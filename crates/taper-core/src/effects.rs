//! Simple mastering for a set of tracks: fade in on the first track and out
//! on the last, a few bands of EQ, loudness or peak normalization with a
//! true-peak ceiling, and dither on the way to the output bit depth.
//!
//! The chain runs per file in this order: channel selection (polywav ISO
//! tracks), sample-rate change, EQ, fades, gain, quantize (with dither).
//! Normalization measures the audio after EQ and fades, so the gain it picks
//! is what the output gets.

use std::path::{Path, PathBuf};

use crate::audio::{self, PcmRead};
use crate::dsp::{self, Biquad, Dither, Loudness, LoudnessMeter, Quantizer, TruePeakMeter};
use crate::error::{Error, Result};
use crate::format::PcmFormat;
use crate::ops::{self, OutputSpec, SampleFormat};
use crate::resample::Resampler;

// ---------------------------------------------------------------- fades

/// Fade shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FadeCurve {
    /// Straight line in amplitude.
    Linear,
    /// Quarter sine: quick at first, gentle at the end. The default.
    #[default]
    Sine,
    /// Straight line in decibels (from −60 dB): sounds even to the ear,
    /// stays quiet longer.
    Log,
}

impl FadeCurve {
    pub const ALL: [FadeCurve; 3] = [FadeCurve::Linear, FadeCurve::Sine, FadeCurve::Log];

    pub fn name(self) -> &'static str {
        match self {
            FadeCurve::Linear => "linear",
            FadeCurve::Sine => "sine",
            FadeCurve::Log => "log",
        }
    }

    /// Gain for position `t` in [0, 1] through a fade in.
    pub fn gain(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            FadeCurve::Linear => t,
            FadeCurve::Sine => (t * std::f64::consts::FRAC_PI_2).sin(),
            FadeCurve::Log => {
                if t <= 0.0 {
                    0.0
                } else {
                    10f64.powf(-3.0 * (1.0 - t))
                }
            }
        }
    }
}

impl std::fmt::Display for FadeCurve {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for FadeCurve {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "linear" | "lin" => Ok(FadeCurve::Linear),
            "sine" | "sin" | "qsin" => Ok(FadeCurve::Sine),
            "log" | "exp" | "db" => Ok(FadeCurve::Log),
            _ => Err(format!("bad fade curve {s:?} (use linear, sine or log)")),
        }
    }
}

// ---------------------------------------------------------------- EQ

/// What an EQ band does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqKind {
    LowShelf,
    HighShelf,
    Peak,
    HighPass,
    LowPass,
}

impl EqKind {
    pub const ALL: [EqKind; 5] = [EqKind::HighPass, EqKind::LowShelf, EqKind::Peak, EqKind::HighShelf, EqKind::LowPass];

    pub fn name(self) -> &'static str {
        match self {
            EqKind::LowShelf => "low-shelf",
            EqKind::HighShelf => "high-shelf",
            EqKind::Peak => "peak",
            EqKind::HighPass => "highpass",
            EqKind::LowPass => "lowpass",
        }
    }

    pub fn has_gain(self) -> bool {
        matches!(self, EqKind::LowShelf | EqKind::HighShelf | EqKind::Peak)
    }

    /// Default Q (shelves: slope 1; filters: Butterworth; peak: about 1.4 octaves).
    pub fn default_q(self) -> f64 {
        match self {
            EqKind::Peak => 1.0,
            _ => std::f64::consts::FRAC_1_SQRT_2,
        }
    }
}

/// One EQ band (RBJ "Audio EQ Cookbook" biquads).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqBand {
    pub kind: EqKind,
    pub freq: f64,
    /// Boost or cut in dB (shelves and peaks only).
    pub gain_db: f64,
    pub q: f64,
}

impl EqBand {
    pub fn new(kind: EqKind, freq: f64, gain_db: f64) -> EqBand {
        EqBand { kind, freq, gain_db, q: kind.default_q() }
    }

    fn check(&self, rate: u32) -> std::result::Result<(), String> {
        let nyq = rate as f64 / 2.0;
        if !(self.freq > 0.0 && self.freq < nyq * 0.98) {
            return Err(format!("EQ frequency {} Hz is out of range for {} Hz audio", self.freq, rate));
        }
        if !(self.q > 0.01 && self.q <= 40.0) {
            return Err(format!("EQ Q {} is out of range (0.01-40)", self.q));
        }
        if self.gain_db.abs() > 24.0 {
            return Err(format!("EQ gain {} dB is out of range (±24)", self.gain_db));
        }
        Ok(())
    }

