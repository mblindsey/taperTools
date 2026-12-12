//! Sun/NeXT audio (`.au`, `.snd`): a 24-byte big-endian header, an
//! annotation, then the samples, big-endian.
//!
//! ```text
//! ".snd"  data offset  data size  encoding  sample rate  channels  (6 × u32, big-endian)
//! annotation (at least 4 bytes, up to the data offset)
//! samples
//! ```
//!
//! The data size may be `0xFFFFFFFF` ("unknown"): then the audio runs to
//! the end of the file, which is also how a file past 4 GB is written here.
//! Linear PCM (encodings 2 to 5: 8 to 32 bits) and IEEE float (6 and 7) are
//! read and written. The 8-bit µ-law and A-law telephone encodings (1 and
//! 27) are refused: they are companded and hold far less than 16 bits.
//!
//! The layout comes from the format's published description (the Sun
//! `audio_filehdr` header and NeXT's `.snd`); the tests check that ffmpeg
//! reads what is written here.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::rawpcm::{RawLayout, RawPcmReader, RawPcmWriter};

/// The header's first four bytes.
pub const MAGIC: &[u8; 4] = b".snd";
/// Header plus the 4-byte empty annotation this module writes.
const HEADER_LEN: u32 = 28;
const UNKNOWN_SIZE: u32 = 0xFFFF_FFFF;

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes(b[..4].try_into().unwrap())
}

/// Read an AU header and report where the audio is.
pub fn parse_layout(path: &Path) -> Result<RawLayout> {
    let mut f = File::open(path).at(path)?;
    let file_size = f.metadata().at(path)?.len();
    let mut h = [0u8; 24];
    f.read_exact(&mut h).map_err(|_| Error::Unsupported(path.into()))?;
    if &h[0..4] != MAGIC {
        return Err(Error::Unsupported(path.into()));
    }
    let offset = be32(&h[4..]) as u64;
    let size = be32(&h[8..]);
    let encoding = be32(&h[12..]);
    let rate = be32(&h[16..]);
    let channels = be32(&h[20..]);
    let (bits, float) = match encoding {
        2 => (8, false),
        3 => (16, false),
        4 => (24, false),
        5 => (32, false),
        6 => (32, true),
        7 => (64, true),
        1 | 27 => {
            return Err(Error::format(path, "AU: 8-bit µ-law and A-law (telephone) audio are not supported"));
        }
        e => return Err(Error::format(path, format!("AU: unsupported encoding {e}"))),
    };
    if offset < 24 {
        return Err(Error::format(path, "AU: the data offset points inside the header"));
    }
    if channels == 0 || channels > u16::MAX as u32 {
        return Err(Error::format(path, format!("AU: unsupported channel count {channels}")));
    }
    let format = PcmFormat { sample_rate: rate, channels: channels as u16, bits_per_sample: bits, float };
    format.validate().map_err(|m| Error::format(path, format!("AU: {m}")))?;
    let declared = if size == UNKNOWN_SIZE { file_size.saturating_sub(offset) } else { size as u64 };
    Ok(RawLayout {
        format,
        data_offset: offset,
        data_len: 0,
        declared_data_len: declared,
        file_size,
        big_endian: true,
        signed8: true,
        // Anything in the annotation besides zeros (a name, a comment).
        extra_chunks: offset > 32,
    }
    .clamp())
}

/// Open an AU file for reading.
pub fn open(path: &Path) -> Result<RawPcmReader> {
    RawPcmReader::open(path, parse_layout(path)?)
}

fn header(format: PcmFormat, data_len: u64) -> Result<Vec<u8>> {
    let encoding: u32 = match (format.float, format.bits_per_sample) {
        (false, 8) => 2,
        (false, 16) => 3,
        (false, 24) => 4,
        (false, 32) => 5,
        (true, 32) => 6,
        (true, 64) => 7,
        _ => return Err(Error::msg(format!("AU can't hold {format}"))),
    };
    let size = u32::try_from(data_len).ok().filter(|&s| s != UNKNOWN_SIZE).unwrap_or(UNKNOWN_SIZE);
    let mut h = Vec::with_capacity(HEADER_LEN as usize);
    for v in [u32::from_be_bytes(*MAGIC), HEADER_LEN, size, encoding, format.sample_rate, format.channels as u32, 0] {
        h.extend_from_slice(&v.to_be_bytes());
    }
    Ok(h)
}

/// Create an AU file (samples big-endian, 8-bit signed).
pub fn create(path: &Path, format: PcmFormat) -> Result<RawPcmWriter> {
    RawPcmWriter::create(path, format, header, true, true, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{PcmRead, PcmWrite};

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.au");
        for f in
            [PcmFormat::int(8000, 1, 8), PcmFormat::CD, PcmFormat::int(96000, 2, 24), PcmFormat::float(48000, 2, 64)]
        {
            let pcm: Vec<u8> = (0..f.block_align() * 999).map(|i| (i * 13) as u8).collect();
            let mut w: Box<dyn PcmWrite> = Box::new(create(&p, f).unwrap());
            w.write(&pcm[..3]).unwrap();
            w.write(&pcm[3..]).unwrap();
            w.finish().unwrap();
            let mut r = open(&p).unwrap();
            assert_eq!(r.format(), f);
            let mut got = vec![0u8; pcm.len() + 10];
            let n = crate::audio::read_full(&mut r, &mut got).unwrap();
            assert_eq!(&got[..n], &pcm[..]);
        }
    }

    #[test]
    fn mu_law_is_refused_with_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.au");
        let mut h = Vec::new();
        for v in [u32::from_be_bytes(*MAGIC), 28, 4, 1, 8000, 1, 0] {
            h.extend_from_slice(&v.to_be_bytes());
        }
        h.extend_from_slice(&[0; 4]);
        std::fs::write(&p, h).unwrap();
        assert!(open(&p).err().unwrap().to_string().contains("µ-law"));
    }
}
