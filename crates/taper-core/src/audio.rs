//! Format-independent reading and writing of PCM audio.
//!
//! Every format module provides a reader implementing [`PcmRead`] and a
//! writer implementing [`PcmWrite`], so the operations in [`crate::ops`] and
//! [`crate::effects`] work on any combination of input and output formats
//! without knowing about them. Files are recognized by their first bytes
//! ("magic numbers"), never by their extension: a FLAC file named `.wav` is
//! still read as FLAC.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{Error, IoContext, Result};
use crate::flac::{FlacOptions, FlacReader, FlacWriter};
use crate::format::{OutputFormat, PcmFormat};
use crate::legacy::{self, LegacyCodec, LegacyWriter};
use crate::{aiff, flac, wav};

/// A source of PCM bytes in WAV layout.
pub trait PcmRead: Send {
    /// The sample format of the bytes [`read`](PcmRead::read) produces.
    fn format(&self) -> PcmFormat;
    /// Total PCM bytes this source will produce.
    fn data_len(&self) -> u64;
    /// Read up to `buf.len()` bytes; 0 means end of audio.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize>;
}

/// A sink for PCM bytes in WAV layout.
pub trait PcmWrite: Send {
    /// Append PCM bytes. Calls may split a sample frame; writers that need whole
    /// samples keep the remainder until the next call.
    fn write(&mut self, data: &[u8]) -> Result<()>;
    /// Flush and finalise headers. Must be called; dropping without it leaves a broken file.
    fn finish(self: Box<Self>) -> Result<()>;
}

/// Lossless audio formats TaperBench can read, as detected from a file's contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioKind {
    /// RIFF WAVE (including RF64/BW64).
    Wav,
    /// AIFF or uncompressed AIFF-C.
    Aiff,
    /// FLAC.
    Flac,
    /// WavPack.
    WavPack,
    /// Monkey's Audio.
    Ape,
    /// Shorten.
    Shn,
    /// True Audio.
    Tta,
    /// Apple Lossless (ALAC) in an MPEG-4 file.
    Alac,
    /// Sony Wave64.
    W64,
    /// Sun/NeXT AU.
    Au,
    /// Apple Core Audio Format (PCM or Apple Lossless inside).
    Caf,
    /// DSD (1-bit) in a Sony DSF file: converted, never edited (see [`crate::dsd`]).
    Dsf,
    /// DSD in a Philips DSDIFF file.
    Dff,
    /// DSD in a WSD file.
    Wsd,
}

impl AudioKind {
    /// Short name, as used for the file extension.
    pub fn name(&self) -> &'static str {
        match self {
            AudioKind::Wav => "wav",
            AudioKind::Aiff => "aiff",
            AudioKind::Flac => "flac",
            AudioKind::WavPack => "wv",
            AudioKind::Ape => "ape",
            AudioKind::Shn => "shn",
            AudioKind::Tta => "tta",
            AudioKind::Alac => "m4a",
            AudioKind::W64 => "w64",
            AudioKind::Au => "au",
            AudioKind::Caf => "caf",
            AudioKind::Dsf => "dsf",
            AudioKind::Dff => "dff",
            AudioKind::Wsd => "wsd",
        }
    }

    /// DSD (1-bit) audio, which is only ever converted to PCM.
    pub fn is_dsd(&self) -> bool {
        matches!(self, AudioKind::Dsf | AudioKind::Dff | AudioKind::Wsd)
    }

    /// The output format that keeps a file as it is (FLAC for FLAC, and so
    /// on): what Repair, Fix and the other in-place jobs write.
    pub fn output_format(&self) -> OutputFormat {
        match self {
            AudioKind::Wav => OutputFormat::Wav,
            AudioKind::Aiff => OutputFormat::Aiff,
            AudioKind::Flac => OutputFormat::Flac,
            AudioKind::WavPack => OutputFormat::WavPack,
            AudioKind::Ape => OutputFormat::Ape,
            AudioKind::Shn => OutputFormat::Shn,
            AudioKind::Tta => OutputFormat::Tta,
            AudioKind::Alac => OutputFormat::Alac,
            AudioKind::W64 => OutputFormat::W64,
            AudioKind::Au => OutputFormat::Au,
            // TaperBench writes CAF as PCM.
            AudioKind::Caf => OutputFormat::Caf,
            // TaperBench doesn't write DSD: it becomes FLAC.
            AudioKind::Dsf | AudioKind::Dff | AudioKind::Wsd => OutputFormat::Flac,
        }
    }
}

