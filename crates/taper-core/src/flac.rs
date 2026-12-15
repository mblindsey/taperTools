//! FLAC support through the reference libFLAC (statically linked).
//!
//! FLAC is the lossless format of choice for trading live recordings. This
//! module uses the reference implementation (libFLAC, compiled into the
//! program by the `libflac-sys` crate), the same code as the `flac` command,
//! so files written here are bit-identical in content to `flac -8` and are
//! checked the same way as `flac -t`.
//!
//! Every FLAC file stores the MD5 of its decoded audio in the STREAMINFO
//! header block. That MD5 is what `.ffp` "FLAC fingerprint" files list, so a
//! fingerprint can be checked without decoding ([`read_streaminfo`]), and a
//! full test decodes everything and compares ([`test_file`]).
//!
//! libFLAC reads and writes through callbacks (`dec_*` and `enc_*` below)
//! that use Rust's own file handles, so file names in any encoding and long
//! Windows paths work, and every error ends up as a Rust error.

use std::ffi::{c_void, CStr};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use libflac_sys as ffi;

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::wav::id3v2_len;

/// The parts of a FLAC STREAMINFO block TaperBench uses.
#[derive(Clone, Debug)]
pub struct StreamInfo {
    /// Decoded sample format (bits rounded up to whole bytes).
    pub format: PcmFormat,
    /// Bits per sample as stored (may be e.g. 20; `format` rounds up to bytes).
    pub stored_bits: u16,
    /// Sample frames in the stream; 0 when the encoder didn't know (rare).
    pub total_samples: u64,
    /// MD5 of the decoded audio in WAV layout (the FLAC fingerprint); all zeros
    /// when the encoder didn't compute one.
    pub md5: [u8; 16],
    /// Smallest block (frame) size used, in samples.
    pub min_blocksize: u16,
    /// Largest block size used, in samples.
    pub max_blocksize: u16,
    /// Offset of the "fLaC" marker (non-zero when an ID3v2 tag precedes it).
    pub marker_offset: u64,
}

impl StreamInfo {
    /// The audio MD5 as 32 lowercase hex digits, as `.ffp` files write it.
    pub fn md5_hex(&self) -> String {
        crate::util::hex(&self.md5)
    }
    /// False when the encoder stored no MD5 (all zeros).
    pub fn md5_is_set(&self) -> bool {
        self.md5.iter().any(|b| *b != 0)
    }
    /// Decoded PCM length in bytes.
    pub fn data_len(&self) -> u64 {
        self.total_samples * self.format.block_align() as u64
    }
}

/// Read STREAMINFO directly from the file header (no decoding).
///
/// STREAMINFO must be the first metadata block, right after the `fLaC`
/// marker. Its 34 bytes pack the sample rate (20 bits), channels − 1 (3),
/// bits per sample − 1 (5) and total samples (36) into one 64-bit field.
pub fn read_streaminfo(path: &Path) -> Result<StreamInfo> {
    let mut f = BufReader::new(File::open(path).at(path)?);
    let mut head = [0u8; 10];
    f.read_exact(&mut head).map_err(|_| Error::Unsupported(path.into()))?;
    let mut marker_offset = 0;
    if let Some(len) = id3v2_len(&head) {
        marker_offset = len;
        f.seek(SeekFrom::Start(len)).at(path)?;
        f.read_exact(&mut head[..4]).map_err(|_| Error::Unsupported(path.into()))?;
    }
    if &head[0..4] != b"fLaC" {
        return Err(Error::Unsupported(path.into()));
    }
    f.seek(SeekFrom::Start(marker_offset + 4)).at(path)?;
    let mut bh = [0u8; 4];
    f.read_exact(&mut bh).map_err(|_| Error::format(path, "truncated FLAC header"))?;
    if bh[0] & 0x7f != 0 {
        return Err(Error::format(path, "first FLAC metadata block is not STREAMINFO"));
    }
    let mut si = [0u8; 34];
    f.read_exact(&mut si).map_err(|_| Error::format(path, "truncated STREAMINFO"))?;
    let min_blocksize = u16::from_be_bytes([si[0], si[1]]);
    let max_blocksize = u16::from_be_bytes([si[2], si[3]]);
    let packed = u64::from_be_bytes(si[10..18].try_into().unwrap());
    let sample_rate = (packed >> 44) as u32;
    let channels = ((packed >> 41) & 0x7) as u16 + 1;
    let bits = ((packed >> 36) & 0x1f) as u16 + 1;
    let total_samples = packed & 0xF_FFFF_FFFF;
    let mut md5 = [0u8; 16];
    md5.copy_from_slice(&si[18..34]);
    let format = PcmFormat { sample_rate, channels, bits_per_sample: bits.div_ceil(8) * 8, float: false };
    Ok(StreamInfo { format, stored_bits: bits, total_samples, md5, min_blocksize, max_blocksize, marker_offset })
}

