//! Shorten (.shn), Monkey's Audio (.ape) and True Audio (.tta).
//!
//! Decoding uses pure-Rust codecs: TaperBench's own Shorten decoder (in
//! [`crate::shorten`], which also makes seek tables), `ape-decoder` and
//! `oxideav-tta`; encoding uses `oxideav-shorten`, `oxideav-ape` and
//! `oxideav-tta`.
//!
//! These are older lossless formats still found in live-music archives:
//! Shorten was the original etree trading format (many 1990s and early 2000s
//! circulations are still `.shn`), and Monkey's Audio and TTA turn up in
//! older trades. TaperBench reads all three so they can be checked and
//! converted to FLAC, and writes them for people who need to match an
//! existing circulation.
//!
//! # Memory
//!
//! Decoded audio is never held whole, so a two-hour set does not need
//! gigabytes. Monkey's Audio and TTA are read from the file one frame at a
//! time. Shorten has no frames (its optional seek tables, see
//! [`crate::shorten`], are for players) and its decoder reads from a byte
//! slice, so the compressed file is read into memory (about half the
//! size of the audio as WAV) and decoded block by block on a helper thread.
//! Opening a Shorten file decodes it once to count its length (its header
//! has none), keeping nothing.
//!
//! The encoders take audio in pieces and keep only the compressed result
//! until `finish` writes the file, because Shorten and TTA put the total
//! length in their header and Monkey's Audio's encoder assembles its file
//! at the end.
//!
//! The guard function below wraps every call into these young codec crates:
//! see its comment.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver};

use crate::audio::{PcmRead, PcmWrite};
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

// ---------------------------------------------------------------- helpers

/// Run a third-party decoder call, turning a panic inside it into an error.
///
/// These codec crates are young and assume well-formed input; a damaged or
/// hostile file can make them hit an out-of-range index or an arithmetic
/// overflow. Reading one bad file must report that file, not take the whole
/// program down (in the GUI that would lose the user's other work).
///
/// The panic's own message (`thread '…' panicked at …/dec.rs`) is kept
/// off stderr while the call runs, where it would read like a crash on the
/// command line: the error returned says what happened.
pub(crate) fn guard<T>(path: &Path, codec: &str, f: impl FnOnce() -> T) -> Result<T> {
    quiet_panics_in_guard();
    IN_GUARD.with(|g| g.set(g.get() + 1));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    IN_GUARD.with(|g| g.set(g.get() - 1));
    r.map_err(|_| Error::format(path, format!("{codec}: the file is damaged (the decoder gave up)")))
}

thread_local! {
    /// How many [`guard`] calls this thread is inside.
    static IN_GUARD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Install, once, a panic hook that stays silent for panics inside
/// [`guard`] on the same thread and hands every other panic to the hook
/// that was there before (Rust's default message, or the app's own).
fn quiet_panics_in_guard() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let earlier = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if IN_GUARD.with(|g| g.get()) == 0 {
                earlier(info);
            }
        }));
    });
}

/// Interleaved i32 samples (right-justified) to WAV-layout bytes.
///
/// `bytes_per_sample` is 1 to 4; 8-bit output is unsigned, as WAV stores it.
pub fn samples_to_bytes(samples: &[i32], bytes_per_sample: usize, out: &mut Vec<u8>) {
    out.reserve(samples.len() * bytes_per_sample);
    for &v in samples {
        match bytes_per_sample {
            // 8-bit WAV is unsigned: shift the signed value up by 128.
            1 => out.push(v.wrapping_add(128) as u8),
            2 => out.extend_from_slice(&(v as i16).to_le_bytes()),
            3 => out.extend_from_slice(&v.to_le_bytes()[..3]),
            _ => out.extend_from_slice(&v.to_le_bytes()),
        }
    }
}

/// WAV-layout bytes to interleaved i32 samples.
///
/// The inverse of [`samples_to_bytes`]: 8-bit input is unsigned, wider input
/// signed little-endian; 24-bit samples are sign-extended with an arithmetic
/// shift.
pub fn bytes_to_samples(data: &[u8], bytes_per_sample: usize) -> Vec<i32> {
    data.chunks_exact(bytes_per_sample)
        .map(|s| match bytes_per_sample {
            1 => s[0] as i32 - 128,
            2 => i16::from_le_bytes([s[0], s[1]]) as i32,
            3 => i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8,
            _ => i32::from_le_bytes([s[0], s[1], s[2], s[3]]),
        })
        .collect()
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).at(path)
}

/// Parse the fmt chunk of a RIFF/WAVE header held in memory (the header a
/// Shorten file stores verbatim). Returns the PCM format.
fn format_from_wav_header(h: &[u8]) -> Option<PcmFormat> {
    if h.len() < 12 || &h[0..4] != b"RIFF" || &h[8..12] != b"WAVE" {
        return None;
    }
    let mut p = 12;
    while p + 8 <= h.len() {
        let size = u32::from_le_bytes(h[p + 4..p + 8].try_into().ok()?) as usize;
        if &h[p..p + 4] == b"fmt " && p + 8 + 16 <= h.len() {
            let b = &h[p + 8..];
            return Some(PcmFormat {
                channels: u16::from_le_bytes([b[2], b[3]]),
                sample_rate: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
                bits_per_sample: u16::from_le_bytes([b[14], b[15]]),
                float: false,
            });
        }
        p = p.saturating_add(8).saturating_add(size).saturating_add(size & 1);
    }
    None
}

/// Bytes of decoded PCM a reader hands over at a time.
const CHUNK_BYTES: usize = 1 << 16;

/// The highest sample rate TTA can store (its header field is 23 bits).
const TTA_MAX_RATE: u32 = 0x7F_FFFF;

// ---------------------------------------------------------------- Shorten

/// The most verbatim (stored header) bytes kept from a Shorten file. The WAV
/// header is at the start and is all that is used.
const SHN_VERBATIM_KEEP: usize = 1 << 20;

/// The most samples held back while decoding, waiting for the other
/// channels to catch up (all channels together). Blocks arrive one channel
/// at a time, so a real file holds at most a block per channel; a damaged
/// or crafted stream that keeps feeding some channels (changing the block
/// size partway through a round, say) must not grow memory without end.
const SHN_MAX_SKEW: usize = 1 << 24;