    fn biquad(&self, rate: u32) -> Biquad {
        let w0 = 2.0 * std::f64::consts::PI * self.freq / rate as f64;
        let (sin, cos) = w0.sin_cos();
        let a = 10f64.powf(self.gain_db / 40.0);
        let alpha = sin / (2.0 * self.q);
        let (b, a_) = match self.kind {
            EqKind::Peak => {
                ([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a])
            }
            EqKind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    [
                        a * ((a + 1.0) - (a - 1.0) * cos + s),
                        2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                        a * ((a + 1.0) - (a - 1.0) * cos - s),
                    ],
                    [
                        (a + 1.0) + (a - 1.0) * cos + s,
                        -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                        (a + 1.0) + (a - 1.0) * cos - s,
                    ],
                )
            }
            EqKind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    [
                        a * ((a + 1.0) + (a - 1.0) * cos + s),
                        -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                        a * ((a + 1.0) + (a - 1.0) * cos - s),
                    ],
                    [
                        (a + 1.0) - (a - 1.0) * cos + s,
                        2.0 * ((a - 1.0) - (a + 1.0) * cos),
                        (a + 1.0) - (a - 1.0) * cos - s,
                    ],
                )
            }
            EqKind::HighPass => {
                ([(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
            }
            EqKind::LowPass => {
                ([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
            }
        };
        let a0 = a_[0];
        Biquad::new([b[0] / a0, b[1] / a0, b[2] / a0], [1.0, a_[1] / a0, a_[2] / a0])
    }

    /// Magnitude response in dB at `freq` (for drawing the curve).
    pub fn response_db(&self, rate: u32, freq: f64) -> f64 {
        let bq = self.biquad(rate);
        let w = 2.0 * std::f64::consts::PI * freq / rate as f64;
        let (c1, s1) = (w.cos(), -w.sin());
        let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let num = (bq.b[0] + bq.b[1] * c1 + bq.b[2] * c2, bq.b[1] * s1 + bq.b[2] * s2);
        let den = (1.0 + bq.a[1] * c1 + bq.a[2] * c2, bq.a[1] * s1 + bq.a[2] * s2);
        let mag = ((num.0 * num.0 + num.1 * num.1) / (den.0 * den.0 + den.1 * den.1)).sqrt();
        dsp::to_db(mag)
    }
}

impl std::fmt::Display for EqBand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.kind.has_gain() {
            write!(f, "{}:{}:{:+}:{}", self.kind.name(), self.freq, self.gain_db, self.q)
        } else {
            write!(f, "{}:{}:{}", self.kind.name(), self.freq, self.q)
        }
    }
}

impl std::str::FromStr for EqBand {
    type Err = String;
    /// `low-shelf:100:+3`, `peak:1000:-2:1.4`, `high-shelf:8000:+2`,
    /// `highpass:40`, `lowpass:18000[:q]`. Frequencies may end in `k`.
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        let parts: Vec<&str> = s.split(':').map(str::trim).collect();
        let kind = match parts[0].to_ascii_lowercase().replace(['_', ' '], "-").as_str() {
            "low-shelf" | "lowshelf" | "ls" | "bass" => EqKind::LowShelf,
            "high-shelf" | "highshelf" | "hs" | "treble" => EqKind::HighShelf,
            "peak" | "bell" | "pk" | "eq" => EqKind::Peak,
            "highpass" | "high-pass" | "hp" | "hpf" | "lowcut" | "low-cut" => EqKind::HighPass,
            "lowpass" | "low-pass" | "lp" | "lpf" | "highcut" | "high-cut" => EqKind::LowPass,
            other => {
                return Err(format!("bad EQ type {other:?} (use low-shelf, peak, high-shelf, highpass or lowpass)"))
            }
        };
        let num = |v: &str, what: &str| -> std::result::Result<f64, String> {
            let (v, mul) = match v.strip_suffix(['k', 'K']) {
                Some(v) => (v, 1000.0),
                None => (v.trim_end_matches("Hz").trim_end_matches("dB"), 1.0),
            };
            v.trim_start_matches('+')
                .parse::<f64>()
                .map(|x| x * mul)
                .map_err(|_| format!("bad EQ {what} {v:?} in {s:?}"))
        };
        let freq = num(parts.get(1).ok_or_else(|| format!("EQ band {s:?} needs a frequency"))?, "frequency")?;
        let mut band = EqBand::new(kind, freq, 0.0);
        let mut rest = parts[2..].iter();
        if kind.has_gain() {
            band.gain_db = num(rest.next().ok_or_else(|| format!("EQ band {s:?} needs a gain in dB"))?, "gain")?;
        }
        if let Some(q) = rest.next() {
            band.q = num(q, "Q")?;
        }
        if rest.next().is_some() {
            return Err(format!("too many fields in EQ band {s:?}"));
        }
        Ok(band)
    }
}

