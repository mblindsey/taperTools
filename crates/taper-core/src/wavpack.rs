//! WavPack support through the reference libwavpack (vendored, BSD-3-Clause).
//!
//! WavPack (`.wv`) is a lossless format popular with tapers for high-resolution
//! and 32-bit float recordings, which FLAC can't hold. This module calls the
//! reference C library, compiled into the program from the `vendor` folder by
//! `build.rs`; the declarations below mirror the parts of `wavpack.h` used.
//!
//! Hybrid WavPack files keep a lossy `.wv` plus a `.wvc` correction file; with
//! both present (same name, next to each other) decoding is lossless again,
//! which the reader asks for with `OPEN_WVC`. Like FLAC, WavPack can store the
//! MD5 of the decoded audio, which [`test_file`] checks.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

// Opaque handle owned by libwavpack.
#[repr(C)]
struct WavpackContext {
    _p: [u8; 0],
}

// Mirrors libwavpack's WavpackConfig (field order and types must match the C struct).
#[repr(C)]
struct WavpackConfig {
    bitrate: f32,
    shaping_weight: f32,
    bits_per_sample: c_int,
    bytes_per_sample: c_int,
    qmode: c_int,
    flags: c_int,
    xmode: c_int,
    num_channels: c_int,
    float_norm_exp: c_int,
    block_samples: i32,
    extra_flags: i32,
    sample_rate: i32,
    channel_mask: i32,
    md5_checksum: [u8; 16],
    md5_read: u8,
    num_tag_strings: c_int,
    tag_strings: *mut *mut c_char,
}

impl Default for WavpackConfig {
    fn default() -> Self {
        // An all-zero config (null tag_strings) is what libwavpack expects as a base.
        unsafe { std::mem::zeroed() }
    }
}

// libwavpack calls this with each finished block of encoded bytes.
type BlockOutput = unsafe extern "C" fn(id: *mut c_void, data: *mut c_void, bcount: i32) -> c_int;

extern "C" {
    fn WavpackOpenFileInput(
        name: *const c_char,
        error: *mut c_char,
        flags: c_int,
        norm_offset: c_int,
    ) -> *mut WavpackContext;
    fn WavpackGetMode(wpc: *mut WavpackContext) -> c_int;
    fn WavpackGetQualifyMode(wpc: *mut WavpackContext) -> c_int;
    fn WavpackGetErrorMessage(wpc: *mut WavpackContext) -> *mut c_char;
    fn WavpackUnpackSamples(wpc: *mut WavpackContext, buffer: *mut i32, samples: u32) -> u32;
    fn WavpackGetNumSamples64(wpc: *mut WavpackContext) -> i64;
    fn WavpackGetNumErrors(wpc: *mut WavpackContext) -> c_int;
    fn WavpackLossyBlocks(wpc: *mut WavpackContext) -> c_int;
    fn WavpackCloseFile(wpc: *mut WavpackContext) -> *mut WavpackContext;
    fn WavpackGetSampleRate(wpc: *mut WavpackContext) -> u32;
    fn WavpackGetBitsPerSample(wpc: *mut WavpackContext) -> c_int;
    fn WavpackGetBytesPerSample(wpc: *mut WavpackContext) -> c_int;
    fn WavpackGetNumChannels(wpc: *mut WavpackContext) -> c_int;
    fn WavpackGetMD5Sum(wpc: *mut WavpackContext, data: *mut u8) -> c_int;

    fn WavpackOpenFileOutput(blockout: BlockOutput, wv_id: *mut c_void, wvc_id: *mut c_void) -> *mut WavpackContext;
    fn WavpackSetConfiguration64(
        wpc: *mut WavpackContext,
        config: *mut WavpackConfig,
        total_samples: i64,
        chan_ids: *const u8,
    ) -> c_int;
    fn WavpackStoreMD5Sum(wpc: *mut WavpackContext, data: *mut u8) -> c_int;
    fn WavpackPackInit(wpc: *mut WavpackContext) -> c_int;
    fn WavpackPackSamples(wpc: *mut WavpackContext, buffer: *mut i32, count: u32) -> c_int;
    fn WavpackFlushSamples(wpc: *mut WavpackContext) -> c_int;
    fn WavpackUpdateNumSamples(wpc: *mut WavpackContext, first_block: *mut c_void);
}