/// Extensions TaperBench treats as audio when expanding folders.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "wave", "aif", "aiff", "aifc", "flac", "wv", "ape", "shn", "tta", "m4a", "w64", "au", "snd", "caf", "dsf",
    "dff", "wsd",
];

/// Identify a file by its contents.
///
/// An MPEG-4 file (`ftyp` at byte 4) is only accepted when it holds Apple
/// Lossless; for one holding AAC the error says it is lossy.
pub fn detect(path: &Path) -> Result<AudioKind> {
    let mut f = File::open(path).at(path)?;
    let mut head = [0u8; 40];
    let n = read_up_to(&mut f, &mut head).at(path)?;
    let head = &head[..n];
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        crate::alac::header(path)?;
        return Ok(AudioKind::Alac);
    }
    let skip = wav::id3v2_len(head);
    if let Some(len) = skip {
        // FLAC (and occasionally WAV) files can carry a leading ID3v2 tag.
        use std::io::{Seek, SeekFrom};
        f.seek(SeekFrom::Start(len)).at(path)?;
        let mut h2 = [0u8; 40];
        let n2 = read_up_to(&mut f, &mut h2).at(path)?;
        return detect_magic(&h2[..n2]).ok_or_else(|| Error::Unsupported(path.into()));
    }
    detect_magic(head).ok_or_else(|| Error::Unsupported(path.into()))
}

/// Read until `buf` is full or the file ends (a single `read` may stop short).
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

/// Match the first bytes of a file against each format's signature.
fn detect_magic(h: &[u8]) -> Option<AudioKind> {
    if crate::w64::is_w64(h) {
        return Some(AudioKind::W64);
    }
    if crate::caf::is_caf(h) {
        return Some(AudioKind::Caf);
    }
    match crate::dsd::container_of(h) {
        Some(crate::dsd::DsdContainer::Dsf) => return Some(AudioKind::Dsf),
        Some(crate::dsd::DsdContainer::Dff) => return Some(AudioKind::Dff),
        Some(crate::dsd::DsdContainer::Wsd) => return Some(AudioKind::Wsd),
        None => {}
    }
    if h.len() >= 4 && &h[0..4] == b"fLaC" {
        return Some(AudioKind::Flac);
    }
    if h.len() >= 12 && (&h[0..4] == b"RIFF" || &h[0..4] == b"RF64" || &h[0..4] == b"BW64") && &h[8..12] == b"WAVE" {
        return Some(AudioKind::Wav);
    }
    if h.len() >= 12 && &h[0..4] == b"FORM" && (&h[8..12] == b"AIFF" || &h[8..12] == b"AIFC") {
        return Some(AudioKind::Aiff);
    }
    if h.len() >= 4 {
        match &h[0..4] {
            b"wvpk" => return Some(AudioKind::WavPack),
            b"MAC " => return Some(AudioKind::Ape),
            b"ajkg" => return Some(AudioKind::Shn),
            b"TTA1" => return Some(AudioKind::Tta),
            b".snd" => return Some(AudioKind::Au),
            _ => {}
        }
    }
    None
}

/// How files that are only ever converted are read: see [`open_source`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceOptions {
    /// The PCM rate DSD becomes.
    pub dsd: crate::dsd::DsdOptions,
}

/// What a file is, as far as Convert is concerned: which formats it may
/// become. See [`Source::conversion_problem`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Lossless PCM: anything goes, and it can be edited.
    Pcm(AudioKind),
    /// DSD: converted to lossless PCM only, never edited.
    Dsd(AudioKind),
    /// MP3, AAC, Ogg Vorbis or Opus: another lossy format or a listening WAV.
    Lossy(crate::lossyread::LossyKind),
    /// A WAV TaperBench decoded from a lossy file (named): treated as that
    /// lossy file.
    Listening(String),
}

impl Source {
    /// "FLAC", "DSD", "MP3", "a WAV decoded from MP3"...
    pub fn describe(&self) -> String {
        match self {
            Source::Pcm(k) => k.name().to_ascii_uppercase(),
            Source::Dsd(_) => "DSD".into(),
            Source::Lossy(k) => k.name().into(),
            Source::Listening(o) => format!("a WAV decoded from {o}"),
        }
    }

