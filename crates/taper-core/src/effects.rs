//! Simple mastering for a set of tracks: a track mixer (per-channel EQ,
//! gain, pan, polarity, mute and solo), stereo width, EQ, VST3/CLAP/AU plugins, fade
//! in on the first track and out on the last, loudness or peak normalization
//! with a true-peak ceiling, and dither on the way to the output bit depth.
//! This is what `taper process`, `taper render` and the Editor's processing run.
//!
//! The chain runs per output file in this order:
//!
//! 1. **Source**: the input file, or several files read side by side (a
//!    left and a right recorder file), with their channels numbered one
//!    after another. Channel selection (polywav ISO tracks) happens here.
//! 2. **Mixer**: each channel as a track, mixed to stereo or mono.
//! 3. **Resample** to the output rate.
//! 4. **Width** (mid/side) on stereo.
//! 5. **EQ** on every output channel.
//! 6. **Plugins**, latency-compensated so lengths don't change.
//! 7. **Fades** (first file in, last file out).
//! 8. **Gain** from normalization plus any extra gain.
//! 9. **Quantize** to the output sample format, with dither.
//!
//! Normalization needs to know the loudness before it can pick a gain, so
//! it runs the chain twice: once to measure (steps 1-7) and once to write.
//! Because it measures after EQ, plugins and fades, the gain it picks is
//! exactly what the output gets. In album mode (the default) one gain is
//! picked for the whole set, keeping the balance between songs as played.
//!
//! Nothing here ever changes the input files; outputs go to new files.

use std::path::{Path, PathBuf};

use crate::audio::{self, PcmRead};
use crate::dsp::{self, Biquad, Dither, Loudness, LoudnessMeter, Quantizer, TruePeakMeter};
use crate::error::{Error, Result};
use crate::format::PcmFormat;
use crate::ops::{self, OutputSpec, SampleFormat};
use crate::resample::Resampler;

// ---------------------------------------------------------------- fades

/// Fade shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    /// Every curve, for menus.
    pub const ALL: [FadeCurve; 3] = [FadeCurve::Linear, FadeCurve::Sine, FadeCurve::Log];

    /// Name used on the command line and in settings.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EqKind {
    /// Boost or cut everything below `freq`.
    LowShelf,
    /// Boost or cut everything above `freq`.
    HighShelf,
    /// Boost or cut a bell around `freq`; `q` sets how narrow.
    Peak,
    /// Remove everything below `freq` (rumble, wind, stage thumps), 12 dB/octave.
    HighPass,
    /// Remove everything above `freq` (hiss), 12 dB/octave.
    LowPass,
}

impl EqKind {
    /// Every kind, in the order a menu shows them (low to high frequency).
    pub const ALL: [EqKind; 5] = [EqKind::HighPass, EqKind::LowShelf, EqKind::Peak, EqKind::HighShelf, EqKind::LowPass];

    /// Name used on the command line (`low-shelf:100:+3`).
    pub fn name(self) -> &'static str {
        match self {
            EqKind::LowShelf => "low-shelf",
            EqKind::HighShelf => "high-shelf",
            EqKind::Peak => "peak",
            EqKind::HighPass => "highpass",
            EqKind::LowPass => "lowpass",
        }
    }

    /// Whether the kind takes a gain (filters only cut).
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
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EqBand {
    /// What the band does.
    pub kind: EqKind,
    /// Corner or centre frequency, Hz.
    pub freq: f64,
    /// Boost or cut in dB (shelves and peaks only).
    pub gain_db: f64,
    /// Width (peak) or slope/resonance (shelves and filters); see
    /// [`EqKind::default_q`].
    pub q: f64,
}

