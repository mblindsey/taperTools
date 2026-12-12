//! Sony Wave64 (`.w64`): WAV with 64-bit sizes, as Sound Forge, Vegas and
//! some field recorders write it for recordings past 4 GB.
//!
//! The layout follows WAV, but each chunk is named by a 16-byte GUID instead
//! of four letters, its size is a 64-bit little-endian count that includes
//! the 24-byte chunk header, and chunks start on 8-byte boundaries:
//!
//! ```text
//! riff GUID, file size (8)   wave GUID
//! fmt  GUID, size (8)        the same body as WAV's fmt chunk
//! data GUID, size (8)        the samples, little-endian as in WAV
//! ```
//!
//! The GUIDs and layout are taken from the format as Sony documented it and
//! as libsndfile and ffmpeg write it; the tests check that ffmpeg reads what
//! is written here.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::rawpcm::{RawLayout, RawPcmReader, RawPcmWriter};

/// `riff` chunk GUID {66666972-912E-11CF-A5D6-28DB04C10000}, as stored.
pub const RIFF: [u8; 16] =
    [0x72, 0x69, 0x66, 0x66, 0x2E, 0x91, 0xCF, 0x11, 0xA5, 0xD6, 0x28, 0xDB, 0x04, 0xC1, 0x00, 0x00];
/// `wave` form GUID {65766177-ACF3-11D3-8CD1-00C04F8EDB8A}, as stored.
pub const WAVE: [u8; 16] =
    [0x77, 0x61, 0x76, 0x65, 0xF3, 0xAC, 0xD3, 0x11, 0x8C, 0xD1, 0x00, 0xC0, 0x4F, 0x8E, 0xDB, 0x8A];
/// `fmt ` chunk GUID.
const FMT: [u8; 16] = [0x66, 0x6D, 0x74, 0x20, 0xF3, 0xAC, 0xD3, 0x11, 0x8C, 0xD1, 0x00, 0xC0, 0x4F, 0x8E, 0xDB, 0x8A];
/// `data` chunk GUID.
const DATA: [u8; 16] = [0x64, 0x61, 0x74, 0x61, 0xF3, 0xAC, 0xD3, 0x11, 0x8C, 0xD1, 0x00, 0xC0, 0x4F, 0x8E, 0xDB, 0x8A];

/// True if `head` (the first 40 bytes or more) starts a Wave64 file.
pub fn is_w64(head: &[u8]) -> bool {
    head.len() >= 40 && head[0..16] == RIFF && head[24..40] == WAVE
}

/// Walk a Wave64 file's chunks and report where the audio is.
pub fn parse_layout(path: &Path) -> Result<RawLayout> {
    let mut f = File::open(path).at(path)?;
    let file_size = f.metadata().at(path)?.len();
    let mut head = [0u8; 40];
    f.read_exact(&mut head).map_err(|_| Error::Unsupported(path.into()))?;
    if !is_w64(&head) {
        return Err(Error::Unsupported(path.into()));
    }
    let mut r = BufReader::new(f);
    let mut pos = 40u64;
    let mut format = None;
    let mut data = None;
    let mut extra = false;
    while pos + 24 <= file_size {
        r.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 24];
        if r.read_exact(&mut ch).is_err() {
            break;
        }
        let size = u64::from_le_bytes(ch[16..24].try_into().unwrap());
        if size < 24 {
            return Err(Error::format(path, "Wave64: a chunk is shorter than its own header"));
        }
        let body = size - 24;
        if ch[0..16] == FMT {
            let mut b = vec![0u8; body.min(64) as usize];
            r.read_exact(&mut b).map_err(|_| Error::format(path, "Wave64: truncated fmt chunk"))?;
            let (pf, _) = crate::wav::parse_fmt(&b).map_err(|m| Error::format(path, format!("Wave64: {m}")))?;
            format = Some(pf);
        } else if ch[0..16] == DATA {
            data = Some((pos + 24, body));
        } else {
            extra = true;
        }
        // Chunks start on 8-byte boundaries.
        pos = pos.saturating_add(size).saturating_add(7) & !7;
    }
    let format = format.ok_or_else(|| Error::format(path, "Wave64: no fmt chunk"))?;
    let (data_offset, declared) = data.ok_or_else(|| Error::format(path, "Wave64: no data chunk"))?;
    Ok(RawLayout {
        format,
        data_offset,
        data_len: 0,
        declared_data_len: declared,
        file_size,
        big_endian: false,
        signed8: false,
        extra_chunks: extra,
    }
    .clamp())
}

/// Open a Wave64 file for reading.
pub fn open(path: &Path) -> Result<RawPcmReader> {
    RawPcmReader::open(path, parse_layout(path)?)
}

/// The riff, fmt and data headers for `data_len` bytes of samples.
fn header(format: PcmFormat, data_len: u64) -> Result<Vec<u8>> {
    let mut fmt = crate::wav::fmt_body(format);
    let fmt_size = 24 + fmt.len() as u64;
    fmt.resize(fmt.len().next_multiple_of(8), 0);
    let data_size = 24 + data_len;
    let total = 40 + 24 + fmt.len() as u64 + data_size.next_multiple_of(8);
    let mut h = Vec::with_capacity(128);
    h.extend_from_slice(&RIFF);
    h.extend_from_slice(&total.to_le_bytes());
    h.extend_from_slice(&WAVE);
    h.extend_from_slice(&FMT);
    h.extend_from_slice(&fmt_size.to_le_bytes());
    h.extend_from_slice(&fmt);
    h.extend_from_slice(&DATA);
    h.extend_from_slice(&data_size.to_le_bytes());
    Ok(h)
}

/// Create a Wave64 file (samples little-endian, as in WAV).
pub fn create(path: &Path, format: PcmFormat) -> Result<RawPcmWriter> {
    RawPcmWriter::create(path, format, header, false, false, 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{PcmRead, PcmWrite};

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.w64");
        for f in [PcmFormat::CD, PcmFormat::int(96000, 6, 24), PcmFormat::float(48000, 1, 32)] {
            let pcm: Vec<u8> = (0..f.block_align() * 1001).map(|i| (i * 7) as u8).collect();
            let mut w: Box<dyn PcmWrite> = Box::new(create(&p, f).unwrap());
            w.write(&pcm[..5]).unwrap();
            w.write(&pcm[5..]).unwrap();
            w.finish().unwrap();
            assert_eq!(std::fs::metadata(&p).unwrap().len() % 8, 0);
            let mut r = open(&p).unwrap();
            assert_eq!(r.format(), f);
            let mut got = vec![0u8; pcm.len() + 10];
            let n = crate::audio::read_full(&mut r, &mut got).unwrap();
            assert_eq!(&got[..n], &pcm[..]);
        }
    }
}
