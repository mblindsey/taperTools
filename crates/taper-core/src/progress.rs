//! Progress of a long task, in words: percent done, how much is done and
//! left, the rate and an estimate of the time left. The app's progress
//! window and log and the command line's progress line all read it from
//! here, so they agree.
//!
//! A [`Tracker`] is fed `(done, total)` counts in its [`Unit`] and the time
//! they were seen. The rate is measured over the last [`WINDOW`] of updates,
//! so it follows a connection that slows down or a drive that speeds up,
//! and the time left is what's left at that rate. When a task starts a new
//! pass (counts go back down, or count something else), the rate starts
//! again from there.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How long a stretch of updates the rate is measured over.
pub const WINDOW: Duration = Duration::from_secs(20);
/// How long the rate is measured before a time left is given.
const SETTLE: Duration = Duration::from_secs(3);
/// No progress lines in the log for tasks shorter than this.
const QUIET: Duration = Duration::from_secs(5);
/// The most time between two progress lines in the log.
const LOG_EVERY: Duration = Duration::from_secs(60);

/// Bytes in a CD audio sector.
pub const SECTOR_BYTES: u64 = 2352;
/// CD audio sectors in a second of audio (1× speed).
pub const SECTORS_PER_SECOND: u64 = 75;

/// What a task counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Steps with no meaning of their own: only the percent and the time
    /// are shown.
    Steps,
    /// Things, named in the singular and the plural ("file", "files").
    Items(&'static str, &'static str),
    /// Bytes of data.
    Bytes,
    /// Audio frames at this sample rate.
    Frames(u32),
    /// CD audio sectors (2352 bytes, 1/75 of a second).
    Sectors,
}

impl Unit {
    /// Files.
    pub const FILES: Unit = Unit::Items("file", "files");
    /// Tracks.
    pub const TRACKS: Unit = Unit::Items("track", "tracks");

    /// `n` in this unit, for people: "1.25 GB", "1:02:15", "3 files".
    pub fn amount(self, n: u64) -> String {
        match self {
            Unit::Steps => group(n),
            Unit::Items(one, many) => format!("{} {}", group(n), if n == 1 { one } else { many }),
            Unit::Bytes => size(n),
            Unit::Frames(rate) => clock(Duration::from_secs(n / rate.max(1) as u64)),
            Unit::Sectors => clock(Duration::from_secs(n / SECTORS_PER_SECOND)),
        }
    }

    /// `done` of `total` with what's left: "1.25 GB of 2.90 GB (1.65 GB left)".
    /// `None` for [`Unit::Steps`], which has nothing to show.
    pub fn of(self, done: u64, total: u64) -> Option<String> {
        let left = total.saturating_sub(done);
        Some(match self {
            Unit::Steps => return None,
            Unit::Items(_, many) => format!("{} of {} {many}", group(done), group(total)),
            Unit::Frames(_) | Unit::Sectors => {
                format!("{} of {} of audio ({} left)", self.amount(done), self.amount(total), self.amount(left))
            }
            Unit::Bytes => format!("{} of {} ({} left)", size(done), size(total), size(left)),
        })
    }

    /// A rate in this unit per second, for people: "11.2 MB/s",
    /// "18.5× real time", "8.0× speed", "12 files a minute".
    pub fn rate(self, per_sec: f64) -> Option<String> {
        Some(match self {
            Unit::Steps => return None,
            Unit::Items(_, many) => {
                if per_sec >= 1.0 {
                    format!("{per_sec:.1} {many} a second")
                } else {
                    format!("{:.1} {many} a minute", per_sec * 60.0)
                }
            }
            Unit::Bytes => format!("{}/s", size(per_sec.max(0.0) as u64)),
            Unit::Frames(rate) => format!("{:.1}× real time", per_sec / rate.max(1) as f64),
            Unit::Sectors => format!("{:.1}× speed", per_sec / SECTORS_PER_SECOND as f64),
        })
    }
}