impl EqBand {
    /// A band with the kind's default Q.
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
        if !self.gain_db.is_finite() || self.gain_db.abs() > 24.0 {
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
        if !v.is_finite() || v > 0.0 {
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

// ---------------------------------------------------------------- mixer

/// One input channel (a mono track) or two (a stereo track) with its own
/// EQ, effect plugins, gain, polarity, pan, mute and solo. Nothing changes
/// in the source file: tracks are mixed into the output.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Track {
    /// Input channel, 0-based (the left one of a stereo track). When
    /// several files are combined, their channels are numbered one after
    /// another (file 1 L, file 1 R, file 2...).
    pub channel: usize,
    /// The right channel of a stereo track: its two channels go through the
    /// track's EQ and plugins as a real stereo pair, and the pan is a
    /// balance control. `None` for a mono track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<usize>,
    /// Hear the track as mono: a stereo track's two channels are averaged
    /// into one, and the track sits in the centre unless panned (a mono
    /// track already is one channel, so only its pan is affected).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mono: bool,
    /// The FX group the track is in (an index into the project's groups):
    /// its plugins are then the group's, shared with the group's other
    /// tracks. Resolved by [`with_groups`] before mixing; the mixer itself
    /// runs each track's own `plugins`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<usize>,
    /// Label for lists (optional).
    pub name: String,
    /// Level change in dB.
    pub gain_db: f64,
    /// −1 hard left to +1 hard right; `None` leaves the channel where it
    /// sits (left of a pair left, right right, mono centre).
    pub pan: Option<f64>,
    /// Leave the track out of the mix.
    pub mute: bool,
    /// When any track is soloed, only soloed tracks are heard.
    pub solo: bool,
    /// Flip polarity (for a mic wired backwards or a cancelling pair).
    pub invert: bool,
    /// EQ on this track only (before it is panned into the mix).
    pub eq: Vec<EqBand>,
    /// Effect plugins on this track only, in order, after its EQ. They get
    /// the track as a stereo pair (a mono track's channel on both sides, a
    /// stereo track's left and right), so stereo effects like reverb work;
    /// their output is then panned like a balance control. Latency is
    /// compensated across all tracks.
    pub plugins: Vec<crate::plugins::PluginSlot>,
    /// Turn the track's whole plugin chain off (each plugin keeps its own
    /// bypass switch too).
    pub fx_bypass: bool,
}

impl Track {
    /// A track for input `channel` at unity gain, panned where it sits.
    pub fn new(channel: usize) -> Track {
        Track {
            channel,
            right: None,
            mono: false,
            group: None,
            name: String::new(),
            gain_db: 0.0,
            pan: None,
            mute: false,
            solo: false,
            invert: false,
            eq: Vec::new(),
            plugins: Vec::new(),
            fx_bypass: false,
        }
    }

    /// A stereo track of input channels `left` and `right`, balanced in
    /// the centre: each side stays where it is.
    pub fn stereo(left: usize, right: usize) -> Track {
        Track { right: Some(right), pan: Some(0.0), ..Track::new(left) }
    }

    /// Whether any of the track's plugins will run.
    pub fn has_active_fx(&self) -> bool {
        !self.fx_bypass && self.plugins.iter().any(|p| !p.bypass)
    }

    /// Whether the track has two channels (it may still be heard as mono).
    pub fn is_stereo(&self) -> bool {
        self.right.is_some()
    }

    /// The input channels the track uses: one, or a stereo track's two.
    pub fn channels(&self) -> impl Iterator<Item = usize> {
        std::iter::once(self.channel).chain(self.right)
    }

    /// Where the track sits when not panned, among `total` input channels:
    /// a stereo track or a mono one made mono in the centre, otherwise as
    /// [`Mixer::default_pan`] has it.
    pub fn default_pan(&self, total: usize) -> f64 {
        if self.right.is_some() || self.mono {
            0.0
        } else {
            Mixer::default_pan(self.channel, total)
        }
    }

    /// `3` for a mono track, `3+4` for a stereo one (counted from 1).
    pub fn channel_text(&self) -> String {
        match self.right {
            Some(r) => format!("{}+{}", self.channel + 1, r + 1),
            None => format!("{}", self.channel + 1),
        }
    }
}

/// Tracks that share one plugin chain: one setting of each plugin for all
/// of them (each track still runs its own copy, on its own sound). For a
/// matrix recording, say, one EQ for both cardioids and one compressor for
/// both omnis.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FxGroup {
    /// Shown on the tracks' FX buttons and the chain's window.
    pub name: String,
    pub plugins: Vec<crate::plugins::PluginSlot>,
    /// The whole chain off.
    pub fx_bypass: bool,
}

/// The tracks as the mixer runs them: each track in a group gets the
/// group's plugins and chain switch in place of its own. A track whose
/// group doesn't exist keeps its own.
pub fn with_groups(tracks: &[Track], groups: &[FxGroup]) -> Vec<Track> {
    tracks
        .iter()
        .map(|t| match t.group.and_then(|g| groups.get(g)) {
            Some(g) => Track { plugins: g.plugins.clone(), fx_bypass: g.fx_bypass, ..t.clone() },
            None => t.clone(),
        })
        .collect()
}

impl std::str::FromStr for Track {
    type Err = String;
    /// `CH[+CH2][,pan=P][,gain=DB][,mute][,solo][,invert][,mono][,eq=BAND]...[,name=N]`
    /// with CH counted from 1 and P from −1 (left) to 1 (right), or L, C, R.
    /// `CH+CH2` is a stereo track (CH left, CH2 right), whose pan is a
    /// balance. Example: `2,pan=0.3,gain=-2,eq=low-shelf:200:+3,eq=hp:60`,
    /// or `3+4,mono`.
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        let mut parts = s.split(',').map(str::trim).filter(|p| !p.is_empty());
        let first = parts.next().ok_or("empty track")?;
        let ch = first.strip_prefix("ch=").unwrap_or(first);
        let number = |c: &str| -> std::result::Result<usize, String> {
            let c: usize = c.trim().parse().map_err(|_| format!("track {s:?} must start with a channel number"))?;
            if c == 0 {
                return Err("channels count from 1".into());
            }
            Ok(c - 1)
        };
        let mut t = match ch.split_once('+') {
            Some((l, r)) => {
                let (l, r) = (number(l)?, number(r)?);
                if l == r {
                    return Err(format!("a stereo track needs two different channels, not {}+{}", l + 1, r + 1));
                }
                Track { right: Some(r), ..Track::new(l) }
            }
            None => Track::new(number(ch)?),
        };
        for p in parts {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            match (k.to_ascii_lowercase().as_str(), v) {
                ("mute", "") => t.mute = true,
                ("solo", "") => t.solo = true,
                ("invert" | "phase" | "polarity", "") => t.invert = true,
                ("mono", "") => t.mono = true,
                ("pan", v) => t.pan = Some(parse_pan(v)?),
                ("gain", v) => {
                    t.gain_db = v
                        .trim_end_matches("dB")
                        .trim_start_matches('+')
                        .parse()
                        .ok()
                        .filter(|g: &f64| g.is_finite())
                        .ok_or_else(|| format!("bad gain {v:?}"))?
                }
                ("eq", v) => t.eq.push(v.parse()?),
                ("name", v) => t.name = v.to_string(),
                _ => {
                    return Err(format!(
                        "unknown track setting {p:?} (use pan=, gain=, eq=, name=, mute, solo, invert, mono)"
                    ))
                }
            }
        }
        Ok(t)
    }
}

/// `-1`..`1`, or `L`, `C`, `R`, or `L30` / `R75` (percent).
pub fn parse_pan(v: &str) -> std::result::Result<f64, String> {
    let u = v.trim().to_ascii_uppercase();
    let p = match u.as_str() {
        "L" | "LEFT" => -1.0,
        "R" | "RIGHT" => 1.0,
        "C" | "CENTER" | "CENTRE" | "0" => 0.0,
        _ if u.starts_with('L') => -u[1..].parse::<f64>().map_err(|_| format!("bad pan {v:?}"))? / 100.0,
        _ if u.starts_with('R') => u[1..].parse::<f64>().map_err(|_| format!("bad pan {v:?}"))? / 100.0,
        _ => u.parse::<f64>().map_err(|_| format!("bad pan {v:?} (use -1 to 1, or L, C, R)"))?,
    };
    if !(-1.0..=1.0).contains(&p) {
        return Err(format!("pan {v:?} is out of range"));
    }
    Ok(p)
}

/// Mixes input channels (as tracks) down to a stereo (or mono) output.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mixer {
    /// The tracks to mix; channels without a track are left out. Empty
    /// means every channel, each where it sits.
    pub tracks: Vec<Track>,
    /// Mono output (the average of left and right) instead of stereo.
    pub mono: bool,
}

