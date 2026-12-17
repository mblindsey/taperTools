//! Track markers for other audio editors.
//!
//! The Editor's splits (and, if asked, the suggested ones not yet accepted)
//! written as markers another program can load, so a taper can fine-tune
//! them there: Adobe Audition, REAPER, Audacity, Pro Tools, Logic Pro (or
//! any program that reads markers from a MIDI file), a cue sheet, or a
//! plain CSV for a spreadsheet.
//!
//! Each format is written from the program's own documentation and from
//! files those programs export; nothing here is taken from another tool.
//! What each one looks like, and what the tests compare against:
//!
//! - **Audition** (`.csv`): Audition's own marker export, tab-separated
//!   despite the extension: `Name`, `Start`, `Duration`, `Time Format`,
//!   `Type`, `Description`, with times as `m:ss.ddd` (`h:mm:ss.ddd` past an
//!   hour) and the time format `decimal`. Each track is a range marker of
//!   type `Cue`, so **Export › Audio from range markers** writes the tracks.
//!   Load it in the Markers panel with **Import markers**.
//! - **REAPER** (`.csv`): the Region/Marker Manager's CSV, `#,Name,Start,
//!   End,Length`, one region (`R1`, `R2`, ...) per track, times as
//!   `h:mm:ss.ddd`. Its **Import** reads it back; regions render as tracks.
//! - **Audacity** (`.txt`): a label track, tab-separated start, end (seconds
//!   to six places) and name, one region label per track, loaded with
//!   **File › Import › Labels**; **Export Multiple** then writes the tracks.
//! - **Pro Tools** (`.txt`): the `MARKERS LISTING` section of **Export
//!   Session Info as Text** (number, location `h:mm:ss.ddd`, time
//!   reference in samples, units, name, comments), which marker tools for
//!   Pro Tools read. Pro Tools itself loads markers only from a MIDI file,
//!   so the MIDI format below is the one to import directly.
//! - **MIDI markers** (`.mid`): a Standard MIDI File (type 0) holding only a
//!   tempo of 120 BPM and a Marker meta event (`FF 06`) at each track's
//!   start. Logic Pro (**File › Import › MIDI File**), Pro Tools (import
//!   with **Import Markers**), Cubase, Nuendo and Studio One read markers
//!   from it. 960 ticks a beat at 120 BPM is 1,920 ticks a second, so a
//!   marker lands within a quarter millisecond of the split.
//! - **Cue sheet** (`.cue`): one `FILE` for the recording, a `TRACK` per
//!   split (see [`crate::cue`]), times rounded to the nearest CD frame.
//! - **CSV** (`.csv`): comma-separated, quoted where needed, with a header:
//!   track, title, set, start, end and length (`h:mm:ss.ddd`), start and
//!   end in seconds and in samples, and whether the split is a suggestion.

use std::fmt::Write as _;

use crate::cue::{CueSheet, CueTrack};
use crate::format::CD_FRAMES_PER_SEC;
use crate::project::{Mark, Project, Trim};

/// The programs and files markers can be written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkerFormat {
    Audition,
    Reaper,
    Audacity,
    ProTools,
    Midi,
    Cue,
    Csv,
}

impl MarkerFormat {
    /// Every format, in the order the Editor lists them.
    pub const ALL: [MarkerFormat; 7] = [
        MarkerFormat::Audition,
        MarkerFormat::Reaper,
        MarkerFormat::Audacity,
        MarkerFormat::ProTools,
        MarkerFormat::Midi,
        MarkerFormat::Cue,
        MarkerFormat::Csv,
    ];