// ---------------------------------------------------------------- decoding

/// What the decoder callbacks share with [`FlacReader`]. libFLAC calls the
/// `dec_*` functions below with a pointer to this as its "client data".
///
/// The callbacks are called from C, so they must never panic: a panic can't
/// unwind through libFLAC and would abort the whole program.
struct DecState {
    /// The file being decoded (read through these callbacks, not by libFLAC
    /// itself, so file names in any encoding and long Windows paths work).
    file: BufReader<File>,
    /// File size, for libFLAC's length and end-of-file queries.
    len: u64,
    /// Decoded PCM in WAV layout not yet handed out by `read`.
    out: Vec<u8>,
    /// How much of `out` has been handed out.
    out_pos: usize,
    /// Container bytes per sample, from STREAMINFO.
    bytes_per_sample: usize,
    /// Channels, from STREAMINFO. Every frame must have this many.
    channels: usize,
    /// First error seen by a callback, reported by the next `read`.
    error: Option<String>,
}

/// libFLAC wants more bytes of the file.
unsafe extern "C" fn dec_read(
    _d: *const ffi::FLAC__StreamDecoder,
    buffer: *mut ffi::FLAC__byte,
    bytes: *mut usize,
    client: *mut c_void,
) -> ffi::FLAC__StreamDecoderReadStatus {
    let st = &mut *(client as *mut DecState);
    let want = *bytes;
    if want == 0 {
        return ffi::FLAC__STREAM_DECODER_READ_STATUS_ABORT;
    }
    let slice = std::slice::from_raw_parts_mut(buffer, want);
    match st.file.read(slice) {
        Ok(0) => {
            *bytes = 0;
            ffi::FLAC__STREAM_DECODER_READ_STATUS_END_OF_STREAM
        }
        Ok(n) => {
            *bytes = n;
            ffi::FLAC__STREAM_DECODER_READ_STATUS_CONTINUE
        }
        Err(e) => {
            st.error = Some(e.to_string());
            ffi::FLAC__STREAM_DECODER_READ_STATUS_ABORT
        }
    }
}

/// libFLAC wants to move in the file (used for seeking and the final MD5 check).
unsafe extern "C" fn dec_seek(
    _d: *const ffi::FLAC__StreamDecoder,
    off: ffi::FLAC__uint64,
    client: *mut c_void,
) -> ffi::FLAC__StreamDecoderSeekStatus {
    let st = &mut *(client as *mut DecState);
    match st.file.seek(SeekFrom::Start(off)) {
        Ok(_) => ffi::FLAC__STREAM_DECODER_SEEK_STATUS_OK,
        Err(_) => ffi::FLAC__STREAM_DECODER_SEEK_STATUS_ERROR,
    }
}

/// libFLAC asks for the current position in the file.
unsafe extern "C" fn dec_tell(
    _d: *const ffi::FLAC__StreamDecoder,
    off: *mut ffi::FLAC__uint64,
    client: *mut c_void,
) -> ffi::FLAC__StreamDecoderTellStatus {
    let st = &mut *(client as *mut DecState);
    match st.file.stream_position() {
        Ok(p) => {
            *off = p;
            ffi::FLAC__STREAM_DECODER_TELL_STATUS_OK
        }
        Err(_) => ffi::FLAC__STREAM_DECODER_TELL_STATUS_ERROR,
    }
}

/// libFLAC asks for the file size.
unsafe extern "C" fn dec_length(
    _d: *const ffi::FLAC__StreamDecoder,
    len: *mut ffi::FLAC__uint64,
    client: *mut c_void,
) -> ffi::FLAC__StreamDecoderLengthStatus {
    let st = &mut *(client as *mut DecState);
    *len = st.len;
    ffi::FLAC__STREAM_DECODER_LENGTH_STATUS_OK
}