// ---------------------------------------------------------------- normalize

/// What to normalize to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Normalize {
    /// Integrated loudness (EBU R128 / BS.1770), in LUFS.
    Lufs(f64),
    /// Sample peak, in dBFS.
    Peak(f64),
    /// True (inter-sample) peak, in dBTP.
    TruePeak(f64),
}

impl std::fmt::Display for Normalize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Normalize::Lufs(v) => write!(f, "{v} LUFS"),
            Normalize::Peak(v) => write!(f, "{v} dBFS peak"),
            Normalize::TruePeak(v) => write!(f, "{v} dBTP"),
        }
    }
}

impl std::str::FromStr for Normalize {
    type Err = String;
    /// `lufs:-16`, `peak:-1`, `tp:-1` (or just `-16` for LUFS).
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        let (kind, v) = s.split_once(':').unwrap_or(("lufs", s));
        let v: f64 = v.trim().parse().map_err(|_| format!("bad normalize level {v:?}"))?;
        if v > 0.0 {
            return Err(format!("normalize level {v} must be 0 or below"));
        }
        match kind.trim().to_ascii_lowercase().as_str() {
            "lufs" | "lu" | "loudness" | "r128" => Ok(Normalize::Lufs(v)),
            "peak" | "dbfs" | "sample" => Ok(Normalize::Peak(v)),
            "tp" | "truepeak" | "true-peak" | "dbtp" => Ok(Normalize::TruePeak(v)),
            k => Err(format!("bad normalize type {k:?} (use lufs, peak or tp)")),
        }
    }
}

// ---------------------------------------------------------------- chain

/// Everything `process` can do. The default does nothing but copy.
#[derive(Clone, Debug, Default)]
pub struct ProcessOptions {
    /// Keep only these channels (0-based), in this order.
    pub channels: Option<Vec<usize>>,
    /// Output sample rate.
    pub rate: Option<u32>,
    /// Output sample format (bit depth / float).
    pub sample: Option<SampleFormat>,
    /// Fade in at the start of the first file, in seconds.
    pub fade_in: f64,
    /// Fade out at the end of the last file, in seconds.
    pub fade_out: f64,
    pub fade_curve: FadeCurve,
    pub eq: Vec<EqBand>,
    pub normalize: Option<Normalize>,
    /// Normalize each file on its own instead of the set as one (album).
    pub per_track: bool,
    /// Never let the true peak go above this (dBTP); lowers the gain if needed.
    pub true_peak_ceiling: Option<f64>,
    /// Extra gain in dB, after normalization.
    pub gain_db: f64,
    pub dither: Dither,
}

impl ProcessOptions {
    /// Whether this changes the audio (beyond copying).
    pub fn is_noop(&self) -> bool {
        self.channels.is_none()
            && self.rate.is_none()
            && self.sample.is_none()
            && self.fade_in <= 0.0
            && self.fade_out <= 0.0
            && self.eq.is_empty()
            && self.normalize.is_none()
            && self.true_peak_ceiling.is_none()
            && self.gain_db == 0.0
    }
}

/// What happened to one file.
#[derive(Clone, Debug)]
pub struct ProcessResult {
    pub input: PathBuf,
    pub output: PathBuf,
    /// Loudness after EQ and fades, before gain (when it was measured).
    pub lufs_before: Option<f64>,
    /// True peak after EQ and fades, before gain, in dBTP (when measured).
    pub true_peak_before: Option<f64>,
    /// Gain applied in dB.
    pub gain_db: f64,
    pub faded_in: bool,
    pub faded_out: bool,
}

impl ProcessResult {
    pub fn lufs_after(&self) -> Option<f64> {
        self.lufs_before.map(|l| l + self.gain_db)
    }
    pub fn true_peak_after(&self) -> Option<f64> {
        self.true_peak_before.map(|p| p + self.gain_db)
    }
}