// Flags and modes from wavpack.h.
const OPEN_WVC: c_int = 0x1;
const OPEN_FILE_UTF8: c_int = 0x80;
const MODE_LOSSLESS: c_int = 0x2;
const MODE_FLOAT: c_int = 0x8;
const QMODE_DSD_AUDIO: c_int = 0x30;

const CONFIG_FAST_FLAG: c_int = 0x200;
const CONFIG_HIGH_FLAG: c_int = 0x800;
const CONFIG_VERY_HIGH_FLAG: c_int = 0x1000;
const CONFIG_EXTRA_MODE: c_int = 0x2000000;
const CONFIG_MD5_CHECKSUM: c_int = 0x8000000;
#[cfg(test)]
const CONFIG_HYBRID_FLAG: c_int = 0x8;

#[cfg(test)]
thread_local! {
    /// Tests set this to write a hybrid (lossy) file at this many bits per
    /// sample, with no `.wvc`; TaperBench itself only writes lossless files.
    static HYBRID_BITS: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// The path as the C library opens it.
///
/// On macOS and Linux a file name is just bytes, and old trades often have
/// Latin-1 names that aren't valid UTF-8: pass the bytes through as they
/// are. On Windows the library converts UTF-8 to the system's UTF-16 itself
/// (OPEN_FILE_UTF8), but opens files without the long-path prefix, so a path
/// over 260 characters (deep folders of long show names) is first turned
/// into the `\\?\` form, which has no length limit.
fn c_path(path: &Path) -> Result<CString> {
    let nul = || Error::format(path, "file name contains a NUL byte");
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        CString::new(path.as_os_str().as_bytes()).map_err(|_| nul())
    }
    #[cfg(not(unix))]
    {
        let long;
        let path = if path.as_os_str().len() > 240 {
            // canonicalize gives the \\?\C:\... form on Windows.
            long = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            long.as_path()
        } else {
            path
        };
        let s = path.to_str().ok_or_else(|| Error::format(path, "file name is not valid Unicode"))?;
        CString::new(s).map_err(|_| nul())
    }
}