/// libFLAC asks whether the end of the file has been reached.
unsafe extern "C" fn dec_eof(_d: *const ffi::FLAC__StreamDecoder, client: *mut c_void) -> ffi::FLAC__bool {
    let st = &mut *(client as *mut DecState);
    match st.file.stream_position() {
        Ok(p) => (p >= st.len) as ffi::FLAC__bool,
        Err(_) => 1,
    }
}

/// libFLAC hands over one decoded frame: one buffer of 32-bit samples per
/// channel. They are interleaved into WAV-layout bytes in `out`.
unsafe extern "C" fn dec_write(
    _d: *const ffi::FLAC__StreamDecoder,
    frame: *const ffi::FLAC__Frame,
    buffer: *const *const ffi::FLAC__int32,
    client: *mut c_void,
) -> ffi::FLAC__StreamDecoderWriteStatus {
    let st = &mut *(client as *mut DecState);
    let h = &(*frame).header;
    let n = h.blocksize as usize;
    let ch = h.channels as usize;
    let bps = st.bytes_per_sample;
    // The output layout comes from STREAMINFO: a frame with another channel
    // count or a deeper sample size (possible only in a damaged or crafted
    // file) would scramble it, so stop with an error instead.
    if ch != st.channels || h.bits_per_sample > bps as u32 * 8 {
        st.error = Some(format!(
            "a frame has {ch} channels of {} bits, but the stream header says {} channels of at most {} bits",
            h.bits_per_sample,
            st.channels,
            bps * 8
        ));
        return ffi::FLAC__STREAM_DECODER_WRITE_STATUS_ABORT;
    }
    // Shift samples whose stored depth is not a whole number of bytes (e.g. 20-bit)
    // up to the container size, as WAV stores them.
    let shift = (bps as u32 * 8).saturating_sub(h.bits_per_sample);
    let chans: Vec<&[i32]> = (0..ch).map(|c| std::slice::from_raw_parts(*buffer.add(c), n)).collect();
    if st.out_pos > 0 {
        st.out.drain(..st.out_pos);
        st.out_pos = 0;
    }
    st.out.reserve(n * ch * bps);
    for i in 0..n {
        for c in &chans {
            let v = c[i] << shift;
            match bps {
                // 8-bit WAV is unsigned.
                1 => st.out.push(v.wrapping_add(128) as u8),
                2 => st.out.extend_from_slice(&(v as i16).to_le_bytes()),
                3 => st.out.extend_from_slice(&v.to_le_bytes()[..3]),
                _ => st.out.extend_from_slice(&v.to_le_bytes()),
            }
        }
    }
    ffi::FLAC__STREAM_DECODER_WRITE_STATUS_CONTINUE
}

/// Metadata blocks are read separately ([`read_streaminfo`], [`crate::tags`]).
unsafe extern "C" fn dec_metadata(
    _d: *const ffi::FLAC__StreamDecoder,
    _m: *const ffi::FLAC__StreamMetadata,
    _client: *mut c_void,
) {
}

/// libFLAC reports a problem in the stream (lost sync, a CRC mismatch, ...).
/// The first one is kept and returned by the next `read`.
unsafe extern "C" fn dec_error(
    _d: *const ffi::FLAC__StreamDecoder,
    status: ffi::FLAC__StreamDecoderErrorStatus,
    client: *mut c_void,
) {
    let st = &mut *(client as *mut DecState);
    let msg = match status {
        ffi::FLAC__STREAM_DECODER_ERROR_STATUS_LOST_SYNC => "lost sync",
        ffi::FLAC__STREAM_DECODER_ERROR_STATUS_BAD_HEADER => "bad frame header",
        ffi::FLAC__STREAM_DECODER_ERROR_STATUS_FRAME_CRC_MISMATCH => "frame CRC mismatch",
        ffi::FLAC__STREAM_DECODER_ERROR_STATUS_UNPARSEABLE_STREAM => "unparseable stream",
        _ => "decoding error",
    };
    if st.error.is_none() {
        st.error = Some(msg.to_string());
    }
}

/// Streams decoded PCM out of a FLAC file.
pub struct FlacReader {
    dec: *mut ffi::FLAC__StreamDecoder,
    state: Box<DecState>,
    info: StreamInfo,
    path: PathBuf,
    done: bool,
    produced: u64,
    /// Bytes of PCM in all: STREAMINFO's count, or, when that is 0
    /// ("unknown", as streaming encoders leave it), what decoding the
    /// file gives.
    len: u64,
}

