//! Lossy-source detection from the average spectrum: lossy encoders (MP3,
//! AAC, Vorbis at modest bitrates) cut everything above a fixed frequency
//! with a brick-wall lowpass, well below where a lossless recording's
//! anti-alias filter sits. A transcode back to a lossless format keeps that
//! shelf. Analog lineages (cassette, reel) roll off gradually instead.

use std::path::Path;

use crate::audio;
use crate::error::Result;

const FFT_LEN: usize = 4096;
/// Spectrum resolution for the analysis, in Hz.
const BAND_HZ: f64 = 100.0;

/// In-place iterative radix-2 FFT on (re, im) pairs.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let a = start + k;
                let b = a + len / 2;
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// What the spectrum suggests about the recording's lineage.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Content reaches the anti-alias region: no sign of a lossy source.
    FullBandwidth,
    /// A steep shelf well below Nyquist: very likely decoded from lossy audio.
    BrickWall,
    /// Highs fade out gradually (analog lineage, mic or EQ): not a lossy shelf.
    GradualRolloff,
    /// Too short or too quiet to judge.
    Inconclusive,
}

/// The result of [`analyze`].
#[derive(Clone, Debug)]
pub struct SpectrumReport {
    /// The file's sample rate (Nyquist is half of it).
    pub sample_rate: u32,
    /// Highest frequency with content clearly above the noise floor, in Hz.
    pub cutoff_hz: f64,
    /// Level drop across the cutoff (1 kHz below vs. 0.3-1 kHz above), in dB.
    pub drop_db: f64,
    /// The conclusion drawn from the cutoff and drop.
    pub verdict: Verdict,
    /// Average level per `BAND_HZ` band, in dB, from 0 Hz to Nyquist.
    pub bands_db: Vec<f64>,
}

impl SpectrumReport {
    /// What lossy settings usually produce a shelf at this frequency.
    pub fn likely_source(&self) -> Option<&'static str> {
        if self.verdict != Verdict::BrickWall {
            return None;
        }
        let k = self.cutoff_hz / 1000.0;
        Some(match k {
            k if k < 11.5 => "low-bitrate lossy (64 kbps MP3 or less)",
            k if k < 15.0 => "lossy at 96-112 kbps",
            k if k < 17.2 => "lossy at ~128 kbps (MP3 or AAC 128k; older MP3 encoders cut at 16 kHz)",
            k if k < 18.3 => "lossy at ~160 kbps",
            k if k < 19.6 => "lossy at ~192 kbps or VBR V1-V2",
            _ => "high-bitrate lossy (MP3 V0/320k cut near 19.5-20.5 kHz)",
        })
    }
}

/// Analyse a file.
pub fn analyze(path: &Path) -> Result<SpectrumReport> {
    let mut r = audio::open(path)?;
    let fmt = r.format();
    let ch = fmt.channels as usize;
    let align = fmt.block_align() as usize;
    let window: Vec<f64> = (0..FFT_LEN)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (FFT_LEN - 1) as f64).cos())
        .collect();
    let bins = FFT_LEN / 2;
    let mut power = vec![0f64; bins];
    let mut frames_used = 0usize;

    let mut raw = vec![0u8; align * FFT_LEN];
    let mut floats = Vec::with_capacity(ch * FFT_LEN);
    let (mut re, mut im) = (vec![0f64; FFT_LEN], vec![0f64; FFT_LEN]);
    loop {
        let n = audio::read_full(r.as_mut(), &mut raw)?;
        if n < raw.len() {
            break;
        }
        floats.clear();
        crate::resample::pcm_to_f32(&fmt, &raw, &mut floats);
        let mut energy = 0.0;
        for (i, frame) in floats.chunks_exact(ch).enumerate() {
            let m = frame.iter().map(|&v| v as f64).sum::<f64>() / ch as f64;
            energy += m * m;
            re[i] = m * window[i];
            im[i] = 0.0;
        }
        // Skip near-silence, which only shows the noise floor.
        if energy / FFT_LEN as f64 <= 1e-6 {
            continue;
        }
        fft(&mut re, &mut im);
        for (k, p) in power.iter_mut().enumerate() {
            *p += re[k] * re[k] + im[k] * im[k];
        }
        frames_used += 1;
    }

    let nyquist = fmt.sample_rate as f64 / 2.0;
    let bin_hz = fmt.sample_rate as f64 / FFT_LEN as f64;
    let nbands = (nyquist / BAND_HZ).floor() as usize;
    let mut bands_db = vec![-200.0; nbands];
    if frames_used > 0 {
        for (b, slot) in bands_db.iter_mut().enumerate() {
            let lo = ((b as f64 * BAND_HZ) / bin_hz).floor() as usize;
            let hi = ((((b + 1) as f64 * BAND_HZ) / bin_hz).ceil() as usize).clamp(lo + 1, bins);
            let avg = power[lo..hi].iter().sum::<f64>() / (hi - lo) as f64 / frames_used as f64;
            *slot = 10.0 * (avg + 1e-30).log10();
        }
    }
    Ok(judge(fmt.sample_rate, bands_db, frames_used))
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        return -200.0;
    }
    v.iter().sum::<f64>() / v.len() as f64
}