/// One file's place in the set and the processing state for it.
struct Stage {
    rs: Option<Resampler>,
    eq: Vec<Vec<Biquad>>,
    channels: usize,
    rate: u32,
    /// Output frames in total, and how many have passed.
    total: u64,
    done: u64,
    fade_in: u64,
    fade_out: u64,
    curve: FadeCurve,
}

impl Stage {
    fn new(src: PcmFormat, frames: u64, opts: &ProcessOptions, first: bool, last: bool) -> Result<Stage> {
        let rate = opts.rate.unwrap_or(src.sample_rate);
        let channels = src.channels as usize;
        let rs = (rate != src.sample_rate).then(|| Resampler::new(src.sample_rate, rate, channels));
        let total = rs.as_ref().map_or(frames, |r| r.output_len(frames));
        for b in &opts.eq {
            b.check(rate).map_err(Error::msg)?;
        }
        let eq = opts.eq.iter().map(|b| vec![b.biquad(rate); channels]).collect();
        let secs = |s: f64| ((s.max(0.0) * rate as f64).round() as u64).min(total);
        Ok(Stage {
            rs,
            eq,
            channels,
            rate,
            total,
            done: 0,
            fade_in: if first { secs(opts.fade_in) } else { 0 },
            fade_out: if last { secs(opts.fade_out) } else { 0 },
            curve: opts.fade_curve,
        })
    }

    /// Run the chain (up to but not including gain) over a chunk of input.
    fn run(&mut self, input: &[f32], out: &mut Vec<f32>) {
        out.clear();
        match &mut self.rs {
            Some(rs) => rs.process(input, out),
            None => out.extend_from_slice(input),
        }
        self.effects(out);
    }

    fn finish(&mut self, out: &mut Vec<f32>) {
        out.clear();
        if let Some(rs) = &mut self.rs {
            rs.finish(out);
            // The resampler may give a frame more or less than promised.
            let keep = ((self.total - self.done.min(self.total)) as usize * self.channels).min(out.len());
            out.truncate(keep);
        }
        self.effects(out);
    }

    fn effects(&mut self, buf: &mut [f32]) {
        let ch = self.channels;
        if !self.eq.is_empty() {
            for frame in buf.chunks_exact_mut(ch) {
                for (c, s) in frame.iter_mut().enumerate() {
                    let mut v = *s as f64;
                    for band in &mut self.eq {
                        v = band[c].run(v);
                    }
                    *s = v as f32;
                }
            }
        }
        let start = self.done;
        let frames = (buf.len() / ch) as u64;
        self.done += frames;
        let fade_out_start = self.total - self.fade_out;
        if (self.fade_in > 0 && start < self.fade_in) || (self.fade_out > 0 && start + frames > fade_out_start) {
            for (i, frame) in buf.chunks_exact_mut(ch).enumerate() {
                let n = start + i as u64;
                let mut g = 1.0;
                if n < self.fade_in {
                    g *= self.curve.gain(n as f64 / self.fade_in as f64);
                }
                if self.fade_out > 0 && n >= fade_out_start {
                    // The last frame lands on zero.
                    let left = self.total - 1 - n.min(self.total - 1);
                    g *= self.curve.gain(left as f64 / self.fade_out.max(1) as f64);
                }
                if g != 1.0 {
                    frame.iter_mut().for_each(|s| *s = (*s as f64 * g) as f32);
                }
            }
        }
    }
}

fn open(path: &Path, opts: &ProcessOptions) -> Result<Box<dyn PcmRead>> {
    crate::polywav::open_channels(path, opts.channels.as_deref())
}

/// Read a whole source through `f` as interleaved float chunks.
fn for_each_chunk(r: &mut dyn PcmRead, mut f: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
    let fmt = r.format();
    let align = fmt.block_align() as usize;
    let mut buf = vec![0u8; align * 16384];
    let mut floats = Vec::new();
    loop {
        let n = audio::read_full(r, &mut buf)?;
        let whole = n / align * align;
        if whole > 0 {
            floats.clear();
            crate::resample::pcm_to_f32(&fmt, &buf[..whole], &mut floats);
            f(&floats)?;
        }
        if n < buf.len() {
            return Ok(());
        }
    }
}

/// Loudness and true peak of one file after EQ and fades.
pub struct Analysis {
    pub loudness: Loudness,
    pub true_peak: f64,
}