    /// The name the Editor's menu shows.
    pub fn label(self) -> &'static str {
        match self {
            MarkerFormat::Audition => "Adobe Audition (.csv)",
            MarkerFormat::Reaper => "REAPER regions (.csv)",
            MarkerFormat::Audacity => "Audacity labels (.txt)",
            MarkerFormat::ProTools => "Pro Tools marker list (.txt)",
            MarkerFormat::Midi => "Logic Pro, Pro Tools and others: MIDI markers (.mid)",
            MarkerFormat::Cue => "Cue sheet (.cue)",
            MarkerFormat::Csv => "Spreadsheet (.csv)",
        }
    }

    /// The name `taper markers --format` takes.
    pub fn name(self) -> &'static str {
        match self {
            MarkerFormat::Audition => "audition",
            MarkerFormat::Reaper => "reaper",
            MarkerFormat::Audacity => "audacity",
            MarkerFormat::ProTools => "protools",
            MarkerFormat::Midi => "midi",
            MarkerFormat::Cue => "cue",
            MarkerFormat::Csv => "csv",
        }
    }

    /// The file extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            MarkerFormat::Audition | MarkerFormat::Reaper | MarkerFormat::Csv => "csv",
            MarkerFormat::Audacity | MarkerFormat::ProTools => "txt",
            MarkerFormat::Midi => "mid",
            MarkerFormat::Cue => "cue",
        }
    }

    /// What goes after the recording's name in the file name offered, so
    /// formats that share an extension don't overwrite each other.
    pub fn file_suffix(self) -> &'static str {
        match self {
            MarkerFormat::Audition => ".audition.csv",
            MarkerFormat::Reaper => ".reaper.csv",
            MarkerFormat::Audacity => ".labels.txt",
            MarkerFormat::ProTools => ".protools.txt",
            MarkerFormat::Midi => ".markers.mid",
            MarkerFormat::Cue => ".cue",
            MarkerFormat::Csv => ".markers.csv",
        }
    }
}

impl std::str::FromStr for MarkerFormat {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim().to_ascii_lowercase().replace([' ', '-', '_'], "");
        let alias = match s.as_str() {
            "adobeaudition" => "audition",
            "pro" | "protoolstext" => "protools",
            "logic" | "logicpro" | "mid" => "midi",
            "cuesheet" => "cue",
            "spreadsheet" => "csv",
            "labels" => "audacity",
            other => other,
        };
        MarkerFormat::ALL.into_iter().find(|f| f.name() == alias).ok_or_else(|| {
            format!("unknown marker format {s:?}: use audition, reaper, audacity, protools, midi, cue or csv")
        })
    }
}

/// One track: where it starts and ends in the recording (frames), its
/// title and set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkerTrack {
    pub start: u64,
    pub end: u64,
    /// Empty when the split has no name yet.
    pub title: String,
    pub set: Option<String>,
    /// Made by a suggested split that wasn't accepted yet.
    pub suggested: bool,
}

/// A show's tracks, ready to write as markers.
#[derive(Clone, Debug, Default)]
pub struct Markers {
    /// The recording's sample rate.
    pub rate: u32,
    /// The recording's file name (for the cue sheet's `FILE`).
    pub file: Option<String>,
    /// The show's title and band (for the cue sheet and the MIDI file).
    pub title: Option<String>,
    pub performer: Option<String>,
    pub tracks: Vec<MarkerTrack>,
}

impl Markers {
    /// The tracks Render would cut: the first starts at the trimmed start,
    /// the last ends at the trimmed end, and a track before a cut-out set
    /// break ends where the cut starts. `marks` start with one at frame 0
    /// (as [`Project::marks`] gives them); `frames` is the recording's
    /// length; `sets` is each track's set as the info file shows it.
    pub fn from_marks(marks: &[Mark], trim: Trim, frames: u64, rate: u32, sets: &[Option<String>]) -> Markers {
        let end = trim.end_in(frames);
        let tracks = (0..marks.len())
            .map(|i| {
                let start = if i == 0 { marks[0].frame.max(trim.start) } else { marks[i].frame };
                let stop = marks.get(i + 1).map_or(end, Mark::end_of_previous).max(start);
                MarkerTrack {
                    start,
                    end: stop,
                    title: marks[i].title.trim().to_string(),
                    set: sets.get(i).cloned().flatten(),
                    suggested: false,
                }
            })
            .collect();
        Markers { rate: rate.max(1), tracks, ..Default::default() }
    }

    /// A project's tracks, as the Editor shows them.
    pub fn from_project(p: &Project) -> crate::error::Result<Markers> {
        let frames = crate::layout::track_frames(&p.recording.layout)?.into_iter().max().unwrap_or(0);
        let first = p.recording.first().ok_or_else(|| crate::error::Error::msg("the project has no recording"))?;
        let rate = crate::audio::info(first)?.format.sample_rate;
        let planned = p.planned_tracks();
        let sets: Vec<Option<String>> =
            p.show.info(None, &planned, Default::default()).tracks.into_iter().map(|t| t.set).collect();
        let mut m = Markers::from_marks(&p.marks(), p.trim, frames, rate, &sets);
        let one_file = p.recording.files().count() == 1;
        m.file = one_file.then(|| first.file_name().map(|n| n.to_string_lossy().into_owned())).flatten();
        m.title = p.show.album_title();
        m.performer = Some(p.show.artist.trim().to_string()).filter(|s| !s.is_empty());
        Ok(m)
    }