fn judge(sample_rate: u32, bands_db: Vec<f64>, frames: usize) -> SpectrumReport {
    let nyquist = sample_rate as f64 / 2.0;
    let n = bands_db.len();
    let band = |hz: f64| ((hz / BAND_HZ) as usize).min(n.saturating_sub(1));
    let inconclusive = |cutoff| SpectrumReport {
        sample_rate,
        cutoff_hz: cutoff,
        drop_db: 0.0,
        verdict: Verdict::Inconclusive,
        bands_db: bands_db.clone(),
    };
    // Need ~3 s of audible material.
    if frames * FFT_LEN < sample_rate as usize * 3 || n < 40 {
        return inconclusive(0.0);
    }
    // Floor: the quietest stretch of 1 kHz anywhere above 4 kHz.
    let win = (1000.0 / BAND_HZ) as usize;
    let floor =
        (band(4000.0)..n.saturating_sub(win)).map(|i| mean(&bands_db[i..i + win])).fold(f64::INFINITY, f64::min);
    let reference = mean(&bands_db[band(1000.0)..band(4000.0)]);
    if !floor.is_finite() {
        return inconclusive(nyquist);
    }
    // The highs never fall far below the mids: full bandwidth.
    if reference - floor < 20.0 {
        return SpectrumReport {
            sample_rate,
            cutoff_hz: nyquist,
            drop_db: 0.0,
            verdict: Verdict::FullBandwidth,
            bands_db,
        };
    }
    // Cutoff: the highest band clearly above the floor.
    let threshold = floor + 12.0;
    let cut = (0..n).rev().find(|&i| bands_db[i] > threshold).unwrap_or(0);
    let cutoff_hz = (cut + 1) as f64 * BAND_HZ;
    let below = mean(&bands_db[cut.saturating_sub(win)..cut.saturating_sub(1).max(1)]);
    let above_lo = (cut + 3).min(n);
    let above = mean(&bands_db[above_lo..(cut + win).min(n).max(above_lo)]);
    let drop_db = if above_lo >= n { 0.0 } else { below - above };
    // Lossless sources reach the converter's anti-alias filter (about 91%
    // of Nyquist and up: 20 kHz at 44.1 kHz).
    let verdict = if cutoff_hz >= 0.9 * nyquist {
        Verdict::FullBandwidth
    } else if drop_db >= 25.0 {
        Verdict::BrickWall
    } else {
        Verdict::GradualRolloff
    };
    SpectrumReport { sample_rate, cutoff_hz, drop_db, verdict, bands_db }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_tone() {
        let n = 1024;
        let mut re: Vec<f64> =
            (0..n).map(|i| (2.0 * std::f64::consts::PI * 50.0 * i as f64 / n as f64).sin()).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mag: Vec<f64> = (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).collect();
        let peak = mag.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(peak, 50);
        assert!((mag[50] - n as f64 / 2.0).abs() < 1e-6);
    }
}
