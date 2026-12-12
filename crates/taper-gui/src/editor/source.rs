//! Reading audio from any position, for playback and close-up waveforms.
//!
//! A recording can be several files: each track of the layout is one or
//! more files end to end (a recorder that started a new file at its size limit), and
//! the tracks play side by side. [`SeekSource`] reads them as one stream.
//!
//! WAV, Wave64, AU, CAF, FLAC and ALAC files seek directly (ALAC packets
//! decode on their own, so a seek decodes just the one holding the position). The other
//! compressed formats have no seek in their decoders yet, so they are
//! reopened and decoded up to the position (quick near the start, slower an
//! hour in).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use taper_core::alac::AlacReader;
use taper_core::audio::{self, AudioKind, PcmRead};
use taper_core::flac::FlacReader;
use taper_core::resample::pcm_to_f32;
use taper_core::{wav, PcmFormat};

enum Inner {
    Wav {
        file: BufReader<File>,
        data_offset: u64,
    },
    Flac {
        reader: FlacReader,
    },
    Alac {
        reader: AlacReader,
    },
    /// Wave64, AU and CAF (PCM or ALAC).
    Seekable {
        reader: Box<dyn SeekRead>,
    },
    Stream {
        reader: Box<dyn PcmRead>,
    },
}

/// A reader that can jump to a sample frame.
trait SeekRead: PcmRead {
    fn seek_to(&mut self, frame: u64) -> taper_core::Result<()>;
}

impl SeekRead for taper_core::rawpcm::RawPcmReader {
    fn seek_to(&mut self, frame: u64) -> taper_core::Result<()> {
        self.seek_frame(frame)
    }
}

impl SeekRead for taper_core::caf::CafReader {
    fn seek_to(&mut self, frame: u64) -> taper_core::Result<()> {
        self.seek_frame(frame)
    }
}

/// One file.
struct FileSource {
    path: PathBuf,
    format: PcmFormat,
    frames: u64,
    inner: Inner,
    /// Next frame `read` returns.
    pos: u64,
    raw: Vec<u8>,
}

impl FileSource {
    fn open(path: &Path) -> Result<FileSource, String> {
        let s = |e: taper_core::Error| e.to_string();
        let kind = audio::detect(path).map_err(s)?;
        if kind == AudioKind::Flac {
            let reader = FlacReader::open(path).map_err(s)?;
            let format = reader.format();
            return Ok(FileSource {
                path: path.into(),
                format,
                frames: reader.data_len() / format.block_align() as u64,
                inner: Inner::Flac { reader },
                pos: 0,
                raw: Vec::new(),
            });
        }
        if kind == AudioKind::Alac {
            let reader = AlacReader::open(path).map_err(s)?;
            let format = reader.format();
            return Ok(FileSource {
                path: path.into(),
                format,
                frames: reader.data_len() / format.block_align() as u64,
                inner: Inner::Alac { reader },
                pos: 0,
                raw: Vec::new(),
            });
        }
        if kind == AudioKind::Wav {
            let l = wav::parse_layout(path).map_err(s)?;
            if let Some(o) = &l.lossy_origin {
                return Err(wav::lossy_origin_refusal(o));
            }
            let mut file = File::open(path).map_err(|e| e.to_string())?;
            // Start at the first sample, not the header.
            file.seek(SeekFrom::Start(l.data_offset)).map_err(|e| e.to_string())?;
            let align = l.format.block_align() as u64;
            return Ok(FileSource {
                path: path.into(),
                format: l.format,
                frames: l.data_len / align,
                inner: Inner::Wav { file: BufReader::with_capacity(1 << 16, file), data_offset: l.data_offset },
                pos: 0,
                raw: Vec::new(),
            });
        }
        let seekable: Option<Box<dyn SeekRead>> = match kind {
            AudioKind::W64 => Some(Box::new(taper_core::w64::open(path).map_err(s)?)),
            AudioKind::Au => Some(Box::new(taper_core::au::open(path).map_err(s)?)),
            AudioKind::Caf => Some(Box::new(taper_core::caf::open(path).map_err(s)?)),
            _ => None,
        };
        if let Some(reader) = seekable {
            let format = reader.format();
            return Ok(FileSource {
                path: path.into(),
                format,
                frames: reader.data_len() / format.block_align() as u64,
                inner: Inner::Seekable { reader },
                pos: 0,
                raw: Vec::new(),
            });
        }
        let reader = audio::open(path).map_err(s)?;
        let format = reader.format();
        Ok(FileSource {
            path: path.into(),
            format,
            frames: reader.data_len() / format.block_align() as u64,
            inner: Inner::Stream { reader },
            pos: 0,
            raw: Vec::new(),
        })
    }

