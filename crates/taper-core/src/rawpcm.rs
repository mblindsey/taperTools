//! Uncompressed PCM stored somewhere in a file, in any byte order: the part
//! Wave64, Sun AU and CAF share once their headers have said where the
//! samples are and how they are laid out.
//!
//! [`RawPcmReader`] turns the samples into the WAV layout the rest of the
//! library uses (little-endian, 8-bit unsigned) and can jump to any sample
//! frame, so the Editor plays these files as directly as WAV.
//! [`RawPcmWriter`] does the reverse, with a header that each format
//! module builds and that is rewritten with the real sizes at the end.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

/// Where a file's samples are and how they are stored.
#[derive(Clone, Debug)]
pub struct RawLayout {
    /// The sample format, as handed out (WAV layout).
    pub format: PcmFormat,
    /// Byte offset of the first sample.
    pub data_offset: u64,
    /// Bytes of whole sample frames actually present in the file.
    pub data_len: u64,
    /// Bytes the header claims (more than `data_len` when the file is cut short).
    pub declared_data_len: u64,
    /// Size of the whole file.
    pub file_size: u64,
    /// Samples wider than 8 bits are stored big-endian.
    pub big_endian: bool,
    /// 8-bit samples are stored signed (WAV's are unsigned).
    pub signed8: bool,
    /// The file has chunks or fields besides the format and the audio
    /// (names, markers, channel layouts, ...).
    pub extra_chunks: bool,
}

impl RawLayout {
    /// Fill in `data_len` from what the header claims and what the file
    /// holds, keeping whole sample frames only.
    pub fn clamp(mut self) -> Self {
        let available = self.file_size.saturating_sub(self.data_offset);
        let len = self.declared_data_len.min(available);
        self.data_len = len - len % self.format.block_align() as u64;
        self
    }
    /// The file is shorter than its header says.
    pub fn truncated(&self) -> bool {
        self.data_len < self.declared_data_len
    }
}

/// Convert stored samples to the WAV layout, or back: the change is its own
/// inverse (a byte swap and a sign flip).
pub fn to_wav_layout(buf: &mut [u8], bytes_per_sample: usize, big_endian: bool, signed8: bool) {
    match bytes_per_sample {
        1 if signed8 => buf.iter_mut().for_each(|b| *b ^= 0x80),
        1 => {}
        n if big_endian => buf.chunks_exact_mut(n).for_each(|c| c.reverse()),
        _ => {}
    }
}

/// Streams the samples of a [`RawLayout`] in WAV layout.
pub struct RawPcmReader {
    path: PathBuf,
    inner: BufReader<File>,
    layout: RawLayout,
    /// Bytes of audio not read yet.
    remaining: u64,
    buf: Vec<u8>,
    pos: usize,
}

impl RawPcmReader {
    /// Open `path` at the first sample of `layout`.
    pub fn open(path: &Path, layout: RawLayout) -> Result<Self> {
        let mut f = File::open(path).at(path)?;
        f.seek(SeekFrom::Start(layout.data_offset)).at(path)?;
        Ok(RawPcmReader {
            path: path.into(),
            inner: BufReader::with_capacity(1 << 16, f),
            remaining: layout.data_len,
            layout,
            buf: Vec::new(),
            pos: 0,
        })
    }

    /// What the header said.
    pub fn layout(&self) -> &RawLayout {
        &self.layout
    }

    /// Continue reading from sample frame `frame` (past the end means end of audio).
    pub fn seek_frame(&mut self, frame: u64) -> Result<()> {
        let at = frame.saturating_mul(self.layout.format.block_align() as u64).min(self.layout.data_len);
        self.inner.seek(SeekFrom::Start(self.layout.data_offset + at)).at(&self.path)?;
        self.remaining = self.layout.data_len - at;
        self.buf.clear();
        self.pos = 0;
        Ok(())
    }
}

impl crate::audio::PcmRead for RawPcmReader {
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
            self.inner.read_exact(&mut self.buf).map_err(|_| Error::format(&self.path, "the audio is cut short"))?;
            self.remaining -= want as u64;
            self.pos = 0;
            to_wav_layout(&mut self.buf, bps, self.layout.big_endian, self.layout.signed8);
        }
        let n = (self.buf.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Builds a format's header for `data_len` bytes of samples. It must be the
/// same length whatever `data_len` is, since the samples follow it.
pub type HeaderFn = fn(PcmFormat, u64) -> Result<Vec<u8>>;

/// Writes samples after a header that [`HeaderFn`] builds, and rewrites the
/// header with the real length at the end.
pub struct RawPcmWriter {
    out: BufWriter<File>,
    path: PathBuf,
    format: PcmFormat,
    header: HeaderFn,
    big_endian: bool,
    signed8: bool,
    /// The file's length is padded with zeros to a multiple of this (1: none).
    pad_to: u64,
    header_len: u64,
    written: u64,
    // Bytes of a sample split across two `write` calls, kept until the rest arrives.
    carry: Vec<u8>,
}

impl RawPcmWriter {
    /// Create `path` (replacing any existing file) with a placeholder header.
    pub fn create(
        path: &Path,
        format: PcmFormat,
        header: HeaderFn,
        big_endian: bool,
        signed8: bool,
        pad_to: u64,
    ) -> Result<Self> {
        let h = header(format, 0).map_err(|e| match e {
            Error::Msg(m) => Error::format(path, m),
            e => e,
        })?;
        let mut out = BufWriter::with_capacity(1 << 16, File::create(path).at(path)?);
        out.write_all(&h).at(path)?;
        Ok(RawPcmWriter {
            out,
            path: path.into(),
            format,
            header,
            big_endian,
            signed8,
            pad_to: pad_to.max(1),
            header_len: h.len() as u64,
            written: 0,
            carry: Vec::new(),
        })
    }
}

impl crate::audio::PcmWrite for RawPcmWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        let bps = self.format.bytes_per_sample() as usize;
        let chunk: Vec<u8> = if self.carry.is_empty() && data.len().is_multiple_of(bps) {
            data.to_vec()
        } else {
            self.carry.extend_from_slice(data);
            let whole = self.carry.len() / bps * bps;
            self.carry.drain(..whole).collect()
        };
        let mut chunk = chunk;
        to_wav_layout(&mut chunk, bps, self.big_endian, self.signed8);
        self.out.write_all(&chunk).at(&self.path)?;
        self.written += chunk.len() as u64;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        let path = self.path.clone();
        if !self.carry.is_empty() || !self.written.is_multiple_of(self.format.block_align() as u64) {
            return Err(Error::format(&path, "PCM data ended in the middle of a sample frame"));
        }
        let end = self.header_len + self.written;
        let pad = (self.pad_to - end % self.pad_to) % self.pad_to;
        self.out.write_all(&vec![0u8; pad as usize]).at(&path)?;
        let header = (self.header)(self.format, self.written).map_err(|e| match e {
            Error::Msg(m) => Error::format(&path, m),
            e => e,
        })?;
        debug_assert_eq!(header.len() as u64, self.header_len);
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
    fn the_layout_change_is_its_own_inverse() {
        let orig: Vec<u8> = (0..=255).collect();
        for (bps, be, s8) in [(1, false, true), (2, true, false), (3, true, false), (4, true, false), (2, false, false)]
        {
            let mut b = orig[..orig.len() / bps * bps].to_vec();
            to_wav_layout(&mut b, bps, be, s8);
            to_wav_layout(&mut b, bps, be, s8);
            assert_eq!(b, orig[..orig.len() / bps * bps]);
        }
    }
}
