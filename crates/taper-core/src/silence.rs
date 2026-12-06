//! Finding the gaps between songs, to suggest where to split a show.
//!
//! Live recordings rarely go silent between songs. On an audience tape, or a
//! soundboard/audience matrix, the crowd claps and cheers, often as loudly
//! as the band played. So a gap is not found by its level alone. What
//! applause, cheering, talking and tuning lack is the low end: the kick drum
//! and bass guitar that carry nearly every song. The [`Envelope`] keeps two
//! levels for every 50 ms of the recording: the whole signal, and the bass
//! below 150 Hz. Both are measured against the show itself (the level the
//! music stays under nine tenths of the time, see [`loudness`]), so the
//! settings work on loud and quiet tapes alike. A stretch counts as between
//! songs when either level stays a set number of dB under the show's for
//! long enough: the bass drop finds the applause, the level drop finds true
//! silence on a soundboard.
//!
//! [`find_gaps`] puts each suggested split at the gap's quietest half second
//! (the lull after the applause, before the count-in), keeps the strongest
//! gaps first when two would make a track shorter than the shortest
//! allowed, and can put each split on a CD frame (1/75 s) so the tracks have
//! no [sector boundary errors](crate::ops). These are suggestions: the
//! editor shows them for you to hear and accept, and `taper gaps` prints
//! them for you to check.

use crate::dsp::Biquad;
use crate::format::CD_FRAMES_PER_SEC;
use crate::Result;
use std::path::PathBuf;

/// Windows per second the levels are measured in.
const WINDOWS_PER_SEC: u32 = 20;
/// Quieter than this counts as digital silence (no level at all).
const FLOOR_DB: f32 = -120.0;
/// The top of the bass band, in Hz.
const BASS_HZ: f64 = 150.0;
/// A noise in a gap shorter than this (a clap, a thump) doesn't end it.
const BRIDGE_SECS: f64 = 0.25;
/// The split goes in the middle of the quietest stretch this long.
const QUIETEST_SECS: f64 = 0.5;

/// The levels of a recording, window by window.
#[derive(Debug, Clone)]
pub struct Envelope {
    /// Sample rate of the recording.
    pub rate: u32,
    /// Frames per window (the last window may be shorter).
    pub window: u64,
    /// Frames in the recording.
    pub frames: u64,
    /// Level of each window in dBFS (RMS over all channels).
    pub db: Vec<f32>,
    /// Level of the bass (below 150 Hz) in each window, in dBFS.
    pub bass_db: Vec<f32>,
}

/// Builds an [`Envelope`] from interleaved samples, a chunk at a time.
pub struct EnvelopeBuilder {
    channels: usize,
    rate: u32,
    window: u64,
    in_window: u64,
    sum: f64,
    bass_sum: f64,
    /// Two low-pass stages per channel (4th-order Butterworth).
    bass: Vec<[Biquad; 2]>,
    frames: u64,
    db: Vec<f32>,
    bass_db: Vec<f32>,
}

fn to_db(mean_square: f64) -> f32 {
    if mean_square <= 0.0 {
        FLOOR_DB
    } else {
        ((10.0 * mean_square.log10()) as f32).max(FLOOR_DB)
    }
}

/// A 2nd-order low-pass (RBJ cookbook) with this Q.
fn lowpass(rate: u32, hz: f64, q: f64) -> Biquad {
    let w = 2.0 * std::f64::consts::PI * hz / rate.max(1) as f64;
    let (sin, cos) = w.sin_cos();
    let alpha = sin / (2.0 * q);
    let a0 = 1.0 + alpha;
    let b1 = (1.0 - cos) / a0;
    Biquad::new([b1 / 2.0, b1, b1 / 2.0], [1.0, -2.0 * cos / a0, (1.0 - alpha) / a0])
}

impl EnvelopeBuilder {
    pub fn new(channels: usize, rate: u32) -> EnvelopeBuilder {
        let channels = channels.max(1);
        let window = (rate / WINDOWS_PER_SEC).max(1) as u64;
        // The Butterworth Qs for two cascaded stages.
        let stages = [lowpass(rate, BASS_HZ, 0.541_196_1), lowpass(rate, BASS_HZ, 1.306_563)];
        EnvelopeBuilder {
            channels,
            rate,
            window,
            in_window: 0,
            sum: 0.0,
            bass_sum: 0.0,
            bass: vec![stages; channels],
            frames: 0,
            db: Vec::new(),
            bass_db: Vec::new(),
        }
    }

