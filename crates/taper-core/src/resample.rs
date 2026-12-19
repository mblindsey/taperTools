//! Sample-rate conversion: a streaming polyphase windowed-sinc resampler for
//! interleaved `f32` audio, for any rational ratio (44.1 kHz to 48 kHz,
//! 96 kHz to 44.1 kHz, ...). The output is time-aligned with the input (the
//! filter delay is compensated) and has exactly `ceil(frames * out / in)`
//! frames.

/// Taps per phase, counted at the lower of the two rates. With a Kaiser
/// window (beta 8.96, about 90 dB of stopband rejection) 256 taps give a
/// transition band about 2.2% of the lower rate wide (~1 kHz at 44.1 kHz).
const BASE_TAPS: usize = 256;
const KAISER_BETA: f64 = 8.96;
const STOPBAND_DB: f64 = 90.0;

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Modified Bessel function of the first kind, order 0.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..64 {
        term *= half / k as f64;
        let t2 = term * term;
        sum += t2;
        if t2 < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// A streaming sample-rate converter for interleaved `f32` audio.
///
/// The ratio out/in is reduced to `up/down`. Conceptually the input is
/// upsampled by `up` (zeros inserted), lowpass filtered below the lower
/// Nyquist frequency, and every `down`-th sample kept; the polyphase table
/// stores the filter split into `up` phases so only the products that are
/// needed are ever computed.
pub struct Resampler {
    channels: usize,
    /// Interpolation factor (output rate / gcd).
    up: u64,
    /// Decimation factor (input rate / gcd).
    down: u64,
    taps: usize,
    half: i64,
    /// `up` phases of `taps` coefficients each.
    table: Vec<f32>,
    /// Buffered input frames, interleaved; `buf[0]` is absolute frame `base`.
    buf: Vec<f32>,
    base: i64,
    frames_in: u64,
    /// Next output frame to produce.
    next_out: u64,
}

impl Resampler {
    /// Check that converting between these rates is sensible before calling
    /// [`Resampler::new`]. The filter table holds `up × taps` values, which
    /// for two unrelated rates (say 44101 to 1536000, from a damaged header)
    /// could need gigabytes: refuse rates outside 1 kHz to 1.536 MHz and
    /// tables over 32 million values (128 MB).
    pub fn check(from_rate: u32, to_rate: u32) -> std::result::Result<(), String> {
        for r in [from_rate, to_rate] {
            if !(1000..=1_536_000).contains(&r) {
                return Err(format!("can't resample {r} Hz audio (1000 to 1536000 Hz supported)"));
            }
        }
        let g = gcd(from_rate as u64, to_rate as u64).max(1);
        let (up, down) = (to_rate as u64 / g, from_rate as u64 / g);
        let taps = (BASE_TAPS as f64 * (down as f64 / up as f64).max(1.0)).ceil() as u64;
        if up.saturating_mul(taps) > 32_000_000 {
            return Err(format!(
                "converting {from_rate} Hz to {to_rate} Hz isn't supported (the rates share no common factor)"
            ));
        }
        Ok(())
    }

    /// Set up conversion from `from_rate` to `to_rate` for `channels`
    /// interleaved channels. Check unusual rates with [`Resampler::check`] first.
    pub fn new(from_rate: u32, to_rate: u32, channels: usize) -> Resampler {
        let g = gcd(from_rate as u64, to_rate as u64).max(1);
        let up = to_rate as u64 / g;
        let down = from_rate as u64 / g;
        let ratio = (down as f64 / up as f64).max(1.0);
        let taps = ((BASE_TAPS as f64 * ratio).ceil() as usize).next_multiple_of(2);
        let half = (taps / 2) as i64;
        // Transition width, as a fraction of the lower rate; the stopband
        // starts right at the lower Nyquist frequency so nothing aliases.
        let tw = (STOPBAND_DB - 7.95) / (14.36 * BASE_TAPS as f64);
        // Cutoff in cycles per input sample.
        let fc = (up as f64 / down as f64).min(1.0) * (0.5 - tw / 2.0);
        let i0b = bessel_i0(KAISER_BETA);
        let mut table = vec![0f32; up as usize * taps];
        for phase in 0..up as usize {
            let row = &mut table[phase * taps..(phase + 1) * taps];
            let mut sum = 0.0;
            let mut vals = vec![0f64; taps];
            for (j, v) in vals.iter_mut().enumerate() {
                // Distance (in input samples) from the output instant to tap j.
                let t = phase as f64 / up as f64 + j as f64 - half as f64 + 1.0;
                let x = 2.0 * fc * t;
                let sinc =
                    if x.abs() < 1e-12 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                let r = t / (half as f64 + 1.0);
                let w = if r.abs() >= 1.0 { 0.0 } else { bessel_i0(KAISER_BETA * (1.0 - r * r).sqrt()) / i0b };
                *v = 2.0 * fc * sinc * w;
                sum += *v;
            }
            // Normalise each phase to unity DC gain.
            for (o, v) in row.iter_mut().zip(&vals) {
                *o = (v / sum) as f32;
            }
        }
        Resampler { channels, up, down, taps, half, table, buf: Vec::new(), base: 0, frames_in: 0, next_out: 0 }
    }

    /// Frames of output for `frames` of input.
    pub fn output_len(&self, frames: u64) -> u64 {
        (frames * self.up).div_ceil(self.down)
    }

    fn frame(&self, abs: i64, ch: usize) -> f32 {
        if abs < self.base || abs >= self.frames_in as i64 {
            return 0.0;
        }
        self.buf[(abs - self.base) as usize * self.channels + ch]
    }

    /// Input frames `[first, last]` that output frame `k` reads.
    fn span(&self, k: u64) -> (i64, i64, usize) {
        let pos = k * self.down;
        let center = (pos / self.up) as i64;
        let phase = (pos % self.up) as usize;
        let last = center + self.half - 1;
        (last - self.taps as i64 + 1, last, phase)
    }

    fn produce(&mut self, out: &mut Vec<f32>, limit: u64, flushing: bool) {
        while self.next_out < limit {
            let (_, last, phase) = self.span(self.next_out);
            if !flushing && last >= self.frames_in as i64 {
                break;
            }
            let coeffs = &self.table[phase * self.taps..(phase + 1) * self.taps];
            for ch in 0..self.channels {
                let mut acc = 0f32;
                // coeffs[j] weights input frame (last - j).
                for (j, c) in coeffs.iter().enumerate() {
                    acc += c * self.frame(last - j as i64, ch);
                }
                out.push(acc);
            }
            self.next_out += 1;
        }
        // Drop input no future output needs.
        let (first, _, _) = self.span(self.next_out);
        let drop = (first - self.base).clamp(0, (self.buf.len() / self.channels) as i64);
        if drop > 0 {
            self.buf.drain(..drop as usize * self.channels);
            self.base += drop;
        }
    }

    /// Feed interleaved input; appends whatever output is ready to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.buf.extend_from_slice(input);
        self.frames_in += (input.len() / self.channels) as u64;
        self.produce(out, u64::MAX, false);
    }

    /// Emit the remaining output (the tail is filled with silence).
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let total = self.output_len(self.frames_in);
        self.produce(out, total, true);
    }
}