// The decoder is only used from the thread that owns the reader.
unsafe impl Send for FlacReader {}

impl FlacReader {
    /// Open `path` for decoding (without the MD5 check; see [`FlacReader::open_with`]).
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, false)
    }

    /// `check_md5` makes `finish` compare the decoded audio with STREAMINFO's MD5.
    ///
    /// A file whose STREAMINFO gives no length (0 samples, allowed and left
    /// by encoders writing to a pipe) is decoded once here to measure it,
    /// so [`PcmRead::data_len`](crate::audio::PcmRead::data_len) is right.
    pub fn open_with(path: &Path, check_md5: bool) -> Result<Self> {
        let mut r = Self::open_decoder(path, check_md5)?;
        if r.info.total_samples == 0 {
            let mut m = Self::open_decoder(path, false)?;
            let mut buf = vec![0u8; 1 << 16];
            let mut total = 0u64;
            loop {
                let n = crate::audio::PcmRead::read(&mut m, &mut buf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
            }
            r.len = total;
        }
        Ok(r)
    }

    fn open_decoder(path: &Path, check_md5: bool) -> Result<Self> {
        let info = read_streaminfo(path)?;
        info.format.validate().map_err(|m| Error::format(path, m))?;
        let file = File::open(path).at(path)?;
        let len = file.metadata().at(path)?.len();
        let mut state = Box::new(DecState {
            file: BufReader::with_capacity(1 << 16, file),
            len,
            out: Vec::new(),
            out_pos: 0,
            bytes_per_sample: info.format.bytes_per_sample() as usize,
            channels: info.format.channels as usize,
            error: None,
        });
        unsafe {
            let dec = ffi::FLAC__stream_decoder_new();
            if dec.is_null() {
                return Err(Error::msg("could not allocate FLAC decoder"));
            }
            ffi::FLAC__stream_decoder_set_md5_checking(dec, check_md5 as ffi::FLAC__bool);
            let st = ffi::FLAC__stream_decoder_init_stream(
                dec,
                Some(dec_read),
                Some(dec_seek),
                Some(dec_tell),
                Some(dec_length),
                Some(dec_eof),
                Some(dec_write),
                Some(dec_metadata),
                Some(dec_error),
                &mut *state as *mut DecState as *mut c_void,
            );
            if st != ffi::FLAC__STREAM_DECODER_INIT_STATUS_OK {
                ffi::FLAC__stream_decoder_delete(dec);
                return Err(Error::format(path, "could not initialise FLAC decoder"));
            }
            let len = info.data_len();
            Ok(FlacReader { dec, state, info, path: path.to_path_buf(), done: false, produced: 0, len })
        }
    }

    /// The file's STREAMINFO.
    pub fn info(&self) -> &StreamInfo {
        &self.info
    }

    /// Continue reading from sample frame `frame` (using the seek table
    /// when the file has one), for playback from any point.
    pub fn seek_frame(&mut self, frame: u64) -> Result<()> {
        self.state.out.clear();
        self.state.out_pos = 0;
        let ok = unsafe { ffi::FLAC__stream_decoder_seek_absolute(self.dec, frame) } != 0;
        let err = self.state.error.take();
        if !ok || err.is_some() {
            // After a failed seek the decoder must be flushed before reuse.
            unsafe { ffi::FLAC__stream_decoder_flush(self.dec) };
            return Err(Error::format(&self.path, err.unwrap_or_else(|| format!("can't seek to sample {frame}"))));
        }
        self.produced = frame.saturating_mul(self.info.format.block_align() as u64);
        Ok(())
    }

    /// Finish decoding. Returns Ok(true) when MD5 checking was on and matched
    /// (or was off), Ok(false) on an MD5 mismatch.
    pub fn finish(mut self) -> Result<bool> {
        let ok = unsafe { ffi::FLAC__stream_decoder_finish(self.dec) } != 0;
        self.done = true;
        if let Some(e) = self.state.error.take() {
            return Err(Error::format(&self.path, e));
        }
        Ok(ok)
    }

    /// Decode the next frame into `state.out`; false at the end of the stream.
    fn decode_more(&mut self) -> Result<bool> {
        unsafe {
            let state = ffi::FLAC__stream_decoder_get_state(self.dec);
            if state == ffi::FLAC__STREAM_DECODER_END_OF_STREAM {
                return Ok(false);
            }
            let ok = ffi::FLAC__stream_decoder_process_single(self.dec) != 0;
            if let Some(e) = self.state.error.take() {
                return Err(Error::format(&self.path, e));
            }
            if !ok {
                let state = ffi::FLAC__stream_decoder_get_state(self.dec);
                let s = CStr::from_ptr(*ffi::FLAC__StreamDecoderStateString.as_ptr().add(state as usize));
                return Err(Error::format(&self.path, format!("FLAC decoder failed: {}", s.to_string_lossy())));
            }
            Ok(true)
        }
    }
}

