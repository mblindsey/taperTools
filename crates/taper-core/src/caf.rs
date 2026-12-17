//! Apple's Core Audio Format (`.caf`), as Logic, GarageBand and `afconvert`
//! write it: uncompressed PCM (either byte order, integer or float) or
//! Apple Lossless.
//!
//! A CAF file is an 8-byte header (`caff`, version 1) and then chunks, each
//! a four-letter type and a 64-bit big-endian size:
//!
//! ```text
//! desc  the stream: sample rate (f64), format ('lpcm', 'alac', ...), flags,
//!       bytes and frames per packet, channels, bits per channel
//! kuki  the codec's "magic cookie" (ALAC's configuration)
//! pakt  the size of every packet, for formats whose packets vary (ALAC)
//! data  an edit count (u32), then the audio; size -1 means "to the end"
//! ```
//!
//! Written here: PCM, little-endian (the samples then need no swapping),
//! with no size limit. Read: PCM and ALAC; other codecs CAF can hold (AAC,
//! IMA4, µ-law, ...) are refused with their name. ALAC packets are decoded
//! by [`crate::alac`].
//!
//! The layout comes from Apple's published "Core Audio Format
//! Specification 1.0"; the tests check that ffmpeg reads what is written here.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::alac::AlacReader;
use crate::audio::PcmRead;
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::rawpcm::{RawLayout, RawPcmReader, RawPcmWriter};

/// `kCAFLinearPCMFormatFlagIsFloat`.
const FLAG_FLOAT: u32 = 1;
/// `kCAFLinearPCMFormatFlagIsLittleEndian`.
const FLAG_LITTLE: u32 = 2;
/// The most packets an ALAC stream's table may list (about 2 days at 44.1 kHz).
const MAX_PACKETS: u64 = 1 << 26;

