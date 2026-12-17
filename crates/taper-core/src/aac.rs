//! AAC encoding (AAC-LC in an `.m4a` file) through the operating system's
//! own encoder: Core Audio's AudioToolbox on macOS (what Music and
//! `afconvert` use) and Media Foundation on Windows. Neither is shipped with
//! TaperBench, so nothing here carries a patent licence of its own; Linux
//! has no system AAC encoder, so AAC output is refused there with
//! [`unavailable`]'s reason.
//!
//! The encoders take 44.1 or 48 kHz (Media Foundation takes nothing else),
//! so other rates are resampled first: the 44.1 kHz family (88.2, 176.4)
//! to 44.1 kHz and everything else to 48 kHz. Mono and stereo only.

use std::path::{Path, PathBuf};

use crate::audio::PcmWrite;
use crate::error::{Error, Result};
use crate::format::PcmFormat;
use crate::lossy::{LossyOptions, SampleBuf};
use crate::resample::Resampler;

#[cfg(target_os = "macos")]
#[path = "aac/macos.rs"]
mod sys;
#[cfg(windows)]
#[path = "aac/windows.rs"]
mod sys;

/// The bit rates offered, in kbps. Media Foundation's AAC encoder takes
/// 96 to 192 kbps; Core Audio's goes higher, and 256 kbps is what Apple
/// sells music at.
pub const BIT_RATES: &[u32] = if cfg!(windows) { &[96, 128, 160, 192] } else { &[96, 128, 160, 192, 256] };

/// The default bit rate, in kbps.
pub const DEFAULT_KBPS: u32 = 192;

/// Why AAC can't be written on this system, or `None` where it can.
pub fn unavailable() -> Option<&'static str> {
    if cfg!(any(target_os = "macos", windows)) {
        None
    } else {
        Some("AAC is made by the system's own encoder, on Mac and Windows only; use MP3, Ogg Vorbis or Opus here")
    }
}

/// The rate a `rate` Hz recording is encoded at: 44.1 kHz for the 44.1 kHz
/// family, 48 kHz for everything else.
pub fn encode_rate(rate: u32) -> u32 {
    if rate.is_multiple_of(11_025) {
        44_100
    } else {
        48_000
    }
}

/// The offered bit rate nearest `kbps` without going over it (or the
/// lowest one).
pub fn bit_rate(kbps: u32) -> u32 {
    BIT_RATES.iter().copied().filter(|&r| r <= kbps).max().unwrap_or(BIT_RATES[0])
}

/// Writes AAC through the system encoder.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub struct AacWriter {
    samples: SampleBuf,
    resampler: Option<Resampler>,
    resampled: Vec<f32>,
    #[cfg(any(target_os = "macos", windows))]
    enc: sys::Encoder,
    #[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
    path: PathBuf,
}

impl AacWriter {
    /// Create `path` and set the system's AAC encoder up at
    /// `opts.aac_kbps` (see [`bit_rate`]).
    pub fn create(path: &Path, fmt: PcmFormat, opts: &LossyOptions) -> Result<AacWriter> {
        if let Some(why) = unavailable() {
            return Err(Error::format(path, why));
        }
        if !matches!(fmt.channels, 1 | 2) {
            return Err(Error::format(path, "AAC output supports 1 or 2 channels"));
        }
        let rate = encode_rate(fmt.sample_rate);
        if fmt.sample_rate != rate {
            Resampler::check(fmt.sample_rate, rate).map_err(|m| Error::format(path, m))?;
        }
        let resampler = (fmt.sample_rate != rate).then(|| Resampler::new(fmt.sample_rate, rate, fmt.channels as usize));
        #[cfg(any(target_os = "macos", windows))]
        let enc = sys::Encoder::create(path, rate, fmt.channels as u32, bit_rate(opts.aac_kbps))?;
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = opts;
        Ok(AacWriter {
            samples: SampleBuf::new(fmt),
            resampler,
            resampled: Vec::new(),
            #[cfg(any(target_os = "macos", windows))]
            enc,
            path: path.into(),
        })
    }

    #[cfg(any(target_os = "macos", windows))]
    fn encode(&mut self, floats: &[f32]) -> Result<()> {
        match &mut self.resampler {
            Some(r) => {
                self.resampled.clear();
                r.process(floats, &mut self.resampled);
                self.enc.push(&self.resampled)
            }
            None => self.enc.push(floats),
        }
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn encode(&mut self, _floats: &[f32]) -> Result<()> {
        Err(Error::format(&self.path, unavailable().unwrap_or_default()))
    }
}

impl PcmWrite for AacWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.samples.push(data);
        let floats = std::mem::take(&mut self.samples.floats);
        let r = self.encode(&floats);
        self.samples.floats = floats;
        r
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        if let Some(r) = &mut self.resampler {
            let mut tail = Vec::new();
            r.finish(&mut tail);
            self.resampler = None;
            self.encode(&tail)?;
        }
        (*self).close()
    }
}

impl AacWriter {
    #[cfg(any(target_os = "macos", windows))]
    fn close(self) -> Result<()> {
        self.enc.finish()
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn close(self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_and_bit_rates() {
        assert_eq!(encode_rate(44_100), 44_100);
        assert_eq!(encode_rate(88_200), 44_100);
        assert_eq!(encode_rate(176_400), 44_100);
        assert_eq!(encode_rate(48_000), 48_000);
        assert_eq!(encode_rate(96_000), 48_000);
        assert_eq!(encode_rate(32_000), 48_000);
        assert_eq!(bit_rate(192), 192);
        assert_eq!(bit_rate(200), 192);
        assert_eq!(bit_rate(10), 96);
        assert_eq!(unavailable().is_none(), cfg!(any(target_os = "macos", windows)));
    }
}