fn analyze(path: &Path, opts: &ProcessOptions, first: bool, last: bool) -> Result<Analysis> {
    let mut r = open(path, opts)?;
    let src = r.format();
    let frames = r.data_len() / src.block_align() as u64;
    let mut st = Stage::new(src, frames, opts, first, last)?;
    let mfmt = PcmFormat { sample_rate: st.rate, ..src };
    let mut lm = LoudnessMeter::new(mfmt);
    let mut tp = TruePeakMeter::new(mfmt);
    let mut work = Vec::new();
    for_each_chunk(r.as_mut(), |chunk| {
        st.run(chunk, &mut work);
        lm.process(&work);
        tp.process(&work);
        Ok(())
    })?;
    st.finish(&mut work);
    lm.process(&work);
    tp.process(&work);
    Ok(Analysis { loudness: lm.finish(), true_peak: tp.peak() })
}

/// Pick gain in dB for audio with this loudness and peaks.
fn pick_gain(opts: &ProcessOptions, lufs: Option<f64>, sample_peak: f64, true_peak: f64) -> f64 {
    let mut g = match opts.normalize {
        Some(Normalize::Lufs(t)) => lufs.map_or(0.0, |l| t - l),
        Some(Normalize::Peak(t)) if sample_peak > 0.0 => t - dsp::to_db(sample_peak),
        Some(Normalize::TruePeak(t)) if true_peak > 0.0 => t - dsp::to_db(true_peak),
        _ => 0.0,
    } + opts.gain_db;
    if let Some(ceiling) = opts.true_peak_ceiling {
        if true_peak > 0.0 {
            g = g.min(ceiling - dsp::to_db(true_peak));
        }
    }
    g
}

/// Process a set of files in order (the first gets the fade in, the last
/// the fade out). `dest` gives each output path. `progress` is called with
/// the file index after each file (twice as many calls when normalizing).
pub fn process(
    files: &[PathBuf],
    opts: &ProcessOptions,
    spec_for: impl Fn(&Path) -> Result<OutputSpec>,
    dest: impl Fn(&Path, &OutputSpec) -> PathBuf,
    mut progress: impl FnMut(&str) -> Result<()>,
) -> Result<Vec<ProcessResult>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let last = files.len() - 1;
    let measure = opts.normalize.is_some() || opts.true_peak_ceiling.is_some();
    // Pass 1: measure.
    let mut analyses = Vec::new();
    if measure {
        for (i, f) in files.iter().enumerate() {
            progress(&format!("measuring {}", f.display()))?;
            analyses.push(analyze(f, opts, i == 0, i == last)?);
        }
    }
    let gains: Vec<f64> = if !measure {
        vec![opts.gain_db; files.len()]
    } else if opts.per_track {
        analyses
            .iter()
            .map(|a| pick_gain(opts, dsp::integrated([&a.loudness]), a.loudness.peak as f64, a.true_peak))
            .collect()
    } else {
        let lufs = dsp::integrated(analyses.iter().map(|a| &a.loudness));
        let sp = analyses.iter().map(|a| a.loudness.peak as f64).fold(0.0, f64::max);
        let tp = analyses.iter().map(|a| a.true_peak).fold(0.0, f64::max);
        vec![pick_gain(opts, lufs, sp, tp); files.len()]
    };
    // Pass 2: write.
    let mut results = Vec::new();
    for (i, f) in files.iter().enumerate() {
        progress(&format!("processing {}", f.display()))?;
        let spec = spec_for(f)?;
        let out_path = dest(f, &spec);
        if out_path == *f {
            return Err(Error::msg(format!("{} would overwrite its input", f.display())));
        }
        let mut r = open(f, opts)?;
        let src = r.format();
        let frames = r.data_len() / src.block_align() as u64;
        let mut st = Stage::new(src, frames, opts, i == 0, i == last)?;
        let out = PcmFormat {
            sample_rate: st.rate,
            bits_per_sample: opts.sample.map_or(src.bits_per_sample, |s| s.bits),
            float: opts.sample.map_or(src.float, |s| s.float),
            ..src
        };
        out.validate().map_err(|m| Error::format(f, m))?;
        let gain = 10f64.powf(gains[i] / 20.0);
        let mut q = Quantizer::with_dither(out, opts.dither);
        let total = st.total;
        let (faded_in, faded_out) = (st.fade_in > 0, st.fade_out > 0);
        ops::write_audio(&out_path, &spec, out, Some(total * out.block_align() as u64), |w| {
            let mut work = Vec::new();
            let mut bytes = Vec::new();
            let mut emit = |work: &mut Vec<f32>, w: &mut dyn audio::PcmWrite| -> Result<()> {
                if gain != 1.0 {
                    work.iter_mut().for_each(|s| *s = (*s as f64 * gain) as f32);
                }
                bytes.clear();
                q.quantize(work, &mut bytes);
                w.write(&bytes)
            };
            for_each_chunk(r.as_mut(), |chunk| {
                st.run(chunk, &mut work);
                emit(&mut work, w)
            })?;
            st.finish(&mut work);
            emit(&mut work, w)
        })?;
        let a = analyses.get(i);
        let (lufs_before, true_peak_before) = match a {
            Some(a) => (dsp::integrated([&a.loudness]), Some(dsp::to_db(a.true_peak))),
            None => (None, None),
        };
        results.push(ProcessResult {
            input: f.clone(),
            output: out_path,
            lufs_before,
            true_peak_before,
            gain_db: gains[i],
            faded_in,
            faded_out,
        });
    }
    Ok(results)
}

