//! Stereo recentering: pulls an off-center stereo image back to the middle.
//!
//! Audience and stage recordings often lean to one side: one mic was closer
//! to the PA, a channel's gain was set hotter, or the taper stood off to the
//! side. A balance knob fixes a lean that never changes, but a lean that
//! drifts (a soloist moving across the stage, a crowd shifting) needs a knob
//! that follows the music. This does that automatically.
//!
//! How it works: a detector follows the energy of the left and right
//! channels, averaged over a few seconds ([`Recenter::response`]). Their
//! ratio is how far the image leans. Each channel then gets a gain that
//! evens the two out, at a constant total power so the level doesn't
//! change. The gains glide to their new values, so nothing clicks.
//!
//! Only the gain of each channel changes: the channels are never mixed into
//! each other, so the image keeps its width and stays mono-compatible, and
//! nothing is delayed (no latency to make up for).
//!
//! With [`Recenter::multiband`] on, the audio is split into four frequency
//! bands (below 150 Hz, 150 Hz to 1.2 kHz, 1.2 to 5.5 kHz and above), each
//! recentered on its own. That helps when, say, the bass leans one way and
//! the vocals the other. The bands are split with Linkwitz-Riley crossovers
//! and phase-matched, so they add back up to a flat response.
//!
//! Quiet passages (below about -70 dBFS in a band) hold the last correction
//! rather than chase the noise floor between songs.
//!
//! Optionally, everything below [`Recenter::mono_bass`] is made mono: bass
//! carries little sense of direction, and a lopsided low end eats headroom
//! on one side.

use crate::dsp::Biquad;
use crate::error::{Error, Result};

/// Recentering settings.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Recenter {
    /// How much of the lean to correct: 0 none, 1 all of it (centered),
    /// up to 1.5 (over-corrects, for a lean the detector underestimates).
    pub amount: f64,
    /// Seconds the detector averages over: longer is steadier, shorter
    /// follows a moving image faster. 0.1 to 30.
    pub response: f64,
    /// Correct four frequency bands separately.
    pub multiband: bool,
    /// Make everything below this frequency (Hz) mono. 20 to 500.
    pub mono_bass: Option<f64>,
}

impl Default for Recenter {
    fn default() -> Self {
        Recenter { amount: 1.0, response: 2.0, multiband: false, mono_bass: None }
    }
}

/// The most correction applied, in dB of difference between the channels.
/// A larger lean usually means a dead or disconnected channel, which gain
/// can't fix; boosting it further would only raise its noise.
pub const MAX_CORRECTION_DB: f64 = 15.0;

/// Band energies (mean square) below this hold the last correction: about
/// -70 dBFS.
const GATE: f64 = 1e-7;

/// Correlation below this means one side is likely polarity-flipped: the
/// two channels mostly carry the same sound, one of them upside down.
pub const FLIPPED_BELOW: f64 = -0.3;

/// A snapshot of what the processor sees, for a display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// How far the incoming image leans, in dB (positive = louder left);
    /// `None` while it's too quiet to tell.
    pub lean_db: Option<f64>,
    /// The correction applied now, in dB of left-minus-right gain change.
    pub correction_db: f64,
    /// Correlation of the incoming channels, -1 to 1: 1 is the same sound on
    /// both, 0 unrelated, -1 the same sound with one side flipped. `None`
    /// while it's too quiet to tell.
    pub correlation: Option<f64>,
}

impl Status {
    /// The incoming audio looks polarity-flipped on one side, which
    /// recentering can't fix (the mixer's Invert can).
    pub fn looks_flipped(&self) -> bool {
        self.correlation.is_some_and(|c| c < FLIPPED_BELOW)
    }
}

/// Crossover frequencies of the four bands.
pub const BAND_EDGES: [f64; 3] = [150.0, 1200.0, 5500.0];

/// How long the channel gains take to glide to a new value (seconds).
const GLIDE: f64 = 0.05;

/// Targets are worked out every this many frames.
const BLOCK: u32 = 32;

