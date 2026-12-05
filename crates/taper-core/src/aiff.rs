//! AIFF / AIFF-C (uncompressed) reading and AIFF writing.
//!
//! Samples are converted to and from the WAV byte layout (little-endian,
//! 8-bit unsigned) so the rest of the library sees one PCM layout.
//!
//! AIFF is Apple's counterpart to WAV, built on the same idea (an IFF
//! container of chunks) but big-endian: the `FORM` header, then a `COMM` chunk
//! (channels, frame count, bits, and the sample rate as an 80-bit extended
//! float) and an `SSND` chunk holding the samples. AIFF-C adds a compression
//! type to `COMM`: `NONE`/`twos` (big-endian PCM), `sowt` (little-endian PCM,
//! as some Macs write) and `fl32`/`fl64` (floating point) are read here;
//! genuinely compressed AIFF-C is refused.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

/// Where the audio is in an AIFF file, and what the header says about it.
#[derive(Clone, Debug)]
pub struct AiffLayout {
    /// Sample format from `COMM` (bits rounded up to whole bytes).
    pub format: PcmFormat,
    /// Byte offset of the first sample (after the `SSND` offset field).
    pub data_offset: u64,
    /// Bytes of whole sample frames actually present in the file.
    pub data_len: u64,
    /// Bytes the `SSND` chunk claims (more than `data_len` when truncated).
    pub declared_data_len: u64,
    /// Size of the whole file.
    pub file_size: u64,
    /// AIFF-C 'sowt': samples are already little-endian.
    pub little_endian: bool,
    /// Chunks other than `COMM` and `SSND` are present (names, markers, ...).
    pub extra_chunks: bool,
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}
fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// Decode an 80-bit IEEE 754 extended float (big-endian) to f64.
///
/// AIFF stores the sample rate in this old 68k/x87 format: 1 sign bit, a
/// 15-bit exponent biased by 16383, and a 64-bit mantissa with an explicit
/// leading 1 bit. The value is mantissa × 2^(exponent − 16383 − 63).
pub fn ext80_to_f64(b: &[u8; 10]) -> f64 {
    let sign = b[0] & 0x80 != 0;
    let exp = (((b[0] & 0x7f) as i32) << 8) | b[1] as i32;
    let mant = u64::from_be_bytes(b[2..10].try_into().unwrap());
    if exp == 0 && mant == 0 {
        return 0.0;
    }
    let v = (mant as f64) * 2f64.powi(exp - 16383 - 63);
    if sign {
        -v
    } else {
        v
    }
}

/// Encode a non-negative integer sample rate as an 80-bit extended float.
pub fn u32_to_ext80(v: u32) -> [u8; 10] {
    let mut out = [0u8; 10];
    if v == 0 {
        return out;
    }
    let shift = (v as u64).leading_zeros();
    let mant = (v as u64) << shift;
    let exp = 16383 + 63 - shift as u16;
    out[0..2].copy_from_slice(&exp.to_be_bytes());
    out[2..10].copy_from_slice(&mant.to_be_bytes());
    out
}