    /// Lossy, or decoded from lossy.
    pub fn is_lossy(&self) -> bool {
        matches!(self, Source::Lossy(_) | Source::Listening(_))
    }

    /// Why this file can't become `out`, if it can't. The rules:
    ///
    /// | From | To |
    /// | --- | --- |
    /// | Lossless | anything |
    /// | DSD | lossless formats only |
    /// | Lossy | another lossy format, or a WAV for listening only |
    pub fn conversion_problem(&self, out: OutputFormat) -> Option<String> {
        if let Some(why) = out.unavailable() {
            return Some(why.into());
        }
        match self {
            Source::Pcm(_) => None,
            Source::Dsd(_) if out.is_lossy() => Some(format!(
                "DSD converts to lossless formats only, not {}: convert it to FLAC first, then make listening \
                 copies from the FLAC",
                out.label()
            )),
            Source::Dsd(_) => None,
            _ if out.is_lossy() || out == OutputFormat::Wav => None,
            src => Some(format!(
                "{} is lossy: it can become another lossy format (MP3, AAC, Ogg Vorbis, Opus) or a WAV for listening, \
                 but not {} or any other lossless format. That would be a transcode, which etree and the Live \
                 Music Archive reject",
                match src {
                    Source::Lossy(k) => format!("{} audio", k.name()),
                    other => other.describe(),
                },
                out.label()
            )),
        }
    }
}

/// Classify a file for Convert (see [`Source`]).
pub fn source(path: &Path) -> Result<Source> {
    match detect(path) {
        Ok(k) if k.is_dsd() => Ok(Source::Dsd(k)),
        Ok(AudioKind::Wav) => match wav::parse_layout(path)?.lossy_origin {
            Some(o) => Ok(Source::Listening(o)),
            None => Ok(Source::Pcm(AudioKind::Wav)),
        },
        Ok(k) => Ok(Source::Pcm(k)),
        Err(e) => crate::lossyread::detect(path).map(Source::Lossy).ok_or(e),
    }
}

/// Open a file to convert it: anything [`open`] opens, plus DSD (as
/// 24-bit PCM, see [`crate::dsd`]), lossy files and listening WAVs (as
/// 32-bit float, see [`crate::lossyread`]). Only Convert uses this, and it
/// checks [`Source::conversion_problem`] first.
pub fn open_source(path: &Path, opts: &SourceOptions) -> Result<Box<dyn PcmRead>> {
    match source(path)? {
        Source::Dsd(_) => Ok(Box::new(crate::dsd::DsdReader::open(path, &opts.dsd)?)),
        Source::Lossy(_) => crate::lossyread::open(path),
        Source::Listening(_) => Ok(Box::new(wav::WavReader::open(path)?)),
        Source::Pcm(_) => open(path),
    }
}

/// The message for a file that can only be converted.
pub(crate) const DSD_ONLY_CONVERTS: &str = "DSD (1-bit) audio can't be edited or processed: convert it to PCM \
     first (Tools › Convert, or `taper convert -f flac`), then work on the converted copy";

/// Open any supported lossless file for reading, choosing the decoder from
/// the file's contents. DSD, and WAVs decoded from lossy files, are refused:
/// they are only converted, with [`open_source`].
pub fn open(path: &Path) -> Result<Box<dyn PcmRead>> {
    Ok(match detect(path)? {
        AudioKind::Dsf | AudioKind::Dff | AudioKind::Wsd => return Err(Error::format(path, DSD_ONLY_CONVERTS)),
        AudioKind::Wav => {
            let r = wav::WavReader::open(path)?;
            if let Some(o) = &r.layout().lossy_origin {
                return Err(Error::format(path, wav::lossy_origin_refusal(o)));
            }
            Box::new(r)
        }
        AudioKind::Aiff => Box::new(aiff::AiffReader::open(path)?),
        AudioKind::Flac => Box::new(FlacReader::open(path)?),
        // A hybrid file without its .wvc is lossy: never taken for the original.
        AudioKind::WavPack => Box::new(crate::wavpack::WavpackReader::open_lossless(path)?),
        AudioKind::Ape => Box::new(legacy::ApeReader::open(path)?),
        AudioKind::Shn => Box::new(legacy::open_shn(path)?),
        AudioKind::Tta => Box::new(legacy::open_tta(path)?),
        AudioKind::Alac => Box::new(crate::alac::AlacReader::open(path)?),
        AudioKind::W64 => Box::new(crate::w64::open(path)?),
        AudioKind::Au => Box::new(crate::au::open(path)?),
        AudioKind::Caf => Box::new(crate::caf::open(path)?),
    })
}

