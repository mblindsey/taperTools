//! Reading lossy files (MP3, AAC, Ogg Vorbis, Opus), only ever to convert
//! them: to another lossy format (an MP3 to Opus for a phone), or to a
//! WAV for listening that TaperBench marks as such and won't edit, render
//! or upload (see [`crate::ops::convert`]). A lossy file never becomes
//! FLAC or any other lossless format: that is a transcode, which etree and
//! the Live Music Archive reject.
//!
//! MP3, AAC (in `.m4a`/`.mp4` or raw ADTS `.aac`) and Vorbis are decoded by
//! Symphonia (pure Rust, MPL-2.0), with MP3's encoder delay and padding
//! removed where the file records them (LAME's gapless header). Opus is
//! decoded by libopus, the same library that encodes it, with its
//! pre-skip and end trimming applied from the Ogg granule positions, and
//! its output gain.
//!
//! Every lossy file decodes to 32-bit floating point at its own rate and
//! channel count. The length is found by decoding the file once before
//! the real decode, so [`PcmRead::data_len`] is exact.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions, CODEC_ID_NULL_AUDIO};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::audio::PcmRead;
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

/// A lossy format TaperBench decodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LossyKind {
    /// MPEG-1/2 Layer III.
    Mp3,
    /// AAC, in an MPEG-4 file or raw ADTS.
    Aac,
    /// Ogg Vorbis.
    Vorbis,
    /// Opus in Ogg.
    Opus,
}

impl LossyKind {
    /// "MP3", "AAC", "Ogg Vorbis", "Opus".
    pub fn name(&self) -> &'static str {
        match self {
            LossyKind::Mp3 => "MP3",
            LossyKind::Aac => "AAC",
            LossyKind::Vorbis => "Ogg Vorbis",
            LossyKind::Opus => "Opus",
        }
    }
    /// A short lowercase tag for file names: "mp3", "aac", "ogg", "opus".
    pub fn tag(&self) -> &'static str {
        match self {
            LossyKind::Mp3 => "mp3",
            LossyKind::Aac => "aac",
            LossyKind::Vorbis => "ogg",
            LossyKind::Opus => "opus",
        }
    }
}

/// The lossy format of the file at `path`, judged from its contents.
pub fn detect(path: &Path) -> Option<LossyKind> {
    let mut f = File::open(path).ok()?;
    let mut head = [0u8; 64];
    let n = read_up_to(&mut f, &mut head).ok()?;
    let head = &head[..n];
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        return (crate::alac::audio_codec(path)? == *b"mp4a").then_some(LossyKind::Aac);
    }
    if head.len() >= 28 && &head[0..4] == b"OggS" {
        let segments = head[26] as usize;
        let body = head.get(27 + segments..)?;
        if body.starts_with(b"\x01vorbis") {
            return Some(LossyKind::Vorbis);
        }
        if body.starts_with(b"OpusHead") {
            return Some(LossyKind::Opus);
        }
        return None;
    }
    // MP3 and ADTS AAC: a frame sync, perhaps after an ID3v2 tag.
    let mut sync = [0u8; 4];
    let at = crate::wav::id3v2_len(head).unwrap_or(0);
    f.seek(SeekFrom::Start(at)).ok()?;
    if read_up_to(&mut f, &mut sync).ok()? < 4 || sync[0] != 0xFF || sync[1] & 0xE0 != 0xE0 {
        return None;
    }
    match (sync[1] >> 1) & 3 {
        1 if (sync[1] >> 3) & 3 != 1 => Some(LossyKind::Mp3),
        0 if sync[1] & 0xF0 == 0xF0 => Some(LossyKind::Aac),
        _ => None,
    }
}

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

/// Open a lossy file to convert it.
pub fn open(path: &Path) -> Result<Box<dyn PcmRead>> {
    match detect(path) {
        Some(LossyKind::Opus) => Ok(Box::new(OpusReader::open(path)?)),
        Some(kind) => Ok(Box::new(SymReader::open(path, kind)?)),
        None => Err(Error::Unsupported(path.into())),
    }
}

// ---------------------------------------------------------------- Symphonia

/// A Symphonia demuxer and decoder for one file's first audio track.
struct Sym {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
}

fn sym_err(path: &Path, kind: LossyKind, e: SymError) -> Error {
    Error::format(path, format!("{}: {e}", kind.name()))
}

