//! Format-independent reading and writing of PCM audio.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{Error, IoContext, Result};
use crate::flac::{FlacOptions, FlacReader, FlacWriter};
use crate::format::{OutputFormat, PcmFormat};
use crate::{aiff, flac, wav};

/// A source of PCM bytes in WAV layout.
pub trait PcmRead: Send {
    fn format(&self) -> PcmFormat;
    /// Total PCM bytes this source will produce.
    fn data_len(&self) -> u64;
    /// Read up to `buf.len()` bytes; 0 means end of audio.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize>;
}

/// A sink for PCM bytes in WAV layout.
pub trait PcmWrite: Send {
    fn write(&mut self, data: &[u8]) -> Result<()>;
    /// Flush and finalise headers. Must be called; dropping without it leaves a broken file.
    fn finish(self: Box<Self>) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioKind {
    Wav,
    Aiff,
    Flac,
}

impl AudioKind {
    pub fn name(&self) -> &'static str {
        match self {
            AudioKind::Wav => "wav",
            AudioKind::Aiff => "aiff",
            AudioKind::Flac => "flac",
        }
    }
}

/// Extensions TaperTools treats as audio when expanding folders.
pub const AUDIO_EXTENSIONS: &[&str] = &["wav", "wave", "aif", "aiff", "aifc", "flac"];

/// Identify a file by its contents.
pub fn detect(path: &Path) -> Result<AudioKind> {
    let mut f = File::open(path).at(path)?;
    let mut head = [0u8; 12];
    let n = f.read(&mut head).at(path)?;
    let head = &head[..n];
    let skip = wav::id3v2_len(head);
    if let Some(len) = skip {
        // FLAC (and occasionally WAV) files can carry a leading ID3v2 tag.
        use std::io::{Seek, SeekFrom};
        f.seek(SeekFrom::Start(len)).at(path)?;
        let mut h2 = [0u8; 12];
        let n2 = f.read(&mut h2).at(path)?;
        return detect_magic(&h2[..n2]).ok_or_else(|| Error::Unsupported(path.into()));
    }
    detect_magic(head).ok_or_else(|| Error::Unsupported(path.into()))
}

fn detect_magic(h: &[u8]) -> Option<AudioKind> {
    if h.len() >= 4 && &h[0..4] == b"fLaC" {
        return Some(AudioKind::Flac);
    }
    if h.len() >= 12 && (&h[0..4] == b"RIFF" || &h[0..4] == b"RF64" || &h[0..4] == b"BW64") && &h[8..12] == b"WAVE" {
        return Some(AudioKind::Wav);
    }
    if h.len() >= 12 && &h[0..4] == b"FORM" && (&h[8..12] == b"AIFF" || &h[8..12] == b"AIFC") {
        return Some(AudioKind::Aiff);
    }
    None
}

pub fn open(path: &Path) -> Result<Box<dyn PcmRead>> {
    Ok(match detect(path)? {
        AudioKind::Wav => Box::new(wav::WavReader::open(path)?),
        AudioKind::Aiff => Box::new(aiff::AiffReader::open(path)?),
        AudioKind::Flac => Box::new(FlacReader::open(path)?),
    })
}

#[derive(Clone, Debug, Default)]
pub struct WriteOptions {
    pub flac: FlacOptions,
}

pub fn create(
    path: &Path,
    out: OutputFormat,
    format: PcmFormat,
    total_bytes_hint: Option<u64>,
    opts: &WriteOptions,
) -> Result<Box<dyn PcmWrite>> {
    Ok(match out {
        OutputFormat::Wav => Box::new(wav::WavWriter::create(path, format)?),
        OutputFormat::Aiff => Box::new(aiff::AiffWriter::create(path, format)?),
        OutputFormat::Flac => Box::new(FlacWriter::create(path, format, total_bytes_hint, &opts.flac)?),
    })
}

/// Everything `len` and `info` report about a file.
#[derive(Clone, Debug)]
pub struct AudioInfo {
    pub kind: AudioKind,
    pub format: PcmFormat,
    pub data_len: u64,
    pub file_size: u64,
    pub header_len: u64,
    /// WAV only: header is not the canonical 44-byte form.
    pub non_canonical: bool,
    pub extra_chunks: bool,
    pub extensible: bool,
    pub id3v2: bool,
    pub truncated: bool,
    pub trailing_bytes: u64,
    /// FLAC only.
    pub flac: Option<flac::StreamInfo>,
}

impl AudioInfo {
    /// Compression ratio (file size / uncompressed WAV size).
    pub fn ratio(&self) -> f64 {
        let wav = self.data_len + 44;
        if wav == 0 {
            0.0
        } else {
            self.file_size as f64 / wav as f64
        }
    }
    pub fn block_aligned(&self) -> bool {
        self.data_len % self.format.block_align() as u64 == 0
    }
}

pub fn info(path: &Path) -> Result<AudioInfo> {
    let kind = detect(path)?;
    Ok(match kind {
        AudioKind::Wav => {
            let l = wav::parse_layout(path)?;
            AudioInfo {
                kind,
                format: l.format,
                data_len: l.data_len,
                file_size: l.file_size,
                header_len: l.data_offset,
                non_canonical: !l.canonical,
                extra_chunks: l.extra_chunks,
                extensible: l.extensible,
                id3v2: l.id3v2,
                truncated: l.truncated(),
                trailing_bytes: l.trailing_bytes,
                flac: None,
            }
        }
        AudioKind::Aiff => {
            let l = aiff::parse_layout(path)?;
            AudioInfo {
                kind,
                format: l.format,
                data_len: l.data_len,
                file_size: l.file_size,
                header_len: l.data_offset,
                non_canonical: false,
                extra_chunks: l.extra_chunks,
                extensible: false,
                id3v2: false,
                truncated: l.data_len < l.declared_data_len,
                trailing_bytes: 0,
                flac: None,
            }
        }
        AudioKind::Flac => {
            let si = flac::read_streaminfo(path)?;
            let file_size = std::fs::metadata(path).at(path)?.len();
            let data_len = if si.total_samples == 0 { count_pcm(path)? } else { si.data_len() };
            AudioInfo {
                kind,
                format: si.format,
                data_len,
                file_size,
                header_len: 0,
                non_canonical: false,
                extra_chunks: false,
                extensible: false,
                id3v2: si.marker_offset > 0,
                truncated: false,
                trailing_bytes: 0,
                flac: Some(si),
            }
        }
    })
}

/// Decode a whole file just to count its PCM bytes.
fn count_pcm(path: &Path) -> Result<u64> {
    let mut r = open(path)?;
    let mut buf = vec![0u8; 1 << 16];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(total);
        }
        total += n as u64;
    }
}

/// Copy up to `limit` bytes from `r` to `w`; returns bytes copied.
pub fn copy_pcm(r: &mut dyn PcmRead, w: &mut dyn PcmWrite, limit: Option<u64>) -> Result<u64> {
    let mut buf = vec![0u8; 1 << 16];
    let mut copied = 0u64;
    loop {
        let want = match limit {
            Some(l) => ((l - copied) as usize).min(buf.len()),
            None => buf.len(),
        };
        if want == 0 {
            return Ok(copied);
        }
        let n = r.read(&mut buf[..want])?;
        if n == 0 {
            return Ok(copied);
        }
        w.write(&buf[..n])?;
        copied += n as u64;
    }
}

/// Read exactly `buf.len()` bytes unless the source ends first; returns bytes read.
pub fn read_full(r: &mut dyn PcmRead, buf: &mut [u8]) -> Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        let n = r.read(&mut buf[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    Ok(got)
}