/// A number of bytes in decimal units, as the Finder and archive.org give
/// them: "980 KB", "12.3 MB", "2.90 GB".
pub fn size(b: u64) -> String {
    let f = b as f64;
    if b >= 1_000_000_000 {
        format!("{:.2} GB", f / 1e9)
    } else if b >= 1_000_000 {
        format!("{:.1} MB", f / 1e6)
    } else if b >= 1_000 {
        format!("{:.0} KB", f / 1e3)
    } else {
        format!("{b} bytes")
    }
}

/// A time as h:mm:ss, or m:ss under an hour.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A time left, in words: "about 40 seconds", "about 12 minutes",
/// "about 1 hour 25 minutes".
pub fn about(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        // Round up to 5 seconds, so it doesn't flicker.
        let s = s.div_ceil(5).max(1) * 5;
        if s == 60 {
            return "about 1 minute".to_string();
        }
        format!("about {s} seconds")
    } else if s < 3600 {
        let m = (s + 30) / 60;
        format!("about {m} minute{}", if m == 1 { "" } else { "s" })
    } else {
        let (h, m) = (s / 3600, (s % 3600 + 30) / 60);
        let (h, m) = if m == 60 { (h + 1, 0) } else { (h, m) };
        let hours = format!("{h} hour{}", if h == 1 { "" } else { "s" });
        if m == 0 {
            format!("about {hours}")
        } else {
            format!("about {hours} {m} minute{}", if m == 1 { "" } else { "s" })
        }
    }
}

/// 1234567 as "1,234,567".
fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Follows one task's progress.
#[derive(Clone, Debug)]
pub struct Tracker {
    unit: Unit,
    started: Instant,
    stage: Option<String>,
    done: u64,
    total: u64,
    /// Recent (time, done) updates of the current pass, oldest first.
    recent: VecDeque<(Instant, u64)>,
    /// When the current pass started.
    pass_started: Instant,
    /// When the log last had a progress line, and the tenth of the way
    /// it was at.
    logged: Option<(Instant, u64)>,
}

impl Tracker {
    /// A task that starts at `now`.
    pub fn new(now: Instant) -> Tracker {
        Tracker {
            unit: Unit::Steps,
            started: now,
            stage: None,
            done: 0,
            total: 0,
            recent: VecDeque::new(),
            pass_started: now,
            logged: None,
        }
    }

    /// What the task counts.
    pub fn unit(&self) -> Unit {
        self.unit
    }

    /// What the task is doing now, if it said.
    pub fn stage_name(&self) -> Option<&str> {
        self.stage.as_deref()
    }

    /// The last counts: done and total. A total of 0 means not known.
    pub fn counts(&self) -> (u64, u64) {
        (self.done, self.total)
    }

    /// What the task is doing now, such as "Writing track 3 of 12". The
    /// rate carries on: it starts again only when the counts do (a new
    /// pass starts from 0, or counts something else).
    pub fn stage(&mut self, name: impl Into<String>) {
        self.stage = Some(name.into());
    }

    fn restart(&mut self, now: Instant) {
        self.recent.clear();
        self.pass_started = now;
    }

    /// `done` of `total`, in `unit`, at `now`.
    pub fn update(&mut self, now: Instant, unit: Unit, done: u64, total: u64) {
        if unit != self.unit || done < self.done || total != self.total {
            // A new pass, or counting something else.
            self.restart(now);
            self.logged = self.logged.map(|(t, _)| (t, 0));
        }
        self.unit = unit;
        self.done = done;
        self.total = total;
        self.recent.push_back((now, done));
        // Keep one update older than the window, to measure across all of it.
        while self.recent.len() > 2 && now.duration_since(self.recent[1].0) >= WINDOW {
            self.recent.pop_front();
        }
    }