impl Sym {
    fn open(path: &Path, kind: LossyKind) -> Result<(Sym, u32, u16)> {
        let file = File::open(path).at(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        hint.with_extension(match kind {
            LossyKind::Mp3 => "mp3",
            LossyKind::Aac if crate::alac::audio_codec(path).is_some() => "m4a",
            LossyKind::Aac => "aac",
            LossyKind::Vorbis => "ogg",
            LossyKind::Opus => "opus",
        });
        let format = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| sym_err(path, kind, e))?;
        let (id, params) = format
            .tracks()
            .iter()
            .find_map(|t| {
                let p = t.codec_params.as_ref()?.audio()?;
                (p.codec != CODEC_ID_NULL_AUDIO).then_some((t.id, p))
            })
            .ok_or_else(|| Error::format(path, format!("{}: no audio track", kind.name())))?;
        let rate = params.sample_rate.unwrap_or(0);
        let channels = params.channels.as_ref().map_or(0, |c| c.count()) as u16;
        // Gapless (on by default): the encoder's delay and padding, where
        // the file records them (LAME/Xing header, Ogg granule positions),
        // are trimmed, as players do.
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default().gapless(true))
            .map_err(|e| sym_err(path, kind, e))?;
        Ok((Sym { format, decoder, track: id }, rate, channels))
    }

    /// The next packet's samples, interleaved, or `None` at the end. A
    /// damaged frame is skipped, as players do.
    fn next(&mut self, path: &Path, kind: LossyKind, out: &mut Vec<f32>) -> Result<Option<(u32, u16)>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(None),
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(SymError::ResetRequired) => return Ok(None),
                Err(e) => return Err(sym_err(path, kind, e)),
            };
            if packet.track_id != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    // Resizes `out` to exactly this packet's samples.
                    buf.copy_to_vec_interleaved(out);
                    let spec = buf.spec();
                    return Ok(Some((spec.rate(), spec.channels().count() as u16)));
                }
                Err(SymError::DecodeError(_)) => continue,
                Err(e) => return Err(sym_err(path, kind, e)),
            }
        }
    }
}

/// Decodes MP3, AAC or Vorbis with Symphonia.
struct SymReader {
    path: PathBuf,
    kind: LossyKind,
    sym: Sym,
    format: PcmFormat,
    total: u64,
    /// Bytes still to drop from the start (an M4A's priming).
    skip: u64,
    given: u64,
    samples: Vec<f32>,
    pending: Vec<u8>,
    pos: usize,
}

impl SymReader {
    fn open(path: &Path, kind: LossyKind) -> Result<SymReader> {
        // Decode once to learn the exact length (and that the whole file
        // decodes), then again for real.
        let (mut sym, mut rate, mut channels) = Sym::open(path, kind)?;
        let mut buf = Vec::new();
        let mut frames = 0u64;
        while let Some((r, c)) = sym.next(path, kind, &mut buf)? {
            if rate == 0 || channels == 0 {
                (rate, channels) = (r, c);
            }
            if (r, c) != (rate, channels) {
                return Err(Error::format(path, format!("{}: the rate or channels change mid-file", kind.name())));
            }
            frames += (buf.len() / c.max(1) as usize) as u64;
        }
        let format = PcmFormat::float(rate, channels, 32);
        format.validate().map_err(|m| Error::format(path, format!("{}: {m}", kind.name())))?;
        // An M4A's edit list says how much of the start is the encoder's
        // priming, and how long the audio really is.
        let (skip, keep) = match kind {
            LossyKind::Aac => crate::alac::sound_edit(path).unwrap_or((0, None)),
            _ => (0, None),
        };
        let skip = skip.min(frames);
        let frames = keep.map_or(frames - skip, |k| k.min(frames - skip));
        let (sym, _, _) = Sym::open(path, kind)?;
        Ok(SymReader {
            path: path.into(),
            kind,
            sym,
            format,
            total: frames * format.block_align() as u64,
            skip: skip * format.block_align() as u64,
            given: 0,
            samples: Vec::new(),
            pending: Vec::new(),
            pos: 0,
        })
    }
}

