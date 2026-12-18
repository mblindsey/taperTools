//! Signal processing: loudness (ITU-R BS.1770 / EBU R128, for ReplayGain 2.0),
//! CD de-emphasis, true peak, and conversion back to integer PCM with dither.

use crate::format::PcmFormat;

// ---------------------------------------------------------------- biquad

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Biquad {
    pub(crate) b: [f64; 3],
    pub(crate) a: [f64; 3],
    z1: f64,
    z2: f64,
}

impl Biquad {
    pub(crate) fn new(b: [f64; 3], a: [f64; 3]) -> Biquad {
        Biquad { b, a, z1: 0.0, z2: 0.0 }
    }

    #[inline]
    pub(crate) fn run(&mut self, x: f64) -> f64 {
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
/// The analog prototypes' constants below are libebur128's (© 2011 Jan
/// Kokemüller, MIT; see THIRD_PARTY_NOTICES.md and licenses/libebur128.txt).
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
    /// A meter for audio in `fmt` (its rate sets the K-weighting filters).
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

    /// Feed interleaved samples (any chunk size).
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

    /// End the measurement (closing the last partial gating block).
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

/// ReplayGain 2.0 gain for audio at `lufs`: the change that brings it to −18 LUFS.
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
    /// A de-emphasis filter for audio in `fmt`.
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

    /// Filter interleaved samples in place.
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

/// How to dither when reducing to fewer integer bits.
///
/// Dither matters at 16 bits. At 24 bits the rounding error (about
/// -149 dBFS RMS undithered, -145 with TPDF) sits far below the analog noise
/// of any real recording (mics, preamps, converters and the room, -90 to
/// -125 dBFS), which already decorrelates it, so there dither is harmless
/// and optional; `Tpdf` stays the default because it is never wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Dither {
    /// Plain rounding (truncation distortion on quiet passages).
    None,
    /// Rectangular dither, 1 LSB peak to peak.
    Rpdf,
    /// Triangular dither, 2 LSB peak to peak: removes distortion and noise
    /// modulation. The default.
    #[default]
    Tpdf,
    /// TPDF with noise shaping (Lipshitz's 5-tap E-weighted filter at 44.1
    /// and 48 kHz) that moves the noise up where hearing is least sensitive.
    /// At other rates it is plain TPDF.
    Shaped,
}

impl Dither {
    /// Every choice, for menus.
    pub const ALL: [Dither; 4] = [Dither::None, Dither::Rpdf, Dither::Tpdf, Dither::Shaped];

    /// Name used on the command line and in settings.
    pub fn name(self) -> &'static str {
        match self {
            Dither::None => "none",
            Dither::Rpdf => "rpdf",
            Dither::Tpdf => "tpdf",
            Dither::Shaped => "shaped",
        }
    }
}

impl std::fmt::Display for Dither {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for Dither {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "none" | "off" | "round" => Ok(Dither::None),
            "rpdf" | "rect" => Ok(Dither::Rpdf),
            "tpdf" | "triangular" => Ok(Dither::Tpdf),
            "shaped" | "ns" | "noise-shaped" => Ok(Dither::Shaped),
            _ => Err(format!("bad dither {s:?} (use none, rpdf, tpdf or shaped)")),
        }
    }
}

/// Lipshitz et al., "Minimally audible noise shaping" (JAES 1991), E-weighted.
const SHAPE_44K: [f64; 5] = [2.033, -2.165, 1.959, -1.590, 0.6149];

/// Converts float samples to the output format, dithering when the output
/// has fewer integer bits.
pub struct Quantizer {
    bits: u16,
    float: bool,
    channels: usize,
    dither: Dither,
    shape: bool,
    /// Past quantization errors per channel, newest first.
    err: Vec<[f64; 5]>,
    pos: usize,
    rng: u64,
}

impl Quantizer {
    /// A quantizer to `fmt` with TPDF dither.
    pub fn new(fmt: PcmFormat) -> Quantizer {
        Quantizer::with_dither(fmt, Dither::Tpdf)
    }