    /// Add interleaved samples (whole frames, -1.0 to 1.0).
    pub fn process(&mut self, samples: &[f32]) {
        let ch = self.channels;
        for frame in samples.chunks_exact(ch) {
            for (&v, f) in frame.iter().zip(self.bass.iter_mut()) {
                let v = v as f64;
                self.sum += v * v;
                let lo = f[0].run(v);
                let b = f[1].run(lo);
                self.bass_sum += b * b;
            }
            self.in_window += 1;
            if self.in_window == self.window {
                self.end_window();
            }
        }
        self.frames += (samples.len() / ch) as u64;
    }

    fn end_window(&mut self) {
        let n = (self.in_window as usize * self.channels) as f64;
        self.db.push(to_db(self.sum / n));
        self.bass_db.push(to_db(self.bass_sum / n));
        self.sum = 0.0;
        self.bass_sum = 0.0;
        self.in_window = 0;
    }

    pub fn finish(mut self) -> Envelope {
        if self.in_window > 0 {
            self.end_window();
        }
        Envelope { rate: self.rate, window: self.window, frames: self.frames, db: self.db, bass_db: self.bass_db }
    }
}

/// The level (dBFS) 90% of the windows with any sound stay under: loud
/// enough to be the music, but not thrown by a few peaks. `None` when
/// every window is silent.
pub fn loudness(levels: &[f32]) -> Option<f64> {
    let mut v: Vec<f32> = levels.iter().copied().filter(|&d| d > FLOOR_DB).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let i = ((v.len() - 1) as f64 * 0.9).round() as usize;
    Some(v[i] as f64)
}

impl Envelope {
    /// First frame of window `w`.
    fn frame_of(&self, w: usize) -> u64 {
        (w as u64 * self.window).min(self.frames)
    }

    fn secs_to_windows(&self, secs: f64) -> usize {
        (secs.max(0.0) * self.rate.max(1) as f64 / self.window as f64).round() as usize
    }

    fn windows_to_secs(&self, w: usize) -> f64 {
        w as f64 * self.window as f64 / self.rate.max(1) as f64
    }
}

/// Read the recording's files (tracks side by side, each track's parts end
/// to end, as [`crate::layout`] lays them out) and measure its levels.
/// `channels` picks channels, like the editor's picked tracks. `progress`
/// gets the frames read so far and returns false to stop: then the result
/// is `Ok(None)`.
pub fn scan_layout(
    layout: &[Vec<PathBuf>],
    channels: Option<&[usize]>,
    mut progress: impl FnMut(u64) -> bool,
) -> Result<Option<Envelope>> {
    let mut src = crate::effects::Source::open_layout(layout)?;
    let in_ch = src.fmt.channels.max(1) as usize;
    if let Some(sel) = channels {
        if sel.is_empty() || sel.iter().any(|&c| c >= in_ch) {
            return Err(crate::Error::msg("the picked channels aren't all in this recording"));
        }
    }
    let ch = channels.map_or(in_ch, <[usize]>::len);
    let mut env = EnvelopeBuilder::new(ch, src.fmt.sample_rate);
    let (mut chunk, mut picked) = (Vec::new(), Vec::new());
    loop {
        src.next(&mut chunk)?;
        if chunk.is_empty() {
            break;
        }
        let data = match channels {
            Some(sel) => {
                picked.clear();
                for f in chunk.chunks_exact(in_ch) {
                    picked.extend(sel.iter().map(|&c| f[c]));
                }
                &picked[..]
            }
            None => &chunk[..],
        };
        env.process(data);
        if !progress(env.frames) {
            return Ok(None);
        }
    }
    Ok(Some(env.finish()))
}

/// What counts as a gap between songs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GapSettings {
    /// How far under the show's level (dB, positive) the sound, or the bass
    /// alone, must stay.
    pub below_db: f64,
    /// The shortest gap, in seconds.
    pub min_gap_secs: f64,
    /// The shortest track a split may make, in seconds.
    pub min_track_secs: f64,
    /// Put splits on CD frames (1/75 s).
    pub snap_cd: bool,
    /// At most this many new splits, the strongest gaps (from the setlist:
    /// one fewer than its songs, less the splits already placed).
    pub max_splits: Option<usize>,
}

/// The middle of [`sensitivity_db`]'s scale: 20 dB.
pub const DEFAULT_SENSITIVITY: f64 = 5.0;