/// The library's last error message for `wpc`.
fn error_message(wpc: *mut WavpackContext) -> String {
    unsafe {
        let p = WavpackGetErrorMessage(wpc);
        if p.is_null() {
            "unknown WavPack error".into()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

/// Streams decoded PCM out of a WavPack file (lossless or hybrid-with-.wvc).
pub struct WavpackReader {
    wpc: *mut WavpackContext,
    path: PathBuf,
    format: PcmFormat,
    total_samples: u64,
    samples_done: u64,
    ibuf: Vec<i32>,
    out: Vec<u8>,
    out_pos: usize,
    md5: Option<Md5>,
    /// Opened by [`WavpackReader::open_lossless`]: a damaged or lossy block
    /// met while decoding is an error, not something to report later.
    strict: bool,
}

unsafe impl Send for WavpackReader {}

impl WavpackReader {
    /// Open `path` (and its `.wvc` correction file, if present) for decoding.
    /// DSD (1-bit) WavPack files are refused: they aren't PCM.
    pub fn open(path: &Path) -> Result<Self> {
        let name = c_path(path)?;
        let mut err = [0 as c_char; 128];
        let wpc = unsafe { WavpackOpenFileInput(name.as_ptr(), err.as_mut_ptr(), OPEN_WVC | OPEN_FILE_UTF8, 0) };
        if wpc.is_null() {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
            return Err(Error::format(path, format!("WavPack: {msg}")));
        }
        let mut r = WavpackReader {
            wpc,
            path: path.to_path_buf(),
            format: PcmFormat::CD,
            total_samples: 0,
            samples_done: 0,
            ibuf: Vec::new(),
            out: Vec::new(),
            out_pos: 0,
            md5: None,
            strict: false,
        };
        unsafe {
            // Float samples come back as their raw 32-bit IEEE bits, already
            // in WAV float layout.
            let float = WavpackGetMode(wpc) & MODE_FLOAT != 0;
            if WavpackGetQualifyMode(wpc) & QMODE_DSD_AUDIO != 0 {
                return Err(Error::format(path, "DSD WavPack files cannot be decoded to PCM yet"));
            }
            let bytes = WavpackGetBytesPerSample(wpc) as u16;
            // The unpack buffer is sized from this count, so it must not be
            // truncated by the cast below (WavPack itself allows 4096).
            let channels = WavpackGetNumChannels(wpc);
            if !(1..=u16::MAX as i32).contains(&channels) {
                return Err(Error::format(path, format!("WavPack file claims {channels} channels")));
            }
            r.format = PcmFormat {
                sample_rate: WavpackGetSampleRate(wpc),
                channels: channels as u16,
                bits_per_sample: bytes * 8,
                float,
            };
            let n = WavpackGetNumSamples64(wpc);
            if n < 0 {
                return Err(Error::format(path, "WavPack file has an unknown length"));
            }
            r.total_samples = n as u64;
        }
        r.format.validate().map_err(|m| Error::format(path, m))?;
        Ok(r)
    }

    /// [`open`](Self::open) for work that needs the lossless audio
    /// (converting, editing, rendering, archiving): a hybrid file without
    /// its `.wvc` correction file is refused, and decoding stops with an
    /// error at a damaged block, or a block the `.wvc` beside it doesn't
    /// correct (one that belongs to another file).
    pub fn open_lossless(path: &Path) -> Result<Self> {
        let mut r = Self::open(path)?;
        if !r.is_lossless() {
            let mut wvc = path.as_os_str().to_os_string();
            wvc.push("c");
            return Err(Error::format(
                path,
                format!(
                    "this is a hybrid (lossy) WavPack file and its correction file {} isn't next to it, so only \
                     the lossy part could be decoded. Put the .wvc beside it, or make listening copies another way",
                    Path::new(&wvc).file_name().unwrap_or_default().to_string_lossy()
                ),
            ));
        }
        r.strict = true;
        Ok(r)
    }

    /// Bits per sample as stored (e.g. 20), before rounding up to whole bytes.
    pub fn stored_bits(&self) -> u32 {
        unsafe { WavpackGetBitsPerSample(self.wpc) as u32 }
    }

    /// False for hybrid (lossy) files opened without their `.wvc` correction
    /// file. Known from the header, before decoding; lossy blocks met while
    /// decoding also clear it.
    pub fn is_lossless(&self) -> bool {
        unsafe { WavpackGetMode(self.wpc) & MODE_LOSSLESS != 0 && WavpackLossyBlocks(self.wpc) == 0 }
    }

    /// The MD5 of the audio stored at encode time, if any.
    pub fn stored_md5(&self) -> Option<[u8; 16]> {
        let mut m = [0u8; 16];
        let ok = unsafe { WavpackGetMD5Sum(self.wpc, m.as_mut_ptr()) } != 0;
        ok.then_some(m)
    }

    /// Compute the MD5 of everything decoded from now on (for [`test_file`]).
    fn enable_md5(&mut self) {
        self.md5 = Some(Md5::new());
    }
}

impl crate::audio::PcmRead for WavpackReader {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        // Saturating: the sample count comes from the file's header.
        self.total_samples.saturating_mul(self.format.block_align() as u64)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if self.out_pos == self.out.len() {
            if self.samples_done >= self.total_samples {
                return Ok(0);
            }
            let ch = self.format.channels as usize;
            let frames = 4096u32;
            self.ibuf.resize(frames as usize * ch, 0);
            let got = unsafe { WavpackUnpackSamples(self.wpc, self.ibuf.as_mut_ptr(), frames) } as usize;
            if got == 0 {
                return Err(Error::format(&self.path, "WavPack file ended early"));
            }
            if self.strict {
                let errors = unsafe { WavpackGetNumErrors(self.wpc) };
                if errors > 0 {
                    return Err(Error::format(&self.path, format!("{errors} damaged WavPack block(s)")));
                }
                if !self.is_lossless() {
                    return Err(Error::format(
                        &self.path,
                        "a block of this WavPack file decoded only lossily: its .wvc correction file doesn't \
                         match it",
                    ));
                }
            }
            self.samples_done += got as u64;
            let bps = self.format.bytes_per_sample() as usize;
            self.out.clear();
            self.out_pos = 0;
            for &v in &self.ibuf[..got * ch] {
                match bps {
                    // 8-bit WAV is unsigned.
                    1 => self.out.push(v.wrapping_add(128) as u8),
                    2 => self.out.extend_from_slice(&(v as i16).to_le_bytes()),
                    3 => self.out.extend_from_slice(&v.to_le_bytes()[..3]),
                    _ => self.out.extend_from_slice(&v.to_le_bytes()),
                }
            }
            if let Some(h) = self.md5.as_mut() {
                h.update(&self.out);
            }
        }
        let n = (self.out.len() - self.out_pos).min(buf.len());
        buf[..n].copy_from_slice(&self.out[self.out_pos..self.out_pos + n]);
        self.out_pos += n;
        Ok(n)
    }
}

impl Drop for WavpackReader {
    fn drop(&mut self) {
        unsafe {
            WavpackCloseFile(self.wpc);
        }
    }
}

/// Decode a WavPack file completely, checking block CRCs and the stored MD5.
/// A hybrid file whose `.wvc` isn't beside it decodes to its lossy part only,
/// which can't match the MD5 of the lossless audio: that's
/// [`VerifyOutcome::Lossy`](crate::flac::VerifyOutcome::Lossy), not damage.
pub fn test_file(path: &Path) -> Result<crate::flac::VerifyOutcome> {
    use crate::audio::PcmRead;
    use crate::flac::VerifyOutcome;
    let mut r = WavpackReader::open(path)?;
    let stored = r.stored_md5();
    r.enable_md5();
    let mut buf = vec![0u8; 1 << 16];
    while r.read(&mut buf)? > 0 {}
    let errors = unsafe { WavpackGetNumErrors(r.wpc) };
    if errors > 0 {
        return Err(Error::format(path, format!("{errors} damaged WavPack block(s)")));
    }
    if !r.is_lossless() {
        return Ok(VerifyOutcome::Lossy);
    }
    let actual: [u8; 16] = r.md5.take().unwrap().finalize().into();
    Ok(match stored {
        None => VerifyOutcome::NoMd5,
        Some(m) if m == actual => VerifyOutcome::Ok,
        Some(_) => VerifyOutcome::Md5Mismatch,
    })
}

// ---------------------------------------------------------------- encoding

/// How hard the encoder works (`wavpack -f`, default, `-h`, `-hh`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WavpackMode {
    /// `-f`: fastest, largest.
    Fast,
    /// Default.
    #[default]
    Normal,
    /// `-h`: smaller, slower (TaperBench's default).
    High,
    /// `-hh`: smallest, slowest to encode and decode.
    VeryHigh,
}

/// WavPack encoder settings.
#[derive(Clone, Debug)]
pub struct WavpackOptions {
    /// Speed / size trade-off.
    pub mode: WavpackMode,
    /// Extra processing level 0-6 (`wavpack -x`).
    pub extra: u8,
}

impl Default for WavpackOptions {
    fn default() -> Self {
        WavpackOptions { mode: WavpackMode::High, extra: 0 }
    }
}

/// What the block callback shares with [`WavpackWriter`].
struct OutState {
    file: BufWriter<File>,
    // A copy of the first block: its header gets the final sample count
    // (WavpackUpdateNumSamples) and is written back when the stream ends.
    first_block: Option<Vec<u8>>,
    error: Option<String>,
}

/// Write one block of encoded bytes (called by libwavpack).
unsafe extern "C" fn block_out(id: *mut c_void, data: *mut c_void, bcount: i32) -> c_int {
    let st = &mut *(id as *mut OutState);
    let bytes = std::slice::from_raw_parts(data as *const u8, bcount as usize);
    if st.first_block.is_none() {
        st.first_block = Some(bytes.to_vec());
    }
    match st.file.write_all(bytes) {
        Ok(()) => 1,
        Err(e) => {
            st.error = Some(e.to_string());
            0
        }
    }
}

/// Encodes WAV-layout PCM (integer or 32-bit float) to a WavPack file, with
/// the audio MD5 stored in the file.
pub struct WavpackWriter {
    wpc: *mut WavpackContext,
    state: Box<OutState>,
    path: PathBuf,
    format: PcmFormat,
    carry: Vec<u8>,
    ibuf: Vec<i32>,
    md5: Md5,
    started: bool,
    closed: bool,
}

unsafe impl Send for WavpackWriter {}

impl WavpackWriter {
    /// Create `path` and start a WavPack stream for audio in `format`.
    pub fn create(path: &Path, format: PcmFormat, opts: &WavpackOptions) -> Result<Self> {
        format.validate().map_err(|m| Error::format(path, m))?;
        if format.float && format.bits_per_sample != 32 {
            return Err(Error::format(path, "WavPack holds 32-bit float, not 64-bit"));
        }
        let file = File::create(path).at(path)?;
        let mut state =
            Box::new(OutState { file: BufWriter::with_capacity(1 << 16, file), first_block: None, error: None });
        let wpc = unsafe {
            WavpackOpenFileOutput(block_out, &mut *state as *mut OutState as *mut c_void, std::ptr::null_mut())
        };
        if wpc.is_null() {
            return Err(Error::msg("could not allocate WavPack encoder"));
        }
        let mut cfg = WavpackConfig {
            bits_per_sample: format.bits_per_sample as c_int,
            bytes_per_sample: format.bytes_per_sample() as c_int,
            num_channels: format.channels as c_int,
            sample_rate: format.sample_rate as i32,
            // Float audio normalised to +/-1.0, as WAV float files are.
            float_norm_exp: if format.float { 127 } else { 0 },
            // Speaker positions. Other counts get the first N WAV speaker
            // positions, as the `wavpack` program gives a plain WAV: with a
            // mask of 0 (no positions), FFmpeg-based players refuse the file.
            channel_mask: match format.channels {
                1 => 0x4,
                2 => 0x3,
                6 => 0x3F,
                8 => 0x63F,
                n @ 3..=18 => (1 << n) - 1,
                _ => 0,
            },
            flags: CONFIG_MD5_CHECKSUM
                | match opts.mode {
                    WavpackMode::Fast => CONFIG_FAST_FLAG,
                    WavpackMode::Normal => 0,
                    WavpackMode::High => CONFIG_HIGH_FLAG,
                    WavpackMode::VeryHigh => CONFIG_HIGH_FLAG | CONFIG_VERY_HIGH_FLAG,
                },
            ..Default::default()
        };
        if opts.extra > 0 {
            cfg.flags |= CONFIG_EXTRA_MODE;
            cfg.xmode = opts.extra.min(6) as c_int;
        }
        #[cfg(test)]
        if let Some(bits) = HYBRID_BITS.with(|h| h.get()) {
            cfg.flags |= CONFIG_HYBRID_FLAG;
            cfg.bitrate = bits;
        }
        let mut w = WavpackWriter {
            wpc,
            state,
            path: path.to_path_buf(),
            format,
            carry: Vec::new(),
            ibuf: Vec::new(),
            md5: Md5::new(),
            started: false,
            closed: false,
        };
        unsafe {
            if WavpackSetConfiguration64(wpc, &mut cfg, -1, std::ptr::null()) == 0 || WavpackPackInit(wpc) == 0 {
                return Err(Error::format(path, format!("WavPack: {}", error_message(wpc))));
            }
        }
        w.started = true;
        Ok(w)
    }

    /// The most useful error after a failed library call: a write error from the
    /// callback if there was one, else libwavpack's own message.
    fn fail(&self) -> Error {
        match &self.state.error {
            Some(e) => Error::format(&self.path, e.clone()),
            None => Error::format(&self.path, format!("WavPack: {}", error_message(self.wpc))),
        }
    }
}

impl crate::audio::PcmWrite for WavpackWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.md5.update(data);
        let block = self.format.block_align() as usize;
        let bps = self.format.bytes_per_sample() as usize;
        self.carry.extend_from_slice(data);
        let whole = self.carry.len() / block * block;
        if whole == 0 {
            return Ok(());
        }
        self.ibuf.clear();
        for s in self.carry[..whole].chunks_exact(bps) {
            self.ibuf.push(match bps {
                1 => s[0] as i32 - 128,
                2 => i16::from_le_bytes([s[0], s[1]]) as i32,
                3 => i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8,
                _ => i32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            });
        }
        self.carry.drain(..whole);
        let frames = (whole / block) as u32;
        if unsafe { WavpackPackSamples(self.wpc, self.ibuf.as_mut_ptr(), frames) } == 0 {
            return Err(self.fail());
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        if !self.carry.is_empty() {
            return Err(Error::format(&self.path, "PCM data ended in the middle of a sample frame"));
        }
        let mut digest: [u8; 16] = std::mem::take(&mut self.md5).finalize().into();
        unsafe {
            if WavpackFlushSamples(self.wpc) == 0 {
                return Err(self.fail());
            }
            WavpackStoreMD5Sum(self.wpc, digest.as_mut_ptr());
            if WavpackFlushSamples(self.wpc) == 0 {
                return Err(self.fail());
            }
            // Rewrite the first block now that the total length is known.
            if let Some(mut first) = self.state.first_block.take() {
                WavpackUpdateNumSamples(self.wpc, first.as_mut_ptr() as *mut c_void);
                let path = self.path.clone();
                self.state.file.flush().at(&path)?;
                self.state.file.seek(SeekFrom::Start(0)).at(&path)?;
                self.state.file.write_all(&first).at(&path)?;
            }
            WavpackCloseFile(self.wpc);
        }
        self.closed = true;
        let path = self.path.clone();
        self.state.file.flush().at(&path)?;
        Ok(())
    }
}