impl Recenter {
    /// Check the settings are in range.
    pub fn check(&self) -> std::result::Result<(), String> {
        if !(0.0..=1.5).contains(&self.amount) {
            return Err(format!("recenter amount {}% is out of range (0 to 150%)", self.amount * 100.0));
        }
        if !(0.1..=30.0).contains(&self.response) {
            return Err(format!("recenter response {} s is out of range (0.1 to 30 s)", self.response));
        }
        if let Some(f) = self.mono_bass {
            if !(20.0..=500.0).contains(&f) {
                return Err(format!("mono bass frequency {f} Hz is out of range (20 to 500 Hz)"));
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- filters

/// A second-order section from the usual bilinear-transform recipes, at
/// Butterworth Q.
fn section(kind: u8, freq: f64, rate: u32) -> Biquad {
    let w0 = 2.0 * std::f64::consts::PI * freq / rate as f64;
    let (s, c) = w0.sin_cos();
    let alpha = s / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
    let a = [1.0 + alpha, -2.0 * c, 1.0 - alpha];
    let b = match kind {
        b'l' => [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
        b'h' => [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
        // All-pass: what a Linkwitz-Riley low and high pass add up to.
        _ => [1.0 - alpha, -2.0 * c, 1.0 + alpha],
    };
    Biquad::new([b[0] / a[0], b[1] / a[0], b[2] / a[0]], [1.0, a[1] / a[0], a[2] / a[0]])
}

/// Keep crossovers safely below Nyquist at low sample rates.
fn usable(freq: f64, rate: u32) -> f64 {
    freq.min(rate as f64 * 0.4)
}

/// A 4th-order Linkwitz-Riley crossover: low and high outputs that add up to
/// an all-pass (flat level, a gentle phase turn around the frequency).
#[derive(Clone)]
struct Crossover {
    lp: [Biquad; 2],
    hp: [Biquad; 2],
}

impl Crossover {
    fn new(freq: f64, rate: u32) -> Crossover {
        let f = usable(freq, rate);
        Crossover { lp: [section(b'l', f, rate); 2], hp: [section(b'h', f, rate); 2] }
    }

    #[inline]
    fn run(&mut self, x: f64) -> (f64, f64) {
        let lo = self.lp[0].run(x);
        let lo = self.lp[1].run(lo);
        let hi = self.hp[0].run(x);
        let hi = self.hp[1].run(hi);
        (lo, hi)
    }
}

/// Splits one channel into the four bands. The branches that skip a
/// crossover pass through its all-pass instead, so all four bands share the
/// same phase and add back up flat.
#[derive(Clone)]
struct FourBands {
    mid: Crossover,
    low: Crossover,
    high: Crossover,
    /// The low branch's stand-in for the high crossover, and vice versa.
    low_ap: Biquad,
    high_ap: Biquad,
}

impl FourBands {
    fn new(rate: u32) -> FourBands {
        let [a, b, c] = BAND_EDGES;
        FourBands {
            mid: Crossover::new(b, rate),
            low: Crossover::new(a, rate),
            high: Crossover::new(c, rate),
            low_ap: section(b'a', usable(c, rate), rate),
            high_ap: section(b'a', usable(a, rate), rate),
        }
    }

    #[inline]
    fn run(&mut self, x: f64) -> [f64; 4] {
        let (lo, hi) = self.mid.run(x);
        let (b0, b1) = self.low.run(self.low_ap.run(lo));
        let (b2, b3) = self.high.run(self.high_ap.run(hi));
        [b0, b1, b2, b3]
    }
}

// ---------------------------------------------------------------- processor

/// One band's detector and gains.
#[derive(Clone, Default)]
struct Band {
    /// Running mean square of each channel.
    energy: [f64; 2],
    /// Gain each channel is gliding toward, and its gain now.
    target: [f64; 2],
    gain: [f64; 2],
}

impl Band {
    fn new() -> Band {
        Band { energy: [0.0; 2], target: [1.0; 2], gain: [1.0; 2] }
    }

    /// Work out new target gains from the energies.
    fn retarget(&mut self, amount: f64) {
        let [el, er] = self.energy;
        if (el + er) * 0.5 < GATE {
            return;
        }
        let lean = lean_db(el, er);
        let corr = (lean * amount).clamp(-MAX_CORRECTION_DB, MAX_CORRECTION_DB);
        // Half the correction comes off the loud side, half goes on the
        // quiet side; then both are scaled to keep the total power.
        let gl = 10f64.powf(-corr / 40.0);
        let gr = 10f64.powf(corr / 40.0);
        let k = ((el + er) / (gl * gl * el + gr * gr * er)).sqrt();
        self.target = [gl * k, gr * k];
    }
}

/// How much louder the left channel is than the right, in dB.
fn lean_db(el: f64, er: f64) -> f64 {
    10.0 * (el.max(1e-30) / er.max(1e-30)).log10()
}

/// The recentering processor for interleaved stereo audio.
pub struct Processor {
    amount: f64,
    /// Detector and glide smoothing coefficients (per frame).
    follow: f64,
    glide: f64,
    bands: Vec<Band>,
    /// Band splitters for left and right (multiband only).
    split: Option<[FourBands; 2]>,
    /// Bass crossovers for left and right (mono bass only).
    bass: Option<[Crossover; 2]>,
    /// Running mean of left times right, for the correlation readout.
    cross: f64,
    count: u32,
}

impl Processor {
    /// A processor for audio at `rate` Hz.
    pub fn new(opts: &Recenter, rate: u32) -> Result<Processor> {
        opts.check().map_err(Error::msg)?;
        let coeff = |secs: f64| 1.0 - (-1.0 / (secs * rate as f64)).exp();
        let n = if opts.multiband { 4 } else { 1 };
        Ok(Processor {
            amount: opts.amount,
            follow: coeff(opts.response),
            glide: coeff(GLIDE),
            bands: vec![Band::new(); n],
            split: opts.multiband.then(|| [FourBands::new(rate), FourBands::new(rate)]),
            bass: opts.mono_bass.map(|f| [Crossover::new(f, rate), Crossover::new(f, rate)]),
            cross: 0.0,
            count: 0,
        })
    }

    /// Recenter a buffer of interleaved stereo samples in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        for f in buf.chunks_exact_mut(2) {
            let (l, r) = self.frame(f[0] as f64, f[1] as f64);
            f[0] = l as f32;
            f[1] = r as f32;
        }
    }

    #[inline]
    fn frame(&mut self, l: f64, r: f64) -> (f64, f64) {
        if self.count == 0 {
            for b in &mut self.bands {
                b.retarget(self.amount);
            }
        }
        self.count = (self.count + 1) % BLOCK;
        let (fa, ga) = (self.follow, self.glide);
        self.cross += fa * (l * r - self.cross);
        let step = |b: &mut Band, x: [f64; 2]| -> [f64; 2] {
            let mut y = [0.0; 2];
            for c in 0..2 {
                b.energy[c] += fa * (x[c] * x[c] - b.energy[c]);
                b.gain[c] += ga * (b.target[c] - b.gain[c]);
                y[c] = x[c] * b.gain[c];
            }
            y
        };
        let (mut ol, mut or) = match &mut self.split {
            None => {
                let [a, b] = step(&mut self.bands[0], [l, r]);
                (a, b)
            }
            Some([sl, sr]) => {
                let (bl, br) = (sl.run(l), sr.run(r));
                let (mut a, mut b) = (0.0, 0.0);
                for (i, band) in self.bands.iter_mut().enumerate() {
                    let [y0, y1] = step(band, [bl[i], br[i]]);
                    a += y0;
                    b += y1;
                }
                (a, b)
            }
        };
        if let Some([xl, xr]) = &mut self.bass {
            let (ll, hl) = xl.run(ol);
            let (lr, hr) = xr.run(or);
            let m = (ll + lr) * 0.5;
            ol = m + hl;
            or = m + hr;
        }
        (ol, or)
    }

    /// Pick up where `old` left off (its detector and gains), so rebuilding
    /// the chain mid-playback (after a seek or a settings change) doesn't
    /// restart the correction from nothing. Only when both have the same
    /// number of bands.
    pub fn continue_from(&mut self, old: &Processor) {
        if old.bands.len() == self.bands.len() {
            self.bands.clone_from(&old.bands);
        }
        self.cross = old.cross;
    }

    /// How far the incoming image leans right now, in dB: positive is
    /// louder on the left. `None` while it's too quiet to tell.
    pub fn lean_db(&self) -> Option<f64> {
        let el: f64 = self.bands.iter().map(|b| b.energy[0]).sum();
        let er: f64 = self.bands.iter().map(|b| b.energy[1]).sum();
        ((el + er) * 0.5 >= GATE).then(|| lean_db(el, er))
    }

    /// Everything a display needs, in one go.
    pub fn status(&self) -> Status {
        let lean_db = self.lean_db();
        let el: f64 = self.bands.iter().map(|b| b.energy[0]).sum();
        let er: f64 = self.bands.iter().map(|b| b.energy[1]).sum();
        let correlation = lean_db.map(|_| (self.cross / (el * er).sqrt().max(1e-30)).clamp(-1.0, 1.0));
        Status { lean_db, correction_db: self.correction_db(), correlation }
    }

    /// The correction being applied now, in dB of left-minus-right gain
    /// change (negative turns the left down). For multiband, the bands'
    /// average weighted by their energy.
    pub fn correction_db(&self) -> f64 {
        let (mut num, mut den) = (0.0, 0.0);
        for b in &self.bands {
            let w = b.energy[0] + b.energy[1];
            num += w * 20.0 * (b.gain[0].max(1e-9) / b.gain[1].max(1e-9)).log10();
            den += w;
        }
        if den > 0.0 {
            num / den
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;

    /// Noise-like test signal: a sum of a few unrelated sines.
    fn tone(i: usize) -> f64 {
        let t = i as f64 / RATE as f64;
        [(97.0, 0.3), (440.0, 0.3), (2300.0, 0.2), (9100.0, 0.1)]
            .iter()
            .map(|(f, a)| a * (2.0 * std::f64::consts::PI * f * t + f / 7.0).sin())
            .sum()
    }

    fn rms(buf: &[f32], c: usize) -> f64 {
        let n = buf.len() / 2;
        (buf.chunks_exact(2).map(|f| (f[c] as f64).powi(2)).sum::<f64>() / n as f64).sqrt()
    }

    /// `secs` of a source panned with left gain `gl` and right gain `gr`.
    fn panned(secs: f64, gl: f64, gr: f64) -> Vec<f32> {
        let n = (secs * RATE as f64) as usize;
        (0..n).flat_map(|i| [(tone(i) * gl) as f32, (tone(i) * gr) as f32]).collect()
    }

    fn tail(buf: &[f32], secs: f64) -> &[f32] {
        let n = (secs * RATE as f64) as usize * 2;
        &buf[buf.len() - n..]
    }

    #[test]
    fn centers_a_lean_and_keeps_power() {
        for multiband in [false, true] {
            let opts = Recenter { response: 0.5, multiband, ..Default::default() };
            let mut p = Processor::new(&opts, RATE).unwrap();
            // 6 dB louder on the left.
            let mut buf = panned(4.0, 1.0, 0.5);
            let before = (rms(tail(&buf, 1.0), 0).powi(2) + rms(tail(&buf, 1.0), 1).powi(2)).sqrt();
            p.process(&mut buf);
            let t = tail(&buf, 1.0);
            let (l, r) = (rms(t, 0), rms(t, 1));
            let diff = 20.0 * (l / r).log10();
            assert!(diff.abs() < 0.5, "multiband {multiband}: still leans {diff:.2} dB");
            let after = (l * l + r * r).sqrt();
            assert!((20.0 * (after / before).log10()).abs() < 0.5, "multiband {multiband}: level changed");
            let lean = p.lean_db().unwrap();
            assert!((lean - 6.02).abs() < 0.5, "multiband {multiband}: lean read as {lean}");
            assert!((p.correction_db() + 6.02).abs() < 0.6, "{}", p.correction_db());
        }
    }

    #[test]
    fn amount_scales_the_correction() {
        let opts = Recenter { amount: 0.5, response: 0.5, ..Default::default() };
        let mut p = Processor::new(&opts, RATE).unwrap();
        let mut buf = panned(4.0, 1.0, 0.5);
        p.process(&mut buf);
        let t = tail(&buf, 1.0);
        let diff = 20.0 * (rms(t, 0) / rms(t, 1)).log10();
        assert!((diff - 3.01).abs() < 0.5, "{diff}");
    }

    #[test]
    fn centered_audio_is_left_alone() {
        let mut p = Processor::new(&Recenter::default(), RATE).unwrap();
        let src = panned(2.0, 0.7, 0.7);
        let mut buf = src.clone();
        p.process(&mut buf);
        for (a, b) in src.iter().zip(&buf) {
            assert!((a - b).abs() < 1e-4);
        }
    }

    #[test]
    fn bands_add_up_flat() {
        // With nothing to correct, the four bands must sum back to the input
        // level at every frequency.
        let opts = Recenter { multiband: true, ..Default::default() };
        for f in [40.0, 150.0, 600.0, 1200.0, 3000.0, 5500.0, 12000.0] {
            let mut p = Processor::new(&opts, RATE).unwrap();
            let n = RATE as usize;
            let mut buf: Vec<f32> = (0..n)
                .flat_map(|i| {
                    let v = (0.5 * (2.0 * std::f64::consts::PI * f * i as f64 / RATE as f64).sin()) as f32;
                    [v, v]
                })
                .collect();
            p.process(&mut buf);
            let level = rms(tail(&buf, 0.5), 0) / (0.5 / 2f64.sqrt());
            assert!((20.0 * level.log10()).abs() < 0.1, "{f} Hz: {:.3} dB", 20.0 * level.log10());
        }
    }

    #[test]
    fn mono_bass() {
        let opts = Recenter { amount: 0.0, mono_bass: Some(120.0), ..Default::default() };
        let mut p = Processor::new(&opts, RATE).unwrap();
        // 40 Hz only on the left: comes out on both sides, half each.
        let n = RATE as usize;
        let mut buf: Vec<f32> = (0..n)
            .flat_map(|i| [(0.5 * (2.0 * std::f64::consts::PI * 40.0 * i as f64 / RATE as f64).sin()) as f32, 0.0])
            .collect();
        p.process(&mut buf);
        let t = tail(&buf, 0.5);
        let (l, r) = (rms(t, 0), rms(t, 1));
        assert!((l / r - 1.0).abs() < 0.1, "{l} {r}");
    }

    #[test]
    fn dead_channel_is_limited() {
        let mut p = Processor::new(&Recenter { response: 0.3, ..Default::default() }, RATE).unwrap();
        let mut buf = panned(3.0, 1.0, 0.0);
        p.process(&mut buf);
        assert!(p.correction_db() >= -MAX_CORRECTION_DB - 0.1, "{}", p.correction_db());
        assert!(buf.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn silence_holds_the_correction() {
        let mut p = Processor::new(&Recenter { response: 0.3, ..Default::default() }, RATE).unwrap();
        let mut buf = panned(3.0, 1.0, 0.5);
        p.process(&mut buf);
        let held = p.correction_db();
        let mut quiet = panned(5.0, 0.0, 0.0);
        p.process(&mut quiet);
        assert!(p.lean_db().is_none());
        assert!((p.correction_db() - held).abs() < 0.1, "{held} -> {}", p.correction_db());
    }

    #[test]
    fn spots_a_flipped_side() {
        let mut p = Processor::new(&Recenter { response: 0.3, ..Default::default() }, RATE).unwrap();
        let mut buf = panned(2.0, 0.6, 0.5);
        p.process(&mut buf);
        let st = p.status();
        assert!(st.correlation.unwrap() > 0.99 && !st.looks_flipped(), "{st:?}");
        let mut buf = panned(3.0, 0.6, -0.5);
        p.process(&mut buf);
        let st = p.status();
        assert!(st.correlation.unwrap() < -0.99 && st.looks_flipped(), "{st:?}");
        // Unrelated sounds on each side are not "flipped".
        let n = 2 * RATE as usize;
        let mut buf: Vec<f32> = (0..n).flat_map(|i| [tone(i) as f32, tone(i + 12345) as f32]).collect();
        p.process(&mut buf);
        assert!(!p.status().looks_flipped(), "{:?}", p.status());
    }

    #[test]
    fn low_rates_and_ranges() {
        let opts = Recenter { multiband: true, mono_bass: Some(200.0), ..Default::default() };
        let mut p = Processor::new(&opts, 8000).unwrap();
        let mut buf = vec![0.1f32; 16000];
        p.process(&mut buf);
        assert!(buf.iter().all(|s| s.is_finite()));
        assert!(Processor::new(&Recenter { amount: 2.0, ..Default::default() }, RATE).is_err());
        assert!(Processor::new(&Recenter { response: 0.0, ..Default::default() }, RATE).is_err());
        assert!(Processor::new(&Recenter { mono_bass: Some(5.0), ..Default::default() }, RATE).is_err());
    }
}