impl crate::audio::PcmRead for FlacReader {
    fn format(&self) -> PcmFormat {
        self.info.format
    }
    fn data_len(&self) -> u64 {
        self.len
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        loop {
            let avail = self.state.out.len() - self.state.out_pos;
            if avail > 0 {
                let n = avail.min(buf.len());
                let p = self.state.out_pos;
                buf[..n].copy_from_slice(&self.state.out[p..p + n]);
                self.state.out_pos += n;
                self.produced += n as u64;
                return Ok(n);
            }
            self.state.out.clear();
            self.state.out_pos = 0;
            if !self.decode_more()? {
                if self.info.total_samples != 0 && self.produced < self.info.data_len() {
                    return Err(Error::format(&self.path, "file is truncated (fewer samples than STREAMINFO says)"));
                }
                return Ok(0);
            }
        }
    }
}

impl Drop for FlacReader {
    fn drop(&mut self) {
        unsafe {
            if !self.done {
                ffi::FLAC__stream_decoder_finish(self.dec);
            }
            ffi::FLAC__stream_decoder_delete(self.dec);
        }
    }
}

/// Fully decode a FLAC file and check frame CRCs and the STREAMINFO MD5
/// (the equivalent of `flac -t`).
pub fn test_file(path: &Path) -> Result<VerifyOutcome> {
    use crate::audio::PcmRead;
    let mut r = FlacReader::open_with(path, true)?;
    let md5_set = r.info.md5_is_set();
    let mut buf = vec![0u8; 1 << 16];
    while r.read(&mut buf)? > 0 {}
    let ok = r.finish()?;
    Ok(if !md5_set {
        VerifyOutcome::NoMd5
    } else if ok {
        VerifyOutcome::Ok
    } else {
        VerifyOutcome::Md5Mismatch
    })
}

/// Result of a full integrity test of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// Decoded cleanly and the stored MD5 matched.
    Ok,
    /// Decoded cleanly, but the encoder stored no MD5 to compare.
    NoMd5,
    /// Decoded, but the audio doesn't match the stored MD5: the file is damaged
    /// (or was edited without updating the MD5).
    Md5Mismatch,
    /// Decoded cleanly, but only the lossy part was there: a hybrid WavPack
    /// file without its `.wvc` correction file. Its stored MD5 is of the
    /// lossless audio, so it can't be checked.
    Lossy,
}

// ---------------------------------------------------------------- encoding

/// What the encoder callbacks share with [`FlacWriter`].
struct EncState {
    file: BufWriter<File>,
    error: Option<String>,
}

/// libFLAC hands over encoded bytes to write to the file.
unsafe extern "C" fn enc_write(
    _e: *const ffi::FLAC__StreamEncoder,
    buffer: *const ffi::FLAC__byte,
    bytes: usize,
    _samples: u32,
    _frame: u32,
    client: *mut c_void,
) -> ffi::FLAC__StreamEncoderWriteStatus {
    let st = &mut *(client as *mut EncState);
    let data = std::slice::from_raw_parts(buffer, bytes);
    match st.file.write_all(data) {
        Ok(()) => ffi::FLAC__STREAM_ENCODER_WRITE_STATUS_OK,
        Err(e) => {
            st.error = Some(e.to_string());
            ffi::FLAC__STREAM_ENCODER_WRITE_STATUS_FATAL_ERROR
        }
    }
}

/// libFLAC moves back to rewrite STREAMINFO (length and MD5) when it finishes.
unsafe extern "C" fn enc_seek(
    _e: *const ffi::FLAC__StreamEncoder,
    off: ffi::FLAC__uint64,
    client: *mut c_void,
) -> ffi::FLAC__StreamEncoderSeekStatus {
    let st = &mut *(client as *mut EncState);
    match st.file.seek(SeekFrom::Start(off)) {
        Ok(_) => ffi::FLAC__STREAM_ENCODER_SEEK_STATUS_OK,
        Err(_) => ffi::FLAC__STREAM_ENCODER_SEEK_STATUS_ERROR,
    }
}

