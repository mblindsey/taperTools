//! The command line's progress line, from the same words as the app's
//! progress window (`taper_core::progress`): percent, amounts, rate and time
//! left. On a terminal it is one line on stderr, rewritten in place twice a
//! second; when stderr goes to a file or a pipe, a line is written every
//! tenth of the way instead, as in the app's log.

use std::io::IsTerminal;
use std::time::{Duration, Instant};

use taper_core::progress::{Tracker, Unit};

pub struct ProgressLine {
    t: Tracker,
    tty: bool,
    /// When the line was last drawn.
    drawn: Option<Instant>,
    /// The line is on screen, unfinished: anything else printed must start
    /// a new line first.
    open: bool,
    /// How many characters the line on screen has, to blank out what a
    /// shorter line leaves of it.
    width: usize,
}

impl ProgressLine {
    pub fn new() -> ProgressLine {
        ProgressLine {
            t: Tracker::new(Instant::now()),
            tty: std::io::stderr().is_terminal(),
            drawn: None,
            open: false,
            width: 0,
        }
    }

    /// `done` of `total`, in `unit`.
    pub fn update(&mut self, unit: Unit, done: u64, total: u64) {
        let now = Instant::now();
        self.t.update(now, unit, done, total);
        if self.tty {
            let due = self.drawn.map_or(true, |d| now.duration_since(d) >= Duration::from_millis(500));
            if due || done == total {
                // Spaces, not an ANSI "clear to end of line", blank what's
                // left of a longer earlier line: the Windows console shows
                // escape codes as text unless a program turns them on.
                let line = format!("  {}", self.t.line(now));
                let width = line.chars().count();
                eprint!("\r{line}{}", " ".repeat(self.width.saturating_sub(width)));
                self.width = self.width.max(width);
                self.drawn = Some(now);
                self.open = true;
            }
        } else if let Some(l) = self.t.log_line(now) {
            eprintln!("  {l}");
        }
    }

    /// A new step: printed on its own line, and named in the progress line.
    pub fn stage(&mut self, s: &str) {
        self.note(&format!("{s}..."));
        self.t.stage(s);
    }

    /// Names the step in the progress line only.
    pub fn name(&mut self, s: &str) {
        self.t.stage(s);
    }

    /// Any other line, printed below the progress line.
    pub fn note(&mut self, s: &str) {
        self.end_line();
        eprintln!("{s}");
    }

    /// Ends the progress line, so stdout can print below it.
    pub fn end_line(&mut self) {
        if std::mem::take(&mut self.open) {
            eprintln!();
        }
        self.width = 0;
    }

    /// The task ended: how long it took, and how much at what rate.
    pub fn finish(&mut self) {
        self.end_line();
        let now = Instant::now();
        if self.t.elapsed(now) >= Duration::from_secs(2) {
            eprintln!("{}", self.t.summary(now));
        }
    }
}