/// Encoder settings for every output format, passed to [`create`]. The
/// defaults are sensible for trading (FLAC level 8 with verification, and so on).
#[derive(Clone, Debug, Default)]
pub struct WriteOptions {
    /// FLAC compression level, verification and threads.
    pub flac: FlacOptions,
    /// WavPack mode and options.
    pub wavpack: crate::wavpack::WavpackOptions,
    /// Monkey's Audio compression level.
    pub legacy: legacy::LegacyOptions,
    /// MP3 / Vorbis / Opus quality.
    pub lossy: crate::lossy::LossyOptions,
}

/// Create an output file in format `out` for audio in `format`.
///
/// `total_bytes_hint` is the PCM length when known in advance: FLAC writes it
/// into its header (so players see the length without scanning) and checks
/// it at the end. Formats that can't hold the audio (floating point in FLAC,
/// more than 8 channels in FLAC, more than 2 in MP3, ...) are refused here,
/// before anything is written.
pub fn create(
    path: &Path,
    out: OutputFormat,
    format: PcmFormat,
    total_bytes_hint: Option<u64>,
    opts: &WriteOptions,
) -> Result<Box<dyn PcmWrite>> {
    create_with(path, out, format, total_bytes_hint, opts, None)
}

/// [`create`], carrying recorder metadata (see [`crate::bwf`]) into a WAV
/// file (as `bext`, `iXML` and marker chunks) or a FLAC file (as the WAV
/// chunks `flac --keep-foreign-metadata` keeps, which needs the length in
/// `total_bytes_hint`). Other formats have nowhere to keep it.
pub fn create_with(
    path: &Path,
    out: OutputFormat,
    format: PcmFormat,
    total_bytes_hint: Option<u64>,
    opts: &WriteOptions,
    meta: Option<&crate::bwf::RecorderMeta>,
) -> Result<Box<dyn PcmWrite>> {
    if format.float && !out.holds_float() {
        return Err(Error::format(
            path,
            format!(
                "{} can't store floating-point audio; use WAV, AIFF or WavPack, or `taper resample -b 24` first",
                out.label()
            ),
        ));
    }
    Ok(match out {
        OutputFormat::Wav => Box::new(wav::WavWriter::create_with(path, format, meta, total_bytes_hint)?),
        OutputFormat::Aiff => Box::new(aiff::AiffWriter::create(path, format)?),
        OutputFormat::Flac => {
            let blocks = match (meta, total_bytes_hint) {
                (Some(m), Some(len)) => m.flac_blocks(format, len),
                _ => Vec::new(),
            };
            Box::new(FlacWriter::create_with(path, format, total_bytes_hint, &opts.flac, &blocks)?)
        }
        OutputFormat::WavPack => Box::new(crate::wavpack::WavpackWriter::create(path, format, &opts.wavpack)?),
        OutputFormat::Ape => Box::new(LegacyWriter::create(path, LegacyCodec::Ape, format, &opts.legacy)?),
        OutputFormat::Shn => Box::new(LegacyWriter::create(path, LegacyCodec::Shn, format, &opts.legacy)?),
        OutputFormat::Tta => Box::new(LegacyWriter::create(path, LegacyCodec::Tta, format, &opts.legacy)?),
        OutputFormat::Alac => Box::new(crate::alac::AlacWriter::create(path, format)?),
        OutputFormat::Mp3 => Box::new(crate::lossy::Mp3Writer::create(path, format, &opts.lossy)?),
        OutputFormat::Ogg => Box::new(crate::lossy::VorbisWriter::create(path, format, &opts.lossy)?),
        OutputFormat::Opus => Box::new(crate::lossy::OpusWriter::create(path, format, &opts.lossy)?),
        OutputFormat::W64 => Box::new(crate::w64::create(path, format)?),
        OutputFormat::Au => Box::new(crate::au::create(path, format)?),
        OutputFormat::Caf => Box::new(crate::caf::create(path, format)?),
        OutputFormat::Aac => Box::new(crate::aac::AacWriter::create(path, format, &opts.lossy)?),
    })
}

