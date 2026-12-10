//! Tape-style scrubbing: the sound of rocking a reel to reel's reels by
//! hand while you drag the playhead.
//!
//! The "tape" (the read position) follows the pointer the way a reel
//! follows your hand: it can't jump, it speeds up and slows down smoothly,
//! and the speed sets the pitch, so a slow drag sounds low and slow, a fast
//! one high and fast, and dragging left plays it backwards. Stop moving and
//! the tape coasts to a stop and goes quiet, as a stopped tape would.
//!
//! The follower is a critically damped second-order system (a spring and a
//! damper): the speed it wants is the distance left to go over
//! [`FOLLOW_SECS`], and the actual speed eases toward that over
//! [`EASE_SECS`]. With `EASE_SECS = FOLLOW_SECS / 4` it settles without
//! overshooting, so stopping never rocks back. The speed is capped at
//! [`MAX_SPEED`]; when the pointer is further ahead than the tape can catch
//! up with (a long drag across a zoomed-out view), the sound fades out
//! quickly, the tape jumps to just behind the pointer and fades back in.
//!
//! Between samples the tape is read with Catmull-Rom (cubic) interpolation,
//! and above normal speed a one-pole low-pass takes off some of the
//! aliasing. The volume follows the speed (quiet when crawling, silent when
//! stopped) and is itself smoothed, so starting, stopping and jumping never
//! click.
//!
//! Everything here runs on the player's decoder thread, not in the audio
//! callback: the scrubbed audio goes through the same preview chain and
//! ring buffer as normal playback.

/// The speed the tape wants is the distance to the pointer over this long
/// (seconds). A steady drag at normal speed leaves the sound this far behind.
pub const FOLLOW_SECS: f64 = 0.08;
/// How long the speed takes to ease toward what it wants (seconds).
pub const EASE_SECS: f64 = FOLLOW_SECS / 4.0;
/// Fastest the tape runs, forwards or backwards (times normal speed).
pub const MAX_SPEED: f64 = 4.0;
/// Below this speed (times normal) the sound gets quieter, down to silence
/// at a standstill.
pub const FULL_VOLUME_SPEED: f64 = 0.3;
/// How quickly the volume follows the speed (seconds).
const GAIN_SECS: f64 = 0.005;
/// The pointer further ahead than this (seconds) is jumped to, not chased.
pub const MAX_LAG_SECS: f64 = 0.75;
/// How long audio around the tape is read at a time (seconds): short, so
/// a read (on the decoder thread) is over before the little that is queued
/// runs out.
const WINDOW_SECS: f64 = 1.0;

/// Where the scrubber gets its audio: interleaved floats, `channels` per
/// frame, from any frame.
pub trait Tape {
    /// Frames in the recording.
    fn frames(&self) -> u64;
    /// Read up to `frames` frames starting at `start` into `out`
    /// (replacing its contents). Shorter at the end.
    fn load(&mut self, start: u64, frames: usize, out: &mut Vec<f32>) -> Result<(), String>;
}

impl Tape for super::source::SeekSource {
    fn frames(&self) -> u64 {
        self.frames
    }

    fn load(&mut self, start: u64, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
        self.seek(start)?;
        self.read(frames, out)
    }
}

pub struct Scrubber {
    rate: f64,
    ch: usize,
    /// Read position (source frames) and speed (source frames per frame
    /// played; 1 is normal speed, negative is backwards).
    pos: f64,
    vel: f64,
    gain: f64,
    /// Jumping to the pointer: fading out first.
    jumping: bool,
    /// Audio around the read position, from `win_start`.
    win_start: u64,
    win: Vec<f32>,
    /// The low-pass's last output, per channel.
    lp: Vec<f32>,
    /// Per-frame smoothing coefficients.
    ease: f64,
    gain_ease: f64,
}

impl Scrubber {
    /// A stopped tape at `at` (source frames), for a recording at `rate` Hz
    /// with `channels` channels.
    pub fn new(at: f64, rate: u32, channels: usize) -> Scrubber {
        let rate = rate.max(1) as f64;
        Scrubber {
            rate,
            ch: channels.max(1),
            pos: at,
            vel: 0.0,
            gain: 0.0,
            jumping: false,
            win_start: 0,
            win: Vec::new(),
            lp: vec![0.0; channels.max(1)],
            ease: 1.0 - (-1.0 / (EASE_SECS * rate)).exp(),
            gain_ease: 1.0 - (-1.0 / (GAIN_SECS * rate)).exp(),
        }
    }

