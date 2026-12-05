//! Reading audio from any position, for playback and close-up waveforms.
//!
//! WAV and FLAC files seek directly. The other compressed formats have no
//! seek in their decoders yet, so they are reopened and decoded up to the
//! position (quick near the start, slower an hour in).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use taper_core::audio::{self, AudioKind, PcmRead};
use taper_core::flac::FlacReader;
use taper_core::resample::pcm_to_f32;
use taper_core::{wav, PcmFormat};

enum Inner {
    Wav { file: BufReader<File>, data_offset: u64 },
    Flac { reader: FlacReader },
    Stream { reader: Box<dyn PcmRead> },
}

pub struct SeekSource {
    path: PathBuf,
    pub format: PcmFormat,
    pub frames: u64,
    inner: Inner,
    /// Next frame `read` returns.
    pos: u64,
    raw: Vec<u8>,
}

impl SeekSource {
    pub fn open(path: &Path) -> Result<SeekSource, String> {
        let s = |e: taper_core::Error| e.to_string();
        let kind = audio::detect(path).map_err(s)?;
        if kind == AudioKind::Flac {
            let reader = FlacReader::open(path).map_err(s)?;
            let format = reader.format();
            return Ok(SeekSource {
                path: path.into(),
                format,
                frames: reader.data_len() / format.block_align() as u64,
                inner: Inner::Flac { reader },
                pos: 0,
                raw: Vec::new(),
            });
        }
        if kind == AudioKind::Wav {
            let l = wav::parse_layout(path).map_err(s)?;
            let mut file = File::open(path).map_err(|e| e.to_string())?;
            // Start at the first sample, not the header.
            file.seek(SeekFrom::Start(l.data_offset)).map_err(|e| e.to_string())?;
            let align = l.format.block_align() as u64;
            return Ok(SeekSource {
                path: path.into(),
                format: l.format,
                frames: l.data_len / align,
                inner: Inner::Wav { file: BufReader::with_capacity(1 << 16, file), data_offset: l.data_offset },
                pos: 0,
                raw: Vec::new(),
            });
        }
        let reader = audio::open(path).map_err(s)?;
        let format = reader.format();
        Ok(SeekSource {
            path: path.into(),
            format,
            frames: reader.data_len() / format.block_align() as u64,
            inner: Inner::Stream { reader },
            pos: 0,
            raw: Vec::new(),
        })
    }

    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        let frame = frame.min(self.frames);
        let align = self.format.block_align() as u64;
        match &mut self.inner {
            Inner::Wav { file, data_offset } => {
                file.seek(SeekFrom::Start(*data_offset + frame * align)).map_err(|e| e.to_string())?;
            }
            Inner::Flac { reader } => reader.seek_frame(frame).map_err(|e| e.to_string())?,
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
    pub fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
        out.clear();
        let align = self.format.block_align() as usize;
        let frames = frames.min((self.frames - self.pos.min(self.frames)) as usize);
        self.raw.resize(frames * align, 0);
        let mut got = 0;
        while got < self.raw.len() {
            let n = match &mut self.inner {
                Inner::Wav { file, .. } => file.read(&mut self.raw[got..]).map_err(|e| e.to_string())?,
                Inner::Flac { reader } => reader.read(&mut self.raw[got..]).map_err(|e| e.to_string())?,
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