    fn seek(&mut self, frame: u64) -> Result<(), String> {
        let frame = frame.min(self.frames);
        let align = self.format.block_align() as u64;
        match &mut self.inner {
            Inner::Wav { file, data_offset } => {
                file.seek(SeekFrom::Start(*data_offset + frame * align)).map_err(|e| e.to_string())?;
            }
            Inner::Flac { reader } => reader.seek_frame(frame).map_err(|e| e.to_string())?,
            Inner::Alac { reader } => reader.seek_frame(frame).map_err(|e| e.to_string())?,
            Inner::Seekable { reader } => reader.seek_to(frame).map_err(|e| e.to_string())?,
            Inner::Stream { reader } => {
                if frame < self.pos {
                    *reader = audio::open(&self.path).map_err(|e| e.to_string())?;
                    self.pos = 0;
                }
                let mut skip = (frame - self.pos) * align;
                let mut buf = vec![0u8; 1 << 16];
                while skip > 0 {
                    let want = (skip as usize).min(buf.len());
                    let n = reader.read(&mut buf[..want]).map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    skip -= n as u64;
                }
            }
        }
        self.pos = frame;
        Ok(())
    }

    /// Read up to `frames` frames as interleaved floats into `out`
    /// (replacing its contents). Empty at the end.
    fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
        out.clear();
        let align = self.format.block_align() as usize;
        let frames = frames.min((self.frames - self.pos.min(self.frames)) as usize);
        self.raw.resize(frames * align, 0);
        let mut got = 0;
        while got < self.raw.len() {
            let n = match &mut self.inner {
                Inner::Wav { file, .. } => file.read(&mut self.raw[got..]).map_err(|e| e.to_string())?,
                Inner::Flac { reader } => reader.read(&mut self.raw[got..]).map_err(|e| e.to_string())?,
                Inner::Alac { reader } => reader.read(&mut self.raw[got..]).map_err(|e| e.to_string())?,
                Inner::Seekable { reader } => reader.read(&mut self.raw[got..]).map_err(|e| e.to_string())?,
                Inner::Stream { reader } => reader.read(&mut self.raw[got..]).map_err(|e| e.to_string())?,
            };
            if n == 0 {
                break;
            }
            got += n;
        }
        let whole = got / align * align;
        pcm_to_f32(&self.format, &self.raw[..whole], out);
        self.pos += (whole / align) as u64;
        Ok(())
    }
}

/// A track of the layout: files end to end.
struct Lane {
    parts: Vec<FileSource>,
    /// Frame where each part starts.
    starts: Vec<u64>,
    frames: u64,
    channels: usize,
    /// The part being read.
    cur: usize,
}

impl Lane {
    fn open(paths: &[PathBuf]) -> Result<Lane, String> {
        let mut parts: Vec<FileSource> = Vec::new();
        let mut starts = Vec::new();
        let mut at = 0;
        for p in paths {
            let f = FileSource::open(p)?;
            if let Some(first) = parts.first() {
                if f.format != first.format {
                    return Err(format!(
                        "{} is {} but {} is {}: files joined on one track must have the same format",
                        p.display(),
                        f.format,
                        first.path.display(),
                        first.format
                    ));
                }
            }
            starts.push(at);
            at += f.frames;
            parts.push(f);
        }
        let channels = parts.first().ok_or("a track with no files")?.format.channels as usize;
        Ok(Lane { parts, starts, frames: at, channels, cur: 0 })
    }

    fn seek(&mut self, frame: u64) -> Result<(), String> {
        let frame = frame.min(self.frames);
        let i = self.starts.iter().rposition(|&s| s <= frame).unwrap_or(0);
        self.cur = i;
        self.parts[i].seek(frame - self.starts[i])?;
        // Later parts start from their beginning when reached.
        for p in &mut self.parts[i + 1..] {
            if p.pos != 0 {
                p.seek(0)?;
            }
        }
        Ok(())
    }

    /// Up to `frames` frames, crossing into the next part as needed.
    fn read(&mut self, frames: usize, out: &mut Vec<f32>, tmp: &mut Vec<f32>) -> Result<(), String> {
        out.clear();
        while out.len() < frames * self.channels && self.cur < self.parts.len() {
            let want = frames - out.len() / self.channels;
            self.parts[self.cur].read(want, tmp)?;
            if tmp.is_empty() {
                self.cur += 1;
                if let Some(p) = self.parts.get_mut(self.cur) {
                    p.seek(0)?;
                }
                continue;
            }
            out.extend_from_slice(tmp);
        }
        Ok(())
    }
}

/// A whole recording: tracks side by side, each one or more files end to
/// end, with only the picked channels (numbered across all tracks).
pub struct SeekSource {
    lanes: Vec<Lane>,
    /// The channels kept, when not all.
    select: Option<Vec<usize>>,
    in_ch: usize,
    pub format: PcmFormat,
    pub frames: u64,
    pos: u64,
    bufs: Vec<Vec<f32>>,
    tmp: Vec<f32>,
    all: Vec<f32>,
}

