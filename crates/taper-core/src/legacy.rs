//! Shorten (.shn), Monkey's Audio (.ape) and True Audio (.tta).
//!
//! Decoding uses pure-Rust codecs: `oxideav-shorten`, `ape-decoder` and
//! `oxideav-tta`; encoding uses `oxideav-shorten`, `oxideav-ape` and
//! `oxideav-tta`. Shorten and TTA are decoded and encoded in memory (the
//! codecs work on whole buffers); Monkey's Audio decodes frame by frame.
//!
//! These are older lossless formats still found in live-music archives:
//! Shorten was the original etree trading format (many 1990s and early 2000s
//! circulations are still `.shn`), and Monkey's Audio and TTA turn up in
//! older trades. TaperTools reads all three so they can be checked and
//! converted to FLAC, and writes them for people who need to match an
//! existing circulation.
//!
//! The guard function below wraps every call into these young codec crates:
//! see its comment.

use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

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
pub(crate) fn guard<T>(path: &Path, codec: &str, f: impl FnOnce() -> T) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .map_err(|_| Error::format(path, format!("{codec}: the file is damaged (the decoder gave up)")))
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

/// PCM held in memory.
/// Decoded PCM kept in memory and handed out by [`PcmRead::read`]. Shorten and
/// TTA are decoded whole when opened, because their decoders work on whole
/// buffers; a two-hour 16-bit set takes about 1.3 GB this way.
pub struct MemoryReader {
    format: PcmFormat,
    data: Vec<u8>,
    pos: usize,
}

impl MemoryReader {
    /// Wrap decoded `data` in `format`.
    pub fn new(format: PcmFormat, data: Vec<u8>) -> Self {
        MemoryReader { format, data, pos: 0 }
    }
}