/// libFLAC asks for the current position in the output.
unsafe extern "C" fn enc_tell(
    _e: *const ffi::FLAC__StreamEncoder,
    off: *mut ffi::FLAC__uint64,
    client: *mut c_void,
) -> ffi::FLAC__StreamEncoderTellStatus {
    let st = &mut *(client as *mut EncState);
    match st.file.stream_position() {
        Ok(p) => {
            *off = p;
            ffi::FLAC__STREAM_ENCODER_TELL_STATUS_OK
        }
        Err(_) => ffi::FLAC__STREAM_ENCODER_TELL_STATUS_ERROR,
    }
}

/// FLAC encoder settings.
#[derive(Clone, Debug)]
pub struct FlacOptions {
    /// 0 (fastest) to 8 (smallest).
    pub level: u32,
    /// Decode every frame while encoding and compare (`flac --verify`).
    pub verify: bool,
    /// Encoder threads (libFLAC 1.5+); 1 = single-threaded.
    pub threads: u32,
}

impl Default for FlacOptions {
    fn default() -> Self {
        FlacOptions { level: 8, verify: true, threads: 1 }
    }
}

/// Encodes WAV-layout PCM to a FLAC file.
pub struct FlacWriter {
    enc: *mut ffi::FLAC__StreamEncoder,
    state: Box<EncState>,
    path: PathBuf,
    format: PcmFormat,
    // Bytes of a sample frame split across two `write` calls.
    carry: Vec<u8>,
    // Reused buffer of interleaved samples for libFLAC.
    samples: Vec<i32>,
    finished: bool,
    // Metadata blocks given to the encoder, which must outlive it.
    metadata: Vec<*mut ffi::FLAC__StreamMetadata>,
}

unsafe impl Send for FlacWriter {}

impl FlacWriter {
    /// Create `path` and start a FLAC stream for audio in `format`. With
    /// `total_bytes_hint`, the length goes into STREAMINFO from the start.
    pub fn create(path: &Path, format: PcmFormat, total_bytes_hint: Option<u64>, opts: &FlacOptions) -> Result<Self> {
        Self::create_with(path, format, total_bytes_hint, opts, &[])
    }

    /// [`create`](Self::create), also storing `riff` APPLICATION blocks:
    /// WAV chunks kept the way `flac --keep-foreign-metadata` keeps them
    /// (see [`crate::bwf::RecorderMeta::flac_blocks`]).
    pub fn create_with(
        path: &Path,
        format: PcmFormat,
        total_bytes_hint: Option<u64>,
        opts: &FlacOptions,
        riff_blocks: &[Vec<u8>],
    ) -> Result<Self> {
        format.validate().map_err(|m| Error::format(path, m))?;
        // Checked before the file is created, so a refused job leaves nothing behind.
        if format.channels > 8 {
            return Err(Error::format(
                path,
                format!(
                    "FLAC holds at most 8 channels and this audio has {}; pick fewer channels (polywav split) or write WAV or WavPack",
                    format.channels
                ),
            ));
        }
        let file = File::create(path).at(path)?;
        let mut state = Box::new(EncState { file: BufWriter::with_capacity(1 << 16, file), error: None });
        unsafe {
            let enc = ffi::FLAC__stream_encoder_new();
            if enc.is_null() {
                return Err(Error::msg("could not allocate FLAC encoder"));
            }
            ffi::FLAC__stream_encoder_set_channels(enc, format.channels as u32);
            ffi::FLAC__stream_encoder_set_bits_per_sample(enc, format.bits_per_sample as u32);
            ffi::FLAC__stream_encoder_set_sample_rate(enc, format.sample_rate);
            ffi::FLAC__stream_encoder_set_compression_level(enc, opts.level.min(8));
            ffi::FLAC__stream_encoder_set_verify(enc, opts.verify as ffi::FLAC__bool);
            if opts.threads > 1 {
                ffi::FLAC__stream_encoder_set_num_threads(enc, opts.threads);
            }
            if let Some(b) = total_bytes_hint {
                ffi::FLAC__stream_encoder_set_total_samples_estimate(enc, b / format.block_align() as u64);
            }
            let mut metadata = Vec::new();
            for b in riff_blocks {
                // A block that can't be stored fails the whole file rather
                // than leaving it without the recorder's chunks unnoticed.
                let m = ffi::FLAC__metadata_object_new(ffi::FLAC__METADATA_TYPE_APPLICATION);
                let stored = !m.is_null() && {
                    metadata.push(m);
                    (*m).data.application.id = *b"riff";
                    let mut data = b.clone();
                    // Copied by libFLAC (copy = true), so `data` may go.
                    ffi::FLAC__metadata_object_application_set_data(m, data.as_mut_ptr(), data.len() as u32, 1) != 0
                };
                if !stored {
                    for m in metadata.drain(..) {
                        ffi::FLAC__metadata_object_delete(m);
                    }
                    ffi::FLAC__stream_encoder_delete(enc);
                    return Err(Error::format(path, "could not store the recorder's WAV chunks (out of memory)"));
                }
            }
            if !metadata.is_empty() {
                ffi::FLAC__stream_encoder_set_metadata(enc, metadata.as_mut_ptr(), metadata.len() as u32);
            }
            let st = ffi::FLAC__stream_encoder_init_stream(
                enc,
                Some(enc_write),
                Some(enc_seek),
                Some(enc_tell),
                None,
                &mut *state as *mut EncState as *mut c_void,
            );
            if st != ffi::FLAC__STREAM_ENCODER_INIT_STATUS_OK {
                ffi::FLAC__stream_encoder_delete(enc);
                for m in metadata {
                    ffi::FLAC__metadata_object_delete(m);
                }
                return Err(Error::format(path, format!("could not initialise FLAC encoder (status {st})")));
            }
            Ok(FlacWriter {
                enc,
                state,
                path: path.to_path_buf(),
                format,
                carry: Vec::new(),
                samples: Vec::new(),
                finished: false,
                metadata,
            })
        }
    }