/// How far under the show a gap must be, for a sensitivity from 1 (only the
/// clearest gaps, 30 dB under) to 10 (the slightest dip, 8 dB under). A
/// polite crowd that goes quiet between songs needs little; a rowdy one, or
/// a band that plays quietly, may need more or less.
pub fn sensitivity_db(sensitivity: f64) -> f64 {
    32.0 - 2.4 * sensitivity.clamp(1.0, 10.0)
}

impl Default for GapSettings {
    fn default() -> Self {
        GapSettings { below_db: 20.0, min_gap_secs: 2.5, min_track_secs: 30.0, snap_cd: true, max_splits: None }
    }
}

/// A gap between songs, and where to split in it (all in frames).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gap {
    pub start: u64,
    pub end: u64,
    /// The suggested split: the middle of the gap's quietest half second.
    pub split: u64,
    /// The gap's quietest level (dBFS).
    pub quietest_db: f64,
    /// Only the bass dropped out (applause, cheering, talking), not the
    /// whole sound.
    pub bass_only: bool,
}

/// What [`find_gaps`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct GapReport {
    /// The show's level and its bass level (dBFS), `None` when silent.
    pub loudness_db: Option<f64>,
    pub bass_db: Option<f64>,
    /// The gaps that make a suggested split, in order.
    pub gaps: Vec<Gap>,
    /// Gaps left out: a split there would make a track too short, or the
    /// setlist has fewer songs.
    pub skipped: usize,
}

/// Round `frame` to the nearest CD frame (1/75 s) at this sample rate.
pub fn snap_to_cd_frame(frame: u64, rate: u32) -> u64 {
    let unit = rate as f64 / CD_FRAMES_PER_SEC as f64;
    if unit <= 0.0 {
        return frame;
    }
    ((frame as f64 / unit).round() * unit).round() as u64
}