    /// Where the tape is (source frames).
    #[cfg(test)]
    pub fn position(&self) -> f64 {
        self.pos
    }

    /// How fast it's going (times normal speed; negative is backwards).
    #[cfg(test)]
    pub fn speed(&self) -> f64 {
        self.vel
    }

    /// Play `frames` frames (at the recording's rate) of the tape chasing
    /// `target`, into `out` (interleaved, replacing its contents).
    pub fn render(
        &mut self,
        target: f64,
        frames: usize,
        tape: &mut dyn Tape,
        out: &mut Vec<f32>,
    ) -> Result<(), String> {
        out.clear();
        out.reserve(frames * self.ch);
        let end = tape.frames() as f64;
        let target = target.clamp(0.0, end);
        let max_lag = MAX_LAG_SECS * self.rate;
        let follow = FOLLOW_SECS * self.rate;
        for _ in 0..frames {
            let gap = target - self.pos;
            if !self.jumping && gap.abs() > max_lag {
                self.jumping = true;
            }
            if self.jumping && self.gain < 1e-3 {
                // Silent now: land just behind the pointer, still moving
                // its way, so it fades back in at speed.
                self.pos = target - gap.signum() * follow;
                self.vel = gap.signum() * self.vel.abs().max(1.0);
                self.jumping = false;
            }
            let want = ((target - self.pos) / follow).clamp(-MAX_SPEED, MAX_SPEED);
            self.vel += (want - self.vel) * self.ease;
            self.pos = (self.pos + self.vel).clamp(0.0, end);
            let loud = if self.jumping { 0.0 } else { (self.vel.abs() / FULL_VOLUME_SPEED).min(1.0) };
            // Ease in and out of silence (smoothstep), not in a straight line.
            let loud = loud * loud * (3.0 - 2.0 * loud);
            // Fade out for a jump twice as fast as anything else moves.
            let k = if self.jumping { (self.gain_ease * 2.0).min(1.0) } else { self.gain_ease };
            self.gain += (loud - self.gain) * k;
            // Above normal speed, roll off what would alias.
            let lp = (1.0 / self.vel.abs().max(1.0)) as f32;
            self.frame(tape, lp, out)?;
        }
        Ok(())
    }