impl Mixer {
    /// One track per input channel, each where it sits: the plain split of a
    /// stereo file into L and R tracks, which mixes back to the original.
    pub fn split(channels: usize) -> Mixer {
        Mixer { tracks: (0..channels).map(Track::new).collect(), mono: false }
    }

    /// Where a channel sits when not panned: centre for mono, left/right
    /// for a pair, spread evenly for more.
    pub fn default_pan(channel: usize, total: usize) -> f64 {
        match total {
            0 | 1 => 0.0,
            n => 2.0 * channel as f64 / (n - 1) as f64 - 1.0,
        }
    }
}

/// One track as the mixer runs it.
struct MixTrack {
    channel: usize,
    /// A stereo track's right channel.
    right: Option<usize>,
    /// A stereo track heard as mono: its two channels averaged.
    fold: bool,
    /// Gain to the left and right outputs (level, polarity and pan).
    gl: f64,
    gr: f64,
    eq: Vec<Biquad>,
    /// The same EQ for a stereo track's right channel.
    eq_r: Vec<Biquad>,
    /// The track's plugins (stereo), when it has any running.
    fx: Option<crate::plugins::Chain>,
    /// Delay that lines this track up with the slowest plugin chain, as
    /// left/right pairs (empty when nothing needs delaying).
    delay: std::collections::VecDeque<(f32, f32)>,
    /// Level and polarity (before pan), for the track's meter.
    level: f64,
    /// Highest level since the meters last looked (after EQ, plugins and
    /// level, before pan).
    peak: f32,
}

impl MixTrack {
    /// The track's left and right input for one frame, after its EQ: a mono
    /// track's channel on both sides, a stereo track's two channels, or
    /// their average on both sides when it's heard as mono.
    fn input(&mut self, frame: &[f32]) -> (f64, f64) {
        let mut x = frame[self.channel] as f64;
        for b in self.eq.iter_mut() {
            x = b.run(x);
        }
        let Some(r) = self.right else { return (x, x) };
        let mut y = frame[r] as f64;
        for b in self.eq_r.iter_mut() {
            y = b.run(y);
        }
        if self.fold {
            let m = (x + y) * 0.5;
            (m, m)
        } else {
            (x, y)
        }
    }
}

struct MixState {
    in_ch: usize,
    out_ch: usize,
    tracks: Vec<MixTrack>,
    /// The longest plugin latency among the tracks: every track is delayed
    /// to it, and this many frames are dropped from the start of the mix
    /// (and pushed out at the end), so the output lines up with the input.
    latency: u64,
    skip: u64,
    /// Scratch buffers.
    stereo: Vec<f32>,
    acc: Vec<(f64, f64)>,
}

impl MixState {
    /// With `live`, track plugins come from (and go back to) a pool for
    /// live playback, and the mix comes out late by the plugins' latency
    /// instead of being shifted back.
    fn new(m: &Mixer, in_ch: usize, rate: u32, mut live: Option<&mut crate::plugins::PluginPool>) -> Result<MixState> {
        // No tracks: every channel as a track, where it sits.
        let all;
        let list = if m.tracks.is_empty() {
            all = Mixer::split(in_ch).tracks;
            &all
        } else {
            &m.tracks
        };
        let any_solo = list.iter().any(|t| t.solo);
        let mut tracks = Vec::new();
        for t in list {
            if let Some(c) = t.channels().find(|&c| c >= in_ch) {
                return Err(Error::msg(format!("track channel {} doesn't exist (the input has {in_ch})", c + 1)));
            }
            for b in &t.eq {
                b.check(rate).map_err(Error::msg)?;
            }
            if !t.gain_db.is_finite() || t.pan.is_some_and(|p| !p.is_finite()) {
                return Err(Error::msg("a track's gain or pan isn't a number"));
            }
            if t.mute || (any_solo && !t.solo) {
                continue;
            }
            let pan = t.pan.unwrap_or_else(|| t.default_pan(in_ch)).clamp(-1.0, 1.0);
            let g = 10f64.powf(t.gain_db / 20.0) * if t.invert { -1.0 } else { 1.0 };
            let fold = t.mono && t.right.is_some();
            let (gl, gr) = if t.right.is_some() && !fold {
                // A stereo track's pan is a balance: the far side is turned
                // down, and in the centre each side stays as it is.
                (1.0 - pan.max(0.0), 1.0 + pan.min(0.0))
            } else {
                // Constant power: hard left is 1/0, centre −3 dB each side.
                let theta = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
                // Exact zeros at the extremes, so hard-panned pairs don't leak.
                match pan {
                    p if p <= -1.0 => (1.0, 0.0),
                    p if p >= 1.0 => (0.0, 1.0),
                    _ => (theta.cos(), theta.sin()),
                }
            };
            let fx = if let Some(pool) = live.as_deref_mut() {
                // Loaded even when switched off, so switching is instant.
                (!t.plugins.is_empty())
                    .then(|| {
                        let place = format!("track {}", t.channel);
                        crate::plugins::Chain::live(&t.plugins, !t.fx_bypass, rate as f64, 2, &place, pool)
                    })
                    .transpose()?
            } else if t.has_active_fx() {
                let mut chain = crate::plugins::Chain::new(&t.plugins, rate as f64, 2)?;
                // The mixer lines the tracks up itself.
                chain.set_compensate(false);
                Some(chain)
            } else {
                None
            };
            tracks.push(MixTrack {
                channel: t.channel,
                right: t.right,
                fold,
                gl: g * gl,
                gr: g * gr,
                eq: t.eq.iter().map(|b| b.biquad(rate)).collect(),
                eq_r: if t.right.is_some() { t.eq.iter().map(|b| b.biquad(rate)).collect() } else { Vec::new() },
                fx,
                delay: Default::default(),
                level: g.abs(),
                peak: 0.0,
            });
        }
        let latency = tracks.iter().filter_map(|t| t.fx.as_ref().map(|c| c.latency())).max().unwrap_or(0);
        for t in &mut tracks {
            let own = t.fx.as_ref().map_or(0, |c| c.latency());
            t.delay.extend(std::iter::repeat_n((0.0, 0.0), (latency - own) as usize));
        }
        Ok(MixState {
            in_ch,
            out_ch: if m.mono { 1 } else { 2 },
            tracks,
            latency,
            skip: if live.is_some() { 0 } else { latency },
            stereo: Vec::new(),
            acc: Vec::new(),
        })
    }