/// Walk an AIFF/AIFF-C file's chunks and report where the audio is. Reads
/// headers only.
pub fn parse_layout(path: &Path) -> Result<AiffLayout> {
    let mut f = File::open(path).at(path)?;
    let file_size = f.metadata().at(path)?.len();
    let mut head = [0u8; 12];
    f.read_exact(&mut head).map_err(|_| Error::Unsupported(path.into()))?;
    if &head[0..4] != b"FORM" || !(&head[8..12] == b"AIFF" || &head[8..12] == b"AIFC") {
        return Err(Error::Unsupported(path.into()));
    }
    let aifc = &head[8..12] == b"AIFC";
    let mut r = BufReader::new(f);
    let mut pos = 12u64;
    let mut comm: Option<(PcmFormat, bool)> = None;
    let mut ssnd: Option<(u64, u64)> = None;
    let mut extra = false;
    while pos + 8 <= file_size {
        r.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 8];
        if r.read_exact(&mut ch).is_err() {
            break;
        }
        let size = be32(&ch[4..8]) as u64;
        match &ch[0..4] {
            b"COMM" => {
                let mut b = vec![0u8; size.min(64) as usize];
                r.read_exact(&mut b).map_err(|_| Error::format(path, "truncated COMM chunk"))?;
                if b.len() < 18 {
                    return Err(Error::format(path, "COMM chunk too short"));
                }
                let channels = be16(&b[0..2]);
                let bits = be16(&b[6..8]);
                let rate = ext80_to_f64(b[8..18].try_into().unwrap());
                let mut little = false;
                let mut float = false;
                if aifc && b.len() >= 22 {
                    match &b[18..22] {
                        b"NONE" | b"twos" => {}
                        b"sowt" => little = true,
                        b"fl32" | b"FL32" | b"fl64" | b"FL64" => float = true,
                        other => {
                            return Err(Error::format(
                                path,
                                format!("compressed AIFF-C ('{}') is not supported", String::from_utf8_lossy(other)),
                            ))
                        }
                    }
                }
                // Container size rounds up to whole bytes (20-bit audio sits in
                // 24-bit containers). A damaged header can claim any size, so
                // anything over 64 bits is refused before the arithmetic.
                if bits == 0 || bits > 64 {
                    return Err(Error::format(path, format!("unsupported sample size {bits} bits")));
                }
                let container_bits = bits.div_ceil(8) * 8;
                let pf =
                    PcmFormat { sample_rate: rate.round() as u32, channels, bits_per_sample: container_bits, float };
                pf.validate().map_err(|m| Error::format(path, m))?;
                comm = Some((pf, little));
            }
            b"SSND" => {
                let mut b = [0u8; 8];
                r.read_exact(&mut b).map_err(|_| Error::format(path, "truncated SSND chunk"))?;
                let offset = be32(&b[0..4]) as u64;
                let start = pos + 16 + offset;
                ssnd = Some((start, size.saturating_sub(8 + offset)));
            }
            _ => extra = true,
        }
        pos += 8 + size + (size & 1);
    }
    let (format, little_endian) = comm.ok_or_else(|| Error::format(path, "no COMM chunk"))?;
    let (data_offset, declared) = ssnd.ok_or_else(|| Error::format(path, "no SSND chunk"))?;
    let data_len = declared.min(file_size.saturating_sub(data_offset));
    // Only whole sample frames are usable.
    let data_len = data_len - data_len % format.block_align() as u64;
    Ok(AiffLayout {
        format,
        data_offset,
        data_len,
        declared_data_len: declared,
        file_size,
        little_endian,
        extra_chunks: extra,
    })
}

/// Swap between big-endian/signed-8 AIFF bytes and little-endian/unsigned-8 WAV bytes.
/// The transform is its own inverse.
pub fn swap_layout(buf: &mut [u8], bytes_per_sample: usize) {
    match bytes_per_sample {
        1 => buf.iter_mut().for_each(|b| *b ^= 0x80),
        n => buf.chunks_exact_mut(n).for_each(|c| c.reverse()),
    }
}

/// Streams an AIFF file's samples, converted to the WAV byte layout.
pub struct AiffReader {
    inner: BufReader<File>,
    remaining: u64,
    layout: AiffLayout,
    buf: Vec<u8>,
    pos: usize,
}

impl AiffReader {
    /// Open `path` and position the reader at the first sample.
    pub fn open(path: &Path) -> Result<Self> {
        let layout = parse_layout(path)?;
        let mut f = File::open(path).at(path)?;
        f.seek(SeekFrom::Start(layout.data_offset)).at(path)?;
        Ok(AiffReader {
            inner: BufReader::with_capacity(1 << 16, f),
            remaining: layout.data_len,
            layout,
            buf: Vec::new(),
            pos: 0,
        })
    }
    /// What [`parse_layout`] found.
    pub fn layout(&self) -> &AiffLayout {
        &self.layout
    }
}