impl SeekSource {
    /// One file.
    #[allow(dead_code)]
    pub fn open(path: &Path) -> Result<SeekSource, String> {
        SeekSource::open_layout(&[vec![path.to_path_buf()]], None)
    }

    pub fn open_layout(layout: &[Vec<PathBuf>], channels: Option<&[usize]>) -> Result<SeekSource, String> {
        let lanes = layout.iter().filter(|t| !t.is_empty()).map(|t| Lane::open(t)).collect::<Result<Vec<_>, _>>()?;
        let first = lanes.first().ok_or("no files in the recording")?.parts[0].format;
        for l in &lanes {
            let f = l.parts[0].format;
            if f.sample_rate != first.sample_rate {
                return Err(format!(
                    "{} is {} Hz but {} is {} Hz: tracks side by side must share a sample rate",
                    l.parts[0].path.display(),
                    f.sample_rate,
                    lanes[0].parts[0].path.display(),
                    first.sample_rate
                ));
            }
        }
        let in_ch: usize = lanes.iter().map(|l| l.channels).sum();
        if let Some(sel) = channels {
            if sel.is_empty() {
                return Err("no channels picked".into());
            }
            if let Some(&c) = sel.iter().find(|&&c| c >= in_ch) {
                return Err(format!("channel {} isn't in this recording (it has {in_ch})", c + 1));
            }
        }
        let format = PcmFormat {
            channels: channels.map_or(in_ch, |s| s.len()) as u16,
            bits_per_sample: lanes.iter().map(|l| l.parts[0].format.bits_per_sample).max().unwrap_or(16),
            float: lanes.iter().any(|l| l.parts[0].format.float),
            ..first
        };
        let frames = lanes.iter().map(|l| l.frames).max().unwrap_or(0);
        let n = lanes.len();
        Ok(SeekSource {
            lanes,
            select: channels.map(<[usize]>::to_vec),
            in_ch,
            format,
            frames,
            pos: 0,
            bufs: vec![Vec::new(); n],
            tmp: Vec::new(),
            all: Vec::new(),
        })
    }

    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        let frame = frame.min(self.frames);
        for l in &mut self.lanes {
            l.seek(frame)?;
        }
        self.pos = frame;
        Ok(())
    }

    /// Read up to `frames` frames as interleaved floats into `out`
    /// (replacing its contents). Empty at the end. Shorter tracks are
    /// silent once they run out.
    pub fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
        out.clear();
        let frames = frames.min((self.frames - self.pos.min(self.frames)) as usize);
        if frames == 0 {
            return Ok(());
        }
        if self.lanes.len() == 1 && self.select.is_none() {
            self.lanes[0].read(frames, out, &mut self.tmp)?;
            let got = out.len() / self.in_ch.max(1);
            self.pos += got as u64;
            return Ok(());
        }
        for (l, buf) in self.lanes.iter_mut().zip(&mut self.bufs) {
            l.read(frames, buf, &mut self.tmp)?;
        }
        self.all.clear();
        self.all.resize(frames * self.in_ch, 0.0);
        let mut base = 0;
        for (l, buf) in self.lanes.iter().zip(&self.bufs) {
            for (i, f) in buf.chunks_exact(l.channels).enumerate() {
                self.all[i * self.in_ch + base..i * self.in_ch + base + l.channels].copy_from_slice(f);
            }
            base += l.channels;
        }
        match &self.select {
            Some(sel) => {
                for f in self.all.chunks_exact(self.in_ch) {
                    out.extend(sel.iter().map(|&c| f[c]));
                }
            }
            None => out.extend_from_slice(&self.all),
        }
        self.pos += frames as u64;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taper_core::audio::PcmWrite;

    #[test]
    fn wav_reads_from_the_first_sample() {
        let dir = std::env::temp_dir().join(format!("tt-src-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.wav");
        let fmt = PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 24, float: false };
        let mut w: Box<dyn PcmWrite> = Box::new(wav::WavWriter::create(&path, fmt).unwrap());
        // A quiet ramp: 1000 frames, left and right equal.
        let mut data = Vec::new();
        for i in 0..1000i32 {
            let v = (i * 100).to_le_bytes();
            data.extend_from_slice(&v[..3]);
            data.extend_from_slice(&v[..3]);
        }
        w.write(&data).unwrap();
        w.finish().unwrap();
        let mut src = SeekSource::open(&path).unwrap();
        let mut out = Vec::new();
        src.read(1000, &mut out).unwrap();
        assert_eq!(out.len(), 2000);
        for (i, f) in out.chunks(2).enumerate() {
            let want = (i as f32 * 100.0) / 8_388_608.0;
            assert!((f[0] - want).abs() < 1e-7 && (f[1] - want).abs() < 1e-7, "frame {i}: {f:?}");
        }
        src.seek(500).unwrap();
        src.read(1, &mut out).unwrap();
        assert!((out[0] - 50_000.0 / 8_388_608.0).abs() < 1e-7);
        std::fs::remove_dir_all(&dir).ok();
    }
}