/// Decode a Shorten stream block by block, calling `on_frames` with each run
/// of whole sample frames (interleaved, as the decoder gives them). Stops
/// early when `on_frames` returns false. Verbatim bytes (the stored WAV
/// header) are appended to `verbatim`, up to [`SHN_VERBATIM_KEEP`].
fn shn_walk(
    bytes: &[u8],
    verbatim: &mut Vec<u8>,
    mut on_frames: impl FnMut(&[i32]) -> bool,
) -> std::result::Result<crate::shorten::StreamInfo, String> {
    use crate::shorten::Event;
    let mut queues: Vec<VecDeque<i32>> = Vec::new();
    // Samples in all the queues together.
    let mut queued = 0usize;
    let mut inter = Vec::new();
    let mut failed = None;
    let (info, _) = crate::shorten::walk(bytes, None, |ev| match ev {
        Event::Header(h) => {
            queues = vec![VecDeque::new(); h.channels as usize];
            true
        }
        Event::Verbatim(b) => {
            let room = SHN_VERBATIM_KEEP.saturating_sub(verbatim.len());
            verbatim.extend_from_slice(&b[..b.len().min(room)]);
            true
        }
        Event::Block { channel, samples } => {
            queues[channel].extend(samples);
            queued += samples.len();
            if queued > SHN_MAX_SKEW {
                failed = Some("channels run far ahead of each other");
                return false;
            }
            // Blocks come channel by channel: a frame is whole once the
            // last channel's block is in.
            let Some(n) = queues.iter().map(VecDeque::len).min().filter(|_| channel + 1 == queues.len()) else {
                return true;
            };
            inter.clear();
            inter.reserve(n * queues.len());
            for _ in 0..n {
                for q in &mut queues {
                    inter.push(q.pop_front().unwrap_or(0));
                }
            }
            queued -= n * queues.len();
            on_frames(&inter)
        }
    })?;
    if let Some(m) = failed {
        return Err(m.into());
    }
    Ok(info)
}

/// What a counting pass over a Shorten file found.
struct ShnScan {
    format: PcmFormat,
    /// The stream stores unsigned 8-bit samples as their raw byte value.
    unsigned8: bool,
    frames: u64,
}

/// Decode a whole Shorten file to learn its format and length, keeping
/// none of the audio. Shorten stores no sample rate of its own: it comes
/// from the copy of the original WAV header Shorten keeps inside the file,
/// and is assumed to be 44.1 kHz when there is none.
fn shn_scan(path: &Path, bytes: &[u8]) -> Result<ShnScan> {
    let mut verbatim = Vec::new();
    let mut samples = 0u64;
    let h = guard(path, "Shorten", || {
        shn_walk(bytes, &mut verbatim, |f| {
            samples += f.len() as u64;
            true
        })
    })?
    .map_err(|e| Error::format(path, format!("Shorten: {e}")))?;
    let bits: u16 = match h.filetype {
        1 | 2 => 8, // s8 / u8
        3..=6 => 16,
        t => return Err(Error::format(path, format!("unsupported Shorten sample type {t}"))),
    };
    let channels = h.channels as u16;
    let format = match format_from_wav_header(&verbatim) {
        Some(f) if f.channels == channels && f.bits_per_sample == bits => f,
        // No (or a non-WAV) stored header: Shorten itself stores no sample rate.
        _ => PcmFormat { sample_rate: 44100, channels, bits_per_sample: bits, float: false },
    };
    format.validate().map_err(|m| Error::format(path, m))?;
    Ok(ShnScan { format, unsigned8: h.filetype == 2, frames: samples / channels as u64 })
}

/// Format and PCM length of a Shorten file. Shorten keeps no length in its
/// header, so this decodes the file (without keeping the audio).
pub fn shn_info(path: &Path) -> Result<(PcmFormat, u64)> {
    let s = shn_scan(path, &read_file(path)?)?;
    Ok((s.format, s.frames * s.format.block_align() as u64))
}

/// Streams a Shorten file: a helper thread decodes it block by block and
/// hands over the PCM a chunk at a time. See the module notes on memory.
pub struct ShnReader {
    format: PcmFormat,
    total: u64,
    rx: Receiver<Result<Vec<u8>>>,
    chunk: Vec<u8>,
    pos: usize,
    done: bool,
}

/// Open a Shorten file for reading.
pub fn open_shn(path: &Path) -> Result<ShnReader> {
    let bytes = read_file(path)?;
    let scan = shn_scan(path, &bytes)?;
    let format = scan.format;
    // A few chunks of read-ahead; the thread waits when they are full.
    let (tx, rx) = sync_channel::<Result<Vec<u8>>>(4);
    let p = path.to_path_buf();
    std::thread::Builder::new()
        .name("shn-decode".into())
        .spawn(move || {
            let bps = format.bytes_per_sample() as usize;
            let mut out: Vec<u8> = Vec::with_capacity(CHUNK_BYTES * 2);
            let mut open = true;
            let walked = guard(&p, "Shorten", || {
                shn_walk(&bytes, &mut Vec::new(), |f| {
                    let mut adjusted;
                    let f = if scan.unsigned8 {
                        // Unsigned 8-bit Shorten streams carry the raw unsigned byte value.
                        adjusted = f.to_vec();
                        adjusted.iter_mut().for_each(|v| *v = v.wrapping_sub(128));
                        &adjusted[..]
                    } else {
                        f
                    };
                    samples_to_bytes(f, bps, &mut out);
                    if out.len() >= CHUNK_BYTES {
                        open = tx.send(Ok(std::mem::take(&mut out))).is_ok();
                    }
                    open
                })
            });
            let res = match walked {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(e)) => Err(Error::format(&p, format!("Shorten: {e}"))),
                Err(e) => Err(e),
            };
            if open && !out.is_empty() {
                let _ = tx.send(Ok(out));
            }
            if let Err(e) = res {
                let _ = tx.send(Err(e));
            }
        })
        .at(path)?;
    let total = scan.frames * format.block_align() as u64;
    Ok(ShnReader { format, total, rx, chunk: Vec::new(), pos: 0, done: false })
}