impl PcmRead for SymReader {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        self.total
    }
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        while self.pos == self.pending.len() {
            if self.given >= self.total || self.sym.next(&self.path, self.kind, &mut self.samples)?.is_none() {
                return Ok(0);
            }
            self.pending.clear();
            self.pos = 0;
            let left = (self.total - self.given) as usize;
            for v in &self.samples {
                if self.skip > 0 {
                    self.skip -= 4;
                    continue;
                }
                if self.pending.len() >= left {
                    break;
                }
                self.pending.extend_from_slice(&v.to_le_bytes());
            }
            self.given += self.pending.len() as u64;
        }
        let n = (self.pending.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

// ---------------------------------------------------------------- Opus

/// What an Ogg Opus file's `OpusHead` packet says.
struct OpusHead {
    channels: u16,
    pre_skip: u64,
    gain: f32,
}

fn opus_head(path: &Path, p: &[u8]) -> Result<OpusHead> {
    let bad = |m: &str| Error::format(path, format!("Opus: {m}"));
    if p.len() < 19 || &p[0..8] != b"OpusHead" {
        return Err(bad("no OpusHead header"));
    }
    let channels = p[9] as u16;
    if !(1..=2).contains(&channels) || p[18] != 0 {
        return Err(bad("only mono and stereo Opus are supported"));
    }
    let gain_q8 = i16::from_le_bytes([p[16], p[17]]) as f32 / 256.0;
    Ok(OpusHead { channels, pre_skip: u16::from_le_bytes([p[10], p[11]]) as u64, gain: 10f32.powf(gain_q8 / 20.0) })
}

/// Decodes Ogg Opus with libopus, always at 48 kHz.
struct OpusReader {
    path: PathBuf,
    packets: ogg::PacketReader<BufReader<File>>,
    decoder: opus::Decoder,
    head: OpusHead,
    /// Samples per channel still to drop from the start (pre-skip).
    skip: u64,
    /// Frames (per channel) the file holds after trimming.
    frames: u64,
    given: u64,
    decoded: Vec<f32>,
    pending: Vec<u8>,
    pos: usize,
}

fn ogg_err(path: &Path, e: impl std::fmt::Display) -> Error {
    Error::format(path, format!("Opus: {e}"))
}

impl OpusReader {
    fn open(path: &Path) -> Result<OpusReader> {
        let new_reader = || -> Result<ogg::PacketReader<BufReader<File>>> {
            Ok(ogg::PacketReader::new(BufReader::with_capacity(1 << 16, File::open(path).at(path)?)))
        };
        // The length: the last page's granule position, less the pre-skip.
        let mut packets = new_reader()?;
        let first = packets.read_packet().map_err(|e| ogg_err(path, e))?.ok_or_else(|| ogg_err(path, "empty file"))?;
        let head = opus_head(path, &first.data)?;
        let serial = first.stream_serial();
        let mut last = 0u64;
        while let Some(p) = packets.read_packet().map_err(|e| ogg_err(path, e))? {
            if p.stream_serial() == serial && p.last_in_page() && p.absgp_page() != u64::MAX {
                last = p.absgp_page();
            }
        }
        let frames = last.saturating_sub(head.pre_skip);
        let mut packets = new_reader()?;
        // OpusHead and OpusTags.
        for _ in 0..2 {
            packets.read_packet().map_err(|e| ogg_err(path, e))?;
        }
        let ch = if head.channels == 1 { opus::Channels::Mono } else { opus::Channels::Stereo };
        let decoder = opus::Decoder::new(48000, ch).map_err(|e| ogg_err(path, e))?;
        Ok(OpusReader {
            path: path.into(),
            packets,
            decoder,
            skip: head.pre_skip,
            head,
            frames,
            given: 0,
            decoded: vec![0.0; 5760 * 2],
            pending: Vec::new(),
            pos: 0,
        })
    }
}

impl PcmRead for OpusReader {
    fn format(&self) -> PcmFormat {
        PcmFormat::float(48000, self.head.channels, 32)
    }
    fn data_len(&self) -> u64 {
        self.frames * self.format().block_align() as u64
    }
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        let ch = self.head.channels as usize;
        while self.pos == self.pending.len() {
            if self.given >= self.frames {
                return Ok(0);
            }
            let Some(p) = self.packets.read_packet().map_err(|e| ogg_err(&self.path, e))? else {
                return Ok(0);
            };
            let n = self.decoder.decode_float(&p.data, &mut self.decoded, false).map_err(|e| ogg_err(&self.path, e))?
                as u64;
            let drop = self.skip.min(n);
            self.skip -= drop;
            let keep = (n - drop).min(self.frames - self.given);
            self.pending.clear();
            self.pos = 0;
            for v in &self.decoded[drop as usize * ch..(drop + keep) as usize * ch] {
                self.pending.extend_from_slice(&(v * self.head.gain).to_le_bytes());
            }
            self.given += keep;
        }
        let n = (self.pending.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}
