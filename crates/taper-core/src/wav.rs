//! RIFF/WAVE (and RF64) reading and canonical WAV writing.
//!
//! A WAV file is a RIFF container: a 12-byte header (`RIFF`, size, `WAVE`)
//! followed by chunks, each an ID, a 32-bit little-endian size, the body and a
//! pad byte when the size is odd. Audio needs two: `fmt ` (the sample format)
//! and `data` (the PCM). Recorders and editors add others (`bext` broadcast
//! info, `iXML` track names, `LIST` tags, `JUNK` padding, ...).
//!
//! The "canonical" WAV that shntool and CD burners expect is exactly 44 bytes
//! of header (`fmt ` of 16 bytes, then `data`) with nothing else. [`WavWriter`]
//! always writes that form; [`parse_layout`] reports when a file differs,
//! which `taper fix`/`taper info` show as header problems.
//!
//! RF64 (and BW64) is the same layout for files over 4 GB: the 32-bit sizes are
//! set to 0xFFFFFFFF and the real 64-bit sizes sit in a `ds64` chunk.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

/// What we learned from walking a WAV file's chunks.
#[derive(Clone, Debug)]
pub struct WavLayout {
    /// Sample format from the `fmt ` chunk.
    pub format: PcmFormat,
    /// Byte offset of the first PCM byte.
    pub data_offset: u64,
    /// PCM bytes actually present in the file (clamped to the file size).
    pub data_len: u64,
    /// PCM bytes the header claims.
    pub declared_data_len: u64,
    /// Size of the whole file in bytes.
    pub file_size: u64,
    /// Header is the canonical 44-byte PCM header with nothing else.
    pub canonical: bool,
    /// Chunks other than fmt and data are present.
    pub extra_chunks: bool,
    /// The fmt chunk uses WAVE_FORMAT_EXTENSIBLE.
    pub extensible: bool,
    /// The file is RF64/BW64 (64-bit sizes in a `ds64` chunk).
    pub rf64: bool,
    /// Bytes after the data chunk (and its pad byte) that belong to no chunk we read.
    pub trailing_bytes: u64,
    /// The file starts with an ID3v2 tag before RIFF.
    pub id3v2: bool,
}

impl WavLayout {
    /// The file is shorter than its `data` chunk says (an interrupted copy or download).
    pub fn truncated(&self) -> bool {
        self.data_len < self.declared_data_len
    }
    /// Bytes before the audio (44 for a canonical file).
    pub fn header_len(&self) -> u64 {
        self.data_offset
    }
}

fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn u64le(b: &[u8]) -> u64 {
    u64::from_le_bytes(b[..8].try_into().unwrap())
}

/// Size of an ID3v2 tag at the start of `head`, if any.
///
/// The size field is "syncsafe": four bytes of 7 bits each, so the tag
/// can never contain a false MP3 sync pattern. Bit 4 of the flags byte
/// means a 10-byte footer follows the tag.
pub fn id3v2_len(head: &[u8]) -> Option<u64> {
    if head.len() >= 10 && &head[0..3] == b"ID3" {
        let s = &head[6..10];
        let size = ((s[0] as u64 & 0x7f) << 21)
            | ((s[1] as u64 & 0x7f) << 14)
            | ((s[2] as u64 & 0x7f) << 7)
            | (s[3] as u64 & 0x7f);
        let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
        Some(10 + size + footer)
    } else {
        None
    }
}