    fn mix(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<()> {
        out.clear();
        let frames = input.len() / self.in_ch;
        // The plain case: no plugins anywhere, one pass with no buffers.
        if self.latency == 0 && self.tracks.iter().all(|t| t.fx.is_none()) {
            for frame in input.chunks_exact(self.in_ch) {
                let (mut l, mut r) = (0.0, 0.0);
                for t in &mut self.tracks {
                    let (x, y) = t.input(frame);
                    t.peak = t.peak.max((x.abs().max(y.abs()) * t.level) as f32);
                    l += x * t.gl;
                    r += y * t.gr;
                }
                self.push(l, r, out);
            }
            return Ok(());
        }
        self.acc.clear();
        self.acc.resize(frames, (0.0, 0.0));
        for t in &mut self.tracks {
            // EQ, then the track as a stereo pair through its plugins.
            self.stereo.clear();
            for frame in input.chunks_exact(self.in_ch) {
                let (x, y) = t.input(frame);
                self.stereo.extend([x as f32, y as f32]);
            }
            if let Some(chain) = &mut t.fx {
                chain.process(&mut self.stereo)?;
            }
            let delayed = !t.delay.is_empty();
            for (i, p) in self.stereo.chunks_exact(2).enumerate().take(frames) {
                let (l, r) = if delayed {
                    t.delay.push_back((p[0], p[1]));
                    t.delay.pop_front().unwrap_or_default()
                } else {
                    (p[0], p[1])
                };
                t.peak = t.peak.max((l.abs().max(r.abs()) as f64 * t.level) as f32);
                self.acc[i].0 += l as f64 * t.gl;
                self.acc[i].1 += r as f64 * t.gr;
            }
        }
        let acc = std::mem::take(&mut self.acc);
        for &(l, r) in &acc {
            self.push(l, r, out);
        }
        self.acc = acc;
        Ok(())
    }

    /// Add one mixed frame to the output, unless it is still latency to drop.
    fn push(&mut self, l: f64, r: f64, out: &mut Vec<f32>) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if self.out_ch == 1 {
            out.push(((l + r) * 0.5) as f32);
        } else {
            out.push(l as f32);
            out.push(r as f32);
        }
    }

    /// The frames still held by plugin latency, at the end of the input.
    fn finish(&mut self, out: &mut Vec<f32>) -> Result<()> {
        out.clear();
        if self.latency == 0 {
            return Ok(());
        }
        let silence = vec![0f32; self.latency as usize * self.in_ch];
        self.mix(&silence, out)
    }
}