/// Everything `len` and `info` report about a file.
#[derive(Clone, Debug)]
pub struct AudioInfo {
    /// Which format the file is in.
    pub kind: AudioKind,
    /// Decoded sample format.
    pub format: PcmFormat,
    /// Decoded PCM length in bytes.
    pub data_len: u64,
    /// Size of the file on disk.
    pub file_size: u64,
    /// WAV/AIFF: bytes before the audio. 0 for compressed formats.
    pub header_len: u64,
    /// WAV only: header is not the canonical 44-byte form.
    pub non_canonical: bool,
    /// WAV/AIFF: chunks besides the format and audio chunks are present.
    pub extra_chunks: bool,
    /// WAV: the `fmt ` chunk uses WAVE_FORMAT_EXTENSIBLE (fine for players,
    /// but not the canonical form shntool expects).
    pub extensible: bool,
    /// An ID3v2 tag precedes the audio (some taggers add one to FLAC and WAV).
    pub id3v2: bool,
    /// The file is shorter than its header says.
    pub truncated: bool,
    /// WAV: bytes after the last chunk that belong to no chunk.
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
    /// True when the audio holds a whole number of sample frames. Anything else
    /// means the last frame was cut off.
    pub fn block_aligned(&self) -> bool {
        self.data_len.is_multiple_of(self.format.block_align() as u64)
    }
}

/// Report a file's format, length and header details. Reads headers only,
/// except for FLAC files whose header has no length (some streaming encoders
/// leave it 0) and Shorten, which keeps no length in its header: those are
/// decoded to count, without keeping the audio.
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
        AudioKind::W64 | AudioKind::Au | AudioKind::Caf => {
            let l = match kind {
                AudioKind::W64 => Some(crate::w64::parse_layout(path)?),
                AudioKind::Au => Some(crate::au::parse_layout(path)?),
                _ => match crate::caf::parse_layout(path)? {
                    crate::caf::CafLayout::Pcm(l) => Some(l),
                    crate::caf::CafLayout::Alac { .. } => None,
                },
            };
            match l {
                Some(l) => AudioInfo {
                    kind,
                    format: l.format,
                    data_len: l.data_len,
                    file_size: l.file_size,
                    header_len: l.data_offset,
                    non_canonical: false,
                    extra_chunks: l.extra_chunks,
                    extensible: false,
                    id3v2: false,
                    truncated: l.truncated(),
                    trailing_bytes: 0,
                    flac: None,
                },
                // ALAC in CAF: compressed, so no header length to speak of.
                None => {
                    let r = open(path)?;
                    AudioInfo {
                        kind,
                        format: r.format(),
                        data_len: r.data_len(),
                        file_size: std::fs::metadata(path).at(path)?.len(),
                        header_len: 0,
                        non_canonical: false,
                        extra_chunks: false,
                        extensible: false,
                        id3v2: false,
                        truncated: false,
                        trailing_bytes: 0,
                        flac: None,
                    }
                }
            }
        }
        AudioKind::Dsf | AudioKind::Dff | AudioKind::Wsd => {
            let l = crate::dsd::parse_layout(path)?;
            let (format, frames) =
                crate::dsd::pcm_shape(&l, &Default::default()).map_err(|m| Error::format(path, m))?;
            AudioInfo {
                kind,
                format,
                data_len: frames * format.block_align() as u64,
                file_size: std::fs::metadata(path).at(path)?.len(),
                header_len: l.data_offset,
                non_canonical: false,
                extra_chunks: false,
                extensible: false,
                id3v2: false,
                truncated: l.truncated(),
                trailing_bytes: 0,
                flac: None,
            }
        }
        AudioKind::Flac => {
            let si = flac::read_streaminfo(path)?;
            let file_size = std::fs::metadata(path).at(path)?.len();
            // No length in STREAMINFO: the reader measures it.
            let data_len = if si.total_samples == 0 { open(path)?.data_len() } else { si.data_len() };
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
        // Other codecs: read the header (Shorten has no length in its
        // header, so it is decoded to count, keeping none of the audio).
        _ => {
            let file_size = std::fs::metadata(path).at(path)?.len();
            let (format, data_len) = match kind {
                AudioKind::Shn => legacy::shn_info(path)?,
                AudioKind::Tta => {
                    let r = legacy::TtaReader::open(path)?;
                    (r.format(), r.data_len())
                }
                AudioKind::Alac => crate::alac::header(path)?,
                // A hybrid file without its .wvc still has a length to show.
                AudioKind::WavPack => {
                    let r = crate::wavpack::WavpackReader::open(path)?;
                    (r.format(), r.data_len())
                }
                _ => {
                    let r = open(path)?;
                    (r.format(), r.data_len())
                }
            };
            AudioInfo {
                kind,
                format,
                data_len,
                file_size,
                header_len: 0,
                non_canonical: false,
                extra_chunks: false,
                extensible: false,
                id3v2: false,
                truncated: false,
                trailing_bytes: 0,
                flac: None,
            }
        }
    })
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