    /// How far done, 0 to 1; `None` while the total isn't known.
    pub fn fraction(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32)
    }

    /// Time since the task started.
    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started)
    }

    /// Units a second over the last [`WINDOW`]; `None` until the current
    /// pass has run a few seconds.
    pub fn rate(&self, now: Instant) -> Option<f64> {
        if now.saturating_duration_since(self.pass_started) < SETTLE {
            return None;
        }
        let &(t0, d0) = self.recent.front()?;
        let &(_, d1) = self.recent.back()?;
        // Measured to now, so a stalled task's rate falls.
        let secs = now.saturating_duration_since(t0).as_secs_f64();
        (secs > 0.0 && d1 >= d0).then(|| (d1 - d0) as f64 / secs)
    }

    /// The time left at the current rate; `None` while it can't be told.
    pub fn left(&self, now: Instant) -> Option<Duration> {
        if self.total == 0 {
            return None;
        }
        let rate = self.rate(now)?;
        let left = self.total.saturating_sub(self.done) as f64;
        if left == 0.0 {
            return Some(Duration::ZERO);
        }
        // Over a week means stalled: say nothing rather than nonsense.
        (rate > 0.0).then(|| left / rate).filter(|&s| s < 7.0 * 86400.0).map(Duration::from_secs_f64)
    }

    /// The parts of a progress line, in order: percent, amounts, rate and
    /// time left, each only when known.
    pub fn parts(&self, now: Instant) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(f) = self.fraction() {
            parts.push(format!("{:.0}%", (f * 100.0).floor()));
        }
        if self.total > 0 {
            if let Some(of) = self.unit.of(self.done, self.total) {
                parts.push(of);
            }
        }
        if let Some(r) = self.rate(now).and_then(|r| self.unit.rate(r)) {
            parts.push(r);
        }
        if let Some(l) = self.left(now) {
            parts.push(format!("{} left", about(l)));
        }
        parts
    }

    /// One line for a log or a terminal: "42% · 1.21 GB of 2.90 GB
    /// (1.69 GB left) · 11.2 MB/s · about 2 minutes left".
    pub fn line(&self, now: Instant) -> String {
        let mut parts = self.parts(now);
        if parts.is_empty() {
            parts.push(format!("{} so far", clock(self.elapsed(now))));
        }
        match &self.stage {
            Some(s) => format!("{s}: {}", parts.join(" · ")),
            None => parts.join(" · "),
        }
    }

    /// A progress line for the log, when one is due: after each tenth of
    /// the way, at most every few seconds, and at least every minute. None
    /// in a task's first seconds, so quick tasks don't fill the log.
    pub fn log_line(&mut self, now: Instant) -> Option<String> {
        if self.elapsed(now) < QUIET {
            return None;
        }
        let tenth = self.fraction().map_or(0, |f| (f * 10.0) as u64);
        let due = match self.logged {
            None => true,
            Some((t, at)) => {
                let since = now.saturating_duration_since(t);
                since >= LOG_EVERY || (tenth > at && since >= QUIET)
            }
        };
        if !due || self.fraction() == Some(1.0) {
            return None;
        }
        self.logged = Some((now, tenth));
        Some(self.line(now))
    }

    /// The line for the log when the task ends: how long it took and, for
    /// counted work, how much and how fast on average.
    pub fn summary(&self, now: Instant) -> String {
        let took = self.elapsed(now);
        let mut s = format!("Took {}", clock(took));
        if self.done > 0 && self.unit != Unit::Steps {
            s += &format!(", {}", self.unit.amount(self.done));
            let secs = now.saturating_duration_since(self.pass_started).as_secs_f64();
            if secs >= 1.0 {
                if let Some(r) = self.unit.rate(self.done as f64 / secs) {
                    s += &format!(", {r} on average");
                }
            }
        }
        s + "."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t0: Instant, secs: u64) -> Instant {
        t0 + Duration::from_secs(secs)
    }

    #[test]
    fn sizes_and_times_read_well() {
        assert_eq!(size(512), "512 bytes");
        assert_eq!(size(980_000), "980 KB");
        assert_eq!(size(12_340_000), "12.3 MB");
        assert_eq!(size(2_900_000_000), "2.90 GB");
        assert_eq!(clock(Duration::from_secs(75)), "1:15");
        assert_eq!(clock(Duration::from_secs(3735)), "1:02:15");
        assert_eq!(about(Duration::from_secs(3)), "about 5 seconds");
        assert_eq!(about(Duration::from_secs(41)), "about 45 seconds");
        assert_eq!(about(Duration::from_secs(57)), "about 1 minute");
        assert_eq!(about(Duration::from_secs(89)), "about 1 minute");
        assert_eq!(about(Duration::from_secs(12 * 60 + 10)), "about 12 minutes");
        assert_eq!(about(Duration::from_secs(3600 + 25 * 60)), "about 1 hour 25 minutes");
        assert_eq!(about(Duration::from_secs(2 * 3600 + 59 * 60 + 50)), "about 3 hours");
        assert_eq!(group(1_234_567), "1,234,567");
    }

    #[test]
    fn units_say_what_they_count() {
        assert_eq!(Unit::FILES.of(3, 12).unwrap(), "3 of 12 files");
        assert_eq!(Unit::Bytes.of(1_000_000_000, 3_000_000_000).unwrap(), "1.00 GB of 3.00 GB (2.00 GB left)");
        assert_eq!(Unit::Frames(48000).of(48000 * 60, 48000 * 3600).unwrap(), "1:00 of 1:00:00 of audio (59:00 left)");
        assert_eq!(Unit::Sectors.rate(600.0).unwrap(), "8.0× speed");
        assert_eq!(Unit::Frames(44100).rate(441_000.0).unwrap(), "10.0× real time");
        assert_eq!(Unit::Bytes.rate(11_200_000.0).unwrap(), "11.2 MB/s");
        assert_eq!(Unit::FILES.rate(0.2).unwrap(), "12.0 files a minute");
        assert!(Unit::Steps.of(1, 2).is_none());
    }

    #[test]
    fn time_left_follows_the_rate() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        t.update(t0, Unit::Bytes, 0, 1_000_000_000);
        t.update(at(t0, 1), Unit::Bytes, 10_000_000, 1_000_000_000);
        // Too soon to tell.
        assert_eq!(t.left(at(t0, 1)), None);
        for s in 2..=10 {
            t.update(at(t0, s), Unit::Bytes, s * 10_000_000, 1_000_000_000);
        }
        // 10 MB/s, 900 MB to go.
        assert_eq!(t.left(at(t0, 10)).unwrap().as_secs(), 90);
        assert_eq!(t.line(at(t0, 10)), "10% · 100.0 MB of 1.00 GB (900.0 MB left) · 10.0 MB/s · about 2 minutes left");
        // The connection slows to 1 MB/s: after a window, the estimate follows.
        let mut d = 100_000_000;
        for s in 11..=40 {
            d += 1_000_000;
            t.update(at(t0, s), Unit::Bytes, d, 1_000_000_000);
        }
        let r = t.rate(at(t0, 40)).unwrap();
        assert!((r - 1_000_000.0).abs() < 100_000.0, "{r}");
    }

    #[test]
    fn a_new_pass_starts_the_estimate_again() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        t.stage("Measuring levels");
        for s in 0..=10 {
            t.update(at(t0, s), Unit::Frames(48000), s * 480_000, 4_800_000);
        }
        assert!(t.left(at(t0, 10)).is_some());
        // Writing starts from 0 again.
        t.stage("Writing track 1");
        t.update(at(t0, 11), Unit::Frames(48000), 0, 4_800_000);
        assert_eq!(t.rate(at(t0, 12)), None);
        assert!(t.line(at(t0, 11)).starts_with("Writing track 1: 0%"));
    }

    #[test]
    fn the_log_gets_a_line_each_tenth_but_not_for_quick_tasks() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        t.update(at(t0, 1), Unit::FILES, 5, 10);
        assert_eq!(t.log_line(at(t0, 1)), None);
        let mut lines = 0;
        for s in 5..=200 {
            t.update(at(t0, s), Unit::Bytes, s * 1000, 200_000);
            lines += t.log_line(at(t0, s)).is_some() as usize;
        }
        // One at the start, then about each tenth: never more than 12.
        assert!((8..=12).contains(&lines), "{lines}");
        assert!(t.summary(at(t0, 200)).starts_with("Took 3:20, 200 KB, "));
    }

    #[test]
    fn steps_show_only_percent_and_time() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert_eq!(t.line(at(t0, 65)), "1:05 so far");
        t.update(at(t0, 1), Unit::Steps, 1, 4);
        assert_eq!(t.line(at(t0, 2)), "25%");
        assert_eq!(t.summary(at(t0, 9)), "Took 0:09.");
    }
}