/// Find the gaps between songs. `keep` are splits already placed (frames;
/// the start of the recording always counts as one): suggestions keep the
/// shortest track length from them too.
pub fn find_gaps(env: &Envelope, s: &GapSettings, keep: &[u64]) -> GapReport {
    let loud = loudness(&env.db);
    let bass = loudness(&env.bass_db);
    let mut report = GapReport { loudness_db: loud, bass_db: bass, gaps: Vec::new(), skipped: 0 };
    let Some(loud) = loud else { return report };
    let below = s.below_db.abs();
    let threshold = loud - below;
    // No bass in the whole show (a solo voice, say): the level alone.
    let bass_threshold = bass.map_or(f64::NEG_INFINITY, |b| b - below);
    let n = env.db.len();
    let quiet: Vec<bool> =
        (0..n).map(|w| (env.db[w] as f64) < threshold || (env.bass_db[w] as f64) < bass_threshold).collect();

    // Quiet runs, joined across short noises.
    let bridge = env.secs_to_windows(BRIDGE_SECS);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut w = 0;
    while w < n {
        if !quiet[w] {
            w += 1;
            continue;
        }
        let start = w;
        while w < n && quiet[w] {
            w += 1;
        }
        match runs.last_mut() {
            Some(last) if start - last.1 <= bridge => last.1 = w,
            _ => runs.push((start, w)),
        }
    }

    let min_gap = env.secs_to_windows(s.min_gap_secs).max(1);
    let avg = env.secs_to_windows(QUIETEST_SECS).max(1);
    let mut candidates: Vec<(f64, Gap)> = Vec::new();
    for (a, b) in runs {
        // Quiet at the very start or end is not between songs.
        if a == 0 || b >= n || b - a < min_gap {
            continue;
        }
        // The quietest half second (a sliding average of dB).
        let len = avg.min(b - a);
        let mut sum: f64 = env.db[a..a + len].iter().map(|&d| d as f64).sum();
        let (mut best, mut best_at) = (sum, a);
        for i in a + len..b {
            sum += env.db[i] as f64 - env.db[i - len] as f64;
            if sum < best {
                best = sum;
                best_at = i + 1 - len;
            }
        }
        let quietest = best / len as f64;
        let mut split = (env.frame_of(best_at) + env.frame_of(best_at + len)) / 2;
        if s.snap_cd {
            split = snap_to_cd_frame(split, env.rate);
        }
        let mean = |v: &[f32]| v[a..b].iter().map(|&d| d as f64).sum::<f64>() / (b - a) as f64;
        let depth = (threshold - mean(&env.db)).max(bass_threshold - mean(&env.bass_db));
        let gap = Gap {
            start: env.frame_of(a),
            end: env.frame_of(b),
            split,
            quietest_db: quietest,
            bass_only: mean(&env.db) >= threshold,
        };
        // Longer and deeper gaps are more surely between songs.
        let strength = depth.max(0.1) * env.windows_to_secs(b - a).sqrt();
        candidates.push((strength, gap));
    }

    // Strongest first, each kept only if no track gets too short.
    candidates.sort_by(|x, y| y.0.total_cmp(&x.0));
    let min_track = ((s.min_track_secs.max(0.0) * env.rate as f64) as u64).max(1);
    let mut placed: Vec<u64> = keep.iter().copied().chain([0]).collect();
    for (_, g) in candidates {
        let ok = g.split > 0
            && g.split < env.frames
            && env.frames - g.split >= min_track
            && placed.iter().all(|&p| p.abs_diff(g.split) >= min_track);
        let full = s.max_splits.is_some_and(|m| report.gaps.len() >= m);
        if ok && !full {
            placed.push(g.split);
            report.gaps.push(g);
        } else {
            report.skipped += 1;
        }
    }
    report.gaps.sort_by_key(|g| g.split);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44100;

    /// A section of a stereo test show.
    #[derive(Clone, Copy)]
    struct Part {
        secs: f64,
        /// Amplitudes of an 80 Hz tone (bass), a 1 kHz tone, and white noise.
        bass: f32,
        mid: f32,
        noise: f32,
    }

    fn song(secs: f64) -> Part {
        Part { secs, bass: 0.4, mid: 0.2, noise: 0.0 }
    }
    fn silence(secs: f64) -> Part {
        Part { secs, bass: 0.0, mid: 0.0, noise: 0.002 }
    }
    /// Applause: loud noise, as loud as the band, but no bass to speak of.
    fn applause(secs: f64) -> Part {
        Part { secs, bass: 0.0, mid: 0.0, noise: 0.5 }
    }
    fn crowd(secs: f64, noise: f32) -> Part {
        Part { secs, bass: 0.0, mid: 0.0, noise }
    }

    fn show(parts: &[Part]) -> Envelope {
        let mut b = EnvelopeBuilder::new(2, RATE);
        let mut seed = 1u32;
        let mut t = 0u64;
        let tau = std::f32::consts::TAU;
        for p in parts {
            let n = (p.secs * RATE as f64) as usize;
            let mut buf = Vec::with_capacity(n * 2);
            for _ in 0..n {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0 * p.noise;
                let x = (t % RATE as u64) as f32 / RATE as f32;
                let v = p.bass * (x * 80.0 * tau).sin() + p.mid * (x * 1000.0 * tau).sin() + noise;
                buf.extend([v, v]);
                t += 1;
            }
            b.process(&buf);
        }
        b.finish()
    }

    fn secs(frame: u64) -> f64 {
        frame as f64 / RATE as f64
    }

    #[test]
    fn levels_are_rms_in_dbfs() {
        let env = show(&[Part { secs: 1.0, bass: 0.0, mid: 1.0, noise: 0.0 }]);
        assert_eq!(env.db.len(), 20);
        // A full-scale sine is -3 dBFS RMS; a 1 kHz one has no bass.
        assert!((env.db[5] + 3.0).abs() < 0.1, "{}", env.db[5]);
        assert!(env.bass_db[5] < -40.0, "{}", env.bass_db[5]);
        let env = show(&[Part { secs: 1.0, bass: 1.0, mid: 0.0, noise: 0.0 }]);
        assert!((env.bass_db[5] + 3.0).abs() < 0.5, "{}", env.bass_db[5]);
        let silent = EnvelopeBuilder::new(1, RATE).finish();
        assert_eq!(loudness(&silent.db), None);
        assert!(find_gaps(&silent, &GapSettings::default(), &[]).gaps.is_empty());
    }

    #[test]
    fn finds_silent_gaps() {
        let env = show(&[silence(2.0), song(60.0), silence(3.0), song(60.0), silence(4.0), song(60.0), silence(2.0)]);
        let r = find_gaps(&env, &GapSettings::default(), &[]);
        assert_eq!(r.gaps.len(), 2, "{r:?}");
        let (a, b) = (secs(r.gaps[0].split), secs(r.gaps[1].split));
        assert!((62.0..65.0).contains(&a), "{a}");
        assert!((125.0..129.0).contains(&b), "{b}");
        assert!(!r.gaps[0].bass_only);
        // On CD frames.
        assert!(r.gaps.iter().all(|g| g.split % 588 == 0));
    }

    #[test]
    fn loud_applause_is_a_gap_and_the_split_goes_in_the_lull() {
        // Applause as loud as the music, then a moment's quiet crowd before
        // the next song: the split belongs in that lull.
        let env = show(&[song(60.0), applause(8.0), crowd(1.5, 0.01), applause(2.0), song(60.0)]);
        let full = loudness(&env.db).unwrap();
        let clap = env.db[env.secs_to_windows(63.0)] as f64;
        assert!(clap > full - 6.0, "applause {clap} vs show {full}");
        let r = find_gaps(&env, &GapSettings::default(), &[]);
        assert_eq!(r.gaps.len(), 1, "{r:?}");
        let g = r.gaps[0];
        assert!(g.bass_only);
        assert!((68.0..69.5).contains(&secs(g.split)), "{}", secs(g.split));
        assert!(secs(g.start) < 61.0 && secs(g.end) > 71.0, "{g:?}");
    }

    #[test]
    fn a_quiet_crowd_counts_but_not_a_quiet_song() {
        let env = show(&[song(60.0), crowd(5.0, 0.03), song(60.0)]);
        assert_eq!(find_gaps(&env, &GapSettings::default(), &[]).gaps.len(), 1);
        // A softer passage that keeps its bass is not a gap.
        let soft = Part { secs: 5.0, bass: 0.15, mid: 0.05, noise: 0.0 };
        let env = show(&[song(60.0), soft, song(60.0)]);
        assert!(find_gaps(&env, &GapSettings::default(), &[]).gaps.is_empty());
    }

    #[test]
    fn short_gaps_and_short_tracks_are_left_out() {
        // A one-second pause is too short to be a gap.
        let env = show(&[song(60.0), silence(1.0), song(60.0)]);
        assert!(find_gaps(&env, &GapSettings::default(), &[]).gaps.is_empty());
        // Two gaps 10 s apart: only the stronger (longer) one is kept.
        let env = show(&[song(60.0), silence(3.0), song(10.0), silence(8.0), song(60.0)]);
        let r = find_gaps(&env, &GapSettings::default(), &[]);
        assert_eq!(r.gaps.len(), 1, "{r:?}");
        assert_eq!(r.skipped, 1);
        assert!(secs(r.gaps[0].split) > 73.0, "{:?}", r.gaps);
        // With a shorter shortest track, both.
        let s = GapSettings { min_track_secs: 5.0, ..Default::default() };
        assert_eq!(find_gaps(&env, &s, &[]).gaps.len(), 2);
    }

    #[test]
    fn the_setlist_count_keeps_the_strongest() {
        let env = show(&[song(60.0), silence(3.0), song(60.0), silence(8.0), song(60.0), silence(5.0), song(60.0)]);
        assert_eq!(find_gaps(&env, &GapSettings::default(), &[]).gaps.len(), 3);
        let s = GapSettings { max_splits: Some(2), ..Default::default() };
        let r = find_gaps(&env, &s, &[]);
        assert_eq!(r.gaps.len(), 2);
        assert_eq!(r.skipped, 1);
        // The 3-second gap is the one left out.
        assert!(secs(r.gaps[0].split) > 120.0, "{:?}", r.gaps);
    }

    #[test]
    fn splits_already_placed_are_respected() {
        let env = show(&[song(60.0), silence(3.0), song(60.0)]);
        let near = 50 * RATE as u64;
        let r = find_gaps(&env, &GapSettings::default(), &[near]);
        assert!(r.gaps.is_empty(), "{r:?}");
        let far = 100 * RATE as u64;
        let s = GapSettings { min_track_secs: 10.0, ..Default::default() };
        assert_eq!(find_gaps(&env, &s, &[far]).gaps.len(), 1);
    }

    #[test]
    fn a_thump_doesnt_break_a_gap() {
        let env = show(&[song(60.0), silence(1.5), song(0.1), silence(1.5), song(60.0)]);
        let r = find_gaps(&env, &GapSettings::default(), &[]);
        assert_eq!(r.gaps.len(), 1, "{r:?}");
    }

    #[test]
    fn snapping() {
        assert_eq!(snap_to_cd_frame(587, 44100), 588);
        assert_eq!(snap_to_cd_frame(1000, 48000), 1280);
        assert_eq!(sensitivity_db(DEFAULT_SENSITIVITY), GapSettings::default().below_db);
        let env = show(&[song(60.0), silence(3.0), song(60.0)]);
        let s = GapSettings { snap_cd: false, ..Default::default() };
        let r = find_gaps(&env, &s, &[]);
        assert_eq!(r.gaps[0].split % env.window, 0);
    }
}