/// True if `head` starts a CAF file.
pub fn is_caf(head: &[u8]) -> bool {
    head.len() >= 8 && &head[0..4] == b"caff" && head[4..6] == [0, 1]
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

/// The audio in a CAF file.
#[derive(Clone, Debug)]
pub enum CafLayout {
    /// Uncompressed samples.
    Pcm(RawLayout),
    /// Apple Lossless: the cookie, each packet's offset and size, and the
    /// number of sample frames.
    Alac { cookie: Vec<u8>, packets: Vec<(u64, u32)>, frames: u64, file_size: u64 },
}

/// The `desc` chunk.
struct Desc {
    rate: f64,
    id: [u8; 4],
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    channels: u32,
    bits: u32,
}

/// Read a variable-length integer from the packet table: 7 bits a byte,
/// most significant first, the top bit set on every byte but the last.
fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for _ in 0..10 {
        let byte = *b.get(*at)?;
        *at += 1;
        v = (v << 7) | (byte & 0x7f) as u64;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Walk a CAF file's chunks and report where the audio is.
pub fn parse_layout(path: &Path) -> Result<CafLayout> {
    let bad = |m: &str| Error::format(path, format!("CAF: {m}"));
    let mut f = File::open(path).at(path)?;
    let file_size = f.metadata().at(path)?.len();
    let mut head = [0u8; 8];
    f.read_exact(&mut head).map_err(|_| Error::Unsupported(path.into()))?;
    if !is_caf(&head) {
        return Err(Error::Unsupported(path.into()));
    }
    let mut r = BufReader::new(f);
    let mut pos = 8u64;
    let mut desc = None;
    let mut cookie = None;
    let mut pakt: Option<Vec<u8>> = None;
    let mut data = None;
    let mut extra = false;
    while pos + 12 <= file_size {
        r.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 12];
        if r.read_exact(&mut ch).is_err() {
            break;
        }
        let size = i64::from_be_bytes(ch[4..12].try_into().unwrap());
        let body = pos + 12;
        // -1 is allowed only for the audio, and means it runs to the end.
        let len = if size == -1 && &ch[0..4] == b"data" {
            file_size.saturating_sub(body)
        } else if size < 0 {
            return Err(bad("a chunk has a negative size"));
        } else {
            size as u64
        };
        match &ch[0..4] {
            b"desc" => {
                if len < 32 {
                    return Err(bad("the desc chunk is too short"));
                }
                let mut b = [0u8; 32];
                r.read_exact(&mut b).map_err(|_| bad("the desc chunk is cut short"))?;
                desc = Some(Desc {
                    rate: f64::from_be_bytes(b[0..8].try_into().unwrap()),
                    id: b[8..12].try_into().unwrap(),
                    flags: be32(&b, 12),
                    bytes_per_packet: be32(&b, 16),
                    frames_per_packet: be32(&b, 20),
                    channels: be32(&b, 24),
                    bits: be32(&b, 28),
                });
            }
            b"kuki" if len <= 1 << 16 => {
                let mut b = vec![0u8; len as usize];
                r.read_exact(&mut b).map_err(|_| bad("the kuki chunk is cut short"))?;
                cookie = Some(b);
            }
            b"pakt" => {
                if len > MAX_PACKETS * 10 + 24 || len > file_size {
                    return Err(bad("the packet table is implausibly large"));
                }
                let mut b = vec![0u8; len as usize];
                r.read_exact(&mut b).map_err(|_| bad("the packet table is cut short"))?;
                pakt = Some(b);
            }
            b"data" => {
                if len < 4 {
                    return Err(bad("the data chunk is too short"));
                }
                // Skip the edit count.
                data = Some((body + 4, len - 4));
            }
            _ => extra = true,
        }
        pos = body.saturating_add(len);
    }
    let d = desc.ok_or_else(|| bad("no desc chunk"))?;
    let (data_offset, declared) = data.ok_or_else(|| bad("no data chunk"))?;
    if !(d.rate.is_finite() && d.rate >= 1.0 && d.rate < u32::MAX as f64) {
        return Err(bad("unsupported sample rate"));
    }
    let rate = d.rate.round() as u32;
    match &d.id {
        b"lpcm" => {
            if d.channels == 0 || d.channels > u16::MAX as u32 || d.frames_per_packet != 1 {
                return Err(bad("unsupported PCM layout"));
            }
            if d.bytes_per_packet == 0 || d.bytes_per_packet % d.channels != 0 {
                return Err(bad("the bytes per packet don't match the channels"));
            }
            // The container size; 20-bit audio sits in 3 bytes.
            let container = (d.bytes_per_packet / d.channels).saturating_mul(8);
            if d.bits == 0 || d.bits > container || container > 64 {
                return Err(bad(&format!("unsupported sample size {} bits", d.bits)));
            }
            let float = d.flags & FLAG_FLOAT != 0;
            let format =
                PcmFormat { sample_rate: rate, channels: d.channels as u16, bits_per_sample: container as u16, float };
            format.validate().map_err(|m| bad(&m))?;
            Ok(CafLayout::Pcm(
                RawLayout {
                    format,
                    data_offset,
                    data_len: 0,
                    declared_data_len: declared,
                    file_size,
                    big_endian: d.flags & FLAG_LITTLE == 0,
                    signed8: true,
                    extra_chunks: extra || cookie.is_some() || pakt.is_some(),
                }
                .clamp(),
            ))
        }
        b"alac" => {
            let cookie = cookie.ok_or_else(|| bad("no ALAC configuration (kuki chunk)"))?;
            let t = pakt.ok_or_else(|| bad("no packet table (pakt chunk)"))?;
            if t.len() < 24 {
                return Err(bad("the packet table is cut short"));
            }
            let count = i64::from_be_bytes(t[0..8].try_into().unwrap());
            let valid = i64::from_be_bytes(t[8..16].try_into().unwrap());
            let priming = i32::from_be_bytes(t[16..20].try_into().unwrap());
            if count < 0 || count as u64 > MAX_PACKETS || valid < 0 {
                return Err(bad("the packet table is damaged"));
            }
            if priming != 0 {
                return Err(bad("ALAC with priming frames is not supported"));
            }
            let mut at = 24;
            let mut off = data_offset;
            let end = data_offset.saturating_add(declared).min(file_size);
            let mut packets = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let size = varint(&t, &mut at).ok_or_else(|| bad("the packet table is cut short"))?;
                if size > u32::MAX as u64 || off.saturating_add(size) > end {
                    return Err(bad("a packet lies past the end of the audio (the file is cut short)"));
                }
                packets.push((off, size as u32));
                off += size;
            }
            Ok(CafLayout::Alac { cookie, packets, frames: valid as u64, file_size })
        }
        other => Err(bad(&format!(
            "'{}' audio is not supported (only PCM and Apple Lossless)",
            String::from_utf8_lossy(other).trim()
        ))),
    }
}