/// Labels for the channels of one or more inputs, numbered as tracks are:
/// iXML track names when there are any, otherwise L/R for a pair.
pub fn track_labels(paths: &[PathBuf]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for p in paths {
        let ch = audio::open(p)?.format().channels as usize;
        let names = crate::polywav::track_names(p).unwrap_or_default();
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        for c in 0..ch {
            let side = match (ch, c) {
                (1, _) => String::new(),
                (2, 0) => " L".into(),
                (2, _) => " R".into(),
                _ => format!(" ch {}", c + 1),
            };
            let named = names.iter().find(|(i, _)| *i == c).map(|(_, n)| format!(" ({n})")).unwrap_or_default();
            out.push(if paths.len() == 1 && ch > 1 {
                format!("{}{named}", side.trim())
            } else {
                format!("{stem}{side}{named}")
            });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- chain

/// Everything `process` can do. The default does nothing but copy.
#[derive(Clone, Debug, Default)]
pub struct ProcessOptions {
    /// Keep only these channels of each input (0-based), in this order.
    pub channels: Option<Vec<usize>>,
    /// Treat the channels as tracks and mix them (per-track EQ, gain, pan,
    /// mute, solo) to stereo or mono.
    pub mixer: Option<Mixer>,
    /// Automatic recentering of an off-center stereo image (after the
    /// mixer, before width).
    pub recenter: Option<crate::recenter::Recenter>,
    /// Stereo width: 0 mono, 1 unchanged, up to 3 wider (mid/side).
    pub width: Option<f64>,
    /// Output sample rate.
    pub rate: Option<u32>,
    /// Output sample format (bit depth / float).
    pub sample: Option<SampleFormat>,
    /// Fade in at the start of the first file, in seconds.
    pub fade_in: f64,
    /// Fade out at the end of the last file, in seconds.
    pub fade_out: f64,
    /// Shape of both fades.
    pub fade_curve: FadeCurve,
    /// EQ on every output channel (after the mixer).
    pub eq: Vec<EqBand>,
    /// VST3/CLAP/AU plugins, in order, after the EQ.
    pub plugins: Vec<crate::plugins::PluginSlot>,
    /// Loudness or peak target.
    pub normalize: Option<Normalize>,
    /// Normalize each file on its own instead of the set as one (album).
    pub per_track: bool,
    /// Never let the true peak go above this (dBTP); lowers the gain if needed.
    pub true_peak_ceiling: Option<f64>,
    /// Extra gain in dB, after normalization.
    pub gain_db: f64,
    /// Dither used when reducing to a smaller integer sample size.
    pub dither: Dither,
}

impl ProcessOptions {
    /// Whether this changes the audio (beyond copying).
    pub fn is_noop(&self) -> bool {
        self.channels.is_none()
            && self.mixer.is_none()
            && self.recenter.is_none()
            && self.width.is_none_or(|w| w == 1.0)
            && self.rate.is_none()
            && self.sample.is_none()
            && self.fade_in <= 0.0
            && self.fade_out <= 0.0
            && self.eq.is_empty()
            && self.plugins.iter().all(|p| p.bypass)
            && self.normalize.is_none()
            && self.true_peak_ceiling.is_none()
            && self.gain_db == 0.0
    }
}

/// What happened to one output file.
#[derive(Clone, Debug)]
pub struct ProcessResult {
    /// The (first) input.
    pub input: PathBuf,
    /// The file written.
    pub output: PathBuf,
    /// Loudness after EQ and fades, before gain (when it was measured).
    pub lufs_before: Option<f64>,
    /// True peak after EQ and fades, before gain, in dBTP (when measured).
    pub true_peak_before: Option<f64>,
    /// Gain applied in dB.
    pub gain_db: f64,
    /// A fade in was applied.
    pub faded_in: bool,
    /// A fade out was applied.
    pub faded_out: bool,
}

impl ProcessResult {
    /// Loudness of the output (measured loudness plus the gain applied).
    pub fn lufs_after(&self) -> Option<f64> {
        self.lufs_before.map(|l| l + self.gain_db)
    }
    /// True peak of the output, dBTP (before dither, which adds well under 0.01 dB).
    pub fn true_peak_after(&self) -> Option<f64> {
        self.true_peak_before.map(|p| p + self.gain_db)
    }
}

/// One or more files read side by side as one multichannel source (shorter
/// ones are padded with silence).
pub(crate) struct Source {
    readers: Vec<(Box<dyn PcmRead>, PcmFormat, bool)>,
    pub(crate) fmt: PcmFormat,
    pub(crate) frames: u64,
    raw: Vec<u8>,
    floats: Vec<f32>,
}

const CHUNK_FRAMES: usize = 16384;

impl Source {
    fn open(paths: &[PathBuf], opts: &ProcessOptions) -> Result<Source> {
        let mut readers = Vec::new();
        for p in paths {
            readers.push(crate::polywav::open_channels(p, opts.channels.as_deref())?);
        }
        let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        Source::from_readers(readers, &names)
    }

    /// Tracks side by side, each track's files end to end (see [`crate::layout`]).
    pub(crate) fn open_layout(layout: &[Vec<PathBuf>]) -> Result<Source> {
        let mut readers = Vec::new();
        for track in layout {
            readers.push(crate::layout::open_parts(track, None)?);
        }
        let names: Vec<String> = layout.iter().map(|t| crate::layout::describe_track(t)).collect();
        Source::from_readers(readers, &names)
    }

    fn from_readers(readers: Vec<Box<dyn PcmRead>>, names: &[String]) -> Result<Source> {
        let readers: Vec<(Box<dyn PcmRead>, PcmFormat, bool)> = readers
            .into_iter()
            .map(|r| {
                let f = r.format();
                (r, f, false)
            })
            .collect();
        let first = readers.first().map(|r| r.1).ok_or_else(|| Error::msg("no input"))?;
        if let Some((i, _)) = readers.iter().enumerate().find(|(_, r)| r.1.sample_rate != first.sample_rate) {
            return Err(Error::msg(format!(
                "{} is {} Hz but {} is {} Hz; resample one first",
                names[i], readers[i].1.sample_rate, names[0], first.sample_rate
            )));
        }
        let channels: u32 = readers.iter().map(|r| r.1.channels as u32).sum();
        if channels > u16::MAX as u32 {
            return Err(Error::msg("too many channels"));
        }
        let fmt = PcmFormat {
            channels: channels as u16,
            bits_per_sample: readers.iter().map(|r| r.1.bits_per_sample).max().unwrap_or(16),
            float: readers.iter().any(|r| r.1.float),
            ..first
        };
        let frames = readers.iter().map(|r| r.0.data_len() / r.1.block_align() as u64).max().unwrap_or(0);
        Ok(Source { readers, fmt, frames, raw: Vec::new(), floats: Vec::new() })
    }

    /// Next chunk of interleaved floats; empty at the end.
    pub(crate) fn next(&mut self, out: &mut Vec<f32>) -> Result<()> {
        out.clear();
        if self.readers.len() == 1 {
            let (r, f, done) = &mut self.readers[0];
            if *done {
                return Ok(());
            }
            let align = f.block_align() as usize;
            self.raw.resize(align * CHUNK_FRAMES, 0);
            let n = audio::read_full(r.as_mut(), &mut self.raw)?;
            if n < self.raw.len() {
                *done = true;
            }
            crate::resample::pcm_to_f32(f, &self.raw[..n / align * align], out);
            return Ok(());
        }
        let total_ch = self.fmt.channels as usize;
        let mut frames = 0;
        let mut per: Vec<Vec<f32>> = Vec::with_capacity(self.readers.len());
        for (r, f, done) in &mut self.readers {
            self.floats.clear();
            if !*done {
                let align = f.block_align() as usize;
                self.raw.resize(align * CHUNK_FRAMES, 0);
                let n = audio::read_full(r.as_mut(), &mut self.raw)?;
                if n < self.raw.len() {
                    *done = true;
                }
                crate::resample::pcm_to_f32(f, &self.raw[..n / align * align], &mut self.floats);
            }
            frames = frames.max(self.floats.len() / f.channels as usize);
            per.push(self.floats.clone());
        }
        out.resize(frames * total_ch, 0.0);
        let mut base = 0;
        for ((_, f, _), data) in self.readers.iter().zip(&per) {
            let ch = f.channels as usize;
            for (i, frame) in data.chunks_exact(ch).enumerate() {
                out[i * total_ch + base..i * total_ch + base + ch].copy_from_slice(frame);
            }
            base += ch;
        }
        Ok(())
    }
}

/// One output's place in the set and the processing state for it.
pub(crate) struct Stage {
    mixer: Option<MixState>,
    mixed: Vec<f32>,
    rs: Option<Resampler>,
    recenter: Option<crate::recenter::Processor>,
    width: Option<f64>,
    eq: Vec<Vec<Biquad>>,
    plugins: Option<crate::plugins::Chain>,
    channels: usize,
    rate: u32,
    /// Output frames in total, and how many have passed.
    pub(crate) total: u64,
    done: u64,
    fade_in: u64,
    fade_out: u64,
    curve: FadeCurve,
}

impl Stage {
    pub(crate) fn new(src: PcmFormat, frames: u64, opts: &ProcessOptions, first: bool, last: bool) -> Result<Stage> {
        Stage::build(src, frames, opts, first, last, None)
    }

    /// A stage for live playback: plugins come from `pool`, run in real-time
    /// mode and stay loaded when switched off, and the output comes out late
    /// by [`Stage::live_latency`] instead of being shifted back.
    pub(crate) fn new_live(
        src: PcmFormat,
        frames: u64,
        opts: &ProcessOptions,
        pool: &mut crate::plugins::PluginPool,
    ) -> Result<Stage> {
        Stage::build(src, frames, opts, false, false, Some(pool))
    }

    fn build(
        src: PcmFormat,
        frames: u64,
        opts: &ProcessOptions,
        first: bool,
        last: bool,
        mut live: Option<&mut crate::plugins::PluginPool>,
    ) -> Result<Stage> {
        let mixer = opts
            .mixer
            .as_ref()
            .map(|m| MixState::new(m, src.channels as usize, src.sample_rate, live.as_deref_mut()))
            .transpose()?;
        let channels = mixer.as_ref().map_or(src.channels as usize, |m| m.out_ch);
        let width = opts.width.filter(|&w| w != 1.0);
        if let Some(w) = width {
            if channels != 2 {
                return Err(Error::msg(format!("stereo width needs stereo audio (this has {channels} channels)")));
            }
            if !(0.0..=3.0).contains(&w) {
                return Err(Error::msg(format!("stereo width {w} is out of range (0 to 3)")));
            }
        }
        let rate = opts.rate.unwrap_or(src.sample_rate);
        if rate != src.sample_rate {
            if !(8000..=768_000).contains(&rate) {
                return Err(Error::msg(format!("sample rate {rate} Hz is out of range (8000 to 768000 Hz)")));
            }
            Resampler::check(src.sample_rate, rate).map_err(Error::msg)?;
        }
        let rs = (rate != src.sample_rate).then(|| Resampler::new(src.sample_rate, rate, channels));
        if opts.recenter.is_some() && channels != 2 {
            return Err(Error::msg(format!("recentering needs stereo audio (this has {channels} channels)")));
        }
        let recenter = opts.recenter.as_ref().map(|r| crate::recenter::Processor::new(r, rate)).transpose()?;
        let total = rs.as_ref().map_or(frames, |r| r.output_len(frames));
        for b in &opts.eq {
            b.check(rate).map_err(Error::msg)?;
        }
        // A NaN or infinite level would silently write silence or full scale.
        let levels = [Some(opts.gain_db), opts.true_peak_ceiling, opts.width, Some(opts.fade_in), Some(opts.fade_out)];
        let target = opts.normalize.map(|n| match n {
            Normalize::Lufs(v) | Normalize::Peak(v) | Normalize::TruePeak(v) => v,
        });
        if levels.into_iter().chain([target]).flatten().any(|v| !v.is_finite()) {
            return Err(Error::msg("a gain, level, width or fade isn't a number"));
        }
        let eq = opts.eq.iter().map(|b| vec![b.biquad(rate); channels]).collect();
        let secs = |s: f64| ((s.max(0.0) * rate as f64).round() as u64).min(total);
        let plugins = if let Some(pool) = live {
            (!opts.plugins.is_empty())
                .then(|| crate::plugins::Chain::live(&opts.plugins, true, rate as f64, channels, "master", pool))
                .transpose()?
        } else if opts.plugins.iter().any(|p| !p.bypass) {
            Some(crate::plugins::Chain::new(&opts.plugins, rate as f64, channels)?)
        } else {
            None
        };
        Ok(Stage {
            mixer,
            mixed: Vec::new(),
            rs,
            recenter,
            width,
            eq,
            plugins,
            channels,
            rate,
            total,
            done: 0,
            fade_in: if first { secs(opts.fade_in) } else { 0 },
            fade_out: if last { secs(opts.fade_out) } else { 0 },
            curve: opts.fade_curve,
        })
    }

    pub(crate) fn out_format(&self, src: PcmFormat, opts: &ProcessOptions) -> PcmFormat {
        PcmFormat {
            sample_rate: self.rate,
            channels: self.channels as u16,
            bits_per_sample: opts.sample.map_or(src.bits_per_sample, |s| s.bits),
            float: opts.sample.map_or(src.float, |s| s.float),
        }
    }

    /// Run the chain (up to but not including gain) over a chunk of input.
    pub(crate) fn run(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<()> {
        out.clear();
        let input = match &mut self.mixer {
            Some(m) => {
                m.mix(input, &mut self.mixed)?;
                &self.mixed[..]
            }
            None => input,
        };
        match &mut self.rs {
            Some(rs) => rs.process(input, out),
            None => out.extend_from_slice(input),
        }
        self.effects(out, false)
    }

    pub(crate) fn finish(&mut self, out: &mut Vec<f32>) -> Result<()> {
        out.clear();
        // What the track plugins' latency held back.
        let mut tail = Vec::new();
        if let Some(m) = &mut self.mixer {
            m.finish(&mut tail)?;
        }
        if let Some(rs) = &mut self.rs {
            rs.process(&tail, out);
            let mut rest = Vec::new();
            rs.finish(&mut rest);
            out.extend_from_slice(&rest);
            // The resampler may give a frame more or less than promised.
            let keep = ((self.total - self.done.min(self.total)) as usize * self.channels).min(out.len());
            out.truncate(keep);
        } else {
            out.extend_from_slice(&tail);
        }
        self.effects(out, true)
    }

    /// The recentering processor, when it's on (for its lean readout).
    /// Each mixed track's input channel (a stereo track's left one) and its highest level since the last
    /// call (after its EQ, plugins and level; before pan). Muted and
    /// soloed-out tracks aren't listed. `None` without the mixer.
    pub(crate) fn take_track_peaks(&mut self) -> Option<Vec<(usize, f32)>> {
        let m = self.mixer.as_mut()?;
        Some(m.tracks.iter_mut().map(|t| (t.channel, std::mem::take(&mut t.peak))).collect())
    }

    /// Give a live stage's plugins back to the pool, still running.
    pub(crate) fn release(&mut self, pool: &mut crate::plugins::PluginPool) {
        if let Some(m) = &mut self.mixer {
            for t in &mut m.tracks {
                if let Some(c) = &mut t.fx {
                    c.release(pool);
                }
            }
        }
        if let Some(c) = &mut self.plugins {
            c.release(pool);
        }
    }

    /// How late a live stage's output is, in input frames (at `src_rate`):
    /// the track plugins' latency plus the master plugins'.
    pub(crate) fn live_latency(&self, src_rate: u32) -> u64 {
        let mix = self.mixer.as_ref().map_or(0, |m| m.latency);
        let master = self.plugins.as_ref().map_or(0, |c| c.latency());
        mix + master * src_rate as u64 / self.rate.max(1) as u64
    }

    pub(crate) fn recenter(&self) -> Option<&crate::recenter::Processor> {
        self.recenter.as_ref()
    }

    pub(crate) fn recenter_mut(&mut self) -> Option<&mut crate::recenter::Processor> {
        self.recenter.as_mut()
    }

    fn effects(&mut self, buf: &mut Vec<f32>, last: bool) -> Result<()> {
        let ch = self.channels;
        if let Some(r) = &mut self.recenter {
            r.process(buf);
        }
        if let Some(w) = self.width {
            for f in buf.chunks_exact_mut(2) {
                let (l, r) = (f[0] as f64, f[1] as f64);
                let m = (l + r) * 0.5;
                let s = (l - r) * 0.5 * w;
                f[0] = (m + s) as f32;
                f[1] = (m - s) as f32;
            }
        }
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
        if let Some(chain) = &mut self.plugins {
            chain.process(buf)?;
            if last {
                chain.finish(buf)?;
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
        Ok(())
    }
}

/// Loudness and true peak of one output after EQ and fades.
pub struct Analysis {
    /// Loudness measurement (for integrated LUFS, alone or as part of an album).
    pub loudness: Loudness,
    /// Highest true peak, linear (1.0 = 0 dBTP).
    pub true_peak: f64,
}

fn analyze(item: &[PathBuf], opts: &ProcessOptions, first: bool, last: bool) -> Result<Analysis> {
    let mut src = Source::open(item, opts)?;
    let mut st = Stage::new(src.fmt, src.frames, opts, first, last)?;
    let mfmt = st.out_format(src.fmt, opts);
    let mut lm = LoudnessMeter::new(mfmt);
    let mut tp = TruePeakMeter::new(mfmt);
    let (mut chunk, mut work) = (Vec::new(), Vec::new());
    loop {
        src.next(&mut chunk)?;
        if chunk.is_empty() {
            break;
        }
        st.run(&chunk, &mut work)?;
        lm.process(&work);
        tp.process(&work);
    }
    st.finish(&mut work)?;
    lm.process(&work);
    tp.process(&work);
    Ok(Analysis { loudness: lm.finish(), true_peak: tp.peak() })
}

/// Pick gain in dB for audio with this loudness and peaks.
pub(crate) fn pick_gain(opts: &ProcessOptions, lufs: Option<f64>, sample_peak: f64, true_peak: f64) -> f64 {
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
/// the fade out), one output per file. `dest` gives each output path.
/// `progress` is called before each pass over a file.
pub fn process(
    files: &[PathBuf],
    opts: &ProcessOptions,
    spec_for: impl Fn(&Path) -> Result<OutputSpec>,
    dest: impl Fn(&Path, &OutputSpec) -> PathBuf,
    progress: impl FnMut(&str) -> Result<()>,
) -> Result<Vec<ProcessResult>> {
    let items: Vec<Vec<PathBuf>> = files.iter().map(|f| vec![f.clone()]).collect();
    process_items(&items, opts, spec_for, dest, progress)
}

/// Like [`process`], but each output comes from one or more inputs read
/// side by side (for example `L.wav` and `R.wav`), their channels numbered
/// one after another for the mixer. `spec_for` and `dest` get the first input.
pub fn process_items(
    items: &[Vec<PathBuf>],
    opts: &ProcessOptions,
    spec_for: impl Fn(&Path) -> Result<OutputSpec>,
    dest: impl Fn(&Path, &OutputSpec) -> PathBuf,
    mut progress: impl FnMut(&str) -> Result<()>,
) -> Result<Vec<ProcessResult>> {
    let items: Vec<&Vec<PathBuf>> = items.iter().filter(|i| !i.is_empty()).collect();
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let name = |item: &[PathBuf]| item.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" + ");
    let last = items.len() - 1;
    // Every output named before anything is read or written: no two may
    // collide, and none may land on another item's input.
    let mut pairs = Vec::new();
    for item in &items {
        pairs.push((&item[..], dest(&item[0], &spec_for(&item[0])?)));
    }
    crate::util::check_batch_outputs(&pairs)?;
    // Files of one format processed as a set are one continuous recording
    // cut into tracks: the chain (EQ, resampler, plugins...) runs across the
    // joins instead of starting afresh in each file, so music that runs on
    // over a track change comes out without a click. `--per-track` keeps
    // each file on its own.
    let joined = if items.len() > 1 && !opts.per_track && items.iter().all(|i| i.len() == 1) {
        let files: Vec<PathBuf> = items.iter().map(|i| i[0].clone()).collect();
        Joined::plan(&files, opts)?
    } else {
        None
    };
    let measure = opts.normalize.is_some() || opts.true_peak_ceiling.is_some();
    // Pass 1: measure.
    let mut analyses = Vec::new();
    if measure {
        if let Some(j) = &joined {
            progress(&format!(
                "measuring {}",
                j.files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
            ))?;
            analyses = j.analyze(opts)?;
        } else {
            for (i, item) in items.iter().enumerate() {
                progress(&format!("measuring {}", name(item)))?;
                analyses.push(analyze(item, opts, i == 0, i == last)?);
            }
        }
    }
    let gains: Vec<f64> = if !measure {
        vec![opts.gain_db; items.len()]
    } else if opts.per_track {
        analyses
            .iter()
            .map(|a| pick_gain(opts, dsp::integrated([&a.loudness]), a.loudness.peak as f64, a.true_peak))
            .collect()
    } else {
        let lufs = dsp::integrated(analyses.iter().map(|a| &a.loudness));
        let sp = analyses.iter().map(|a| a.loudness.peak as f64).fold(0.0, f64::max);
        let tp = analyses.iter().map(|a| a.true_peak).fold(0.0, f64::max);
        vec![pick_gain(opts, lufs, sp, tp); items.len()]
    };
    // Pass 2: write.
    let mut results = Vec::new();
    // The joined set's one chain and quantizer, shared by every output.
    let mut shared = match &joined {
        Some(j) => {
            let (feed, staged) = crate::render::Feed::open(std::slice::from_ref(&j.files), opts)?;
            let out = feed.stage.out_format(staged, opts);
            Some((feed, Quantizer::with_dither(out, opts.dither), out))
        }
        None => None,
    };
    for (i, item) in items.iter().enumerate() {
        progress(&format!("processing {}", name(item)))?;
        let f = &item[0];
        let spec = spec_for(f)?;
        let out_path = dest(f, &spec);
        // Compare real paths, so `./a.wav`, `A.WAV` on a case-insensitive
        // disk or a link to the input are caught too.
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let out_real = real(&out_path);
        if item.iter().any(|p| real(p) == out_real) {
            return Err(Error::msg(format!("{} would overwrite an input", out_path.display())));
        }
        let gain = 10f64.powf(gains[i] / 20.0);
        // This file's own chain, or its stretch of the joined set's.
        let mut own = None;
        let (out, total, faded_in, faded_out) = match (&joined, &shared) {
            (Some(j), Some((feed, _, out))) => {
                (*out, j.out_frames[i], i == 0 && feed.stage.fade_in > 0, i == last && feed.stage.fade_out > 0)
            }
            _ => {
                let src = Source::open(item, opts)?;
                let st = Stage::new(src.fmt, src.frames, opts, i == 0, i == last)?;
                let out = st.out_format(src.fmt, opts);
                let r = (out, st.total, st.fade_in > 0, st.fade_out > 0);
                own = Some((src, st, Quantizer::with_dither(out, opts.dither)));
                r
            }
        };
        out.validate().map_err(|m| Error::format(f, m))?;
        // The recorder's metadata (timecode, markers...) of the first input,
        // with a coding history line for the processing.
        let one = item.len() == 1 && opts.mixer.is_none();
        let meta = spec.source_meta(f).map(|m| {
            let seg =
                crate::bwf::Segment { same_audio: false, same_channels: one, ..crate::bwf::Segment::whole(out, total) };
            let mut m = m.for_output(&seg);
            if let (true, Some(c)) = (one, &opts.channels) {
                m.pick_channels(c);
            }
            m
        });
        ops::write_audio_meta(&out_path, &spec, out, Some(total * out.block_align() as u64), meta.as_ref(), |w| {
            let (mut chunk, mut work, mut bytes) = (Vec::new(), Vec::new(), Vec::new());
            let mut emit = |q: &mut Quantizer, work: &mut Vec<f32>, w: &mut dyn audio::PcmWrite| -> Result<()> {
                if gain != 1.0 {
                    work.iter_mut().for_each(|s| *s = (*s as f64 * gain) as f32);
                }
                bytes.clear();
                q.quantize(work, &mut bytes);
                w.write(&bytes)
            };
            if let Some((src, st, q)) = &mut own {
                loop {
                    src.next(&mut chunk)?;
                    if chunk.is_empty() {
                        break;
                    }
                    st.run(&chunk, &mut work)?;
                    emit(q, &mut work, w)?;
                }
                st.finish(&mut work)?;
                return emit(q, &mut work, w);
            }
            let (feed, q, _) = shared.as_mut().expect("a joined set has its chain");
            let mut left = total;
            while left > 0 {
                let got = feed.take((CHUNK_FRAMES as u64).min(left) as usize, &mut work)?;
                if got == 0 {
                    break;
                }
                left -= got as u64;
                emit(q, &mut work, w)?;
            }
            Ok(())
        })?;
        let (lufs_before, true_peak_before) = match analyses.get(i) {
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

/// Files of one format processed as one continuous recording (see
/// [`process_items`]).
struct Joined {
    files: Vec<PathBuf>,
    /// Output frames of each file's stretch.
    out_frames: Vec<u64>,
}

impl Joined {
    /// `None` when the files' formats differ: each is then processed alone.
    fn plan(files: &[PathBuf], opts: &ProcessOptions) -> Result<Option<Joined>> {
        let mut fmt = None;
        let mut ends = Vec::new();
        let mut at = 0u64;
        for f in files {
            let r = audio::open(f)?;
            if *fmt.get_or_insert(r.format()) != r.format() {
                return Ok(None);
            }
            // Counted in whole frames, as the joined reader reads them.
            at += r.data_len().div_ceil(r.format().block_align() as u64);
            ends.push(at);
        }
        let Some(fmt) = fmt else { return Ok(None) };
        // A file's stretch ends where its last input frame lands in the
        // output, so the stretches add up to the whole and none drifts.
        let (from, to) = (fmt.sample_rate as u128, opts.rate.unwrap_or(fmt.sample_rate) as u128);
        let mut prev = 0;
        let out_frames = ends
            .iter()
            .map(|&e| {
                let end = (e as u128 * to).div_ceil(from) as u64;
                let n = end - prev;
                prev = end;
                n
            })
            .collect();
        Ok(Some(Joined { files: files.to_vec(), out_frames }))
    }

    /// Loudness and true peak of each file's stretch of the joined chain.
    fn analyze(&self, opts: &ProcessOptions) -> Result<Vec<Analysis>> {
        let (mut feed, staged) = crate::render::Feed::open(std::slice::from_ref(&self.files), opts)?;
        let mfmt = feed.stage.out_format(staged, opts);
        let mut work = Vec::new();
        let mut out = Vec::new();
        for &n in &self.out_frames {
            let mut lm = LoudnessMeter::new(mfmt);
            let mut tp = TruePeakMeter::new(mfmt);
            let mut left = n;
            while left > 0 {
                let got = feed.take((CHUNK_FRAMES as u64).min(left) as usize, &mut work)?;
                if got == 0 {
                    break;
                }
                left -= got as u64;
                lm.process(&work);
                tp.process(&work);
            }
            out.push(Analysis { loudness: lm.finish(), true_peak: tp.peak() });
        }
        Ok(out)
    }
}

/// Measure loudness, sample peak and true peak of each file and the set.
pub struct LevelReport {
    /// Per file: path, integrated LUFS (`None` for near-silence), sample peak
    /// and true peak (both linear).
    pub files: Vec<(PathBuf, Option<f64>, f64, f64)>,
    /// Loudness of the whole set, as if it were one file.
    pub album_lufs: Option<f64>,
    /// Highest sample peak in the set, linear.
    pub album_peak: f64,
    /// Highest true peak in the set, linear.
    pub album_true_peak: f64,
}

/// Measure loudness (EBU R128 / ITU-R BS.1770), sample peak and true peak of
/// each file and of the set, optionally on some channels only. Decodes
/// every file once.
pub fn measure(files: &[PathBuf], channels: Option<&[usize]>) -> Result<LevelReport> {
    let opts = ProcessOptions { channels: channels.map(<[usize]>::to_vec), ..Default::default() };
    let mut out = Vec::new();
    let mut all = Vec::new();
    for f in files {
        let a = analyze(std::slice::from_ref(f), &opts, false, false)?;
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