    /// A quantizer to `fmt` with the given dither. Dither only applies when the
    /// output is integer PCM of fewer than 32 bits; samples already exactly on
    /// the output grid (audio that was never changed) pass through untouched,
    /// so a copy stays bit-identical.
    pub fn with_dither(fmt: PcmFormat, dither: Dither) -> Quantizer {
        let channels = fmt.channels.max(1) as usize;
        let shape = dither == Dither::Shaped
            && !fmt.float
            && fmt.bits_per_sample < 32
            && (44_000..=48_500).contains(&fmt.sample_rate);
        Quantizer {
            bits: fmt.bits_per_sample,
            float: fmt.float,
            channels,
            dither,
            shape,
            err: vec![[0.0; 5]; channels],
            pos: 0,
            rng: 0x9E37_79B9_7F4A_7C15,
        }
    }

    #[inline]
    fn uniform(&mut self) -> f64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Convert interleaved float samples (±1.0 full scale) to output bytes in
    /// WAV layout, appending to `out`. For integer output, values beyond full
    /// scale are clipped; float output keeps them (float files can go above 0 dBFS).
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
        // 32-bit integer output already has more resolution than float input.
        let dither = if self.bits < 32 { self.dither } else { Dither::None };
        for &s in samples {
            let c = self.pos;
            self.pos = if c + 1 == self.channels { 0 } else { c + 1 };
            // A NaN (never a real sample) is written as silence and kept out
            // of the noise shaper's history, where it would stay forever.
            let mut v = if s.is_nan() { 0.0 } else { s as f64 * scale };
            // Samples already on the output grid (untouched audio at the same
            // bit depth) pass through bit-exact instead of getting noise. With
            // noise shaping, an untouched sample adds no error to the history,
            // so after a processed stretch (a fade, say) the history clears
            // within five samples and nothing after it is re-dithered.
            if v.fract() == 0.0 {
                if self.shape {
                    let h = &mut self.err[c];
                    h.copy_within(0..4, 1);
                    h[0] = 0.0;
                }
                let q = v.clamp(lo, hi) as i64;
                match self.bits {
                    8 => out.push((q + 128) as u8),
                    16 => out.extend_from_slice(&(q as i16).to_le_bytes()),
                    24 => out.extend_from_slice(&(q as i32).to_le_bytes()[..3]),
                    32 => out.extend_from_slice(&(q as i32).to_le_bytes()),
                    _ => unreachable!("validated bit depth"),
                }
                continue;
            }
            if self.shape {
                let e = &self.err[c];
                v -= SHAPE_44K.iter().zip(e).map(|(k, e)| k * e).sum::<f64>();
            }
            let wanted = v;
            match dither {
                Dither::None => {}
                Dither::Rpdf => v += self.uniform() - 0.5,
                Dither::Tpdf | Dither::Shaped => v += self.uniform() - self.uniform(),
            }
            let q = v.round().clamp(lo, hi);
            if self.shape {
                // Clamp the fed-back error so clipping can't make the filter run away.
                let e = (q - wanted).clamp(-4.0, 4.0);
                let h = &mut self.err[c];
                h.copy_within(0..4, 1);
                h[0] = e;
            }
            let q = q as i64;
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

// ---------------------------------------------------------------- true peak

/// True-peak meter (ITU-R BS.1770-4 Annex 2): oversamples 4x below 96 kHz,
/// 2x below 192 kHz, and reports the highest absolute value between samples.
pub struct TruePeakMeter {
    channels: usize,
    factor: usize,
    taps: usize,
    /// `factor` phases of `taps` coefficients.
    phases: Vec<Vec<f64>>,
    /// Per channel history, newest last, `taps` long.
    hist: Vec<Vec<f64>>,
    pos: usize,
    peak: f64,
    /// Highest peak of each channel.
    chan_peak: Vec<f64>,
    /// Per channel, input samples where the signal (or the curve between
    /// it and its neighbours) goes over full scale.
    overs: Vec<u64>,
}

impl TruePeakMeter {
    pub fn new(fmt: PcmFormat) -> TruePeakMeter {
        let factor = match fmt.sample_rate {
            r if r < 96_000 => 4,
            r if r < 192_000 => 2,
            _ => 1,
        };
        let taps = 12;
        let n = factor * taps;
        let beta = 7.0;
        let bessel_i0 = |x: f64| {
            let (mut sum, mut term) = (1.0, 1.0);
            for k in 1..50 {
                term *= (x / 2.0) * (x / 2.0) / (k as f64 * k as f64);
                sum += term;
            }
            sum
        };
        let mid = (n - 1) as f64 / 2.0;
        let h: Vec<f64> = (0..n)
            .map(|i| {
                let t = (i as f64 - mid) / factor as f64;
                let sinc =
                    if t.abs() < 1e-12 { 1.0 } else { (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t) };
                let r = (i as f64 - mid) / (mid + 1.0);
                sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta)
            })
            .collect();
        let phases = (0..factor)
            .map(|p| {
                let mut v: Vec<f64> = (0..taps).map(|k| h[k * factor + p]).collect();
                let sum: f64 = v.iter().sum();
                if sum.abs() > 1e-9 {
                    v.iter_mut().for_each(|c| *c /= sum);
                }
                v
            })
            .collect();
        let channels = fmt.channels.max(1) as usize;
        TruePeakMeter {
            channels,
            factor,
            taps,
            phases,
            hist: vec![vec![0.0; taps]; channels],
            pos: 0,
            peak: 0.0,
            chan_peak: vec![0.0; channels],
            overs: vec![0; channels],
        }
    }

    pub fn process(&mut self, interleaved: &[f32]) {
        for &s in interleaved {
            let c = self.pos;
            self.pos = if c + 1 == self.channels { 0 } else { c + 1 };
            let x = s as f64;
            let mut m = x.abs();
            if self.factor > 1 {
                let h = &mut self.hist[c];
                h.copy_within(1.., 0);
                h[self.taps - 1] = x;
                for ph in &self.phases {
                    // Coefficients run oldest-to-newest reversed (convolution).
                    let y: f64 = ph.iter().rev().zip(h.iter()).map(|(k, v)| k * v).sum();
                    m = m.max(y.abs());
                }
            }
            self.peak = self.peak.max(m);
            self.chan_peak[c] = self.chan_peak[c].max(m);
            if m > 1.0 {
                self.overs[c] += 1;
            }
        }
    }

    /// Highest linear peak of each channel so far.
    pub fn channel_peaks(&self) -> &[f64] {
        &self.chan_peak
    }

    /// Per channel, how many samples so far reach over 0 dBTP.
    pub fn overs(&self) -> &[u64] {
        &self.overs
    }

    /// Highest linear peak so far.
    pub fn peak(&self) -> f64 {
        self.peak
    }
}

/// Linear amplitude to dB (−inf for silence).
pub fn to_db(v: f64) -> f64 {
    if v > 0.0 {
        20.0 * v.log10()
    } else {
        f64::NEG_INFINITY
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

    /// The K-weighting filters, made from libebur128's analog prototypes,
    /// give ITU-R BS.1770-4's published coefficients at 48 kHz (its tables
    /// 1 and 2). Keeps the libebur128 credit in THIRD_PARTY_NOTICES.md true
    /// if this math is ever changed.
    #[test]
    fn k_weighting_matches_bs1770_at_48k() {
        let [shelf, hp] = k_weighting(48_000);
        let close = |got: [f64; 3], want: [f64; 3]| {
            for (g, w) in got.iter().zip(want) {
                assert!((g - w).abs() < 1e-8, "{got:?} vs {want:?}");
            }
        };
        close(shelf.b, [1.53512485958697, -2.69169618940638, 1.19839281085285]);
        close(shelf.a, [1.0, -1.69065929318241, 0.73248077421585]);
        close(hp.b, [1.0, -2.0, 1.0]);
        close(hp.a, [1.0, -1.99004745483398, 0.99007225036621]);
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

    #[test]
    fn untouched_samples_after_shaped_dither_stay_bit_exact() {
        // A faded head (off the grid) then untouched 16-bit audio: once the
        // noise shaper's history has cleared, every sample comes out as it went in.
        let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
        let grid: Vec<i16> = (0..20_000).map(|i| ((i * 37) % 20_001 - 10_000) as i16).collect();
        let mut input: Vec<f32> = grid.iter().map(|&v| v as f32 / 32768.0).collect();
        for (i, s) in input[..200].iter_mut().enumerate() {
            *s *= i as f32 / 200.0;
        }
        input[300] = f32::NAN;
        let mut out = Vec::new();
        Quantizer::with_dither(fmt, Dither::Shaped).quantize(&input, &mut out);
        let got: Vec<i16> = out.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(got[300], 0);
        assert_eq!(got[200..300], grid[200..300]);
        assert_eq!(got[301..], grid[301..]);
    }
}
