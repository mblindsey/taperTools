//! Signal processing: loudness (ITU-R BS.1770 / EBU R128, for ReplayGain 2.0),
//! CD de-emphasis, and conversion back to integer PCM with TPDF dither.

use crate::format::PcmFormat;

// ---------------------------------------------------------------- biquad

#[derive(Clone, Copy, Debug, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 3],
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Biquad {
        Biquad { b, a, z1: 0.0, z2: 0.0 }
    }

    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        // Transposed direct form II.
        let y = self.b[0] * x + self.z1;
        self.z1 = self.b[1] * x - self.a[1] * y + self.z2;
        self.z2 = self.b[2] * x - self.a[2] * y;
        y
    }
}

// ---------------------------------------------------------------- loudness

/// The two K-weighting stages for a sample rate (the BS.1770 filters,
/// derived from their analog prototypes as libebur128 does, so any rate works).
fn k_weighting(rate: u32) -> [Biquad; 2] {
    let rate = rate as f64;
    let pi = std::f64::consts::PI;
    // Stage 1: high-shelf (head effects).
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (pi * f0 / rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad::new(
        [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        [1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    // Stage 2: RLB high-pass.
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (pi * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad::new([1.0, -2.0, 1.0], [1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0]);
    [shelf, hp]
}

/// BS.1770 channel weights: surrounds count 1.41, LFE not at all.
fn channel_weights(channels: usize) -> Vec<f64> {
    match channels {
        5 => vec![1.0, 1.0, 1.0, 1.41, 1.41],
        6 => vec![1.0, 1.0, 1.0, 0.0, 1.41, 1.41],
        n => vec![1.0; n],
    }
}

/// Streaming loudness meter. Feed interleaved samples in [-1, 1).
pub struct LoudnessMeter {
    channels: usize,
    filters: Vec<[Biquad; 2]>,
    weights: Vec<f64>,
    /// Samples per 100 ms segment.
    segment_len: usize,
    in_segment: usize,
    acc: f64,
    /// Weighted mean-square energy of each completed 100 ms segment.
    segments: Vec<f64>,
    peak: f32,
}

/// What a scan of one track found.
#[derive(Clone, Debug, Default)]
pub struct Loudness {
    /// Energy of each 400 ms gating block (75% overlap).
    pub blocks: Vec<f64>,
    /// Highest absolute sample value (1.0 = full scale).
    pub peak: f32,
}

impl LoudnessMeter {
    pub fn new(fmt: PcmFormat) -> LoudnessMeter {
        let channels = fmt.channels as usize;
        LoudnessMeter {
            channels,
            filters: vec![k_weighting(fmt.sample_rate); channels],
            weights: channel_weights(channels),
            segment_len: (fmt.sample_rate as usize / 10).max(1),
            in_segment: 0,
            acc: 0.0,
            segments: Vec::new(),
            peak: 0.0,
        }
    }

    pub fn process(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.channels) {
            let mut e = 0.0;
            for (c, &x) in frame.iter().enumerate() {
                self.peak = self.peak.max(x.abs());
                let [s, h] = &mut self.filters[c];
                let y = h.run(s.run(x as f64));
                e += self.weights[c] * y * y;
            }
            self.acc += e;
            self.in_segment += 1;
            if self.in_segment == self.segment_len {
                self.segments.push(self.acc / self.segment_len as f64);
                self.acc = 0.0;
                self.in_segment = 0;
            }
        }
    }

    pub fn finish(self) -> Loudness {
        let blocks = self.segments.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
        Loudness { blocks, peak: self.peak }
    }
}

fn lufs(energy: f64) -> f64 {
    -0.691 + 10.0 * energy.log10()
}

/// Gated integrated loudness (LUFS) over the blocks of one or more tracks;
/// `None` for silence or audio shorter than 400 ms.
pub fn integrated<'a>(tracks: impl IntoIterator<Item = &'a Loudness> + Clone) -> Option<f64> {
    let abs_gate = |e: &&f64| lufs(**e) > -70.0;
    let (sum, n) = tracks
        .clone()
        .into_iter()
        .flat_map(|t| t.blocks.iter())
        .filter(abs_gate)
        .fold((0.0, 0usize), |(s, n), e| (s + e, n + 1));
    if n == 0 {
        return None;
    }
    let rel_gate = lufs(sum / n as f64) - 10.0;
    let (sum, n) = tracks
        .into_iter()
        .flat_map(|t| t.blocks.iter())
        .filter(abs_gate)
        .filter(|e| lufs(**e) > rel_gate)
        .fold((0.0, 0usize), |(s, n), e| (s + e, n + 1));
    (n > 0).then(|| lufs(sum / n as f64))
}

/// ReplayGain 2.0 reference loudness.
pub const REPLAYGAIN_REFERENCE_LUFS: f64 = -18.0;

pub fn replaygain_db(lufs: f64) -> f64 {
    REPLAYGAIN_REFERENCE_LUFS - lufs
}

// ---------------------------------------------------------------- de-emphasis

/// The 50/15 µs de-emphasis curve some CDs (and DAT recordings) were
/// mastered with, as a first-order shelf, for any sample rate.
pub struct Deemphasis {
    channels: usize,
    b0: f64,
    b1: f64,
    a1: f64,
    x1: Vec<f64>,
    y1: Vec<f64>,
}

impl Deemphasis {
    pub fn new(fmt: PcmFormat) -> Deemphasis {
        let fs = fmt.sample_rate as f64;
        // H(s) = (1 + s*t2) / (1 + s*t1) mapped with the matched-z transform
        // (pole and zero at exp(-1/(fs*tau))), normalised to unity gain at DC.
        // Within 0.25 dB of the analog curve up to 16 kHz at 44.1 kHz, much
        // closer than the bilinear transform.
        let p = (-1.0 / (fs * 50e-6)).exp();
        let z = (-1.0 / (fs * 15e-6)).exp();
        let g = (1.0 - p) / (1.0 - z);
        Deemphasis {
            channels: fmt.channels as usize,
            b0: g,
            b1: -g * z,
            a1: -p,
            x1: vec![0.0; fmt.channels as usize],
            y1: vec![0.0; fmt.channels as usize],
        }
    }

    pub fn process(&mut self, interleaved: &mut [f32]) {
        for frame in interleaved.chunks_exact_mut(self.channels) {
            for (c, s) in frame.iter_mut().enumerate() {
                let x = *s as f64;
                let y = self.b0 * x + self.b1 * self.x1[c] - self.a1 * self.y1[c];
                self.x1[c] = x;
                self.y1[c] = y;
                *s = y as f32;
            }
        }
    }
}

// ---------------------------------------------------------------- quantizing

/// Converts float samples back to PCM in WAV layout: integers with TPDF
/// dither (±1 LSB) for 8- to 24-bit output, clipped at full scale; float
/// output is written as is.
pub struct Quantizer {
    bits: u16,
    float: bool,
    rng: u64,
}

impl Quantizer {
    pub fn new(fmt: PcmFormat) -> Quantizer {
        Quantizer { bits: fmt.bits_per_sample, float: fmt.float, rng: 0x9E37_79B9_7F4A_7C15 }
    }

    #[inline]
    fn uniform(&mut self) -> f64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn quantize(&mut self, samples: &[f32], out: &mut Vec<u8>) {
        if self.float {
            for &s in samples {
                match self.bits {
                    32 => out.extend_from_slice(&s.to_le_bytes()),
                    _ => out.extend_from_slice(&(s as f64).to_le_bytes()),
                }
            }
            return;
        }
        let scale = (1u64 << (self.bits - 1)) as f64;
        let (lo, hi) = (-scale, scale - 1.0);
        let dither = self.bits < 32;
        for &s in samples {
            let mut v = s as f64 * scale;
            if dither {
                v += self.uniform() - self.uniform();
            }
            let q = v.round().clamp(lo, hi) as i64;
            match self.bits {
                8 => out.push((q + 128) as u8),
                16 => out.extend_from_slice(&(q as i16).to_le_bytes()),
                24 => out.extend_from_slice(&(q as i32).to_le_bytes()[..3]),
                32 => out.extend_from_slice(&(q as i32).to_le_bytes()),
                _ => unreachable!("validated bit depth"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, ch: usize, freq: f64, secs: f64, amp: f64) -> Vec<f32> {
        let n = (rate as f64 * secs) as usize;
        (0..n * ch)
            .map(|i| (amp * (2.0 * std::f64::consts::PI * freq * (i / ch) as f64 / rate as f64).sin()) as f32)
            .collect()
    }

    fn measure(rate: u32, ch: usize, s: &[f32]) -> f64 {
        let mut m =
            LoudnessMeter::new(PcmFormat { sample_rate: rate, channels: ch as u16, bits_per_sample: 16, float: false });
        m.process(s);
        integrated([&m.finish()]).unwrap()
    }

    #[test]
    fn ebu_reference_tone_measures_minus_23_lufs() {
        // EBU Tech 3341: a 1 kHz sine at -23 dBFS in both channels of a stereo
        // signal reads -23.0 LUFS.
        let amp = 10f64.powf(-23.0 / 20.0);
        for rate in [44100, 48000, 96000] {
            let l = measure(rate, 2, &sine(rate, 2, 1000.0, 20.0, amp));
            assert!((l + 23.0).abs() < 0.1, "{rate}: {l}");
        }
    }

    #[test]
    fn gating_ignores_silence() {
        let amp = 10f64.powf(-23.0 / 20.0);
        let mut s = sine(48000, 2, 1000.0, 10.0, amp);
        s.extend(std::iter::repeat_n(0.0, 48000 * 2 * 10));
        assert!((measure(48000, 2, &s) + 23.0).abs() < 0.1);
    }

    #[test]
    fn deemphasis_matches_the_curve() {
        // The 50/15 µs curve is about -0.4 dB at 1 kHz, -4.5 dB at 5 kHz and
        // -9.0 dB at 16 kHz.
        let fmt = PcmFormat { sample_rate: 44100, channels: 1, bits_per_sample: 16, float: false };
        for (f, want) in [(1000.0, -0.37), (5000.0, -4.53), (16000.0, -9.04)] {
            let mut s = sine(44100, 1, f, 1.0, 0.5);
            Deemphasis::new(fmt).process(&mut s);
            let peak = s[22050..].iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
            let db = 20.0 * (peak / 0.5).log10();
            assert!((db - want).abs() < 0.3, "{f} Hz: {db:.2} dB, want {want}");
        }
    }

    #[test]
    fn quantizer_roundtrips_within_one_lsb() {
        let input: Vec<f32> = (-100..100).map(|i| i as f32 / 32768.0).collect();
        let mut out = Vec::new();
        Quantizer::new(PcmFormat::CD).quantize(&input, &mut out);
        for (i, c) in out.chunks_exact(2).enumerate() {
            let v = i16::from_le_bytes([c[0], c[1]]) as i32;
            assert!((v - (i as i32 - 100)).abs() <= 1);
        }
    }
}