    /// Add suggested splits (frames) not yet accepted: each one inside a
    /// track splits it in two, the second part a new, unnamed track in the
    /// same set. Ones on a split, outside the show or in a cut-out set
    /// break are left out.
    pub fn with_suggestions(mut self, frames: &[u64]) -> Markers {
        let mut frames = frames.to_vec();
        frames.sort_unstable();
        frames.dedup();
        for f in frames {
            if let Some(i) = self.tracks.iter().position(|t| t.start < f && f < t.end) {
                let t = &mut self.tracks[i];
                let new =
                    MarkerTrack { start: f, end: t.end, title: String::new(), set: t.set.clone(), suggested: true };
                t.end = f;
                self.tracks.insert(i + 1, new);
            }
        }
        self
    }

    /// Track `i`'s name: its title, or "Track 03" for an unnamed one, and
    /// "(suggested)" after a suggestion's.
    pub fn name(&self, i: usize) -> String {
        let t = &self.tracks[i];
        let base = if t.title.is_empty() { format!("Track {:02}", i + 1) } else { t.title.clone() };
        if t.suggested {
            format!("{base} (suggested)")
        } else {
            base
        }
    }

    fn secs(&self, frame: u64) -> f64 {
        frame as f64 / self.rate as f64
    }

    /// The markers in `format`.
    pub fn write(&self, format: MarkerFormat) -> Vec<u8> {
        match format {
            MarkerFormat::Audition => self.audition().into_bytes(),
            MarkerFormat::Reaper => self.reaper().into_bytes(),
            MarkerFormat::Audacity => self.audacity().into_bytes(),
            MarkerFormat::ProTools => self.pro_tools().into_bytes(),
            MarkerFormat::Midi => self.midi(),
            MarkerFormat::Cue => self.cue_sheet().to_text(self.file.as_deref().unwrap_or("recording.wav")).into_bytes(),
            MarkerFormat::Csv => self.csv().into_bytes(),
        }
    }

    fn audition(&self) -> String {
        let mut s = String::from("Name\tStart\tDuration\tTime Format\tType\tDescription\n");
        for (i, t) in self.tracks.iter().enumerate() {
            let desc = t.set.as_deref().unwrap_or("");
            let _ = writeln!(
                s,
                "{}\t{}\t{}\tdecimal\tCue\t{}",
                tsv_field(&self.name(i)),
                clock(self.secs(t.start), false),
                clock(self.secs(t.end - t.start), false),
                tsv_field(desc)
            );
        }
        s
    }

    fn reaper(&self) -> String {
        let mut s = String::from("#,Name,Start,End,Length\n");
        for (i, t) in self.tracks.iter().enumerate() {
            let _ = writeln!(
                s,
                "R{},{},{},{},{}",
                i + 1,
                csv_field(&self.name(i)),
                clock(self.secs(t.start), true),
                clock(self.secs(t.end), true),
                clock(self.secs(t.end - t.start), true)
            );
        }
        s
    }