    /// The sound at the read position, appended to `out`.
    fn frame(&mut self, tape: &mut dyn Tape, lp: f32, out: &mut Vec<f32>) -> Result<(), String> {
        let i = self.pos.floor();
        let t = (self.pos - i) as f32;
        let i = i as i64;
        self.ensure(i - 1, i + 2, tape)?;
        let g = self.gain as f32;
        for c in 0..self.ch {
            let s = |n: i64| self.sample(n, c);
            let (p0, p1, p2, p3) = (s(i - 1), s(i), s(i + 1), s(i + 2));
            // Catmull-Rom between p1 and p2.
            let v =
                p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)));
            self.lp[c] += (v - self.lp[c]) * lp;
            out.push(self.lp[c] * g);
        }
        Ok(())
    }

    fn sample(&self, frame: i64, c: usize) -> f32 {
        if frame < self.win_start as i64 {
            return 0.0;
        }
        let at = (frame as u64 - self.win_start) as usize * self.ch + c;
        self.win.get(at).copied().unwrap_or(0.0)
    }

    /// Make sure frames `lo..=hi` are read (as far as the recording goes),
    /// reading a new window ahead in the direction the tape is going.
    fn ensure(&mut self, lo: i64, hi: i64, tape: &mut dyn Tape) -> Result<(), String> {
        let total = tape.frames() as i64;
        let (lo, hi) = (lo.max(0), hi.min(total - 1));
        let have_end = self.win_start as i64 + (self.win.len() / self.ch) as i64;
        if hi < lo || (lo >= self.win_start as i64 && hi < have_end) {
            return Ok(());
        }
        let len = (WINDOW_SECS * self.rate) as i64;
        let behind = if self.vel >= 0.0 { len / 4 } else { len * 3 / 4 };
        let start = (lo - behind).clamp(0, (total - len).max(0));
        self.win_start = start as u64;
        tape.load(self.win_start, len as usize, &mut self.win)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mono "tape" whose every sample is its own frame number (scaled),
    /// counting how often it's read.
    struct Ramp {
        frames: u64,
        loads: usize,
    }

    impl Tape for Ramp {
        fn frames(&self) -> u64 {
            self.frames
        }
        fn load(&mut self, start: u64, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
            self.loads += 1;
            out.clear();
            out.extend((start..(start + frames as u64).min(self.frames)).map(|f| f as f32 * 1e-6));
            Ok(())
        }
    }

    const RATE: u32 = 48_000;

    fn ramp() -> Ramp {
        Ramp { frames: RATE as u64 * 600, loads: 0 }
    }

    #[test]
    fn a_still_pointer_is_silent() {
        let mut tape = ramp();
        let mut s = Scrubber::new(100_000.0, RATE, 1);
        let mut out = Vec::new();
        s.render(100_000.0, 4800, &mut tape, &mut out).unwrap();
        assert!(out.iter().all(|&v| v == 0.0));
        assert_eq!(s.position(), 100_000.0);
    }

    #[test]
    fn a_steady_drag_plays_at_the_drag_speed_forwards_and_backwards() {
        for speed in [0.5, 1.0, 2.0, -1.0, -3.0] {
            let mut tape = ramp();
            let start = 300_000.0;
            let mut s = Scrubber::new(start, RATE, 1);
            let mut out = Vec::new();
            // A second of dragging, the pointer moving every 1/60 s like a GUI.
            let mut target = start;
            for _ in 0..60 {
                target += speed * RATE as f64 / 60.0;
                s.render(target, RATE as usize / 60, &mut tape, &mut out).unwrap();
            }
            assert!((s.speed() - speed).abs() < 0.05 * speed.abs(), "speed {speed}: got {}", s.speed());
            // The sound is the ramp read at that speed: each sample steps by `speed` frames.
            let step = (out[out.len() - 1] - out[out.len() - 101]) / 100.0 / 1e-6;
            assert!((step as f64 - speed).abs() < 0.1 * speed.abs(), "speed {speed}: step {step}");
            // About FOLLOW_SECS behind the pointer (give or take the
            // pointer's last step, a sixtieth of a second's drag).
            let lag = (target - s.position()) / RATE as f64;
            assert!((lag - speed * FOLLOW_SECS).abs() < 0.01 + speed.abs() / 60.0, "speed {speed}: lag {lag}");
        }
    }

    #[test]
    fn letting_go_coasts_to_a_stop_without_rocking_back() {
        let mut tape = ramp();
        let mut s = Scrubber::new(0.0, RATE, 1);
        let mut out = Vec::new();
        let mut target = 0.0;
        for _ in 0..30 {
            target += 2.0 * RATE as f64 / 60.0;
            s.render(target, RATE as usize / 60, &mut tape, &mut out).unwrap();
        }
        // Hold still: it slows to a stop on the pointer, never past it.
        let mut last = s.position();
        for _ in 0..60 {
            s.render(target, RATE as usize / 60, &mut tape, &mut out).unwrap();
            assert!(s.position() >= last - 1e-9 && s.position() <= target + 1.0);
            last = s.position();
        }
        assert!((target - s.position()).abs() < 2.0);
        assert!(s.speed().abs() < 1e-3);
        // And it has gone quiet.
        assert!(out.iter().all(|v| v.abs() < 1e-4), "{:?}", &out[out.len() - 4..]);
    }

    #[test]
    fn the_sound_never_jumps_even_starting_stopping_and_jumping() {
        // A loud, low tone: any sudden change of level would show as a step.
        struct Tone(u64);
        impl Tape for Tone {
            fn frames(&self) -> u64 {
                self.0
            }
            fn load(&mut self, start: u64, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
                out.clear();
                // In f64: an f32 can't count frames this far into an hour.
                let w = 2.0 * std::f64::consts::PI * 200.0 / RATE as f64;
                out.extend((start..(start + frames as u64).min(self.0)).map(|f| 0.9 * (f as f64 * w).sin() as f32));
                Ok(())
            }
        }
        let mut tape = Tone(RATE as u64 * 3600);
        let mut s = Scrubber::new(10_000.0, RATE, 1);
        let mut out = Vec::new();
        let mut all = Vec::new();
        // Start, drag, then a far jump (a whole hour's view across a few
        // pixels), then let go.
        let targets = [10_000.0, 12_000.0, 14_000.0, 100_000_000.0, 100_000_000.0, 100_002_000.0, 100_002_000.0];
        for t in targets {
            for _ in 0..20 {
                s.render(t, 800, &mut tape, &mut out).unwrap();
                all.extend_from_slice(&out);
            }
        }
        // At 4x the tone itself steps by under 0.1 a sample; a click (the
        // level cut or the tape jumping at full volume) would step by up to 0.9.
        let worst = all.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
        assert!(worst < 0.15, "a step of {worst}");
        // It did jump, and ended up on the pointer.
        assert!((s.position() - (100_002_000.0f64).min(tape.0 as f64)).abs() < 2.0);
    }

    #[test]
    fn reads_the_recording_a_window_at_a_time() {
        let mut tape = ramp();
        let mut s = Scrubber::new(0.0, RATE, 1);
        let mut out = Vec::new();
        let mut target = 0.0;
        // Ten seconds of normal-speed dragging needs about thirteen 1 s
        // windows (each read three quarters ahead).
        for _ in 0..600 {
            target += RATE as f64 / 60.0;
            s.render(target, RATE as usize / 60, &mut tape, &mut out).unwrap();
        }
        assert!(tape.loads <= 15, "{} reads", tape.loads);
    }

    #[test]
    fn stays_inside_the_recording() {
        let mut tape = Ramp { frames: 10_000, loads: 0 };
        let mut s = Scrubber::new(5_000.0, RATE, 1);
        let mut out = Vec::new();
        for t in [-1e9, -1e9, 1e9, 1e9] {
            for _ in 0..50 {
                s.render(t, 480, &mut tape, &mut out).unwrap();
                assert_eq!(out.len(), 480);
                assert!(out.iter().all(|v| v.is_finite()));
            }
            assert!((0.0..=10_000.0).contains(&s.position()));
        }
    }

    /// Real files: a 24-bit WAV and a FLAC of a tone, scrubbed forwards and
    /// backwards at normal speed through the player's own reader, come out
    /// at the tone's level and pitch.
    #[test]
    fn scrubs_real_wav_and_flac_files() {
        use taper_core::audio::PcmWrite;
        use taper_core::PcmFormat;
        let dir = std::env::temp_dir().join(format!("tt-scrub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fmt = PcmFormat { sample_rate: RATE, channels: 2, bits_per_sample: 24, float: false };
        // Ten seconds of a 440 Hz tone at half scale, both channels.
        let mut data = Vec::new();
        for i in 0..RATE as usize * 10 {
            let v = ((i as f64 * 2.0 * std::f64::consts::PI * 440.0 / RATE as f64).sin() * 4_194_304.0) as i32;
            data.extend_from_slice(&v.to_le_bytes()[..3]);
            data.extend_from_slice(&v.to_le_bytes()[..3]);
        }
        let wav = dir.join("tone.wav");
        let flac = dir.join("tone.flac");
        let mut w: Box<dyn PcmWrite> = Box::new(taper_core::wav::WavWriter::create(&wav, fmt).unwrap());
        w.write(&data).unwrap();
        w.finish().unwrap();
        let mut w: Box<dyn PcmWrite> = Box::new(
            taper_core::flac::FlacWriter::create(&flac, fmt, Some(data.len() as u64), &Default::default()).unwrap(),
        );
        w.write(&data).unwrap();
        w.finish().unwrap();
        for path in [&wav, &flac] {
            for speed in [1.0, -1.0] {
                let mut src = super::super::source::SeekSource::open(path).unwrap();
                let start = 5.0 * RATE as f64;
                let mut s = Scrubber::new(start, RATE, 2);
                let mut out = Vec::new();
                let mut target = start;
                for _ in 0..90 {
                    target += speed * RATE as f64 / 60.0;
                    s.render(target, RATE as usize / 60, &mut src, &mut out).unwrap();
                }
                // The last 1/60 s: left and right alike, at the tone's
                // level (0.5 / sqrt 2) and crossing zero at 440 Hz.
                let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
                assert!(out.chunks(2).all(|f| (f[0] - f[1]).abs() < 1e-6));
                let rms = (left.iter().map(|v| v * v).sum::<f32>() / left.len() as f32).sqrt();
                assert!((rms - 0.3536).abs() < 0.03, "{}, speed {speed}: rms {rms}", path.display());
                let crossings = left.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f64;
                let hz = crossings / 2.0 * 60.0;
                assert!((hz - 440.0).abs() < 60.0, "{}, speed {speed}: {hz} Hz", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