impl PcmRead for MemoryReader {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        self.data.len() as u64
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = (self.data.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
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

// ---------------------------------------------------------------- Shorten

/// Decode a whole Shorten file. Shorten stores no sample rate of its own:
/// it comes from the copy of the original WAV header Shorten keeps inside
/// the file, and is assumed to be 44.1 kHz when there is none.
pub fn open_shn(path: &Path) -> Result<MemoryReader> {
    let bytes = read_file(path)?;
    let d = guard(path, "Shorten", || oxideav_shorten::decode_stream(&bytes))?
        .map_err(|e| Error::format(path, format!("Shorten: {e}")))?;
    let h = &d.header;
    let bits: u16 = match h.filetype {
        1 | 2 => 8, // s8 / u8
        3..=6 => 16,
        t => return Err(Error::format(path, format!("unsupported Shorten sample type {t}"))),
    };
    let channels = h.channels as u16;
    let format = match format_from_wav_header(&d.verbatim) {
        Some(f) if f.channels == channels && f.bits_per_sample == bits => f,
        // No (or a non-WAV) stored header: Shorten itself stores no sample rate.
        _ => PcmFormat { sample_rate: 44100, channels, bits_per_sample: bits, float: false },
    };
    format.validate().map_err(|m| Error::format(path, m))?;
    let n = d.channels.iter().map(Vec::len).min().unwrap_or(0);
    let mut inter = Vec::with_capacity(n * channels as usize);
    for i in 0..n {
        for c in &d.channels {
            // Unsigned 8-bit Shorten streams carry the raw unsigned byte value.
            inter.push(if h.filetype == 2 { c[i].wrapping_sub(128) } else { c[i] });
        }
    }
    let mut data = Vec::new();
    samples_to_bytes(&inter, format.bytes_per_sample() as usize, &mut data);
    Ok(MemoryReader::new(format, data))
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

/// Decode a whole TTA (True Audio) file.
pub fn open_tta(path: &Path) -> Result<MemoryReader> {
    let bytes = read_file(path)?;
    let (h, samples) =
        guard(path, "TTA", || oxideav_tta::decode(&bytes))?.map_err(|e| Error::format(path, format!("TTA: {e}")))?;
    let format = PcmFormat {
        sample_rate: h.sample_rate,
        channels: h.channels,
        bits_per_sample: h.bits_per_sample,
        float: false,
    };
    format.validate().map_err(|m| Error::format(path, m))?;
    let mut data = Vec::new();
    samples_to_bytes(&samples, format.bytes_per_sample() as usize, &mut data);
    Ok(MemoryReader::new(format, data))
}

// ---------------------------------------------------------------- encoders

/// The formats [`MemoryWriter`] can encode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryCodec {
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

/// Collects PCM and encodes it when finished.
pub struct MemoryWriter {
    codec: MemoryCodec,
    path: PathBuf,
    format: PcmFormat,
    data: Vec<u8>,
    opts: LegacyOptions,
}

impl MemoryWriter {
    /// Start a file in `codec`. Formats each codec can't hold are refused here,
    /// before any audio is collected.
    pub fn create(path: &Path, codec: MemoryCodec, format: PcmFormat, opts: &LegacyOptions) -> Result<Self> {
        let ok = match codec {
            MemoryCodec::Shn => matches!(format.bits_per_sample, 8 | 16),
            MemoryCodec::Ape => matches!(format.bits_per_sample, 8 | 16 | 24) && format.channels <= 2,
            MemoryCodec::Tta => matches!(format.bits_per_sample, 16 | 24),
        };
        if !ok {
            let name = match codec {
                MemoryCodec::Shn => "Shorten supports 8- and 16-bit audio only",
                MemoryCodec::Ape => "Monkey's Audio output supports 8/16/24-bit mono or stereo only",
                MemoryCodec::Tta => "TTA output supports 16- and 24-bit audio only",
            };
            return Err(Error::format(path, format!("{name} (input is {format})")));
        }
        // Create the file now so path errors show up before any work.
        File::create(path).at(path)?;
        Ok(MemoryWriter { codec, path: path.to_path_buf(), format, data: Vec::new(), opts: opts.clone() })
    }
}

impl PcmWrite for MemoryWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.data.extend_from_slice(data);
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<()> {
        let f = self.format;
        let block = f.block_align() as usize;
        if self.data.len() % block != 0 {
            return Err(Error::format(&self.path, "PCM data ended in the middle of a sample frame"));
        }
        let bps = f.bytes_per_sample() as usize;
        let samples = bytes_to_samples(&self.data, bps);
        let encoded = match self.codec {
            MemoryCodec::Shn => {
                let header = oxideav_shorten::ShortenStreamHeader {
                    version: 2,
                    filetype: if bps == 1 { 2 } else { 5 },
                    channels: f.channels as u32,
                    blocksize: 256,
                    maxlpcorder: 0,
                    meanblocks: 4,
                    skipbytes: 0,
                };
                // Shorten's unsigned 8-bit type stores the raw WAV byte value.
                let shn_samples: Vec<i32> = if bps == 1 { samples.iter().map(|v| v + 128).collect() } else { samples };
                let wav = crate::wav::canonical_header(f, self.data.len() as u64)?;
                let mut shn =
                    guard(&self.path, "Shorten", || oxideav_shorten::encode_stream(&header, &shn_samples, &wav))?
                        .map_err(|e| Error::format(&self.path, format!("Shorten: {e}")))?;
                if self.opts.shn_seek_table && f.channels <= 2 {
                    let table = guard(&self.path, "Shorten", || crate::shorten::build_table(&shn))?
                        .map_err(|e| Error::format(&self.path, format!("Shorten seek table: {e}")))?;
                    shn.extend_from_slice(&table.to_appended_bytes());
                }
                shn
            }
            MemoryCodec::Tta => guard(&self.path, "TTA", || {
                oxideav_tta::encode(&samples, f.channels, f.bits_per_sample, f.sample_rate)
            })?
            .map_err(|e| Error::format(&self.path, format!("TTA: {e}")))?,
            MemoryCodec::Ape => {
                use oxideav_ape::header::CompressionLevel as L;
                let level = match self.opts.ape_level {
                    0 | 1 => L::Fast,
                    2 => L::Normal,
                    3 => L::High,
                    4 => L::ExtraHigh,
                    _ => L::Insane,
                };
                let ch = f.channels as usize;
                let mut planes = vec![Vec::with_capacity(samples.len() / ch); ch];
                for (i, v) in samples.iter().enumerate() {
                    planes[i % ch].push(*v);
                }
                let cfg = oxideav_ape::EncoderConfig::new(level, f.channels, f.sample_rate, f.bits_per_sample);
                guard(&self.path, "Monkey's Audio", || oxideav_ape::encode_pcm(cfg, &planes))?
                    .map_err(|e| Error::format(&self.path, format!("Monkey's Audio: {e}")))?
            }
        };
        let mut out = File::create(&self.path).at(&self.path)?;
        out.write_all(&encoded).at(&self.path)?;
        out.flush().at(&self.path)?;
        Ok(())
    }
}