/// Convert PCM bytes in WAV layout to interleaved `f32` in [-1, 1)
/// (float input is passed through and may exceed that range, but a NaN or
/// infinite sample, or one too large for `f32`, becomes 0: one would
/// otherwise stay in every filter's state and silence the rest of the file).
/// `data.len()` must be a whole number of samples.
pub fn pcm_to_f32(fmt: &crate::format::PcmFormat, data: &[u8], out: &mut Vec<f32>) {
    if fmt.float {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        match fmt.bits_per_sample {
            32 => out.extend(data.chunks_exact(4).map(|c| finite(f32::from_le_bytes([c[0], c[1], c[2], c[3]])))),
            _ => out.extend(data.chunks_exact(8).map(|c| finite(f64::from_le_bytes(c.try_into().unwrap()) as f32))),
        }
        return;
    }
    match fmt.bits_per_sample {
        8 => out.extend(data.iter().map(|&b| (b as f32 - 128.0) / 128.0)),
        16 => out.extend(data.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)),
        24 => out.extend(
            data.chunks_exact(3).map(|c| ((i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32) / 8_388_608.0),
        ),
        32 => out.extend(
            data.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0),
        ),
        _ => unreachable!("validated bit depth"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f64, frames: usize) -> Vec<f32> {
        (0..frames).map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32 * 0.5).collect()
    }

    fn check(from: u32, to: u32, freq: f64) {
        let input = sine(from, freq, from as usize);
        let mut r = Resampler::new(from, to, 1);
        let mut out = Vec::new();
        for chunk in input.chunks(1000) {
            r.process(chunk, &mut out);
        }
        r.finish(&mut out);
        assert_eq!(out.len() as u64, (from as u64 * to as u64).div_ceil(from as u64));
        let want = sine(to, freq, out.len());
        // Ignore the edges, where the input starts and stops abruptly.
        let skip = to as usize / 20;
        let err =
            out[skip..out.len() - skip].iter().zip(&want[skip..]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(err < 2e-3, "{from}->{to} at {freq} Hz: max error {err}");
    }

    #[test]
    fn resampling_preserves_a_sine() {
        check(44100, 48000, 1000.0);
        check(48000, 44100, 1000.0);
        check(96000, 44100, 3000.0);
        check(44100, 88200, 5000.0);
        check(44100, 44100, 440.0);
    }

    #[test]
    fn downsampling_removes_content_above_nyquist() {
        let input = sine(96000, 30000.0, 96000);
        let mut r = Resampler::new(96000, 44100, 1);
        let mut out = Vec::new();
        r.process(&input, &mut out);
        r.finish(&mut out);
        let peak = out[2000..out.len() - 2000].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1e-3, "30 kHz leaked through at {peak}");
    }

    #[test]
    fn non_finite_float_samples_become_silence() {
        let fmt = crate::format::PcmFormat { sample_rate: 48000, channels: 1, bits_per_sample: 32, float: true };
        let data: Vec<u8> = [0.5f32, f32::NAN, f32::INFINITY, -2.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut out = Vec::new();
        pcm_to_f32(&fmt, &data, &mut out);
        assert_eq!(out, [0.5, 0.0, 0.0, -2.0]);
    }
}