/// Walk a WAV file's chunks and report where the audio is and anything
/// unusual about the header. Reads only headers, never the audio, so it is
/// fast on any size of file.
///
/// Damaged files are handled leniently where it is safe: a `data` chunk
/// longer than the file is clamped (and reported as truncated), and bytes
/// after the last chunk that don't look like a chunk ID are reported as
/// trailing junk rather than refused.
pub fn parse_layout(path: &Path) -> Result<WavLayout> {
    let mut f = File::open(path).at(path)?;
    let file_size = f.metadata().at(path)?.len();
    let mut r = BufReader::new(&mut f);

    let mut head = [0u8; 12];
    r.read_exact(&mut head).map_err(|_| Error::Unsupported(path.into()))?;
    let mut start = 0u64;
    let mut id3v2 = false;
    if &head[0..3] == b"ID3" {
        let mut big = [0u8; 10];
        big.copy_from_slice(&head[..10]);
        start = id3v2_len(&big).unwrap();
        id3v2 = true;
        r.seek(SeekFrom::Start(start)).at(path)?;
        r.read_exact(&mut head).map_err(|_| Error::Unsupported(path.into()))?;
    }
    let rf64 = &head[0..4] == b"RF64" || &head[0..4] == b"BW64";
    if !(rf64 || &head[0..4] == b"RIFF") || &head[8..12] != b"WAVE" {
        return Err(Error::Unsupported(path.into()));
    }

    let mut pos = start + 12;
    let mut fmt: Option<(PcmFormat, bool, u32)> = None;
    let mut data: Option<(u64, u64)> = None;
    let mut ds64_data: Option<u64> = None;
    let mut chunk_ids: Vec<[u8; 4]> = Vec::new();
    let mut parsed_end = pos;

    while pos + 8 <= file_size {
        r.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 8];
        if r.read_exact(&mut ch).is_err() {
            break;
        }
        let id: [u8; 4] = ch[0..4].try_into().unwrap();
        let mut size = u32le(&ch[4..8]) as u64;
        let body = pos + 8;
        // Stop if this does not look like a chunk id (junk after the data).
        if !id.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
            break;
        }
        chunk_ids.push(id);
        match &id {
            b"ds64" => {
                // riffSize and dataSize are the first 16 bytes; a shorter
                // chunk is damage, and reading past it would take bytes from
                // the next chunk.
                if size < 16 {
                    return Err(Error::format(path, "ds64 chunk too short"));
                }
                let mut b = [0u8; 16];
                r.read_exact(&mut b).map_err(|_| Error::format(path, "truncated ds64 chunk"))?;
                ds64_data = Some(u64le(&b[8..16]));
            }
            b"fmt " => {
                let mut b = vec![0u8; size.min(64) as usize];
                r.read_exact(&mut b).map_err(|_| Error::format(path, "truncated fmt chunk"))?;
                if b.len() < 16 {
                    return Err(Error::format(path, "fmt chunk too short"));
                }
                let tag = u16le(&b[0..2]);
                let channels = u16le(&b[2..4]);
                let sample_rate = u32le(&b[4..8]);
                let block_align = u16le(&b[12..14]);
                let mut bits = u16le(&b[14..16]);
                let extensible = tag == WAVE_FORMAT_EXTENSIBLE;
                let mut float = false;
                if extensible {
                    if b.len() < 40 {
                        return Err(Error::format(path, "WAVE_FORMAT_EXTENSIBLE fmt chunk too short"));
                    }
                    let valid_bits = u16le(&b[18..20]);
                    let sub = u16le(&b[24..26]);
                    if sub != WAVE_FORMAT_PCM && sub != WAVE_FORMAT_IEEE_FLOAT {
                        return Err(Error::format(path, "only PCM and floating-point WAV files are supported"));
                    }
                    float = sub == WAVE_FORMAT_IEEE_FLOAT;
                    if valid_bits != 0 && valid_bits != bits {
                        // Container bits drive the byte layout; keep those.
                        bits = bits.max(valid_bits);
                    }
                } else if tag == WAVE_FORMAT_IEEE_FLOAT {
                    float = true;
                } else if tag != WAVE_FORMAT_PCM {
                    return Err(Error::format(path, format!("unsupported WAV encoding (format tag {tag:#x})")));
                }
                let pf = PcmFormat { sample_rate, channels, bits_per_sample: bits, float };
                pf.validate().map_err(|m| Error::format(path, m))?;
                if block_align as u32 != pf.block_align() {
                    return Err(Error::format(path, "fmt chunk block align does not match channels and bit depth"));
                }
                fmt = Some((pf, extensible, size as u32));
            }
            b"data" => {
                if rf64 && size == 0xFFFF_FFFF {
                    size = ds64_data.unwrap_or(file_size.saturating_sub(body));
                }
                data = Some((body, size));
                // Saturating: a damaged RF64 size can be near 2^64, and a
                // wrapped sum would send the walk backwards (forever).
                let end = body.saturating_add(size).saturating_add(size & 1);
                parsed_end = end.min(file_size);
                if end >= file_size {
                    break;
                }
                // Keep walking: there may be more chunks (e.g. LIST after data).
                pos = end;
                continue;
            }
            _ => {}
        }
        let end = body.saturating_add(size).saturating_add(size & 1);
        if end > file_size {
            // A chunk (other than the audio) that claims to run past the end
            // of the file is damage: it and what follows count as trailing
            // bytes, so the damage is reported instead of hidden.
            parsed_end = pos;
            break;
        }
        pos = end;
        parsed_end = pos;
    }

    let (format, extensible, fmt_size) = fmt.ok_or_else(|| Error::format(path, "no fmt chunk"))?;
    let (data_offset, declared) = data.ok_or_else(|| Error::format(path, "no data chunk"))?;
    let available = file_size.saturating_sub(data_offset);
    let data_len = declared.min(available);
    let extra_chunks = chunk_ids.iter().any(|c| c != b"fmt " && c != b"data" && c != b"ds64");

    // Bytes after the last chunk we could parse (junk appended to the file).
    let trailing = file_size.saturating_sub(parsed_end);

    let canonical =
        !extensible && !rf64 && !id3v2 && fmt_size == 16 && data_offset == 44 && chunk_ids.len() == 2 && trailing == 0;

    Ok(WavLayout {
        format,
        data_offset,
        data_len,
        declared_data_len: declared,
        file_size,
        canonical,
        extra_chunks,
        extensible,
        rf64,
        trailing_bytes: trailing,
        id3v2,
    })
}