/// Test a file's integrity the way each format allows:
/// FLAC and WavPack decode fully and compare the stored audio MD5;
/// Monkey's Audio checks its file MD5 and every frame's CRC; TTA checks frame
/// CRCs; Shorten and ALAC (which have no checksum) and WAV/AIFF are checked
/// for a clean decode, a length matching the header, and a complete header.
/// A Shorten file's seek table, appended or in a `.skt` beside it, must
/// match its audio (see [`crate::shorten::check`]).
pub fn test_file(path: &Path) -> Result<flac::VerifyOutcome> {
    use flac::VerifyOutcome;
    let drain = |r: &mut dyn PcmRead| -> Result<u64> {
        let mut buf = vec![0u8; 1 << 16];
        let mut total = 0;
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                return Ok(total);
            }
            total += n as u64;
        }
    };
    match detect(path)? {
        AudioKind::Flac => flac::test_file(path),
        AudioKind::WavPack => crate::wavpack::test_file(path),
        AudioKind::Ape => {
            let mut r = legacy::ApeReader::open(path)?;
            let md5_ok = r.verify_md5()?;
            let expect = r.data_len();
            let got = drain(&mut r)?;
            if got != expect {
                return Err(Error::format(path, format!("decoded {got} bytes, expected {expect}")));
            }
            Ok(if md5_ok { VerifyOutcome::Ok } else { VerifyOutcome::Md5Mismatch })
        }
        AudioKind::Tta => {
            let mut r = open(path)?;
            drain(r.as_mut())?;
            Ok(VerifyOutcome::NoMd5)
        }
        AudioKind::Shn => {
            let mut r = open(path)?;
            drain(r.as_mut())?;
            if let crate::shorten::Check::Mismatch(_, why) = crate::shorten::check(path)? {
                return Err(Error::format(
                    path,
                    format!("the seek table does not match the audio ({why}); `taper skt add` makes a new one"),
                ));
            }
            Ok(VerifyOutcome::NoMd5)
        }
        AudioKind::Caf if matches!(crate::caf::parse_layout(path)?, crate::caf::CafLayout::Alac { .. }) => {
            let mut r = open(path)?;
            let expect = r.data_len();
            let got = drain(r.as_mut())?;
            if got != expect {
                return Err(Error::format(path, format!("decoded {got} bytes, expected {expect}")));
            }
            Ok(VerifyOutcome::NoMd5)
        }
        AudioKind::Alac => {
            // Each packet is checked against the index as it decodes.
            let mut r = open(path)?;
            let expect = r.data_len();
            let got = drain(r.as_mut())?;
            if got != expect {
                return Err(Error::format(path, format!("decoded {got} bytes, expected {expect}")));
            }
            Ok(VerifyOutcome::NoMd5)
        }
        AudioKind::Dsf | AudioKind::Dff | AudioKind::Wsd => {
            // DSD stores no checksum: check the header and that every
            // sample it promises is there.
            if crate::dsd::parse_layout(path)?.truncated() {
                return Err(Error::format(path, "file is truncated"));
            }
            Ok(VerifyOutcome::NoMd5)
        }
        AudioKind::Wav | AudioKind::Aiff | AudioKind::W64 | AudioKind::Au | AudioKind::Caf => {
            let i = info(path)?;
            if i.truncated {
                return Err(Error::format(path, "file is truncated"));
            }
            if !i.block_aligned() {
                return Err(Error::format(path, "audio data ends in the middle of a sample"));
            }
            Ok(VerifyOutcome::NoMd5)
        }
    }
}