    fn audacity(&self) -> String {
        let mut s = String::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let _ = writeln!(s, "{:.6}\t{:.6}\t{}", self.secs(t.start), self.secs(t.end), tsv_field(&self.name(i)));
        }
        s
    }

    fn pro_tools(&self) -> String {
        let mut s = String::from("M A R K E R S  L I S T I N G\n");
        s.push_str("#   \tLOCATION     \tTIME REFERENCE    \tUNITS    \tNAME                             \tCOMMENTS\n");
        for (i, t) in self.tracks.iter().enumerate() {
            let _ = writeln!(
                s,
                "{:<4}\t{:<13}\t{:<18}\t{:<9}\t{:<33}\t{}",
                i + 1,
                clock(self.secs(t.start), true),
                t.start,
                "Samples",
                tsv_field(&self.name(i)),
                tsv_field(t.set.as_deref().unwrap_or(""))
            );
        }
        s
    }

    fn csv(&self) -> String {
        let mut s = String::from(
            "Track,Title,Set,Start,End,Length,Start (seconds),End (seconds),Start (samples),End (samples),Suggested\n",
        );
        for (i, t) in self.tracks.iter().enumerate() {
            let _ = writeln!(
                s,
                "{},{},{},{},{},{},{:.6},{:.6},{},{},{}",
                i + 1,
                spreadsheet_field(&t.title),
                spreadsheet_field(t.set.as_deref().unwrap_or("")),
                clock(self.secs(t.start), true),
                clock(self.secs(t.end), true),
                clock(self.secs(t.end - t.start), true),
                self.secs(t.start),
                self.secs(t.end),
                t.start,
                t.end,
                if t.suggested { "yes" } else { "no" }
            );
        }
        s
    }

    /// The cue sheet: track 1 at the start of the file (a cue sheet is for
    /// the recording as it is, so the trims don't apply), the rest at
    /// their splits, rounded to the nearest CD frame.
    pub fn cue_sheet(&self) -> CueSheet {
        let name = self.file.clone().unwrap_or_else(|| "recording.wav".into());
        let cd = |frame: u64| (frame as f64 * CD_FRAMES_PER_SEC as f64 / self.rate as f64).round() as u64;
        CueSheet {
            title: self.title.clone(),
            performer: self.performer.clone(),
            files: vec![name.clone()],
            tracks: self
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| CueTrack {
                    number: i as u32 + 1,
                    title: (!t.title.is_empty()).then(|| t.title.clone()),
                    index1: if i == 0 { 0 } else { cd(t.start) },
                    file: Some(name.clone()),
                    ..Default::default()
                })
                .collect(),
        }
    }

    fn midi(&self) -> Vec<u8> {
        // 960 ticks a quarter note at 120 BPM (500,000 µs a beat).
        const PPQ: u16 = 960;
        const TICKS_PER_SEC: f64 = PPQ as f64 * 2.0;
        let tick = |frame: u64| (frame as f64 * TICKS_PER_SEC / self.rate as f64).round() as u64;
        let mut track = Vec::new();
        let meta = |track: &mut Vec<u8>, delta: u64, kind: u8, data: &[u8]| {
            vlq(track, delta);
            track.extend_from_slice(&[0xFF, kind]);
            vlq(track, data.len() as u64);
            track.extend_from_slice(data);
        };
        if let Some(t) = self.title.as_deref().or(self.file.as_deref()) {
            meta(&mut track, 0, 0x03, t.as_bytes());
        }
        meta(&mut track, 0, 0x51, &[0x07, 0xA1, 0x20]);
        meta(&mut track, 0, 0x58, &[4, 2, 24, 8]);
        let mut now = 0;
        for i in 0..self.tracks.len() {
            // Never back in time: a project edited by hand can put a split
            // before the trimmed start, and a negative delta would make the
            // file unreadable.
            let at = tick(self.tracks[i].start).max(now);
            meta(&mut track, at - now, 0x06, self.name(i).as_bytes());
            now = at;
        }
        let end = self.tracks.last().map_or(now, |t| tick(t.end).max(now));
        meta(&mut track, end - now, 0x2F, &[]);

        let mut out = Vec::with_capacity(track.len() + 22);
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes()); // type 0: one track
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&PPQ.to_be_bytes());
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
        out
    }
}