impl PcmRead for ShnReader {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        self.total
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        while self.pos == self.chunk.len() {
            if self.done {
                return Ok(0);
            }
            match self.rx.recv() {
                Ok(Ok(c)) => (self.chunk, self.pos) = (c, 0),
                Ok(Err(e)) => {
                    self.done = true;
                    return Err(e);
                }
                // The thread is finished.
                Err(_) => self.done = true,
            }
        }
        let n = (self.chunk.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.chunk[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

// ---------------------------------------------------------------- Monkey's Audio

/// Streams a Monkey's Audio file, decoding one frame at a time.
pub struct ApeReader {
    dec: ape_decoder::ApeDecoder<BufReader<File>>,
    format: PcmFormat,
    total: u64,
    frame: u32,
    out: Vec<u8>,
    pos: usize,
    path: PathBuf,
}

impl ApeReader {
    /// Open a Monkey's Audio file and read its header.
    pub fn open(path: &Path) -> Result<Self> {
        let f = BufReader::with_capacity(1 << 16, File::open(path).at(path)?);
        let dec = guard(path, "Monkey's Audio", || ape_decoder::ApeDecoder::new(f))?
            .map_err(|e| Error::format(path, format!("Monkey's Audio: {e}")))?;
        let i = dec.info();
        if i.is_floating_point {
            return Err(Error::format(path, "floating-point Monkey's Audio files are not supported"));
        }
        let format = PcmFormat {
            sample_rate: i.sample_rate,
            channels: i.channels,
            bits_per_sample: i.bits_per_sample,
            float: false,
        };
        format.validate().map_err(|m| Error::format(path, m))?;
        // A damaged header can claim any sample count; don't let it wrap.
        let total = i.total_samples.saturating_mul(format.block_align() as u64);
        Ok(ApeReader { dec, format, total, frame: 0, out: Vec::new(), pos: 0, path: path.to_path_buf() })
    }

    /// Check the MD5 Monkey's Audio stores over the compressed file (3.98+).
    pub fn verify_md5(&mut self) -> Result<bool> {
        let path = self.path.clone();
        let dec = &mut self.dec;
        guard(&path, "Monkey's Audio", || dec.verify_md5())?
            .map_err(|e| Error::format(&path, format!("Monkey's Audio: {e}")))
    }
}

impl PcmRead for ApeReader {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        self.total
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if self.pos == self.out.len() {
            if self.frame >= self.dec.total_frames() {
                return Ok(0);
            }
            let (dec, frame) = (&mut self.dec, self.frame);
            self.out = guard(&self.path, "Monkey's Audio", || dec.decode_frame(frame))?
                .map_err(|e| Error::format(&self.path, format!("Monkey's Audio frame {}: {e}", self.frame)))?;
            self.frame += 1;
            self.pos = 0;
        }
        let n = (self.out.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

// ---------------------------------------------------------------- TTA

/// Streams a TTA (True Audio) file one frame at a time. TTA frames are about
/// a second long and decode on their own, so only the header, the seek
/// table and one frame are in memory.
pub struct TtaReader {
    file: BufReader<File>,
    path: PathBuf,
    file_size: u64,
    /// Where the TTA stream starts (after an ID3v2 tag, if any).
    base: u64,
    header: oxideav_tta::StreamHeader,
    frames: Vec<oxideav_tta::FrameDescriptor>,
    next: usize,
    format: PcmFormat,
    total: u64,
    raw: Vec<u8>,
    out: Vec<u8>,
    pos: usize,
}

impl TtaReader {
    /// Open a TTA file and read its header and seek table.
    pub fn open(path: &Path) -> Result<Self> {
        let bad = |m: &str| Error::format(path, format!("TTA: {m}"));
        let mut f = File::open(path).at(path)?;
        let file_size = f.metadata().at(path)?.len();
        let mut head = [0u8; 10];
        let n = read_up_to(&mut f, &mut head).at(path)?;
        let base = crate::wav::id3v2_len(&head[..n]).unwrap_or(0);
        f.seek(SeekFrom::Start(base)).at(path)?;
        let mut h = [0u8; 22];
        f.read_exact(&mut h).map_err(|_| bad("the header is cut off"))?;
        if &h[0..4] != b"TTA1" {
            return Err(bad("not a TTA1 stream"));
        }
        // Size the seek table from the header before reading it, so a damaged
        // header can't ask for more than the file holds.
        let rate = u32::from_le_bytes([h[10], h[11], h[12], h[13]]) as u64;
        let total_samples = u32::from_le_bytes([h[14], h[15], h[16], h[17]]) as u64;
        let regular = rate * 256 / 245;
        if regular == 0 {
            return Err(bad(&format!("unsupported sample rate {rate}")));
        }
        let table_len = total_samples.div_ceil(regular) * 4 + 4;
        if base + 22 + table_len > file_size {
            return Err(bad("the file is cut off (seek table)"));
        }
        let mut prefix = h.to_vec();
        prefix.resize(22 + table_len as usize, 0);
        f.read_exact(&mut prefix[22..]).at(path)?;
        let dec = guard(path, "TTA", || oxideav_tta::Decoder::new(&prefix).map(|d| (d.header, d.frames)))?;
        let (header, frames) = dec.map_err(|e| bad(&e.to_string()))?;
        let format = PcmFormat {
            sample_rate: header.sample_rate,
            channels: header.channels,
            bits_per_sample: header.bits_per_sample,
            float: false,
        };
        format.validate().map_err(|m| Error::format(path, m))?;
        let total = header.total_samples as u64 * format.block_align() as u64;
        Ok(TtaReader {
            file: BufReader::with_capacity(1 << 16, f),
            path: path.to_path_buf(),
            file_size,
            base,
            header,
            frames,
            next: 0,
            format,
            total,
            raw: Vec::new(),
            out: Vec::new(),
            pos: 0,
        })
    }

    fn decode_next(&mut self) -> Result<bool> {
        let Some(&d) = self.frames.get(self.next) else { return Ok(false) };
        let i = self.next;
        let bad = |m: String| Error::format(&self.path, format!("TTA frame {i}: {m}"));
        let off = self.base.saturating_add(d.file_offset);
        let size = d.disk_size as u64;
        if off.saturating_add(size) > self.file_size {
            return Err(bad("the file is cut off".into()));
        }
        // A compressed frame is never much bigger than its audio as PCM.
        let pcm_size = d.sample_count as u64 * self.format.block_align() as u64;
        if size > pcm_size * 2 + 4096 {
            return Err(bad("the seek table is damaged".into()));
        }
        self.raw.resize(size as usize, 0);
        self.file.seek(SeekFrom::Start(off)).at(&self.path)?;
        self.file.read_exact(&mut self.raw).at(&self.path)?;
        let (header, raw) = (&self.header, &self.raw);
        let pcm =
            guard(&self.path, "TTA", || oxideav_tta::decode_frame(header, &d, raw))?.map_err(|e| bad(e.to_string()))?;
        self.out.clear();
        samples_to_bytes(&pcm, self.format.bytes_per_sample() as usize, &mut self.out);
        self.pos = 0;
        self.next += 1;
        Ok(true)
    }
}

/// Read until `buf` is full or the file ends; returns bytes read.
fn read_up_to(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match f.read(&mut buf[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

/// Open a TTA file for reading.
pub fn open_tta(path: &Path) -> Result<TtaReader> {
    TtaReader::open(path)
}

impl PcmRead for TtaReader {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        self.total
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        while self.pos == self.out.len() {
            if !self.decode_next()? {
                return Ok(0);
            }
        }
        let n = (self.out.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

// ---------------------------------------------------------------- encoders

/// The formats [`LegacyWriter`] can encode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyCodec {
    /// Shorten.
    Shn,
    /// Monkey's Audio.
    Ape,
    /// True Audio.
    Tta,
}

/// Settings for the encoders in this module.
#[derive(Clone, Debug)]
pub struct LegacyOptions {
    /// Monkey's Audio compression level: 1 fast, 2 normal, 3 high, 4 extra
    /// high, 5 insane.
    pub ape_level: u8,
    /// Append a seek table to mono and stereo Shorten files, as `shorten`
    /// 3.x does by default (see [`crate::shorten`]).
    pub shn_seek_table: bool,
}

impl Default for LegacyOptions {
    fn default() -> Self {
        LegacyOptions { ape_level: 2, shn_seek_table: true }
    }
}

/// Encodes PCM as it arrives and writes the file at `finish`. Only the
/// compressed audio is kept in memory (see the module notes).
pub struct LegacyWriter {
    path: PathBuf,
    format: PcmFormat,
    /// Bytes of a sample frame split across `write` calls.
    rem: Vec<u8>,
    data_len: u64,
    enc: Encoder,
    /// Append a Shorten seek table at `finish`.
    seek_table: bool,
}

enum Encoder {
    Shn(Box<ShnEncoder>),
    Tta(TtaEncoder),
    Ape(Box<oxideav_ape::ApeEncoder>),
}

impl LegacyWriter {
    /// Start a file in `codec`. Formats each codec can't hold are refused here,
    /// before any audio is collected.
    pub fn create(path: &Path, codec: LegacyCodec, format: PcmFormat, opts: &LegacyOptions) -> Result<Self> {
        let ok = match codec {
            LegacyCodec::Shn => matches!(format.bits_per_sample, 8 | 16),
            LegacyCodec::Ape => matches!(format.bits_per_sample, 8 | 16 | 24) && format.channels <= 2,
            // TTA's frame length comes from the sample rate, which it caps at
            // 8,388,607 Hz: above that a frame would never fill, and all the
            // audio would pile up in memory before the encoder refused it.
            LegacyCodec::Tta => {
                matches!(format.bits_per_sample, 16 | 24) && format.channels <= 6 && format.sample_rate <= TTA_MAX_RATE
            }
        };
        if !ok {
            let name = match codec {
                LegacyCodec::Shn => "Shorten supports 8- and 16-bit audio only",
                LegacyCodec::Ape => "Monkey's Audio output supports 8/16/24-bit mono or stereo only",
                LegacyCodec::Tta => {
                    "TTA output supports 16- and 24-bit audio with up to 6 channels, at up to 8,388,607 Hz, only"
                }
            };
            return Err(Error::format(path, format!("{name} (input is {format})")));
        }
        let enc = match codec {
            LegacyCodec::Shn => Encoder::Shn(Box::new(ShnEncoder::new(format))),
            LegacyCodec::Tta => Encoder::Tta(TtaEncoder::new(format)),
            LegacyCodec::Ape => {
                use oxideav_ape::header::CompressionLevel as L;
                let level = match opts.ape_level {
                    0 | 1 => L::Fast,
                    2 => L::Normal,
                    3 => L::High,
                    4 => L::ExtraHigh,
                    _ => L::Insane,
                };
                let cfg =
                    oxideav_ape::EncoderConfig::new(level, format.channels, format.sample_rate, format.bits_per_sample);
                let enc = guard(path, "Monkey's Audio", || oxideav_ape::ApeEncoder::new(cfg))?
                    .map_err(|e| Error::format(path, format!("Monkey's Audio: {e}")))?;
                Encoder::Ape(Box::new(enc))
            }
        };
        // Create the file now so path errors show up before any work.
        File::create(path).at(path)?;
        let seek_table = codec == LegacyCodec::Shn && opts.shn_seek_table && format.channels <= 2;
        Ok(LegacyWriter { path: path.to_path_buf(), format, rem: Vec::new(), data_len: 0, enc, seek_table })
    }

    /// Encode whole sample frames.
    fn push(&mut self, data: &[u8]) -> Result<()> {
        let samples = bytes_to_samples(data, self.format.bytes_per_sample() as usize);
        let path = &self.path;
        match &mut self.enc {
            Encoder::Shn(e) => guard(path, "Shorten", || e.push(&samples))?,
            Encoder::Tta(e) => guard(path, "TTA", || e.push(&samples))?,
            Encoder::Ape(e) => guard(path, "Monkey's Audio", || {
                let planes = deinterleave(&samples, self.format.channels as usize);
                let refs: Vec<&[i32]> = planes.iter().map(Vec::as_slice).collect();
                e.push_samples(&refs).map_err(|e| e.to_string())
            })?,
        }
        .map_err(|e| Error::format(path, format!("{}: {e}", self.enc.name())))
    }
}

impl Encoder {
    fn name(&self) -> &'static str {
        match self {
            Encoder::Shn(_) => "Shorten",
            Encoder::Tta(_) => "TTA",
            Encoder::Ape(_) => "Monkey's Audio",
        }
    }
}

/// Interleaved samples to one vector per channel.
fn deinterleave(samples: &[i32], ch: usize) -> Vec<Vec<i32>> {
    let mut planes = vec![Vec::with_capacity(samples.len() / ch); ch];
    for (i, v) in samples.iter().enumerate() {
        planes[i % ch].push(*v);
    }
    planes
}

impl PcmWrite for LegacyWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.data_len += data.len() as u64;
        let block = self.format.block_align() as usize;
        if self.rem.is_empty() {
            let whole = data.len() / block * block;
            self.push(&data[..whole])?;
            self.rem.extend_from_slice(&data[whole..]);
        } else {
            let mut buf = std::mem::take(&mut self.rem);
            buf.extend_from_slice(data);
            let whole = buf.len() / block * block;
            self.push(&buf[..whole])?;
            buf.drain(..whole);
            self.rem = buf;
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<()> {
        let LegacyWriter { path, format, rem, data_len, enc, seek_table } = *self;
        if !rem.is_empty() {
            return Err(Error::format(&path, "PCM data ended in the middle of a sample frame"));
        }
        let name = enc.name();
        let pieces = match enc {
            Encoder::Shn(e) => {
                let wav = crate::wav::canonical_header(format, data_len)?;
                guard(&path, name, || e.finish(&wav))?
            }
            Encoder::Tta(e) => guard(&path, name, || e.finish())?,
            Encoder::Ape(e) => {
                guard(&path, name, || e.finish().map(|f| vec![Piece::bytes(f)]).map_err(|e| e.to_string()))?
            }
        }
        .map_err(|e| Error::format(&path, format!("{name}: {e}")))?;
        // Written piece by piece, so the file is not copied whole once more.
        let mut out = BitSink::new(std::io::BufWriter::with_capacity(1 << 16, File::create(&path).at(&path)?));
        for p in &pieces {
            out.push(&p.data, p.bits).at(&path)?;
        }
        out.finish().at(&path)?.flush().at(&path)?;
        if seek_table {
            // Made from the finished stream, which is read back for it (the
            // pieces above are bit strings, not yet bytes).
            let shn = read_file(&path)?;
            let table = guard(&path, "Shorten", || crate::shorten::build_table(&shn))?
                .map_err(|e| Error::format(&path, format!("Shorten seek table: {e}")))?;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).at(&path)?;
            f.write_all(&table.to_appended_bytes()).at(&path)?;
        }
        Ok(())
    }
}

/// Shorten, encoded a round of blocks at a time. This is the loop of
/// `oxideav_shorten::encode_stream` taken apart so it can run as audio
/// arrives; it produces the same bytes (a test checks).
struct ShnEncoder {
    header: oxideav_shorten::ShortenStreamHeader,
    unsigned8: bool,
    /// Samples per channel not yet in a block.
    planes: Vec<Vec<i32>>,
    carries: Vec<oxideav_shorten::ChannelCarry>,
    means: Vec<oxideav_shorten::MeanEstimator>,
    /// Each channel's last three samples (zeros at the start), for
    /// [`shorten_choice`].
    last: Vec<[i32; 3]>,
    /// The encoded blocks. The stream header goes in front at the end, when
    /// the length for the stored WAV header is known.
    body: oxideav_shorten::BitWriter,
}

impl ShnEncoder {
    fn new(f: PcmFormat) -> Self {
        let unsigned8 = f.bytes_per_sample() == 1;
        let header = oxideav_shorten::ShortenStreamHeader {
            version: 2,
            filetype: if unsigned8 { 2 } else { 5 },
            channels: f.channels as u32,
            blocksize: 256,
            maxlpcorder: 0,
            meanblocks: 4,
            skipbytes: 0,
        };
        let ch = f.channels as usize;
        let carry_len = header.sample_history_carry_len() as usize;
        ShnEncoder {
            header,
            unsigned8,
            planes: vec![Vec::new(); ch],
            carries: (0..ch).map(|_| oxideav_shorten::ChannelCarry::new(carry_len)).collect(),
            means: (0..ch)
                .map(|_| {
                    // Unsigned 8-bit audio's running mean starts at its zero
                    // level, 0x80, as decoders expect (see shorten.rs). The
                    // estimator starts at 0, so fill its window with 0x80.
                    let mut m = oxideav_shorten::MeanEstimator::new(header.meanblocks);
                    if unsigned8 {
                        for _ in 0..header.meanblocks {
                            m.record_block(&[0x80]);
                        }
                    }
                    m
                })
                .collect(),
            last: vec![[0; 3]; ch],
            body: oxideav_shorten::BitWriter::new(),
        }
    }

    fn push(&mut self, samples: &[i32]) -> std::result::Result<(), String> {
        let ch = self.planes.len();
        for (i, &v) in samples.iter().enumerate() {
            // Shorten's unsigned 8-bit type stores the raw WAV byte value.
            self.planes[i % ch].push(if self.unsigned8 { v + 128 } else { v });
        }
        let bs = self.header.blocksize as usize;
        let full = self.planes[0].len() / bs;
        for b in 0..full {
            for c in 0..ch {
                self.emit(c, b * bs, bs)?;
            }
        }
        for p in &mut self.planes {
            p.drain(..full * bs);
        }
        Ok(())
    }

    /// Encode `len` samples of channel `c` from `start` as one block.
    fn emit(&mut self, c: usize, start: usize, len: usize) -> std::result::Result<(), String> {
        let block = &self.planes[c][start..start + len];
        let (carry, mean) = (&mut self.carries[c], &mut self.means[c]);
        let mu = mean.mu_chan();
        if block.iter().all(|&v| v == 0) {
            oxideav_shorten::write_zero_block(&mut self.body);
        } else {
            let (f, energy) = shorten_choice(block, mu, self.last[c]);
            let w = &mut self.body;
            match f {
                0 => oxideav_shorten::write_diff0_block(w, energy, block, mu),
                1 => oxideav_shorten::write_diff1_block(w, energy, block, carry),
                2 => oxideav_shorten::write_diff2_block(w, energy, block, carry),
                _ => oxideav_shorten::write_diff3_block(w, energy, block, carry),
            }
            .map_err(|e| e.to_string())?;
        }
        let l = &mut self.last[c];
        for &v in block {
            *l = [l[1], l[2], v];
        }
        carry.update_after_block(block);
        mean.record_block(block);
        Ok(())
    }

    /// The tail blocks, then the whole file with `wav` stored as its header.
    fn finish(mut self, wav: &[u8]) -> std::result::Result<Vec<Piece>, String> {
        use oxideav_shorten as shn;
        let tail = self.planes[0].len();
        if tail > 0 {
            shn::write_blocksize_command(&mut self.body, tail as u32).map_err(|e| e.to_string())?;
            for c in 0..self.planes.len() {
                self.emit(c, 0, tail)?;
            }
        }
        shn::write_quit_command(&mut self.body);
        let mut out = Vec::new();
        shn::write_byte_aligned_prefix(&mut out, self.header.version).map_err(|e| e.to_string())?;
        let mut head = shn::BitWriter::new();
        shn::write_parameter_block(&mut head, &self.header);
        shn::write_verbatim_block(&mut head, wav).map_err(|e| e.to_string())?;
        // How `shorten` 3.6.1 ends its files (seen in its output, as for
        // `shorten_choice`): a 1 bit after the quit command, then zeros to
        // a whole 32-bit word, counted from after the 5-byte prefix.
        self.body.write_bit(1);
        let used = (head.bits_written() + self.body.bits_written()) % 32;
        for _ in 0..(32 - used) % 32 {
            self.body.write_bit(0);
        }
        let (head_bits, body_bits) = (head.bits_written(), self.body.bits_written());
        Ok(vec![
            Piece::bytes(out),
            Piece { data: head.into_bytes(), bits: head_bits },
            Piece { data: self.body.into_bytes(), bits: body_bits },
        ])
    }
}

/// The predictor and residual size `shorten` 3.6.1 picks for a block, so
/// TaperBench's Shorten files come out byte for byte as `shorten`'s do
/// (SPEC.md, "Shorten parity"). Worked out from `shorten`'s output, not its
/// code (whose license TaperBench can't use): on the reference files in
/// `tests/data/shorten` (2,103 blocks), it takes the fixed predictor
/// (`DIFF0`..`DIFF3`) with the smallest sum of absolute residuals, the
/// lowest on a tie, and the residual size `k` with
/// `2^k <= (50/51) * sum / n < 2^(k+1)` (0 below 2), where `n` is the
/// block's length: the largest `k` that fits, a little below `log2` of the
/// mean residual. A test checks every block of those files.
/// `last` is the channel's previous three samples.
fn shorten_choice(block: &[i32], mu: i64, last: [i32; 3]) -> (u32, u32) {
    let (mut p1, mut p2, mut p3) = (last[2] as i64, last[1] as i64, last[0] as i64);
    let mut sums = [0u64; 4];
    for &x in block {
        let x = x as i64;
        let pred = [mu, p1, 2 * p1 - p2, 3 * (p1 - p2) + p3];
        for (s, p) in sums.iter_mut().zip(pred) {
            *s += (x - p).unsigned_abs();
        }
        (p3, p2, p1) = (p2, p1, x);
    }
    let mut f = 0;
    for i in 1..4 {
        if sums[i] < sums[f] {
            f = i;
        }
    }
    let (sum, n) = (sums[f] as u128, block.len() as u128);
    let mut k = 0u32;
    while k < 31 && 51 * n * (1u128 << (k + 1)) <= 50 * sum {
        k += 1;
    }
    (f as u32, k)
}

/// Part of an encoded file: `bits` bits, MSB first, in `data` (zero-padded
/// to a byte). Shorten's stream header and body are bit strings that don't
/// end on a byte boundary.
struct Piece {
    data: Vec<u8>,
    bits: u64,
}

impl Piece {
    fn bytes(data: Vec<u8>) -> Piece {
        let bits = data.len() as u64 * 8;
        Piece { data, bits }
    }
}

/// Writes bit strings end to end; the end is zero-padded to a byte.
struct BitSink<W: Write> {
    w: W,
    /// Bits not yet written, at the top of `last`.
    last: u8,
    held: u32,
    buf: Vec<u8>,
}

impl<W: Write> BitSink<W> {
    fn new(w: W) -> Self {
        BitSink { w, last: 0, held: 0, buf: Vec::new() }
    }

    fn push(&mut self, data: &[u8], bits: u64) -> std::io::Result<()> {
        let full = (bits / 8) as usize;
        let rest = (bits % 8) as u32;
        let k = self.held;
        if k == 0 {
            self.w.write_all(&data[..full])?;
        } else {
            for chunk in data[..full].chunks(1 << 16) {
                self.buf.clear();
                for &x in chunk {
                    self.buf.push(self.last | (x >> k));
                    self.last = x << (8 - k);
                }
                self.w.write_all(&self.buf)?;
            }
        }
        if rest > 0 {
            let x = data[full];
            if k + rest >= 8 {
                self.w.write_all(&[self.last | (x >> k)])?;
                // k > 0 here, since rest < 8.
                self.last = x << (8 - k);
                self.held = k + rest - 8;
            } else {
                self.last |= x >> k;
                self.held = k + rest;
            }
        }
        if self.held == 0 {
            self.last = 0;
        }
        Ok(())
    }

    fn finish(mut self) -> std::io::Result<W> {
        if self.held > 0 {
            self.w.write_all(&[self.last])?;
        }
        Ok(self.w)
    }
}

/// TTA, encoded a frame at a time. TTA frames are independent, so each is
/// encoded as a one-frame file and its frame bytes kept; `finish` adds the
/// header and seek table. The result is the same as encoding the whole
/// buffer at once (a test checks).
struct TtaEncoder {
    format: PcmFormat,
    /// Samples per channel in a frame.
    regular: usize,
    pending: Vec<i32>,
    frames: Vec<u8>,
    sizes: Vec<u32>,
    total: u64,
}

impl TtaEncoder {
    fn new(format: PcmFormat) -> Self {
        let regular = (format.sample_rate as u64 * 256 / 245).max(1) as usize;
        TtaEncoder { format, regular, pending: Vec::new(), frames: Vec::new(), sizes: Vec::new(), total: 0 }
    }

    fn push(&mut self, samples: &[i32]) -> std::result::Result<(), String> {
        self.pending.extend_from_slice(samples);
        let per = self.regular * self.format.channels as usize;
        let mut start = 0;
        while self.pending.len() - start >= per {
            let frame = self.pending[start..start + per].to_vec();
            self.frame(&frame)?;
            start += per;
        }
        self.pending.drain(..start);
        Ok(())
    }

    fn frame(&mut self, pcm: &[i32]) -> std::result::Result<(), String> {
        let f = self.format;
        let file = oxideav_tta::encode(pcm, f.channels, f.bits_per_sample, f.sample_rate).map_err(|e| e.to_string())?;
        // 22-byte header, a one-entry seek table and its CRC, then the frame.
        let size = file.get(22..26).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
        match (size, file.get(30..)) {
            (Some(size), Some(blob)) if size as usize == blob.len() => {
                self.sizes.push(size);
                self.frames.extend_from_slice(blob);
                self.total += (pcm.len() / f.channels as usize) as u64;
                Ok(())
            }
            _ => Err("unexpected output from the encoder".into()),
        }
    }

    fn finish(mut self) -> std::result::Result<Vec<Piece>, String> {
        if !self.pending.is_empty() {
            let last = std::mem::take(&mut self.pending);
            self.frame(&last)?;
        }
        let total = u32::try_from(self.total).map_err(|_| "too long for a TTA file")?;
        let f = self.format;
        let mut file = Vec::with_capacity(30 + self.sizes.len() * 4);
        file.extend_from_slice(b"TTA1");
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&f.channels.to_le_bytes());
        file.extend_from_slice(&f.bits_per_sample.to_le_bytes());
        file.extend_from_slice(&f.sample_rate.to_le_bytes());
        file.extend_from_slice(&total.to_le_bytes());
        let crc = crc32(&file);
        file.extend_from_slice(&crc.to_le_bytes());
        let table = file.len();
        for s in &self.sizes {
            file.extend_from_slice(&s.to_le_bytes());
        }
        let crc = crc32(&file[table..]);
        file.extend_from_slice(&crc.to_le_bytes());
        Ok(vec![Piece::bytes(file), Piece::bytes(self.frames)])
    }
}

/// CRC-32 (IEEE 802.3), as TTA uses for its header and seek table.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shorten's bitstream, written the way its reader takes it.
    #[derive(Default)]
    struct ShnBits {
        bits: Vec<bool>,
    }

    impl ShnBits {
        fn uvar(&mut self, nbin: u32, v: u32) {
            self.bits.extend(std::iter::repeat_n(false, (v >> nbin) as usize));
            self.bits.push(true);
            self.bits.extend((0..nbin).rev().map(|i| v >> i & 1 != 0));
        }
        fn ulong(&mut self, v: u32) {
            let n = 32 - v.leading_zeros();
            self.uvar(2, n);
            self.uvar(n, v);
        }
        fn bytes(&self) -> Vec<u8> {
            let mut out = b"ajkg\x02".to_vec();
            for c in self.bits.chunks(8) {
                out.push(c.iter().enumerate().fold(0u8, |b, (i, &on)| b | (on as u8) << (7 - i)));
            }
            out.resize(out.len() + 8, 0);
            out
        }
    }

    /// A stream that changes its block size partway through each round, so
    /// all but the last channel get a whole block and the last one a single
    /// sample: memory for the waiting samples must stay bounded overall,
    /// not just per channel (that still allowed about 4 GB).
    #[test]
    fn tta_refuses_rates_it_cannot_store() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.tta");
        let ok = PcmFormat { sample_rate: 192_000, channels: 2, bits_per_sample: 24, float: false };
        assert!(LegacyWriter::create(&p, LegacyCodec::Tta, ok, &LegacyOptions::default()).is_ok());
        let too_fast = PcmFormat { sample_rate: TTA_MAX_RATE + 1, ..ok };
        let e = LegacyWriter::create(&p, LegacyCodec::Tta, too_fast, &LegacyOptions::default()).err().unwrap();
        assert!(e.to_string().contains("8,388,607 Hz"), "{e}");
    }

    #[test]
    fn shorten_channels_running_apart_are_refused() {
        const ZERO: u32 = 8;
        const BLOCKSIZE: u32 = 5;
        const QUIT: u32 = 4;
        let mut b = ShnBits::default();
        for v in [5, 64, 65536, 0, 0, 0] {
            b.ulong(v); // s16, 64 channels, 65536 a block, no LPC, no means, no header
        }
        for _ in 0..300 {
            for _ in 0..63 {
                b.uvar(2, ZERO);
            }
            b.uvar(2, BLOCKSIZE);
            b.ulong(1);
            b.uvar(2, ZERO);
            b.uvar(2, BLOCKSIZE);
            b.ulong(65536);
        }
        b.uvar(2, QUIT);
        let bytes = b.bytes();
        assert!(bytes.len() < 20_000);
        let mut frames = 0usize;
        let e = shn_walk(&bytes, &mut Vec::new(), |f| {
            frames += f.len();
            true
        })
        .unwrap_err();
        assert!(e.contains("far ahead"), "{e}");
        assert!(frames < 1000, "{frames}");
    }

    /// A test signal: a slow sine plus a little noise, in range for `bits`.
    fn signal(frames: usize, ch: usize, bits: u16) -> Vec<i32> {
        let amp = ((1i64 << (bits - 1)) - 1) as f64 * 0.6;
        let mut seed = 0x1234_5678u32;
        (0..frames * ch)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 24) as f64 / 255.0 - 0.5;
                let t = (i / ch) as f64;
                ((t * 0.01 * (1 + i % ch) as f64).sin() * amp + noise * amp * 0.05) as i32
            })
            .collect()
    }

    fn fmt(ch: u16, bits: u16) -> PcmFormat {
        PcmFormat { sample_rate: 44100, channels: ch, bits_per_sample: bits, float: false }
    }

    /// Encode `samples` with LegacyWriter, writing in pieces that split sample
    /// frames, and return the file's bytes.
    fn encode(dir: &Path, codec: LegacyCodec, f: PcmFormat, samples: &[i32]) -> Vec<u8> {
        let path = dir.join("out");
        let mut pcm = Vec::new();
        samples_to_bytes(samples, f.bytes_per_sample() as usize, &mut pcm);
        let mut w = Box::new(LegacyWriter::create(&path, codec, f, &LegacyOptions::default()).unwrap());
        for piece in pcm.chunks(1001) {
            w.write(piece).unwrap();
        }
        w.finish().unwrap();
        std::fs::read(&path).unwrap()
    }

    fn read_all(mut r: impl PcmRead) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; 3000];
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                return out;
            }
            out.extend_from_slice(&buf[..n]);
        }
    }

    // Lengths around the block (256) and frame (46080 at 44.1 kHz) sizes.
    const LENGTHS: [usize; 6] = [0, 1, 255, 256 * 3, 46080, 46080 * 2 + 777];

    /// The streamed Shorten encoder (which makes `shorten`'s choices, see
    /// `shorten_choice` and `tests/shorten.rs`) gives back the input at every
    /// length, and its seek table is the one made from its own stream.
    #[test]
    fn shorten_streamed_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        for (ch, bits) in [(1, 16), (2, 16), (2, 8), (3, 16)] {
            for frames in LENGTHS {
                let f = fmt(ch, bits);
                let s = signal(frames, ch as usize, bits);
                let got = encode(dir.path(), LegacyCodec::Shn, f, &s);
                let what = format!("{ch} ch {bits}-bit, {frames} frames");
                // Mono and stereo files end with a seek table, made from the stream.
                let stream = match crate::shorten::appended(&got) {
                    Some((at, table)) => {
                        assert!(ch <= 2, "{what}: table on a {ch}-channel file");
                        assert_eq!(table, crate::shorten::build_table(&got[..at]).unwrap(), "{what}");
                        &got[..at]
                    }
                    None => {
                        assert!(ch > 2, "{what}: no seek table");
                        &got[..]
                    }
                };
                let (_, d) = crate::shorten::decode(stream).unwrap();
                let raw: Vec<i32> = if bits == 8 { s.iter().map(|v| v + 128).collect() } else { s.clone() };
                for (c, samples) in d.channels.iter().enumerate() {
                    let want: Vec<i32> = raw.iter().skip(c).step_by(ch as usize).copied().collect();
                    assert_eq!(samples, &want, "{what}, channel {c}");
                }
            }
        }
    }

    #[test]
    fn tta_streamed_matches_whole_buffer_encoder() {
        let dir = tempfile::tempdir().unwrap();
        for (ch, bits) in [(1, 16), (2, 16), (2, 24), (6, 24)] {
            for frames in LENGTHS {
                let s = signal(frames, ch as usize, bits);
                let want = oxideav_tta::encode(&s, ch, bits, 44100).unwrap();
                assert_eq!(
                    encode(dir.path(), LegacyCodec::Tta, fmt(ch, bits), &s),
                    want,
                    "{ch} ch {bits}-bit, {frames} frames"
                );
            }
        }
    }

    #[test]
    fn ape_streamed_matches_whole_buffer_encoder() {
        let dir = tempfile::tempdir().unwrap();
        for (ch, bits) in [(1, 16), (2, 16), (2, 24), (2, 8)] {
            for frames in [0, 1, 73728 + 5] {
                let s = signal(frames, ch as usize, bits);
                let cfg =
                    oxideav_ape::EncoderConfig::new(oxideav_ape::header::CompressionLevel::Normal, ch, 44100, bits);
                let want = oxideav_ape::encode_pcm(cfg, &deinterleave(&s, ch as usize)).unwrap();
                assert_eq!(
                    encode(dir.path(), LegacyCodec::Ape, fmt(ch, bits), &s),
                    want,
                    "{ch} ch {bits}-bit, {frames} frames"
                );
            }
        }
    }

    #[test]
    fn shorten_reader_streams_what_the_whole_decoder_gives() {
        let dir = tempfile::tempdir().unwrap();
        for (ch, bits) in [(1, 16), (2, 16), (2, 8)] {
            for frames in [0, 300, 46080 + 3] {
                let f = fmt(ch, bits);
                let s = signal(frames, ch as usize, bits);
                let path = dir.path().join("a.shn");
                std::fs::write(&path, encode(dir.path(), LegacyCodec::Shn, f, &s)).unwrap();
                let mut want = Vec::new();
                samples_to_bytes(&s, f.bytes_per_sample() as usize, &mut want);
                let r = open_shn(&path).unwrap();
                assert_eq!(r.format(), f);
                assert_eq!(r.data_len(), want.len() as u64);
                assert_eq!(read_all(r), want, "{ch} ch {bits}-bit, {frames} frames");
                assert_eq!(shn_info(&path).unwrap(), (f, want.len() as u64));
            }
        }
    }

    #[test]
    fn tta_reader_reads_frame_by_frame() {
        let dir = tempfile::tempdir().unwrap();
        for (ch, bits) in [(1, 16), (2, 24)] {
            for frames in [0, 300, 46080, 46080 * 3 + 11] {
                let f = fmt(ch, bits);
                let s = signal(frames, ch as usize, bits);
                let path = dir.path().join("a.tta");
                let bytes = encode(dir.path(), LegacyCodec::Tta, f, &s);
                // With an ID3v2 tag in front, as some taggers add.
                for id3 in [false, true] {
                    let mut file = Vec::new();
                    if id3 {
                        file.extend_from_slice(b"ID3\x03\x00\x00\x00\x00\x00\x05abcde");
                    }
                    file.extend_from_slice(&bytes);
                    std::fs::write(&path, &file).unwrap();
                    let mut want = Vec::new();
                    samples_to_bytes(&s, f.bytes_per_sample() as usize, &mut want);
                    let r = open_tta(&path).unwrap();
                    assert_eq!((r.format(), r.data_len()), (f, want.len() as u64));
                    assert_eq!(read_all(r), want, "{ch} ch {bits}-bit, {frames} frames");
                }
            }
        }
    }

    #[test]
    fn cut_off_files_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let s = signal(46080 * 2, 2, 16);
        for (codec, name) in [(LegacyCodec::Shn, "a.shn"), (LegacyCodec::Tta, "a.tta")] {
            let bytes = encode(dir.path(), codec, fmt(2, 16), &s);
            let path = dir.path().join(name);
            std::fs::write(&path, &bytes[..bytes.len() * 2 / 3]).unwrap();
            let r = crate::audio::open(&path).and_then(|mut r| {
                let mut buf = vec![0u8; 1 << 16];
                while r.read(&mut buf)? > 0 {}
                Ok(())
            });
            assert!(r.is_err(), "{name}");
        }
    }

    #[test]
    fn dropping_a_shorten_reader_early_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.shn");
        std::fs::write(&path, encode(dir.path(), LegacyCodec::Shn, fmt(2, 16), &signal(500_000, 2, 16))).unwrap();
        let mut r = open_shn(&path).unwrap();
        let mut buf = [0u8; 100];
        assert_eq!(r.read(&mut buf).unwrap(), 100);
        drop(r);
    }

    fn join(pieces: &[(&[u8], u64)]) -> Vec<u8> {
        let mut s = BitSink::new(Vec::new());
        for (d, bits) in pieces {
            s.push(d, *bits).unwrap();
        }
        s.finish().unwrap()
    }

    #[test]
    fn bit_strings_join() {
        // 3 bits "101" then 10 bits "1100110011".
        assert_eq!(join(&[(&[0b1010_0000], 3), (&[0b1100_1100, 0b1100_0000], 10)]), [0b1011_1001, 0b1001_1000]);
        // Byte-aligned first.
        assert_eq!(join(&[(&[0xAB], 8), (&[0xC0], 4)]), [0xAB, 0xC0]);
        assert_eq!(join(&[(&[0x80], 1), (&[], 0)]), [0x80]);
        // Partial bytes that add up to whole ones, then more.
        assert_eq!(join(&[(&[0xE0], 3), (&[0xF8], 5), (&[0x12, 0x34], 16)]), [0xFF, 0x12, 0x34]);
        assert_eq!(join(&[(&[0xC0], 2), (&[0xFC], 7), (&[0x80], 1)]), [0xFF, 0x40]);
        // The same as one long string, for every split of 40 random bits.
        let all = [0x9Au8, 0x5C, 0x33, 0xE1, 0x7F];
        let bit = |i: usize| (all[i / 8] >> (7 - i % 8)) & 1;
        let take = |from: usize, n: usize| {
            let mut v = vec![0u8; n.div_ceil(8)];
            for i in 0..n {
                v[i / 8] |= bit(from + i) << (7 - i % 8);
            }
            v
        };
        for a in 0..=40 {
            for b in a..=40 {
                let (x, y, z) = (take(0, a), take(a, b - a), take(b, 40 - b));
                assert_eq!(join(&[(&x, a as u64), (&y, (b - a) as u64), (&z, (40 - b) as u64)]), all, "{a} {b}");
            }
        }
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