    fn encoder_error(&self) -> Error {
        if let Some(e) = &self.state.error {
            return Error::format(&self.path, e.clone());
        }
        unsafe {
            let state = ffi::FLAC__stream_encoder_get_state(self.enc);
            if state == ffi::FLAC__STREAM_ENCODER_VERIFY_MISMATCH_IN_AUDIO_DATA {
                return Error::format(&self.path, "FLAC verify failed: decoded audio differs from the input");
            }
            let s = CStr::from_ptr(*ffi::FLAC__StreamEncoderStateString.as_ptr().add(state as usize));
            Error::format(&self.path, format!("FLAC encoder failed: {}", s.to_string_lossy()))
        }
    }
}

impl crate::audio::PcmWrite for FlacWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        let block = self.format.block_align() as usize;
        let bps = self.format.bytes_per_sample() as usize;
        let src: &[u8] = if self.carry.is_empty() {
            data
        } else {
            self.carry.extend_from_slice(data);
            &self.carry
        };
        let whole = src.len() / block * block;
        self.samples.clear();
        self.samples.reserve(whole / bps);
        for s in src[..whole].chunks_exact(bps) {
            let v = match bps {
                1 => s[0] as i32 - 128,
                2 => i16::from_le_bytes([s[0], s[1]]) as i32,
                3 => (i32::from_le_bytes([0, s[0], s[1], s[2]])) >> 8,
                _ => i32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            };
            self.samples.push(v);
        }
        let rest = src[whole..].to_vec();
        self.carry = rest;
        let frames = (whole / block) as u32;
        if frames > 0 {
            let ok = unsafe { ffi::FLAC__stream_encoder_process_interleaved(self.enc, self.samples.as_ptr(), frames) };
            if ok == 0 {
                return Err(self.encoder_error());
            }
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        if !self.carry.is_empty() {
            return Err(Error::format(&self.path, "PCM data ended in the middle of a sample frame"));
        }
        let ok = unsafe { ffi::FLAC__stream_encoder_finish(self.enc) } != 0;
        self.finished = true;
        if !ok {
            return Err(self.encoder_error());
        }
        self.state.file.flush().at(&self.path)?;
        Ok(())
    }
}

impl Drop for FlacWriter {
    fn drop(&mut self) {
        unsafe {
            if !self.finished {
                ffi::FLAC__stream_encoder_finish(self.enc);
            }
            ffi::FLAC__stream_encoder_delete(self.enc);
            for m in self.metadata.drain(..) {
                ffi::FLAC__metadata_object_delete(m);
            }
        }
    }
}