/// Measure loudness, sample peak and true peak of each file and the set.
pub struct LevelReport {
    pub files: Vec<(PathBuf, Option<f64>, f64, f64)>,
    pub album_lufs: Option<f64>,
    pub album_peak: f64,
    pub album_true_peak: f64,
}

pub fn measure(files: &[PathBuf], channels: Option<&[usize]>) -> Result<LevelReport> {
    let opts = ProcessOptions { channels: channels.map(<[usize]>::to_vec), ..Default::default() };
    let mut out = Vec::new();
    let mut all = Vec::new();
    for f in files {
        let a = analyze(f, &opts, false, false)?;
        out.push((
            f.clone(),
            dsp::integrated([&a.loudness]),
            dsp::to_db(a.loudness.peak as f64),
            dsp::to_db(a.true_peak),
        ));
        all.push(a);
    }
    Ok(LevelReport {
        files: out,
        album_lufs: dsp::integrated(all.iter().map(|a| &a.loudness)),
        album_peak: dsp::to_db(all.iter().map(|a| a.loudness.peak as f64).fold(0.0, f64::max)),
        album_true_peak: dsp::to_db(all.iter().map(|a| a.true_peak).fold(0.0, f64::max)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bands() {
        let b: EqBand = "low-shelf:100:+3".parse().unwrap();
        assert_eq!((b.kind, b.freq, b.gain_db), (EqKind::LowShelf, 100.0, 3.0));
        let b: EqBand = "peak:1.5k:-2:2".parse().unwrap();
        assert_eq!((b.kind, b.freq, b.gain_db, b.q), (EqKind::Peak, 1500.0, -2.0, 2.0));
        let b: EqBand = "hp:40".parse().unwrap();
        assert_eq!(b.kind, EqKind::HighPass);
        assert!("peak:1000".parse::<EqBand>().is_err());
        assert!("wobble:10".parse::<EqBand>().is_err());
        let back: EqBand = b.to_string().parse().unwrap();
        assert_eq!(back, b);
    }

    #[test]
    fn eq_responses() {
        let r = 48_000;
        let peak = EqBand { q: 1.0, ..EqBand::new(EqKind::Peak, 1000.0, 6.0) };
        assert!((peak.response_db(r, 1000.0) - 6.0).abs() < 0.01);
        assert!(peak.response_db(r, 50.0).abs() < 0.2);
        let ls = EqBand::new(EqKind::LowShelf, 200.0, -4.0);
        assert!((ls.response_db(r, 20.0) + 4.0).abs() < 0.1);
        assert!(ls.response_db(r, 10_000.0).abs() < 0.05);
        let hp = EqBand::new(EqKind::HighPass, 100.0, 0.0);
        assert!((hp.response_db(r, 100.0) + 3.01).abs() < 0.05);
        assert!(hp.response_db(r, 25.0) < -23.0);
    }

    #[test]
    fn normalize_parse() {
        assert_eq!("lufs:-16".parse::<Normalize>().unwrap(), Normalize::Lufs(-16.0));
        assert_eq!("-23".parse::<Normalize>().unwrap(), Normalize::Lufs(-23.0));
        assert_eq!("tp:-1".parse::<Normalize>().unwrap(), Normalize::TruePeak(-1.0));
        assert!("lufs:3".parse::<Normalize>().is_err());
    }

    #[test]
    fn curves() {
        for c in FadeCurve::ALL {
            assert_eq!(c.gain(0.0), 0.0);
            assert!((c.gain(1.0) - 1.0).abs() < 1e-12);
            assert!(c.gain(0.5) > 0.0 && c.gain(0.5) < 1.0);
        }
    }
}