/// Streams the PCM data of a WAV file.
pub struct WavReader {
    inner: BufReader<File>,
    remaining: u64,
    layout: WavLayout,
}

impl WavReader {
    /// Open `path` and position the reader at the first PCM byte.
    pub fn open(path: &Path) -> Result<Self> {
        let layout = parse_layout(path)?;
        let mut f = File::open(path).at(path)?;
        f.seek(SeekFrom::Start(layout.data_offset)).at(path)?;
        Ok(WavReader { inner: BufReader::with_capacity(1 << 16, f), remaining: layout.data_len, layout })
    }
    /// What [`parse_layout`] found.
    pub fn layout(&self) -> &WavLayout {
        &self.layout
    }
}

impl crate::audio::PcmRead for WavReader {
    fn format(&self) -> PcmFormat {
        self.layout.format
    }
    fn data_len(&self) -> u64 {
        self.layout.data_len
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        let want = (buf.len() as u64).min(self.remaining) as usize;
        let n = self.inner.read(&mut buf[..want])?;
        self.remaining -= n as u64;
        if n == 0 {
            self.remaining = 0;
        }
        Ok(n)
    }
}

/// Writes a canonical 44-byte-header WAV file; sizes are patched in `finish`.
pub struct WavWriter {
    out: BufWriter<File>,
    path: PathBuf,
    written: u64,
    format: PcmFormat,
}

/// The 44-byte canonical header for `data_len` bytes of PCM in `format`.
/// Fails past 4 GB, the most a plain RIFF size field can describe.
pub fn canonical_header(format: PcmFormat, data_len: u64) -> Result<[u8; 44]> {
    // The RIFF size field (36 + data + pad byte) must fit in 32 bits.
    if data_len + (data_len & 1) + 36 > u32::MAX as u64 {
        return Err(Error::msg("output is larger than 4 GB, which a WAV file cannot hold"));
    }
    let mut h = [0u8; 44];
    let riff_size = 36 + data_len + (data_len & 1);
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(riff_size as u32).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    let tag = if format.float { WAVE_FORMAT_IEEE_FLOAT } else { WAVE_FORMAT_PCM };
    h[20..22].copy_from_slice(&tag.to_le_bytes());
    h[22..24].copy_from_slice(&format.channels.to_le_bytes());
    h[24..28].copy_from_slice(&format.sample_rate.to_le_bytes());
    h[28..32].copy_from_slice(&(format.bytes_per_sec() as u32).to_le_bytes());
    h[32..34].copy_from_slice(&(format.block_align() as u16).to_le_bytes());
    h[34..36].copy_from_slice(&format.bits_per_sample.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&(data_len as u32).to_le_bytes());
    Ok(h)
}

impl WavWriter {
    /// Create `path` (replacing any existing file) with a placeholder header.
    pub fn create(path: &Path, format: PcmFormat) -> Result<Self> {
        let f = File::create(path).at(path)?;
        let mut out = BufWriter::with_capacity(1 << 16, f);
        out.write_all(&canonical_header(format, 0)?).at(path)?;
        Ok(WavWriter { out, path: path.to_path_buf(), written: 0, format })
    }
}

impl crate::audio::PcmWrite for WavWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.out.write_all(data).at(&self.path)?;
        self.written += data.len() as u64;
        Ok(())
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        let path = self.path.clone();
        if self.written & 1 == 1 {
            self.out.write_all(&[0]).at(&path)?;
        }
        let header = canonical_header(self.format, self.written)?;
        self.out.seek(SeekFrom::Start(0)).at(&path)?;
        self.out.write_all(&header).at(&path)?;
        self.out.flush().at(&path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A canonical 16-bit stereo WAV header for `data` bytes of audio.
    fn wav_bytes(data: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&44100u32.to_le_bytes());
        v.extend_from_slice(&176_400u32.to_le_bytes());
        v.extend_from_slice(&4u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend_from_slice(data);
        v
    }

    #[test]
    fn a_chunk_running_past_the_end_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        let mut v = wav_bytes(&[0u8; 400]);
        // A LIST chunk claiming 4 GB, then 10 bytes of something.
        v.extend_from_slice(b"LIST");
        v.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        v.extend_from_slice(&[7u8; 10]);
        std::fs::write(&p, &v).unwrap();
        let l = parse_layout(&p).unwrap();
        assert_eq!(l.data_len, 400);
        assert_eq!(l.trailing_bytes, 18, "{l:?}");
        assert!(!l.canonical);
    }

    #[test]
    fn a_short_ds64_chunk_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        let mut v = Vec::new();
        v.extend_from_slice(b"RF64");
        v.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        v.extend_from_slice(b"WAVEds64");
        v.extend_from_slice(&8u32.to_le_bytes());
        v.extend_from_slice(&[0u8; 8]);
        v.extend_from_slice(&wav_bytes(&[0u8; 40])[12..]);
        std::fs::write(&p, &v).unwrap();
        let e = parse_layout(&p).unwrap_err().to_string();
        assert!(e.contains("ds64"), "{e}");
    }
}