/// Reads a CAF file's audio, either kind.
pub enum CafReader {
    /// Uncompressed.
    Pcm(RawPcmReader),
    /// Apple Lossless.
    Alac(Box<AlacReader>),
}

impl CafReader {
    /// Continue reading from sample frame `frame`.
    pub fn seek_frame(&mut self, frame: u64) -> Result<()> {
        match self {
            CafReader::Pcm(r) => r.seek_frame(frame),
            CafReader::Alac(r) => r.seek_frame(frame),
        }
    }
}

/// Open a CAF file for reading.
pub fn open(path: &Path) -> Result<CafReader> {
    Ok(match parse_layout(path)? {
        CafLayout::Pcm(l) => CafReader::Pcm(RawPcmReader::open(path, l)?),
        CafLayout::Alac { cookie, packets, frames, .. } => {
            CafReader::Alac(Box::new(crate::alac::open_packets(path, &cookie, packets, frames)?))
        }
    })
}

impl PcmRead for CafReader {
    fn format(&self) -> PcmFormat {
        match self {
            CafReader::Pcm(r) => r.format(),
            CafReader::Alac(r) => r.format(),
        }
    }
    fn data_len(&self) -> u64 {
        match self {
            CafReader::Pcm(r) => r.data_len(),
            CafReader::Alac(r) => r.data_len(),
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        match self {
            CafReader::Pcm(r) => r.read(buf),
            CafReader::Alac(r) => r.read(buf),
        }
    }
}

fn header(format: PcmFormat, data_len: u64) -> Result<Vec<u8>> {
    let mut h = Vec::with_capacity(68);
    h.extend_from_slice(b"caff");
    h.extend_from_slice(&[0, 1, 0, 0]);
    h.extend_from_slice(b"desc");
    h.extend_from_slice(&32i64.to_be_bytes());
    h.extend_from_slice(&(format.sample_rate as f64).to_be_bytes());
    h.extend_from_slice(b"lpcm");
    let flags = FLAG_LITTLE | if format.float { FLAG_FLOAT } else { 0 };
    for v in [flags, format.block_align(), 1, format.channels as u32, format.bits_per_sample as u32] {
        h.extend_from_slice(&v.to_be_bytes());
    }
    h.extend_from_slice(b"data");
    h.extend_from_slice(&((data_len + 4) as i64).to_be_bytes());
    h.extend_from_slice(&0u32.to_be_bytes());
    Ok(h)
}

/// Create a CAF file of little-endian PCM.
pub fn create(path: &Path, format: PcmFormat) -> Result<RawPcmWriter> {
    RawPcmWriter::create(path, format, header, false, true, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::PcmWrite;

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.caf");
        for f in
            [PcmFormat::int(8000, 1, 8), PcmFormat::CD, PcmFormat::int(192000, 8, 32), PcmFormat::float(48000, 2, 32)]
        {
            let pcm: Vec<u8> = (0..f.block_align() * 777).map(|i| (i * 5) as u8).collect();
            let mut w: Box<dyn PcmWrite> = Box::new(create(&p, f).unwrap());
            w.write(&pcm).unwrap();
            w.finish().unwrap();
            let mut r = open(&p).unwrap();
            assert_eq!(r.format(), f);
            let mut got = vec![0u8; pcm.len() + 10];
            let n = crate::audio::read_full(&mut r, &mut got).unwrap();
            assert_eq!(&got[..n], &pcm[..]);
            r.seek_frame(700).unwrap();
            let n = crate::audio::read_full(&mut r, &mut got).unwrap();
            assert_eq!(&got[..n], &pcm[700 * f.block_align() as usize..]);
        }
    }

    #[test]
    fn varints() {
        let b = [0x05, 0x81, 0x00, 0xff, 0x7f];
        let mut at = 0;
        assert_eq!(varint(&b, &mut at), Some(5));
        assert_eq!(varint(&b, &mut at), Some(128));
        assert_eq!(varint(&b, &mut at), Some(0x3fff));
        assert_eq!(varint(&b, &mut at), None);
    }
}