impl crate::audio::PcmRead for AiffReader {
    fn format(&self) -> PcmFormat {
        self.layout.format
    }
    fn data_len(&self) -> u64 {
        self.layout.data_len
    }
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        if self.pos == self.buf.len() {
            let bps = self.layout.format.bytes_per_sample() as usize;
            let want = (self.remaining.min(1 << 16) as usize) / bps * bps;
            if want == 0 {
                return Ok(0);
            }
            self.buf.resize(want, 0);
            self.inner.read_exact(&mut self.buf)?;
            self.remaining -= want as u64;
            self.pos = 0;
            if self.layout.little_endian {
                if bps == 1 {
                    swap_layout(&mut self.buf, 1);
                }
            } else {
                swap_layout(&mut self.buf, bps);
            }
        }
        let n = (self.buf.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Writes an AIFF file (AIFF-C for floating point) from WAV-layout bytes;
/// the header's sizes are filled in by `finish`.
pub struct AiffWriter {
    out: BufWriter<File>,
    path: PathBuf,
    written: u64,
    format: PcmFormat,
    // Bytes of a sample split across two `write` calls, kept until the rest arrives.
    carry: Vec<u8>,
}

/// The FORM, (FVER,) COMM and SSND headers for `data_len` bytes of samples.
fn aiff_header(format: PcmFormat, data_len: u64) -> Result<Vec<u8>> {
    // Floating point needs AIFF-C ('fl32'/'fl64'), which adds an FVER chunk
    // and a compression type and name to COMM.
    let aifc = format.float;
    // Pascal-string name "IEEE 32-bit float": 1 + 17 bytes, already even.
    let comm_len: u64 = if aifc { 18 + 4 + 18 } else { 18 };
    let fver_len: u64 = if aifc { 8 + 4 } else { 0 };
    let header_len = 12 + fver_len + 8 + comm_len + 16;
    if data_len + header_len > u32::MAX as u64 {
        return Err(Error::msg("output is larger than 4 GB, which an AIFF file cannot hold"));
    }
    let frames = data_len / format.block_align() as u64;
    let mut h = Vec::with_capacity(header_len as usize);
    let form_size = header_len - 8 + data_len + (data_len & 1);
    h.extend_from_slice(b"FORM");
    h.extend_from_slice(&(form_size as u32).to_be_bytes());
    h.extend_from_slice(if aifc { b"AIFC" } else { b"AIFF" });
    if aifc {
        h.extend_from_slice(b"FVER");
        h.extend_from_slice(&4u32.to_be_bytes());
        h.extend_from_slice(&0xA280_5140u32.to_be_bytes()); // AIFF-C version 1
    }
    h.extend_from_slice(b"COMM");
    h.extend_from_slice(&(comm_len as u32).to_be_bytes());
    h.extend_from_slice(&format.channels.to_be_bytes());
    h.extend_from_slice(&(frames as u32).to_be_bytes());
    h.extend_from_slice(&format.bits_per_sample.to_be_bytes());
    h.extend_from_slice(&u32_to_ext80(format.sample_rate));
    if aifc {
        let (id, name): (&[u8; 4], &[u8]) = if format.bits_per_sample == 64 {
            (b"fl64", b"IEEE 64-bit float")
        } else {
            (b"fl32", b"IEEE 32-bit float")
        };
        h.extend_from_slice(id);
        h.push(name.len() as u8);
        h.extend_from_slice(name);
    }
    h.extend_from_slice(b"SSND");
    h.extend_from_slice(&((8 + data_len) as u32).to_be_bytes());
    h.extend_from_slice(&0u32.to_be_bytes());
    h.extend_from_slice(&0u32.to_be_bytes());
    Ok(h)
}

impl AiffWriter {
    /// Create `path` (replacing any existing file) with a placeholder header.
    pub fn create(path: &Path, format: PcmFormat) -> Result<Self> {
        let f = File::create(path).at(path)?;
        let mut out = BufWriter::with_capacity(1 << 16, f);
        out.write_all(&aiff_header(format, 0)?).at(path)?;
        Ok(AiffWriter { out, path: path.to_path_buf(), written: 0, format, carry: Vec::new() })
    }
}

impl crate::audio::PcmWrite for AiffWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        let bps = self.format.bytes_per_sample() as usize;
        self.carry.extend_from_slice(data);
        let whole = self.carry.len() / bps * bps;
        let mut chunk: Vec<u8> = self.carry.drain(..whole).collect();
        swap_layout(&mut chunk, bps);
        self.out.write_all(&chunk).at(&self.path)?;
        self.written += chunk.len() as u64;
        Ok(())
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        let path = self.path.clone();
        if !self.carry.is_empty() {
            return Err(Error::format(&path, "PCM data ended in the middle of a sample"));
        }
        if self.written & 1 == 1 {
            self.out.write_all(&[0]).at(&path)?;
        }
        let header = aiff_header(self.format, self.written)?;
        self.out.seek(SeekFrom::Start(0)).at(&path)?;
        self.out.write_all(&header).at(&path)?;
        self.out.flush().at(&path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ext80_roundtrip() {
        for r in [8000u32, 44100, 48000, 88200, 96000, 192000] {
            assert_eq!(ext80_to_f64(&u32_to_ext80(r)), r as f64);
        }
    }
}