/// A MIDI variable-length number: 7 bits a byte, high bit set on all but
/// the last.
fn vlq(out: &mut Vec<u8>, mut v: u64) {
    let mut bytes = vec![(v & 0x7F) as u8];
    v >>= 7;
    while v > 0 {
        bytes.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.extend(bytes.iter().rev());
}

/// `m:ss.ddd`, or `h:mm:ss.ddd` past an hour or when `hours` asks for it,
/// rounded to the millisecond.
fn clock(secs: f64, hours: bool) -> String {
    let ms = (secs.max(0.0) * 1000.0).round() as u64;
    let (h, m, s, f) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    if h > 0 || hours {
        format!("{h}:{m:02}:{s:02}.{f:03}")
    } else {
        format!("{m}:{s:02}.{f:03}")
    }
}

/// A field for a tab-separated line: tabs and line breaks become spaces.
fn tsv_field(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// A CSV field, quoted (with quotes doubled) when it holds a comma, quote
/// or line break; other control characters become spaces.
fn csv_field(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    if s.contains([',', '"', '\n']) || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// A CSV field for a spreadsheet. Titles can come from setlist pages on the
/// web, and a spreadsheet runs a field starting with `=`, `+`, `-` or `@` as
/// a formula (`=HYPERLINK(...)`), so such a field starts with `'`, which
/// spreadsheets show as plain text (OWASP's advice on CSV injection).
fn spreadsheet_field(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@']) {
        csv_field(&format!("'{s}"))
    } else {
        csv_field(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;

    #[test]
    fn spreadsheet_titles_are_never_formulas() {
        assert_eq!(spreadsheet_field("=HYPERLINK(\"http://x\")"), "\"'=HYPERLINK(\"\"http://x\"\")\"");
        assert_eq!(spreadsheet_field("-> Jam"), "'-> Jam");
        assert_eq!(spreadsheet_field("Dark Star"), "Dark Star");
    }

    fn show() -> Markers {
        let s = RATE as u64;
        let marks = vec![
            Mark { frame: 0, title: "Intro".into(), ..Default::default() },
            Mark { frame: 75 * s, title: "Scarlet Begonias >".into(), ..Default::default() },
            Mark { frame: 600 * s, title: "Fire, \"on\" the Mountain".into(), ..Default::default() },
            // A set break cut out from 1:00:00 to 1:20:00.
            Mark { frame: 4800 * s, title: String::new(), cut_from: Some(3600 * s), ..Default::default() },
        ];
        let sets = [Some("Set 1".into()), Some("Set 1".into()), Some("Set 1".into()), Some("Set 2".into())];
        let trim = Trim { start: 2 * s, end: Some(5000 * s) };
        let mut m = Markers::from_marks(&marks, trim, 5100 * s, RATE, &sets);
        m.file = Some("show.wav".into());
        m.title = Some("2026-11-04 The Venue".into());
        m.performer = Some("Band".into());
        m
    }

    #[test]
    fn tracks_follow_trims_and_cut_set_breaks() {
        let m = show();
        let s = RATE as u64;
        let spans: Vec<(u64, u64)> = m.tracks.iter().map(|t| (t.start / s, t.end / s)).collect();
        assert_eq!(spans, [(2, 75), (75, 600), (600, 3600), (4800, 5000)]);
        assert_eq!(m.name(3), "Track 04");
    }

    #[test]
    fn suggestions_split_tracks_but_not_set_breaks() {
        let s = RATE as u64;
        let m = show().with_suggestions(&[300 * s, 4000 * s, 75 * s, 1]);
        assert_eq!(m.tracks.len(), 5);
        assert_eq!((m.tracks[1].end, m.tracks[2].start), (300 * s, 300 * s));
        assert!(m.tracks[2].suggested && m.tracks[2].set.as_deref() == Some("Set 1"));
        assert_eq!(m.name(2), "Track 03 (suggested)");
    }

    // The expected files below are written by hand from each program's
    // documented layout (see the module comment).

    #[test]
    fn audition() {
        let text = String::from_utf8(show().write(MarkerFormat::Audition)).unwrap();
        assert_eq!(
            text,
            "Name\tStart\tDuration\tTime Format\tType\tDescription\n\
             Intro\t0:02.000\t1:13.000\tdecimal\tCue\tSet 1\n\
             Scarlet Begonias >\t1:15.000\t8:45.000\tdecimal\tCue\tSet 1\n\
             Fire, \"on\" the Mountain\t10:00.000\t50:00.000\tdecimal\tCue\tSet 1\n\
             Track 04\t1:20:00.000\t3:20.000\tdecimal\tCue\tSet 2\n"
        );
    }

    #[test]
    fn reaper() {
        let text = String::from_utf8(show().write(MarkerFormat::Reaper)).unwrap();
        assert_eq!(
            text,
            "#,Name,Start,End,Length\n\
             R1,Intro,0:00:02.000,0:01:15.000,0:01:13.000\n\
             R2,Scarlet Begonias >,0:01:15.000,0:10:00.000,0:08:45.000\n\
             R3,\"Fire, \"\"on\"\" the Mountain\",0:10:00.000,1:00:00.000,0:50:00.000\n\
             R4,Track 04,1:20:00.000,1:23:20.000,0:03:20.000\n"
        );
    }

    #[test]
    fn audacity() {
        let text = String::from_utf8(show().write(MarkerFormat::Audacity)).unwrap();
        let first = text.lines().next().unwrap();
        assert_eq!(first, "2.000000\t75.000000\tIntro");
        assert_eq!(text.lines().last().unwrap(), "4800.000000\t5000.000000\tTrack 04");
    }

    #[test]
    fn pro_tools() {
        let text = String::from_utf8(show().write(MarkerFormat::ProTools)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "M A R K E R S  L I S T I N G");
        let cols: Vec<&str> = lines[3].split('\t').map(str::trim).collect();
        assert_eq!(cols, ["2", "0:01:15.000", "3600000", "Samples", "Scarlet Begonias >", "Set 1"]);
    }

    #[test]
    fn csv() {
        let text = String::from_utf8(show().write(MarkerFormat::Csv)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("Track,Title,Set,Start,End,Length"));
        assert_eq!(lines[1], "1,Intro,Set 1,0:00:02.000,0:01:15.000,0:01:13.000,2.000000,75.000000,96000,3600000,no");
        assert!(lines[4].starts_with("4,,Set 2,1:20:00.000,"));
    }

    #[test]
    fn cue_sheet_reads_back() {
        let text = String::from_utf8(show().write(MarkerFormat::Cue)).unwrap();
        let sheet = crate::cue::parse(&text).unwrap();
        assert_eq!(sheet.files, ["show.wav"]);
        assert_eq!(sheet.performer.as_deref(), Some("Band"));
        let starts: Vec<u64> = sheet.tracks.iter().map(|t| t.index1).collect();
        assert_eq!(starts, [0, 75 * 75, 600 * 75, 4800 * 75]);
        assert_eq!(sheet.tracks[1].title.as_deref(), Some("Scarlet Begonias >"));
    }

    /// Read the MIDI file back by its spec (SMF 1.0): header, then each
    /// event's delta time and meta event, to the marker names and times.
    #[test]
    fn midi_markers() {
        let bytes = show().write(MarkerFormat::Midi);
        assert_eq!(&bytes[..4], b"MThd");
        assert_eq!(&bytes[8..14], &[0, 0, 0, 1, 0x03, 0xC0]);
        assert_eq!(&bytes[14..18], b"MTrk");
        let len = u32::from_be_bytes(bytes[18..22].try_into().unwrap()) as usize;
        let mut p = &bytes[22..22 + len];
        assert_eq!(p.len(), len);
        let read_vlq = |p: &mut &[u8]| {
            let mut v = 0u64;
            loop {
                let b = p[0];
                *p = &p[1..];
                v = (v << 7) | (b & 0x7F) as u64;
                if b & 0x80 == 0 {
                    return v;
                }
            }
        };
        let (mut now, mut markers, mut tempo) = (0u64, Vec::new(), None);
        loop {
            now += read_vlq(&mut p);
            assert_eq!(p[0], 0xFF);
            let kind = p[1];
            p = &p[2..];
            let n = read_vlq(&mut p) as usize;
            let data = &p[..n];
            p = &p[n..];
            match kind {
                0x51 => tempo = Some(data.to_vec()),
                0x06 => markers.push((now as f64 / 1920.0, String::from_utf8(data.to_vec()).unwrap())),
                0x2F => break,
                _ => {}
            }
        }
        assert!(p.is_empty());
        assert_eq!(tempo.as_deref(), Some(&[0x07, 0xA1, 0x20][..]));
        assert_eq!(markers[0], (2.0, "Intro".into()));
        assert_eq!(markers[3], (4800.0, "Track 04".into()));
        assert_eq!(now as f64 / 1920.0, 5000.0);
    }

    /// A project edited by hand can trim the start past the first split, so
    /// the first track starts after the second. The MIDI file still reads:
    /// the second marker goes at the first's time, not back in time.
    #[test]
    fn midi_markers_never_go_back_in_time() {
        let s = RATE as u64;
        let marks = [Mark::at(0), Mark::at(10 * s)];
        let m = Markers::from_marks(&marks, Trim { start: 20 * s, end: None }, 60 * s, RATE, &[]);
        let bytes = m.write(MarkerFormat::Midi);
        let len = u32::from_be_bytes(bytes[18..22].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 22 + len);
        // The second marker's delta is 0, not a wrapped-around huge number.
        let second = bytes.windows(4).filter(|w| w[1..3] == [0xFF, 0x06]).nth(1).unwrap();
        assert_eq!(second[0], 0);
    }

    #[test]
    fn small_pieces() {
        let mut v = Vec::new();
        vlq(&mut v, 0x0FFF_FFFF);
        assert_eq!(v, [0xFF, 0xFF, 0xFF, 0x7F]);
        v.clear();
        vlq(&mut v, 0x80);
        assert_eq!(v, [0x81, 0x00]);
        assert_eq!(clock(3599.9996, false), "1:00:00.000");
        assert_eq!(clock(59.25, false), "0:59.250");
        assert_eq!(csv_field(" a"), "\" a\"");
        assert_eq!("Logic Pro".parse::<MarkerFormat>(), Ok(MarkerFormat::Midi));
        assert!("wav".parse::<MarkerFormat>().is_err());
    }
}