impl Drop for WavpackWriter {
    fn drop(&mut self) {
        if !self.closed {
            unsafe {
                WavpackCloseFile(self.wpc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{PcmRead, PcmWrite};
    use crate::flac::VerifyOutcome;

    /// A second of 16-bit stereo noise, which a 3-bit hybrid file can't hold
    /// exactly.
    fn noise() -> Vec<u8> {
        let mut x = 0x1234_5678u32;
        (0..44100 * 4)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    fn write(path: &Path, hybrid: Option<f32>) {
        HYBRID_BITS.with(|h| h.set(hybrid));
        let mut w = WavpackWriter::create(path, PcmFormat::CD, &WavpackOptions::default()).unwrap();
        HYBRID_BITS.with(|h| h.set(None));
        w.write(&noise()).unwrap();
        Box::new(w).finish().unwrap();
    }

    #[test]
    fn a_hybrid_file_without_its_wvc_is_lossy_not_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let lossy = dir.path().join("lossy.wv");
        write(&lossy, Some(3.0));
        let mut r = WavpackReader::open(&lossy).unwrap();
        assert!(!r.is_lossless());
        assert!(r.stored_md5().is_some());
        // It really is lossy: the decode differs from the source.
        let mut got = Vec::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        assert_eq!(got.len(), noise().len());
        assert_ne!(got, noise());
        assert_eq!(test_file(&lossy).unwrap(), VerifyOutcome::Lossy);

        // A lossless file still has its MD5 checked.
        let lossless = dir.path().join("lossless.wv");
        write(&lossless, None);
        assert_eq!(test_file(&lossless).unwrap(), VerifyOutcome::Ok);
    }

    /// Only the lossy part of a hybrid file is never taken for the
    /// recording (review TB-05): opening it to convert, edit or render is
    /// refused, so it can't become a FLAC that looks lossless.
    #[test]
    fn a_hybrid_file_without_its_wvc_is_never_converted() {
        let dir = tempfile::tempdir().unwrap();
        let lossy = dir.path().join("lossy.wv");
        write(&lossy, Some(3.0));
        let e = crate::audio::open(&lossy).err().expect("refused");
        assert!(e.to_string().contains("lossy.wvc"), "{e}");
        let flac = dir.path().join("lossy.flac");
        let spec = crate::ops::OutputSpec { format: crate::OutputFormat::Flac, ..Default::default() };
        assert!(crate::ops::convert(&lossy, &flac, &spec).is_err());
        assert!(!flac.exists());
        // Its length still shows.
        assert_eq!(crate::audio::info(&lossy).unwrap().data_len, noise().len() as u64);
        // A lossless file converts.
        let lossless = dir.path().join("lossless.wv");
        write(&lossless, None);
        crate::ops::convert(&lossless, &flac, &spec).unwrap();
        assert_eq!(crate::ops::cmp(&lossless, &flac).unwrap(), crate::ops::CmpResult::Identical);
    }
}
