//! The Editor tab: a CD Wave Editor-style view of one recording, with
//! playback, the processing, split points (track markers) and cue sheets.
//!
//! A recording can be several files: each track holds one or more files
//! end to end (a recorder that started a new file at its size limit) and
//! tracks play side by side. Nothing here changes a file: Render writes new
//! ones from what is set up here.
//!
//! Trims and fades are set by dragging on the waveform too: a bracket at
//! each end of the show trims off its head or tail, and small square
//! handles beside each split (and inside each trim) set how long a track,
//! or the show, fades in and out. They are drawn as gain curves over the
//! lanes and carried out by Render ([`taper_core::render::Edit`]).
//!
//! A set break left running between two splits can be cut out the same
//! way: the track between them becomes a darkened stretch with a bracket
//! at its start ([`Mark::cut_from`]), which Render reads past and never
//! writes. And a recording holding more than one band's set can be split
//! into separate shows, each a project of its own (see `divide`).

mod clipscan;
mod divide;
mod levels;
pub(crate) mod meter;
mod peaks;
mod player;
mod prefs;
mod scrub;
mod source;

use crate::pick::FilterExt;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};

use super::*;
use clipscan::ClipJob;
pub(crate) use divide::{DivideForm, Divided};
use eframe::egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, Vec2};
use levels::LevelJob;
use meter::{Meter, CLIP_RED};
use peaks::PeakJob;
use player::Player;
pub use prefs::Prefs;
use source::SeekSource;
use taper_core::cue::{self, CueTrack};
use taper_core::effects::ProcessOptions;
use taper_core::markers::{MarkerFormat, Markers};
use taper_core::recenter::{Recenter, Status, MAX_CORRECTION_DB};
use taper_core::silence::{self, Gap, GapSettings};
use taper_core::PcmFormat;

/// A track start (the first is always at frame 0), and the recording:
/// tracks side by side, each one or more files end to end, and the
/// channels picked from them. Both are saved in project files as they are.
pub(crate) use taper_core::project::{Mark, PlannedTrack, Recording, Trim};

/// Open a recording for playing and drawing.
pub(crate) fn open_recording(rec: &Recording) -> Result<SeekSource, String> {
    SeekSource::open_layout(&rec.layout, rec.channels.as_deref())
}

/// A file being dragged between the recording's tracks.
#[derive(Clone, Copy)]
struct DragFile {
    track: usize,
    index: usize,
}

/// What opening a recording in the background found.
struct Opened {
    format: PcmFormat,
    frames: u64,
    joins: Vec<u64>,
    markers: Vec<(u64, String)>,
}

/// Open `rec` and measure it (on a background thread: see [`EditorState::load`]).
fn open_and_measure(rec: &Recording) -> Result<Opened, String> {
    let src = open_recording(rec)?;
    let joins = rec.layout.iter().flat_map(|t| taper_core::layout::part_starts(t).unwrap_or_default()).collect();
    // Marks the recorder placed (its mark button), across the first track's files.
    let markers = rec
        .layout
        .first()
        .and_then(|t| taper_core::bwf::RecorderMeta::read_joined(t).ok().flatten())
        .map(|m| m.markers.into_iter().map(|k| (k.frame, k.label)).collect())
        .unwrap_or_default();
    Ok(Opened { format: src.format, frames: src.frames, joins, markers })
}

struct Loaded {
    rec: Recording,
    format: PcmFormat,
    frames: u64,
    peaks: PeakJob,
    /// Clipping found in the recording (filled in the background).
    clips: ClipJob,
    /// Where a track's next file starts (frames), for the join lines.
    joins: Vec<u64>,
    /// The levels Find gaps works from, read the first time it's asked.
    levels: Option<LevelJob>,
    /// Marks the recorder placed (frame, label), offered as splits.
    markers: Vec<(u64, String)>,
}

/// A change to the split names from a split's menu.
enum NameOp {
    Insert,
    Remove,
    Set(String),
}

/// Names tapers give tracks that aren't songs, offered in each split's menu.
const EXTRA_NAMES: [&str; 7] = ["Intro", "Crowd", "Banter", "Tuning", "Story", "Encore Break", "Outro"];

/// Put `songs` on the splits from `from` on, in order. Splits past the
/// last song keep their names. Returns how many songs found a split.
fn fill_titles(marks: &mut [Mark], from: usize, songs: &[String]) -> usize {
    let mut placed = 0;
    for (m, song) in marks.iter_mut().skip(from).zip(songs) {
        m.title = song.clone();
        placed += 1;
    }
    placed
}

/// Make room for a name at split `at`: its name and every later one move
/// down a split. Returns the last name if it had nowhere to go.
fn insert_title(marks: &mut [Mark], at: usize) -> Option<String> {
    if at >= marks.len() {
        return None;
    }
    let last = std::mem::take(&mut marks.last_mut()?.title);
    for i in (at + 1..marks.len()).rev() {
        marks[i].title = std::mem::take(&mut marks[i - 1].title);
    }
    (!last.trim().is_empty()).then_some(last)
}

/// Take split `at`'s name out: every later name moves up a split, and the
/// last split is left without one.
fn remove_title(marks: &mut [Mark], at: usize) {
    for i in at..marks.len().saturating_sub(1) {
        marks[i].title = std::mem::take(&mut marks[i + 1].title);
    }
    if let Some(m) = marks.get_mut(at.max(marks.len().saturating_sub(1))) {
        m.title.clear();
    }
}

/// Put `titles` on the splits from `at` on, in order, moving the names
/// already there down to make room. Returns the names pushed off the last
/// split (empty ones left out).
fn shift_in_titles(marks: &mut [Mark], at: usize, titles: &[String]) -> Vec<String> {
    if at >= marks.len() {
        return titles.iter().filter(|t| !t.trim().is_empty()).cloned().collect();
    }
    let mut names: Vec<String> = titles.to_vec();
    names.extend(marks[at..].iter_mut().map(|m| std::mem::take(&mut m.title)));
    let mut names = names.into_iter();
    for m in &mut marks[at..] {
        m.title = names.next().unwrap_or_default();
    }
    names.filter(|t| !t.trim().is_empty()).collect()
}

/// After a named split is deleted, its name has gone with it, and the
/// names after it no longer line up with the setlist. This is the offer
/// to put it back in order (see [`EditorState::keep_names_in_order`]).
/// Deleting splits next to each other adds to one offer, so deleting two
/// false splits in a row is set right with one click.
#[derive(Clone, Debug)]
struct NameOffer {
    /// The split the names go back on (0-based).
    at: usize,
    /// The deleted splits' names, in their order in the show.
    titles: Vec<String>,
    /// The splits as the last delete left them: any other change to them
    /// (Undo, a typed name, a moved split) takes the offer away.
    after: Vec<Mark>,
}

/// A song under Not on a split yet was clicked: it becomes the selected
/// split's name (the name it replaces goes back under Not on a split yet),
/// and the next split is selected, so clicking the songs in order names the
/// splits in order, as a CD ripper's track list does.
fn name_split(ed: &mut EditorState, song: String) {
    let Some(i) = ed.selected.filter(|&i| i < ed.marks.len()) else {
        ed.message = "Click a split's name (or its number) first, then the song".into();
        return;
    };
    ed.checkpoint();
    ed.marks[i].title = song;
    ed.message = format!("Named split {:02} \"{}\"", i + 1, ed.marks[i].title);
    if i + 1 < ed.marks.len() {
        ed.selected = Some(i + 1);
        ed.message += &format!("; the next song you click goes on split {:02}", i + 2);
    }
}

/// Setlist songs that no split is named after.
fn unplaced(songs: &[String], marks: &[Mark]) -> Vec<String> {
    let key = |s: &str| s.trim().trim_end_matches('>').trim().to_lowercase();
    let mut used: Vec<String> = marks.iter().map(|m| key(&m.title)).collect();
    let mut out = Vec::new();
    for s in songs {
        // A song played twice needs two splits.
        match used.iter().position(|u| *u == key(s)) {
            Some(i) => {
                used.swap_remove(i);
            }
            None => out.push(s.clone()),
        }
    }
    out
}

/// The show's fade in and out. They belong to the processing panel (where
/// they can be typed in), but are dragged on the waveform and undone with
/// the splits, so the editor keeps a copy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ShowFades {
    in_on: bool,
    fade_in: f64,
    out_on: bool,
    fade_out: f64,
}

impl ShowFades {
    fn of(p: &crate::processing::ProcessState) -> ShowFades {
        ShowFades { in_on: p.fade_in_on, fade_in: p.fade_in, out_on: p.fade_out_on, fade_out: p.fade_out }
    }

    fn put(self, p: &mut crate::processing::ProcessState) {
        (p.fade_in_on, p.fade_in, p.fade_out_on, p.fade_out) = (self.in_on, self.fade_in, self.out_on, self.fade_out);
    }

    /// The fade in's length in seconds (0 when it's off).
    fn fade_in(&self) -> f64 {
        if self.in_on {
            self.fade_in
        } else {
            0.0
        }
    }

    fn fade_out(&self) -> f64 {
        if self.out_on {
            self.fade_out
        } else {
            0.0
        }
    }

    /// Set the fade in from a drag: 0 turns it off (keeping the length it
    /// had, for the panel's tick box).
    fn set_in(&mut self, secs: f64) {
        self.in_on = secs > 0.0;
        if self.in_on {
            self.fade_in = secs;
        }
    }

    fn set_out(&mut self, secs: f64) {
        self.out_on = secs > 0.0;
        if self.out_on {
            self.fade_out = secs;
        }
    }
}

/// What undo takes back: the splits (with their names and fades), the
/// trims and the show's fades.
#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    marks: Vec<Mark>,
    trim: Trim,
    show: ShowFades,
}

/// Something on the waveform that is dragged to trim or fade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    /// The show's trimmed start and end (brackets).
    TrimStart,
    TrimEnd,
    /// The show's fade in and out (squares just inside the trims).
    ShowIn,
    ShowOut,
    /// A track's own fade in and fade out (squares beside its splits).
    TrackIn(usize),
    TrackOut(usize),
    /// Where the set break cut out before split `i` starts (a bracket;
    /// the split is where it ends).
    CutStart(usize),
}

/// The longest show fade the processing panel takes, seconds.
const MAX_SHOW_FADE: f64 = 120.0;

/// Samples for a close-up view, read in the background.
struct Detail {
    start: u64,
    channels: usize,
    samples: Vec<f32>,
}

impl Detail {
    fn frames(&self) -> u64 {
        (self.samples.len() / self.channels.max(1)) as u64
    }
}

pub(crate) struct EditorState {
    /// The recording to show (what is open is `file`, when it opened).
    rec: Recording,
    file: Option<Loaded>,
    /// The recording being opened in the background, and where the answer comes.
    opening: Option<(Recording, Receiver<Result<Opened, String>>)>,
    /// A recording just opened: its first file, for Show info to fill in
    /// empty details from its tags.
    pub(crate) opened: Option<PathBuf>,
    /// A cue sheet's album title and performer, for Show info.
    pub(crate) cue_show: Option<(Option<String>, Option<String>)>,
    /// First frame at the left edge, and frames per pixel.
    view_start: f64,
    fpp: f64,
    cursor: u64,
    pub(crate) marks: Vec<Mark>,
    /// The head and tail trimmed off the show.
    pub(crate) trim: Trim,
    /// The show's fades, as the processing panel has them this frame.
    show_fades: ShowFades,
    selected: Option<usize>,
    dragging: Option<usize>,
    /// A trim or fade handle being dragged.
    dragging_handle: Option<Handle>,
    /// The view is being grabbed and moved with the right or middle button.
    panning: bool,
    /// Fit the view to the waveform's width the next time it's drawn: a
    /// recording opened before the waveform's width was known.
    fit_pending: bool,
    /// The view was moved by hand while playing: don't pull it back to the
    /// playhead until the playhead comes into view again.
    follow_paused: bool,
    pub(crate) snap: bool,
    audition: bool,
    player: Option<Player>,
    /// Scrubbing (the playhead is being dragged, with Scrub on), and
    /// whether it was playing when grabbed, to play on when let go.
    scrub_resume: Option<bool>,
    meter: Meter,
    options_key: String,
    detail: Option<Detail>,
    detail_rx: Option<Receiver<Detail>>,
    detail_want: Option<(u64, u64)>,
    pub(crate) message: String,
    last_width: f32,
    /// Where the waveform was drawn last frame (for the guide's pictures).
    wave_rect: Rect,
    /// The waveform's id, last frame: with the keyboard focus on it, the
    /// Editor's keys still work (see the keys below).
    wave_id: Option<egui::Id>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// Find gaps: sensitivity (1-10), shortest gap and shortest track
    /// (seconds), and whether to suggest only as many as the setlist has.
    gap_sens: f64,
    gap_secs: f64,
    gap_track_secs: f64,
    gap_setlist: bool,
    /// Find gaps was pressed and waits for the levels to be read.
    finding: bool,
    /// Suggested splits, for you to hear and accept or dismiss; and the one
    /// you're on.
    suggestions: Vec<Gap>,
    suggested: Option<usize>,
    /// Labels of suggestions that are recorder marks, by frame.
    marker_labels: Vec<(u64, String)>,
    /// Export markers… writes the suggested splits too.
    pub(crate) export_suggested: bool,
    /// A meter for each mixer track.
    track_meters: Vec<meter::TrackMeter>,
    /// The recording the mixer's tracks were last made for.
    pub(crate) tracks_for: Option<Recording>,
    /// The split the setlist fills from (0-based).
    fill_from: usize,
    /// After deleting a named split: the offer to keep the names in order.
    name_offer: Option<NameOffer>,
    /// Stereo recentering: on/off, and its settings (amount in percent).
    pub(crate) recenter_on: bool,
    pub(crate) rc_amount: f64,
    pub(crate) rc_response: f64,
    pub(crate) rc_bands: bool,
    pub(crate) rc_bass_on: bool,
    pub(crate) rc_bass_hz: f64,
}

impl Default for EditorState {
    fn default() -> Self {
        let rc = taper_core::project::RecenterSettings::default();
        EditorState {
            rec: Recording::default(),
            file: None,
            opened: None,
            cue_show: None,
            view_start: 0.0,
            fpp: 1000.0,
            cursor: 0,
            marks: vec![Mark::at(0)],
            trim: Trim::default(),
            show_fades: ShowFades::default(),
            selected: None,
            dragging: None,
            dragging_handle: None,
            panning: false,
            fit_pending: false,
            follow_paused: false,
            snap: true,
            audition: true,
            player: None,
            meter: Meter::default(),
            options_key: String::new(),
            scrub_resume: None,
            detail: None,
            detail_rx: None,
            detail_want: None,
            opening: None,
            message: String::new(),
            last_width: 800.0,
            wave_rect: Rect::NOTHING,
            wave_id: None,
            undo: Vec::new(),
            redo: Vec::new(),
            gap_sens: silence::DEFAULT_SENSITIVITY,
            gap_secs: GapSettings::default().min_gap_secs,
            gap_track_secs: GapSettings::default().min_track_secs,
            gap_setlist: true,
            finding: false,
            suggestions: Vec::new(),
            suggested: None,
            marker_labels: Vec::new(),
            export_suggested: true,
            track_meters: Vec::new(),
            tracks_for: None,
            fill_from: 0,
            name_offer: None,
            recenter_on: rc.on,
            rc_amount: rc.amount,
            rc_response: rc.response,
            rc_bands: rc.bands,
            rc_bass_on: rc.mono_bass_on,
            rc_bass_hz: rc.mono_bass_hz,
        }
    }
}

/// `h:mm:ss.cc` or `m:ss.cc`.
fn clock(frame: u64, rate: u32) -> String {
    let rate = rate.max(1) as u64;
    let cs = frame * 100 / rate;
    let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{c:02}")
    } else {
        format!("{m}:{s:02}.{c:02}")
    }
}

/// A dragged fade length, to a hundredth of a second.
fn round_fade(secs: f64) -> f64 {
    (secs * 100.0).round() / 100.0
}

/// Frames of one CD frame (1/75 s), the unit of cue sheets.
fn cd_frame(rate: u32) -> f64 {
    rate as f64 / 75.0
}

fn from_cd_frames(cd: u64, rate: u32) -> u64 {
    (cd as f64 * cd_frame(rate)).round() as u64
}

/// The settings live playback uses, and a key that changes when they do.
/// Recentering comes from the editor itself, whatever `o` says.
fn preview_options(o: &ProcessOptions, recenter: Option<Recenter>) -> (ProcessOptions, String) {
    let p = ProcessOptions {
        mixer: o.mixer.clone(),
        recenter,
        width: o.width,
        eq: o.eq.clone(),
        gain_db: o.gain_db,
        plugins: o.plugins.clone(),
        ..Default::default()
    };
    let key = format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}",
        p.channels, p.mixer, p.recenter, p.width, p.eq, p.gain_db, p.plugins
    );
    (p, key)
}

impl EditorState {
    /// The recentering settings, when it's turned on.
    pub(crate) fn recenter_settings(&self) -> Option<Recenter> {
        taper_core::project::RecenterSettings::from(self).settings()
    }

    fn snap_frame(&self, frame: f64, rate: u32) -> u64 {
        let f = frame.max(0.0);
        if self.snap {
            let unit = cd_frame(rate);
            ((f / unit).round() * unit).round() as u64
        } else {
            f.round() as u64
        }
    }

    fn position(&self) -> u64 {
        self.player.as_ref().filter(|p| p.is_playing()).map_or(self.cursor, |p| p.position())
    }

    fn fit(&mut self, width: f32) {
        if let Some(f) = &self.file {
            self.view_start = 0.0;
            self.fpp = (f.frames as f64 / width.max(1.0) as f64).max(0.01);
        }
    }

    fn clamp_view(&mut self, width: f32) {
        let Some(f) = &self.file else { return };
        let max_fpp = (f.frames as f64 / width.max(1.0) as f64).max(0.01);
        self.fpp = self.fpp.clamp(0.01, max_fpp);
        let span = self.fpp * width as f64;
        self.view_start = self.view_start.clamp(0.0, (f.frames as f64 - span).max(0.0));
    }

    fn zoom(&mut self, factor: f64, anchor_x: f32, width: f32) {
        let at = self.view_start + anchor_x as f64 * self.fpp;
        self.fpp *= factor;
        self.clamp_view(width);
        self.view_start = at - anchor_x as f64 * self.fpp;
        self.clamp_view(width);
    }

    /// Where the Zoom buttons and keys zoom around, in pixels from the
    /// waveform's left edge: the playhead when it's in view (click where you
    /// want a closer look, then zoom), otherwise the middle of the view.
    fn zoom_anchor(&self, width: f32) -> f32 {
        let x = ((self.position() as f64 - self.view_start) / self.fpp) as f32;
        if (0.0..=width).contains(&x) {
            x
        } else {
            width / 2.0
        }
    }

    /// Move the view by `screens` widths (negative: back in time), as Page
    /// Up / Page Down do. A tenth of a screen overlaps, to keep your place.
    fn pan_screens(&mut self, screens: f64, width: f32) {
        self.pan_by(screens * 0.9 * self.fpp * width as f64, width);
    }

    /// Move the view by `frames` (negative: back in time), by hand.
    fn pan_by(&mut self, frames: f64, width: f32) {
        self.view_start += frames;
        self.clamp_view(width);
        self.follow_paused = true;
    }

    fn seek(&mut self, frame: u64) {
        self.cursor = frame;
        if let Some(p) = &self.player {
            p.seek(frame);
        }
    }

    fn sort_marks(&mut self) {
        let sel = self.selected.map(|i| self.marks[i].frame);
        self.marks.sort_by_key(|m| m.frame);
        self.selected = sel.and_then(|f| self.marks.iter().position(|m| m.frame == f));
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { marks: self.marks.clone(), trim: self.trim, show: self.show_fades }
    }

    fn restore(&mut self, s: Snapshot) {
        self.marks = s.marks;
        self.trim = s.trim;
        self.show_fades = s.show;
        self.selected = None;
    }

    /// Remember the splits, trims and fades before a change, for undo.
    pub(crate) fn checkpoint(&mut self) {
        self.undo.push(self.snapshot());
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub(crate) fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(s);
        }
    }

    fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(s);
        }
    }

    /// Where the show ends: the trimmed end, or the recording's.
    fn show_end(&self) -> u64 {
        self.file.as_ref().map_or(0, |f| self.trim.end_in(f.frames))
    }

    /// Where track `i` starts and ends (frames), after the trims and
    /// before a set break cut out after it.
    fn track_span(&self, i: usize) -> (u64, u64) {
        let start = if i == 0 { self.marks[0].frame.max(self.trim.start) } else { self.marks[i].frame };
        let end = self.marks.get(i + 1).map_or(self.show_end(), Mark::end_of_previous);
        (start, end.max(start))
    }

    /// How far split `i` may move: between its neighbours (or the trims,
    /// or the set breaks cut out on either side), a CD frame clear of each.
    fn split_range(&self, i: usize, rate: u32) -> (f64, f64) {
        let unit = cd_frame(rate);
        let before = match self.marks[i].cut_from {
            Some(c) => c,
            None if i == 1 => self.marks[0].frame.max(self.trim.start),
            None => self.marks[i - 1].frame,
        };
        let after = self.marks.get(i + 1).map_or(self.show_end(), Mark::end_of_previous);
        let lo = before as f64 + unit;
        (lo, (after as f64 - unit).max(lo))
    }

    /// The set breaks cut out: (split, where the cut starts, where it ends).
    fn cuts(&self) -> Vec<(usize, u64, u64)> {
        self.marks.iter().enumerate().filter_map(|(i, m)| m.cut_from.map(|c| (i, c, m.frame))).collect()
    }

    /// The split whose cut-out set break `frame` is in, if any.
    fn cut_at(&self, frame: u64) -> Option<usize> {
        self.cuts().into_iter().find(|&(_, a, b)| frame >= a && frame < b).map(|(i, _, _)| i)
    }

    /// Cut out track `i` as a set break: Render leaves it out, the track
    /// before ends where it started, and the track after starts where it
    /// ended. Not the first or last track: those are what the trims are for.
    pub(crate) fn cut_track(&mut self, i: usize) {
        let n = self.marks.len();
        if i == 0 || i + 1 >= n {
            self.message = if n < 3 {
                "To cut out a set break, put a split where it starts and one where it ends, then put the \
                 playhead between them."
                    .into()
            } else if i == 0 {
                "That's the first track: use Trim start ([) to leave out the head.".into()
            } else {
                "That's the last track: use Trim end (]) to leave out the tail.".into()
            };
            return;
        }
        self.checkpoint();
        let gone = self.marks.remove(i);
        // A set break already cut out just before it grows to take this one.
        let from = gone.cut_from.unwrap_or(gone.frame);
        self.marks[i].cut_from = Some(from);
        self.selected = None;
        self.name_offer = None;
        let rate = self.file.as_ref().map_or(44100, |f| f.format.sample_rate);
        let what = format!("Cut out the set break from {} to {}", clock(from, rate), clock(self.marks[i].frame, rate));
        self.message = match gone.title.trim() {
            "" => format!("{what}; Render leaves it out"),
            t => format!("{what}, and its name \"{t}\" with it; Render leaves it out"),
        };
    }

    /// "Cut set break" (B): put back the set break the playhead is in, or
    /// cut out the track it's in.
    pub(crate) fn cut_or_restore_at_playhead(&mut self) {
        let at = self.position();
        if let Some(i) = self.cut_at(at) {
            self.restore_cut(i);
        } else if !self.marks.is_empty() {
            let i = (0..self.marks.len()).rev().find(|&i| self.marks[i].frame <= at).unwrap_or(0);
            self.cut_track(i);
        }
    }

    /// Put back the set break cut out before split `i`, as a track of its own.
    pub(crate) fn restore_cut(&mut self, i: usize) {
        let Some(from) = self.marks.get(i).and_then(|m| m.cut_from) else { return };
        self.checkpoint();
        self.marks[i].cut_from = None;
        self.marks.insert(i, Mark::at(from));
        self.selected = Some(i);
        self.message = format!("Put back the set break as track {:02}", i + 1);
    }

    /// Each trim and fade handle: what it is, the edge it belongs to (a
    /// trim, or a split) and where it is now, in frames.
    fn handles(&self, rate: u32) -> Vec<(Handle, f64, f64)> {
        let Some(f) = &self.file else { return Vec::new() };
        let r = rate as f64;
        let (start, end) = (self.trim.start as f64, self.trim.end_in(f.frames) as f64);
        let mut v = vec![
            (Handle::TrimStart, start, start),
            (Handle::TrimEnd, end, end),
            (Handle::ShowIn, start, (start + self.show_fades.fade_in() * r).min(end)),
            (Handle::ShowOut, end, (end - self.show_fades.fade_out() * r).max(start)),
        ];
        for i in 1..self.marks.len() {
            let at = self.marks[i].frame as f64;
            let (a, out_at) = self.track_span(i - 1);
            let out_at = out_at as f64;
            let (_, b) = self.track_span(i);
            if let Some(c) = self.marks[i].cut_from {
                v.push((Handle::CutStart(i), c as f64, c as f64));
            }
            v.push((Handle::TrackOut(i - 1), out_at, (out_at - self.marks[i - 1].fade_out * r).max(a as f64)));
            v.push((Handle::TrackIn(i), at, (at + self.marks[i].fade_in * r).min(b as f64)));
        }
        v
    }

    /// Move `h` to `frame` (a drag), within what it may reach.
    fn drag_handle(&mut self, h: Handle, frame: f64, rate: u32) {
        let Some(total) = self.file.as_ref().map(|f| f.frames) else { return };
        let unit = cd_frame(rate);
        let r = rate as f64;
        let end = self.show_end();
        match h {
            Handle::TrimStart => {
                // Up to the first split (or the end), a CD frame short.
                let limit = self.marks.get(1).map_or(end, Mark::end_of_previous) as f64 - unit;
                self.trim.start = self.snap_frame(frame.clamp(0.0, limit.max(0.0)), rate).min(limit.max(0.0) as u64);
            }
            Handle::TrimEnd => {
                let limit = self.marks.last().map_or(0, |m| m.frame).max(self.trim.start) as f64 + unit;
                let at = self.snap_frame(frame.clamp(limit, total as f64), rate).max(limit as u64);
                self.trim.end = (at < total).then_some(at);
            }
            Handle::ShowIn => {
                let len = end.saturating_sub(self.trim.start) as f64;
                let secs = (frame - self.trim.start as f64).clamp(0.0, len) / r;
                self.show_fades.set_in(round_fade(secs.min(MAX_SHOW_FADE)));
            }
            Handle::ShowOut => {
                let len = end.saturating_sub(self.trim.start) as f64;
                let secs = (end as f64 - frame).clamp(0.0, len) / r;
                self.show_fades.set_out(round_fade(secs.min(MAX_SHOW_FADE)));
            }
            Handle::TrackIn(i) if i < self.marks.len() => {
                let (a, b) = self.track_span(i);
                self.marks[i].fade_in = round_fade((frame - a as f64).clamp(0.0, (b - a) as f64) / r);
            }
            Handle::TrackOut(i) if i < self.marks.len() => {
                let (a, b) = self.track_span(i);
                self.marks[i].fade_out = round_fade((b as f64 - frame).clamp(0.0, (b - a) as f64) / r);
            }
            Handle::CutStart(i) if i > 0 && i < self.marks.len() => {
                // Between the start of the track before and the split, a
                // CD frame clear of each.
                let lo = self.track_span(i - 1).0 as f64 + unit;
                let hi = (self.marks[i].frame as f64 - unit).max(lo);
                self.marks[i].cut_from = Some(self.snap_frame(frame.clamp(lo, hi), rate).clamp(lo as u64, hi as u64));
            }
            _ => {}
        }
    }

    /// Put `h` back where it starts: no trim, or no fade (a double-click).
    fn reset_handle(&mut self, h: Handle) {
        match h {
            Handle::TrimStart => self.trim.start = 0,
            Handle::TrimEnd => self.trim.end = None,
            Handle::ShowIn => self.show_fades.set_in(0.0),
            Handle::ShowOut => self.show_fades.set_out(0.0),
            Handle::TrackIn(i) => self.marks.get_mut(i).into_iter().for_each(|m| m.fade_in = 0.0),
            Handle::TrackOut(i) => self.marks.get_mut(i).into_iter().for_each(|m| m.fade_out = 0.0),
            Handle::CutStart(i) => {
                // `restore_cut` keeps its own undo step; the double-click
                // has already made one.
                if self.undo.last() == Some(&self.snapshot()) {
                    self.undo.pop();
                }
                self.restore_cut(i)
            }
        }
    }

    /// Trim the head or tail at `frame` (the playhead), when it leaves
    /// every split inside the show.
    fn trim_at(&mut self, start: bool, frame: u64, rate: u32) {
        let Some(total) = self.file.as_ref().map(|f| f.frames) else { return };
        let frame = self.snap_frame(frame as f64, rate);
        let ok = if start {
            frame < self.marks.get(1).map_or(self.show_end(), Mark::end_of_previous)
        } else {
            frame > self.marks.last().map_or(0, |m| m.frame).max(self.trim.start)
        };
        if !ok {
            self.message = format!(
                "Can't trim the {} there: it would cut off a split. Move or delete the split first.",
                if start { "start" } else { "end" }
            );
            return;
        }
        self.checkpoint();
        if start {
            self.trim.start = frame;
        } else {
            self.trim.end = (frame < total).then_some(frame);
        }
    }

    fn add_mark(&mut self, frame: u64) {
        let Some(f) = &self.file else { return };
        let frame = self.snap_frame(frame as f64, f.format.sample_rate);
        if frame == 0 || frame >= f.frames || self.marks.iter().any(|m| m.frame == frame) {
            return;
        }
        if frame <= self.trim.start || frame >= self.trim.end_in(f.frames) {
            self.message = "That's in the trimmed part, which Render leaves out: move the trim first.".into();
            return;
        }
        if self.cuts().iter().any(|&(_, a, b)| frame >= a && frame <= b) {
            self.message = "That's in a set break that's cut out: put it back first (double-click its bracket).".into();
            return;
        }
        self.checkpoint();
        self.marks.push(Mark::at(frame));
        self.selected = Some(self.marks.len() - 1);
        self.sort_marks();
    }

    fn delete_selected(&mut self) {
        if let Some(i) = self.selected.take() {
            if i > 0 && i < self.marks.len() {
                self.checkpoint();
                // The track's title and fade in go with it; the previous
                // track runs on, and fades out where this one did. A set
                // break cut out before it goes too: the track runs on
                // through it.
                let gone = self.marks.remove(i);
                self.marks[i - 1].fade_out = gone.fade_out;
                self.offer_names_in_order(i, gone.title);
                if gone.cut_from.is_some() {
                    self.message += ", and the set break cut out before it is back in the track before";
                }
            }
        }
    }

    /// After deleting split `at` (0-based), named `title`: say so, and
    /// offer to keep the names in order (DAWs keep a marker's name with
    /// it, which is the default here too; a setlist runs in order, so the
    /// offer is one click away rather than a question asked every time).
    fn offer_names_in_order(&mut self, at: usize, title: String) {
        // The last delete's offer, if nothing has changed since.
        let prior = self.name_offer.take().filter(|o| o.after == self.marks_before_last_delete());
        let has_name = !title.trim().is_empty();
        let mut offer = match prior {
            // The split right where the names would go back: its name
            // comes after the ones already waiting.
            Some(mut o) if o.at == at => {
                if has_name {
                    o.titles.push(title.clone());
                }
                o
            }
            // The split just before it: its name comes first.
            Some(mut o) if o.at == at + 1 => {
                if has_name {
                    o.titles.insert(0, title.clone());
                }
                o.at = at;
                o
            }
            _ if has_name => NameOffer { at, titles: vec![title.clone()], after: Vec::new() },
            _ => {
                self.message = format!("Deleted split {:02}", at + 1);
                return;
            }
        };
        offer.after = self.marks.clone();
        self.message = if has_name {
            format!("Deleted split {:02} and its name \"{}\"", at + 1, title.trim())
        } else {
            format!("Deleted split {:02}", at + 1)
        };
        self.name_offer = (!offer.titles.is_empty() && at < self.marks.len()).then_some(offer);
    }

    /// The splits as they were before the last change: the top of the
    /// undo list (each delete checkpoints first).
    fn marks_before_last_delete(&self) -> Vec<Mark> {
        self.undo.last().map(|s| s.marks.clone()).unwrap_or_default()
    }

    /// The offer to keep the names in order, while it still applies.
    fn name_offer(&self) -> Option<&NameOffer> {
        self.name_offer.as_ref().filter(|o| o.after == self.marks)
    }

    /// Put the deleted splits' names back on the split after them, moving
    /// the later names down, so the names keep the setlist's order.
    fn keep_names_in_order(&mut self) {
        let Some(o) = self.name_offer().cloned() else { return };
        self.name_offer = None;
        self.checkpoint();
        let lost = shift_in_titles(&mut self.marks, o.at, &o.titles);
        self.message = match lost.as_slice() {
            [] => format!("Moved the names down from split {:02}", o.at + 1),
            [one] => format!(
                "Moved the names down from split {:02}; \"{one}\" fell off the last split: add a split for it",
                o.at + 1
            ),
            many => format!(
                "Moved the names down from split {:02}; {} names fell off the last split: add splits for them",
                o.at + 1,
                many.len()
            ),
        };
    }

    /// The recording the editor shows (or will, once it opens).
    pub(crate) fn recording(&self) -> &Recording {
        &self.rec
    }

    /// How many splits don't start on a CD sector boundary (every 1/75
    /// second: 588 samples at 44.1 kHz).
    pub(crate) fn marks_off_cd(&self) -> usize {
        let Some(rate) = self.source_format().map(|f| f.sample_rate) else { return 0 };
        let unit = cd_frame(rate);
        self.marks.iter().filter(|m| ((m.frame as f64 / unit).round() * unit).round() as u64 != m.frame).count()
    }

    /// Moves every split to the nearest CD sector boundary and turns on
    /// Snap to CD frames, as one step Undo takes back.
    pub(crate) fn snap_marks_to_cd(&mut self) {
        let Some(rate) = self.source_format().map(|f| f.sample_rate) else { return };
        self.checkpoint();
        self.snap = true;
        let frames: Vec<u64> = self.marks.iter().map(|m| self.snap_frame(m.frame as f64, rate)).collect();
        for (m, f) in self.marks.iter_mut().zip(frames) {
            m.frame = f;
        }
        self.message = "Splits moved to CD sector boundaries".into();
    }

    /// What the clipping check found in the open recording: (clipped
    /// samples, true peak in dBTP). `None` until the check has finished.
    pub(crate) fn clip_summary(&self) -> Option<(u64, f64)> {
        let f = self.file.as_ref()?;
        let res = f.clips.result.lock().unwrap_or_else(|e| e.into_inner());
        match res.as_ref() {
            Some(Ok(r)) => Some((r.clipped_samples(), taper_core::dsp::to_db(r.true_peak()))),
            _ => None,
        }
    }

    /// Show another recording, or the same files laid out differently.
    /// Splits are kept when the files are the same ones rearranged (or
    /// some added); a different recording starts over.
    pub(crate) fn set_recording(&mut self, rec: Recording) {
        let rec = rec.tidy();
        let related = rec.files().any(|f| self.rec.files().any(|g| g == f));
        self.rec = rec;
        self.file = None;
        self.opening = None;
        self.player = None;
        self.message = String::new();
        self.clear_suggestions();
        if !related {
            self.marks = vec![Mark::at(0)];
            self.trim = Trim::default();
            self.undo.clear();
            self.redo.clear();
        }
    }

    /// Open the recording. Opening reads every file's header (and decodes a
    /// Shorten file to count it), which can take a while on a slow share, so
    /// it happens on a background thread; [`poll_open`](Self::poll_open)
    /// takes the answer.
    fn load(&mut self, ctx: &egui::Context) {
        self.player = None;
        self.detail = None;
        self.detail_rx = None;
        self.detail_want = None;
        self.selected = None;
        self.file = None;
        let rec = self.rec.clone();
        let (tx, rx) = channel();
        let (r, c) = (rec.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(open_and_measure(&r));
            c.request_repaint();
        });
        self.opening = Some((rec, rx));
    }

    /// Whether the recording is being opened.
    pub(crate) fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// Take the result of [`load`](Self::load) when it is ready.
    pub(crate) fn poll_open(&mut self, ctx: &egui::Context) {
        let Some((rec, rx)) = &self.opening else { return };
        let res = match rx.try_recv() {
            Ok(res) => res,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the recording could not be opened".into()),
        };
        let rec = rec.clone();
        self.opening = None;
        if rec != self.rec {
            return;
        }
        match res {
            Ok(Opened { format, frames, joins, markers }) => {
                let peaks = PeakJob::start(rec.clone(), format.channels as usize, frames, ctx.clone());
                let clips = ClipJob::start(rec.clone(), ctx.clone());
                self.file =
                    Some(Loaded { rec: rec.clone(), format, frames, peaks, clips, joins, levels: None, markers });
                self.clear_suggestions();
                self.meter.reset();
                self.fit(self.last_width);
                self.fit_pending = true;
                self.message = String::new();
                // Splits past the end (the recording got shorter) go.
                self.marks.retain(|m| m.frame == 0 || m.frame < frames);
                // Trims past the end (or that leave nothing) go too.
                if self.trim.end.is_some_and(|e| e >= frames) {
                    self.trim.end = None;
                }
                if self.trim.start >= self.trim.end_in(frames) {
                    self.trim.start = 0;
                }
                self.cursor = self.cursor.min(frames);
                if let Some(first) = rec.first() {
                    self.opened = Some(first.clone());
                    // A cue sheet next to a one-file recording: its split points.
                    let cue_path = first.with_extension("cue");
                    if rec.files().count() == 1 && self.marks.len() == 1 && cue_path.is_file() {
                        self.import_cue(&cue_path);
                    }
                }
                // No splits yet: offer the recorder's marks.
                if self.marks.len() == 1 && self.file.as_ref().is_some_and(|f| !f.markers.is_empty()) {
                    self.suggest_markers();
                }
            }
            Err(e) => {
                self.file = None;
                self.message = format!("Can't open the recording: {e}");
            }
        }
    }

    /// The waveform is drawn in full and the clip scan is done (for the
    /// guide's pictures).
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        self.file.as_ref().is_some_and(|f| {
            f.peaks.finished.load(std::sync::atomic::Ordering::Relaxed)
                && f.clips.result.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        }) && !self.finding
    }

    /// The first frame in view, frames per pixel and where the waveform is
    /// drawn (for the tests).
    #[cfg(test)]
    pub(crate) fn view(&self) -> (f64, f64, Rect) {
        (self.view_start, self.fpp, self.wave_rect)
    }

    /// Where the playhead is, in frames (for the tests).
    #[cfg(test)]
    pub(crate) fn playhead(&self) -> u64 {
        self.position()
    }

    /// Put the playhead at `frame` (for the tests).
    #[cfg(test)]
    pub(crate) fn set_playhead(&mut self, frame: u64) {
        self.seek(frame);
    }

    /// The middle of a track's fade-in square, for a fade that ends at
    /// `frame` (for the guide's pictures).
    #[cfg(test)]
    pub(crate) fn fade_in_square(&self, frame: u64) -> Pos2 {
        let x = self.wave_rect.left() + ((frame as f64 - self.view_start) / self.fpp) as f32;
        handle_rect(Handle::TrackIn(0), x, self.wave_rect).map_or(Pos2::ZERO, |r| r.center())
    }

    /// How many suggested splits are waiting (for the guide's pictures).
    #[cfg(test)]
    pub(crate) fn suggestion_count(&self) -> usize {
        self.suggestions.len()
    }

    /// The audio format of the open recording (picked channels only).
    pub(crate) fn source_format(&self) -> Option<PcmFormat> {
        self.file.as_ref().map(|f| f.format)
    }

    /// Each track Render will write: title, length in seconds, set and
    /// disc break.
    pub(crate) fn planned_tracks(&self) -> Vec<PlannedTrack> {
        let rate = self.file.as_ref().map(|f| f.format.sample_rate.max(1) as f64);
        (0..self.marks.len())
            .map(|i| {
                let m = &self.marks[i];
                let seconds = rate.map_or(0.0, |r| {
                    let (a, b) = self.track_span(i);
                    (b - a) as f64 / r
                });
                PlannedTrack { title: m.title.clone(), seconds, set: m.set.clone(), new_disc: m.new_disc }
            })
            .collect()
    }

    /// The track under the cursor and how far into it the cursor is
    /// (seconds), for a note about something heard there.
    pub(crate) fn cursor_in_track(&self) -> Option<(usize, f64)> {
        let f = self.file.as_ref()?;
        if self.marks.is_empty() {
            return None;
        }
        let rate = f.format.sample_rate.max(1) as f64;
        let i = (0..self.marks.len()).rev().find(|&i| self.track_span(i).0 <= self.cursor).unwrap_or(0);
        let (a, _) = self.track_span(i);
        Some((i, self.cursor.saturating_sub(a) as f64 / rate))
    }

    fn import_cue(&mut self, cue_path: &Path) {
        let Some(f) = &self.file else { return };
        let sheet = match cue::read(cue_path) {
            Ok(s) => s,
            Err(e) => {
                self.message = e.to_string();
                return;
            }
        };
        let stem = |s: &str| {
            Path::new(s.rsplit(['/', '\\']).next().unwrap_or(s))
                .file_stem()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        let ours =
            f.rec.first().and_then(|p| p.file_stem()).map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        // A multi-file sheet: only the tracks that start in this file.
        let tracks: Vec<&CueTrack> = if sheet.files.len() > 1 {
            sheet.tracks.iter().filter(|t| t.file.as_deref().map(stem).as_deref() == Some(ours.as_str())).collect()
        } else {
            sheet.tracks.iter().collect()
        };
        if tracks.is_empty() {
            self.message = format!("{} has no tracks in this file", cue_path.display());
            return;
        }
        let rate = f.format.sample_rate;
        let frames = f.frames;
        let mut marks: Vec<Mark> = tracks
            .iter()
            .map(|t| Mark {
                frame: from_cd_frames(t.index1, rate),
                // A track's own PERFORMER is left out: every track takes
                // the show's artist (the sheet's PERFORMER, below).
                title: t.title.clone().unwrap_or_default(),
                ..Default::default()
            })
            .filter(|m| m.frame < frames)
            .collect();
        // A sheet for a longer recording (or another file): leave the
        // splits as they are rather than leave none.
        if marks.is_empty() {
            self.message = format!("{}: every track starts after the end of this recording", cue_path.display());
            return;
        }
        // Anything before the first track's INDEX 01 stays with it.
        if let Some(m) = marks.first_mut() {
            m.frame = 0;
        }
        marks.dedup_by_key(|m| m.frame);
        self.checkpoint();
        self.marks = marks;
        self.selected = None;
        self.cue_show = Some((sheet.title, sheet.performer));
        self.message = format!("Loaded {} tracks from {}", self.marks.len(), cue_path.display());
    }

    /// Find gaps' settings, to save with the project.
    pub(crate) fn gap_settings(&self) -> taper_core::project::GapFinderSettings {
        taper_core::project::GapFinderSettings {
            sensitivity: self.gap_sens,
            min_gap_secs: self.gap_secs,
            min_track_secs: self.gap_track_secs,
            use_setlist: self.gap_setlist,
        }
    }

    pub(crate) fn set_gap_settings(&mut self, g: &taper_core::project::GapFinderSettings) {
        self.gap_sens = g.sensitivity.clamp(1.0, 10.0);
        self.gap_secs = g.min_gap_secs.clamp(0.5, 30.0);
        self.gap_track_secs = g.min_track_secs.clamp(4.0, 600.0);
        self.gap_setlist = g.use_setlist;
    }

    fn clear_suggestions(&mut self) {
        self.suggestions.clear();
        self.suggested = None;
        self.finding = false;
        self.marker_labels.clear();
    }

    /// Offer the marks the recorder placed (when the taper pressed its mark
    /// button) as suggested splits, to hear and accept or dismiss.
    fn suggest_markers(&mut self) {
        let Some(f) = &self.file else { return };
        let markers: Vec<(u64, String)> = f
            .markers
            .iter()
            .filter(|(fr, _)| *fr > 0 && *fr < f.frames && !self.marks.iter().any(|m| m.frame == *fr))
            .cloned()
            .collect();
        self.clear_suggestions();
        self.suggestions = markers
            .iter()
            .map(|&(fr, _)| Gap { start: fr, end: fr, split: fr, quietest_db: 0.0, bass_only: false })
            .collect();
        self.marker_labels = markers;
        self.message = match self.suggestions.len() {
            0 => "The recorder's marks are all splits already".into(),
            n => format!(
                "{n} mark{} from the recorder, the dashed lines: hear each one, then accept or dismiss it",
                if n == 1 { "" } else { "s" }
            ),
        };
        if !self.suggestions.is_empty() {
            self.go_to_suggestion(0);
        }
    }

    /// The recorder's label for a suggestion at `frame`, when it is a mark.
    fn marker_label(&self, frame: u64) -> Option<&str> {
        self.marker_labels.iter().find(|(f, _)| *f == frame).map(|(_, l)| l.as_str())
    }

    /// Find gaps: read the levels in the background (once), then suggest.
    fn find_gaps(&mut self, ctx: &egui::Context) {
        let Some(f) = &mut self.file else { return };
        if f.levels.is_none() {
            f.levels = Some(LevelJob::start(f.rec.clone(), ctx.clone()));
        }
        self.finding = true;
    }

    /// Once the levels are read, turn the gaps into suggestions. `songs` is
    /// how many songs the setlist has (0 without one).
    fn poll_gaps(&mut self, songs: usize) {
        if !self.finding {
            return;
        }
        let Some(f) = &self.file else { return };
        let Some(res) = f.levels.as_ref().and_then(LevelJob::envelope) else {
            let done = f.levels.as_ref().map_or(0, |j| j.done.load(Ordering::Relaxed));
            self.message = format!("Finding gaps: reading the show… {}%", done * 100 / f.frames.max(1));
            return;
        };
        self.finding = false;
        let env = match res {
            Ok(e) => e,
            Err(e) => {
                self.message = format!("Can't find gaps: {e}");
                return;
            }
        };
        let keep: Vec<u64> = self.marks.iter().map(|m| m.frame).collect();
        let settings = GapSettings {
            below_db: silence::sensitivity_db(self.gap_sens),
            min_gap_secs: self.gap_secs,
            min_track_secs: self.gap_track_secs,
            snap_cd: self.snap,
            max_splits: (self.gap_setlist && songs > 0).then(|| songs.saturating_sub(self.marks.len())),
        };
        let r = silence::find_gaps(&env, &settings, &keep);
        self.marker_labels.clear();
        self.suggestions = r.gaps;
        self.suggested = None;
        self.message = match self.suggestions.len() {
            0 if settings.max_splits == Some(0) => "The splits already cover every song on the setlist".into(),
            0 => "No gaps found: try a higher sensitivity or a shorter gap".into(),
            n => format!(
                "{n} suggested split{}, the dashed lines: hear each one, then accept or dismiss it",
                if n == 1 { "" } else { "s" }
            ),
        };
        if !self.suggestions.is_empty() {
            self.go_to_suggestion(0);
        }
    }

    /// Make suggestion `i` the current one and bring it into view.
    fn go_to_suggestion(&mut self, i: usize) {
        let Some(g) = self.suggestions.get(i) else { return };
        let frame = g.split;
        self.suggested = Some(i);
        self.selected = None;
        self.seek(frame);
        let span = self.fpp * self.last_width as f64;
        if (frame as f64) < self.view_start || (frame as f64) > self.view_start + span {
            self.view_start = frame as f64 - span / 2.0;
            self.clamp_view(self.last_width);
        }
    }

    /// Accept (make a split) or dismiss the current suggestion, and move on
    /// to the next.
    fn answer_suggestion(&mut self, accept: bool) {
        let Some(i) = self.suggested.filter(|&i| i < self.suggestions.len()) else { return };
        let g = self.suggestions.remove(i);
        if accept {
            self.add_mark(g.split);
        }
        self.suggested = None;
        if self.suggestions.is_empty() {
            self.message = "No suggestions left".into();
        } else {
            self.message = format!(
                "{} split; {} suggestion{} left",
                if accept { "Added the" } else { "Dismissed the" },
                self.suggestions.len(),
                if self.suggestions.len() == 1 { "" } else { "s" }
            );
            self.go_to_suggestion(i.min(self.suggestions.len() - 1));
        }
    }

    /// Accept every suggestion left, as one change (one Undo).
    fn accept_all_suggestions(&mut self) {
        let Some(f) = &self.file else { return };
        let (rate, frames) = (f.format.sample_rate, f.frames);
        let new: Vec<u64> = self
            .suggestions
            .iter()
            .map(|g| self.snap_frame(g.split as f64, rate))
            .filter(|&fr| fr > 0 && fr < frames && !self.marks.iter().any(|m| m.frame == fr))
            .collect();
        if !new.is_empty() {
            self.checkpoint();
            self.marks.extend(new.iter().map(|&fr| Mark::at(fr)));
            self.sort_marks();
        }
        self.message = format!("Added {} splits (Undo takes them back)", new.len());
        self.suggestions.clear();
        self.suggested = None;
    }

    /// The splits as markers for another editor (see
    /// [`taper_core::markers`]): the tracks Render would cut, with their
    /// titles and sets (`sets`, as the info file shows them) and, when
    /// `suggested`, the suggested splits not yet accepted.
    pub(crate) fn markers(
        &self,
        title: Option<String>,
        artist: &str,
        sets: &[Option<String>],
        suggested: bool,
    ) -> Option<Markers> {
        let f = self.file.as_ref()?;
        let rate = f.format.sample_rate;
        let mut m = Markers::from_marks(&self.marks, self.trim, f.frames, rate, sets);
        if suggested {
            let frames: Vec<u64> = self.suggestions.iter().map(|g| self.snap_frame(g.split as f64, rate)).collect();
            m = m.with_suggestions(&frames);
        }
        m.file = (f.rec.files().count() == 1)
            .then(|| f.rec.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()))
            .flatten();
        m.title = title;
        m.performer = Some(artist.trim().to_string()).filter(|s| !s.is_empty());
        Some(m)
    }

    /// Save the markers in `format`, asking where.
    fn export_markers(&mut self, markers: &Markers, format: MarkerFormat) {
        let stem = self
            .rec
            .first()
            .and_then(|p| p.file_stem())
            .map_or_else(|| "markers".to_string(), |s| s.to_string_lossy().into_owned());
        let mut d = rfd::FileDialog::new()
            .filter(format.label(), &[format.extension()])
            .set_file_name(format!("{stem}{}", format.file_suffix()));
        if let Some(dir) = self.rec.first().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        if let Some(p) = d.save_file() {
            self.message = match taper_core::util::write_file_replacing(&p, &markers.write(format)) {
                Ok(()) => format!("Wrote {} markers to {}", markers.tracks.len(), p.display()),
                Err(e) => format!("Can't write {}: {e}", p.display()),
            };
        }
    }

    /// Move the playhead to the next (or previous) clip found in the file,
    /// and bring it to the middle of the view.
    fn jump_to_clip(&mut self, forward: bool) {
        let pos = self.position();
        let Some(f) = &self.file else { return };
        let target = {
            let res = f.clips.result.lock().unwrap_or_else(|e| e.into_inner());
            let Some(Ok(r)) = res.as_ref() else { return };
            if forward { r.next_clip(pos + 1) } else { r.prev_clip(pos) }.map(|e| e.start)
        };
        let Some(frame) = target else { return };
        self.selected = None;
        self.seek(frame);
        // Centre it, so Zoom in closes in on the clip.
        let span = self.fpp * self.last_width as f64;
        self.view_start = frame as f64 - span / 2.0;
        self.clamp_view(self.last_width);
    }

    /// How close (frames) the playhead must be to a split or the show's
    /// edge to count as on it: a second while playing, as on a CD player,
    /// so a press after a few seconds of listening goes back to the start
    /// of what you're hearing and a quick second press goes further.
    fn near(&self, rate: u32) -> u64 {
        if self.player.as_ref().is_some_and(|p| p.is_playing()) {
            rate as u64
        } else {
            0
        }
    }

    /// Move the playhead to the previous or next split (Alt/Option+Left
    /// and Right), the first track's start being the start trim. It keeps
    /// playing if it was, and the split is selected, so the arrow keys
    /// nudge it, P hears it again and Delete removes it.
    fn jump_to_split(&mut self, forward: bool, rate: u32) {
        if self.file.is_none() || self.marks.is_empty() {
            return;
        }
        let pos = self.position();
        let near = self.near(rate);
        let starts: Vec<u64> = (0..self.marks.len()).map(|i| self.track_span(i).0).collect();
        let to = if forward {
            starts.iter().position(|&s| s > pos)
        } else {
            starts.iter().rposition(|&s| s + near < pos).or_else(|| (starts[0] < pos).then_some(0))
        };
        let Some(i) = to else { return };
        self.selected = (i > 0).then_some(i);
        self.seek(starts[i]);
        self.reveal(starts[i]);
    }

    /// Move the playhead to the show's start or end (Home / End, or
    /// Cmd+Left / Right on a Mac and Ctrl+Left / Right elsewhere): the
    /// trims when the show is trimmed. Pressed again there, it goes on to
    /// the recording's own start or end, to hear what's trimmed off.
    fn go_to_edge(&mut self, end: bool, rate: u32) {
        let Some(total) = self.file.as_ref().map(|f| f.frames) else { return };
        let pos = self.position();
        let near = self.near(rate);
        let (show, file) = if end { (self.show_end(), total) } else { (self.trim.start, 0) };
        let to = if pos.abs_diff(show) <= near { file } else { show };
        self.seek(to);
        self.reveal(to);
    }

    /// Scroll the waveform to `frame` if it's out of view, centring it.
    fn reveal(&mut self, frame: u64) {
        let span = self.fpp * self.last_width as f64;
        let f = frame as f64;
        if f < self.view_start || f > self.view_start + span {
            self.view_start = f - span / 2.0;
            self.clamp_view(self.last_width);
        }
    }

    /// Ask for samples around the view when zoomed in past the overview's detail.
    fn want_detail(&mut self, width: f32) {
        let Some(f) = &self.file else { return };
        let bucket = f.peaks.peaks.lock().unwrap_or_else(|e| e.into_inner()).finest_bucket() as f64;
        if self.fpp >= bucket {
            return;
        }
        let span = self.fpp * width as f64;
        let start = self.view_start.max(0.0) as u64;
        let end = ((self.view_start + span).ceil() as u64).min(f.frames);
        if let Some(d) = &self.detail {
            if d.start <= start && d.start + d.frames() >= end {
                return;
            }
        }
        // Read three views' worth, at most a million frames.
        let len = ((span * 3.0) as u64).clamp(1, 1 << 20);
        let from = (start + (end - start) / 2).saturating_sub(len / 2);
        if self.detail_want == Some((from, len)) || self.detail_rx.is_some() {
            return;
        }
        self.detail_want = Some((from, len));
        let (tx, rx) = channel();
        self.detail_rx = Some(rx);
        let rec = f.rec.clone();
        std::thread::spawn(move || {
            if let Ok(mut src) = open_recording(&rec) {
                let mut samples = Vec::new();
                if src.seek(from).is_ok() && src.read(len as usize, &mut samples).is_ok() {
                    let _ = tx.send(Detail { start: from, channels: src.format.channels as usize, samples });
                }
            }
        });
    }

    fn poll_detail(&mut self) {
        if let Some(rx) = &self.detail_rx {
            match rx.try_recv() {
                Ok(d) => {
                    self.detail = Some(d);
                    self.detail_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.detail_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }
}

impl App {
    /// Opens the Files tab's recording when there is none yet, so the Editor
    /// and Render both start from what was added on the Files tab.
    pub(crate) fn ensure_recording(&mut self, ctx: &egui::Context) {
        if self.editor.rec.is_empty() && !self.files.is_empty() {
            let rec = self.recording_from_files();
            self.editor.set_recording(rec);
        }
        self.editor.poll_open(ctx);
        if self.editor.file.is_none()
            && !self.editor.is_opening()
            && self.editor.message.is_empty()
            && !self.editor.rec.is_empty()
        {
            self.editor.load(ctx);
        }
        if let Some(first) = self.editor.opened.take() {
            self.show.prefill(&first);
        }
    }

    pub(crate) fn editor_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.ensure_recording(ctx);
        if let Some((title, performer)) = self.editor.cue_show.take() {
            if let Some(t) = title {
                self.show.album = t;
            }
            if let Some(p) = performer {
                self.show.artist = p;
            }
        }
        self.show.poll_setlist();
        let mut layout = std::mem::take(&mut self.layout);
        // ---- which panes are open: a row across the top left of the tab,
        // above the panes, so the toggles are where the eye starts and stay
        // put whichever panes are open.
        ui.horizontal_wrapped(|ui| {
            ui.weak("Show:");
            layout.toggle(ui, &panes::PROCESSING, "Processing").help("editor.processing");
            layout.toggle(ui, &panes::MIXER, "Mixer").help("mixer.show");
            layout.toggle(ui, &panes::SPLITS, "Split list").help("editor.show_splits");
            layout.toggle(ui, &panes::LOG, "Log").help("app.show_log");
        });
        layout.show(ui, &panes::PROCESSING, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Processing").help("editor.processing");
                ui.weak("heard as you play; written when you render");
            });
            self.processing_panel(ui, ctx);
        });
        self.layout = layout;
        let options = self.process_options().ok();
        let profile = self.selected_profile.as_deref().and_then(|n| self.store.get(n));
        let keys = taper_core::setlists::Keys::from_profile(profile);
        let ed = &mut self.editor;
        let mix = &mut self.process;
        let show = &mut self.show;
        let layout = &mut self.layout;
        let prefs = &mut self.editor_prefs;
        // "Split into shows…" was pressed (its window opens at the end).
        let mut open_divide = false;
        // The show's fades are the panel's; dragging them on the waveform
        // (or undoing) changes this copy, which goes back at the end.
        ed.show_fades = ShowFades::of(mix);
        ed.poll_detail();
        if ed.finding {
            ed.poll_gaps(show.songs().len());
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        // ---- the recording: its tracks and their files (drag a file onto
        // another track to join it on the end)
        let mut new_rec: Option<Recording> = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Recording").help("editor.recording");
            let rec = ed.rec.clone();
            let n = rec.layout.len();
            let mut moved: Option<(DragFile, Option<usize>)> = None;
            let mut menu: Option<(DragFile, &str)> = None;
            for (ti, track) in rec.layout.iter().enumerate() {
                let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(6, 3));
                let (_, dropped) = ui.dnd_drop_zone::<DragFile, ()>(frame, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(egui::RichText::new(format!("Track {}", ti + 1)).color(crate::mixer::track_color(ti)));
                        for (fi, p) in track.iter().enumerate() {
                            if fi > 0 {
                                ui.weak("+");
                            }
                            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            let id = ui.scope_id().with(("rec-file", ti, fi));
                            let r = ui
                                .dnd_drag_source(id, DragFile { track: ti, index: fi }, |ui| {
                                    ui.add(egui::Button::new(&name).small().sense(Sense::hover()))
                                })
                                .response;
                            r.on_hover_text(format!(
                                "{}\nDrag onto another track to join it on the end, or onto \"new track\" to play it alongside. Right-click for more.",
                                p.display()
                            ))
                            .context_menu(|ui| {
                                let d = DragFile { track: ti, index: fi };
                                if fi > 0 && ui.button("Move earlier").clicked() {
                                    menu = Some((d, "earlier"));
                                    ui.close();
                                }
                                if fi + 1 < track.len() && ui.button("Move later").clicked() {
                                    menu = Some((d, "later"));
                                    ui.close();
                                }
                                if track.len() > 1 && ui.button("Move to its own track").clicked() {
                                    moved = Some((d, None));
                                    ui.close();
                                }
                                if ui.button("Take out of the recording").clicked() {
                                    menu = Some((d, "remove"));
                                    ui.close();
                                }
                            });
                        }
                    });
                });
                if let Some(d) = dropped {
                    moved = Some((*d, Some(ti)));
                }
            }
            if n > 0 {
                let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(6, 3));
                let (_, dropped) = ui.dnd_drop_zone::<DragFile, ()>(frame, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new("new track").weak()).extend());
                });
                if let Some(d) = dropped {
                    moved = Some((*d, None));
                }
            }
            if ui.button("Open…").help("editor.open").clicked() {
                if let Some(v) = rfd::FileDialog::new().filter("Audio", AUDIO_EXTENSIONS).pick_files() {
                    let mut v = v;
                    natural_sort_paths(&mut v);
                    new_rec = Some(Recording { layout: taper_core::layout::group_parts(&v), channels: None });
                }
            }
            if let Some(picked) = &rec.channels {
                let list = picked.iter().map(|c| (c + 1).to_string()).collect::<Vec<_>>();
                ui.weak(format!("channels {}", list.join(",")));
                if ui.small_button("all channels").help("editor.channels").clicked() {
                    new_rec = Some(Recording { channels: None, ..rec.clone() });
                }
            }
            let mut layout = rec.layout.clone();
            if let Some((d, to)) = moved {
                if to != Some(d.track) && d.track < layout.len() && d.index < layout[d.track].len() {
                    let f = layout[d.track].remove(d.index);
                    match to {
                        Some(t) => layout[t].push(f),
                        None => layout.push(vec![f]),
                    }
                    // Picked channels are numbered across tracks: start over.
                    new_rec = Some(Recording { layout, channels: None });
                }
            } else if let Some((d, what)) = menu {
                let t = &mut layout[d.track];
                match what {
                    "earlier" => t.swap(d.index, d.index - 1),
                    "later" => t.swap(d.index, d.index + 1),
                    _ => {
                        t.remove(d.index);
                    }
                }
                new_rec = Some(Recording { layout, channels: if what == "remove" { None } else { rec.channels.clone() } });
            }
        });
        if let Some(r) = new_rec {
            ed.set_recording(r);
            ed.load(ctx);
        }

        let Some(rate) = ed.file.as_ref().map(|f| f.format.sample_rate) else {
            ui.add_space(20.0);
            ui.label(if ed.opening.is_some() {
                "Opening the recording…"
            } else if ed.message.is_empty() {
                "Add the recording on the Files tab, or press Open…, to edit it here."
            } else {
                &ed.message
            });
            return;
        };
        let total = ed.file.as_ref().map_or(0, |f| f.frames);
        let n_ch = ed.file.as_ref().map_or(0, |f| f.format.channels as usize);
        if let Some(f) = &ed.file {
            let fm = f.format;
            ui.weak(format!(
                "{} Hz, {}-bit{}, {} ch, {}{}",
                fm.sample_rate,
                fm.bits_per_sample,
                if fm.float { " float" } else { "" },
                fm.channels,
                clock(f.frames, fm.sample_rate),
                if f.joins.is_empty() {
                    String::new()
                } else {
                    format!(
                        ", {} join{} between files (dashed lines)",
                        f.joins.len(),
                        if f.joins.len() == 1 { "" } else { "s" }
                    )
                }
            ));
            if !f.peaks.finished.load(Ordering::Relaxed) {
                let done = f.peaks.done.load(Ordering::Relaxed) as f32 / f.frames.max(1) as f32;
                ui.add(egui::ProgressBar::new(done).desired_width(160.0).text("reading"));
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            if let Some(e) = f.peaks.error.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                ui.colored_label(crate::theme::error(ui), e);
            }
        }

        // ---- the mixer's tracks are the recording's channels
        if let Some(f) = &ed.file {
            let stale = !crate::tracks::fit(&mix.tracks, n_ch);
            if stale && ed.tracks_for.as_ref() != Some(&f.rec) {
                ed.tracks_for = Some(f.rec.clone());
                crate::processing::make_tracks(mix, &f.rec);
            }
        }

        // ---- keep live playback in step with the processing
        let (popts, key) = match (&options, ed.audition) {
            (Some(o), true) => preview_options(o, ed.recenter_settings()),
            _ => preview_options(&ProcessOptions::default(), ed.recenter_settings()),
        };
        if let Some(p) = &ed.player {
            if key != ed.options_key {
                p.set_options(popts.clone());
                ed.options_key = key.clone();
            }
        }

        // ---- keys (not while a control has the keyboard focus, unless it's
        // the waveform: Tab there to use them without a mouse)
        let wave_focused = ed.wave_id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
        if !ctx.egui_wants_keyboard_input() || wave_focused {
            let (undo, redo, hear) = ctx.input(|i| {
                let z = i.modifiers.command && i.key_pressed(egui::Key::Z);
                (z && !i.modifiers.shift, z && i.modifiers.shift, i.key_pressed(egui::Key::P))
            });
            if undo {
                ed.undo();
            }
            if redo {
                ed.redo();
            }
            if hear {
                hear_split(ed, &popts, &key, ctx);
            }
            let (trim_start, trim_end) =
                ctx.input(|i| (i.key_pressed(egui::Key::OpenBracket), i.key_pressed(egui::Key::CloseBracket)));
            if trim_start || trim_end {
                let at = ed.position();
                ed.trim_at(trim_start, at, rate);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::B) && !i.modifiers.command) {
                ed.cut_or_restore_at_playhead();
            }
            let (accept, dismiss) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::X)));
            if accept {
                ed.answer_suggestion(true);
            }
            if dismiss {
                ed.answer_suggestion(false);
            }
            let (page_up, page_down, fit) = ctx.input(|i| {
                let plain = !i.modifiers.command && !i.modifiers.alt;
                (
                    i.key_pressed(egui::Key::PageUp),
                    i.key_pressed(egui::Key::PageDown),
                    plain && i.key_pressed(egui::Key::F),
                )
            });
            let (space, m, del, left, right, home, end, plus, minus, shift, next_clip, alt, cmd) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Space),
                    // S (as in most audio editors) or M adds a split.
                    (i.key_pressed(egui::Key::S) || i.key_pressed(egui::Key::M)) && !i.modifiers.command,
                    i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::Home),
                    i.key_pressed(egui::Key::End),
                    i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals),
                    i.key_pressed(egui::Key::Minus),
                    i.modifiers.shift,
                    i.key_pressed(egui::Key::C),
                    i.modifiers.alt,
                    i.modifiers.command,
                )
            });
            if next_clip {
                ed.jump_to_clip(!shift);
            }
            if space {
                // Space is play / stop, as in most recording programs; the
                // Pause button is there to pause where you are.
                if ed.player.as_ref().is_some_and(|p| p.is_playing()) {
                    stop(ed, prefs.return_on_stop);
                } else {
                    toggle_play(ed, &popts, &key, ctx);
                }
            }
            if m {
                let at = ed.position();
                ed.add_mark(at);
            }
            if del {
                ed.delete_selected();
            }
            // Alt/Option+arrows go from split to split; Cmd+arrows (Ctrl
            // off a Mac) to the show's start and end, for keyboards without
            // Home and End. Ctrl+arrows on a Mac switch Spaces, so they're
            // left alone.
            if (left || right) && alt && !cmd {
                ed.jump_to_split(right, rate);
            }
            let (home, end) = (home || (left && cmd && !alt), end || (right && cmd && !alt));
            let (left, right) = (left && !alt && !cmd, right && !alt && !cmd);
            let step = if shift { rate as f64 } else { cd_frame(rate) };
            if left || right {
                let d = if left { -step } else { step };
                match ed.selected.filter(|&i| i > 0) {
                    Some(i) => {
                        ed.checkpoint();
                        let (lo, hi) = ed.split_range(i, rate);
                        let f = (ed.marks[i].frame as f64 + d).clamp(lo, hi);
                        ed.marks[i].frame = ed.snap_frame(f, rate);
                    }
                    None => {
                        let f = (ed.position() as f64 + d).clamp(0.0, total as f64);
                        ed.seek(f as u64);
                    }
                }
            }
            if home || end {
                ed.go_to_edge(end, rate);
            }
            // Zoom and move the view without a mouse wheel: + and - zoom
            // around the playhead, Page Up / Page Down (Fn+Up / Down on a
            // Mac laptop) move a screen back or on, and F fits the show.
            let w = ed.last_width;
            if plus {
                ed.zoom(0.5, ed.zoom_anchor(w), w);
            }
            if minus {
                ed.zoom(2.0, ed.zoom_anchor(w), w);
            }
            if page_up || page_down {
                ed.pan_screens(if page_up { -1.0 } else { 1.0 }, w);
            }
            if fit {
                ed.fit(w);
            }
        }

        // ---- transport
        ui.horizontal_wrapped(|ui| {
            let playing = ed.player.as_ref().is_some_and(|p| p.is_playing());
            if ui.button("Start").help("editor.start").clicked() {
                ed.go_to_edge(false, rate);
            }
            if ui.button(if playing { "Pause" } else { "Play" }).help("editor.play").clicked() {
                toggle_play(ed, &popts, &key, ctx);
            }
            if ui.button("Stop").help("editor.stop").clicked() {
                stop(ed, prefs.return_on_stop);
            }
            ui.monospace(format!("{} / {}", clock(ed.position(), rate), clock(total, rate)));
            ui.separator();
            let w = ed.last_width;
            if ui.button("Zoom in").help("editor.zoom_in").clicked() {
                ed.zoom(0.5, ed.zoom_anchor(w), w);
            }
            if ui.button("Zoom out").help("editor.zoom_out").clicked() {
                ed.zoom(2.0, ed.zoom_anchor(w), w);
            }
            if ui.button("Fit").help("editor.fit").clicked() {
                ed.fit(w);
            }
            ui.separator();
            ui.checkbox(&mut ed.audition, "Hear the processing").help("editor.audition");
            let mut back = prefs.return_on_stop;
            if ui.checkbox(&mut back, "Return on stop").help("editor.return_on_stop").changed() {
                prefs.set_return_on_stop(back);
            }
            let mut scrub = prefs.scrub;
            if ui.checkbox(&mut scrub, "Scrub").help("editor.scrub").changed() {
                prefs.set_scrub(scrub);
            }
            if let Some(p) = &ed.player {
                ui.weak(&p.device);
                if let Some(w) = p.warning() {
                    ui.colored_label(crate::theme::warn(ui), w);
                }
            }
        });

        // ---- levels: live meters and the file's clipping
        let (now, counts) = ed.player.as_ref().map_or(([0.0; 2], [0; 2]), |p| (p.take_levels(), p.clip_counts()));
        if ed.meter.update(now, counts) {
            ctx.request_repaint();
        }
        // Each track's meter: as the track is heard, plugins included (or its
        // channel as recorded, after its level, mute and solo).
        let (levels, as_heard) = ed.player.as_ref().map(|p| p.take_channel_levels(n_ch)).unwrap_or_default();
        let any_solo = mix.tracks.iter().any(|t| t.solo);
        ed.track_meters.resize_with(mix.tracks.len(), Default::default);
        for (t, m) in mix.tracks.iter().zip(&mut ed.track_meters) {
            let heard = !t.mute && (!any_solo || t.solo);
            let raw = t.channels().map(|c| levels.get(c).copied().unwrap_or(0.0)).fold(0.0, f32::max);
            let v = match (as_heard, heard) {
                (true, _) => raw,
                (false, true) => raw * 10f32.powf(t.gain_db as f32 / 20.0),
                (false, false) => 0.0,
            };
            if m.update(v) {
                ctx.request_repaint();
            }
        }
        let mut jump = None;
        ui.horizontal_wrapped(|ui| {
            if !layout.is_open(&panes::MIXER) {
                ed.meter.show(ui, 240.0);
                ui.separator();
            }
            let Some(f) = ed.file.as_ref() else { return };
            let res = f.clips.result.lock().unwrap_or_else(|e| e.into_inner());
            match res.as_ref() {
                None => {
                    let done = f.clips.done.load(Ordering::Relaxed) as f32 / f.frames.max(1) as f32;
                    ui.add(egui::ProgressBar::new(done).desired_width(140.0).text("checking for clipping"));
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
                Some(Err(e)) => {
                    ui.colored_label(crate::theme::error(ui), format!("Can't check for clipping: {e}"));
                }
                Some(Ok(r)) => {
                    let text = format!("Recording: {}", r.verdict());
                    let label = if r.is_clipped() { ui.colored_label(CLIP_RED, text) } else { ui.label(text) };
                    label.help("editor.clips").on_hover_text(clip_details(r));
                    ui.weak(format!(
                        "peak {:+.1} dBFS, true peak {:+.1} dBTP",
                        taper_core::dsp::to_db(r.peak()),
                        taper_core::dsp::to_db(r.true_peak())
                    ));
                    if r.is_clipped() {
                        if ui.button("Previous clip").help("editor.prev_clip").clicked() {
                            jump = Some(false);
                        }
                        if ui.button("Next clip").help("editor.next_clip").clicked() {
                            jump = Some(true);
                        }
                    }
                }
            }
        });
        if let Some(forward) = jump {
            ed.jump_to_clip(forward);
        }

        // ---- stereo recentering
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut ed.recenter_on, "Recenter stereo").help("editor.recenter");
            ui.add_enabled_ui(ed.recenter_on, |ui| {
                let l = ui.label("amount");
                ui.add(egui::Slider::new(&mut ed.rc_amount, 0.0..=150.0).suffix(" %").fixed_decimals(0))
                    .labelled_by(l.id)
                    .help("editor.recenter_amount");
                let l = ui.label("reacts over");
                ui.add(
                    egui::DragValue::new(&mut ed.rc_response)
                        .range(0.1..=30.0)
                        .speed(0.05)
                        .fixed_decimals(1)
                        .suffix(" s"),
                )
                .labelled_by(l.id)
                .help("editor.recenter_response");
                ui.checkbox(&mut ed.rc_bands, "4 bands").help("editor.recenter_bands");
                ui.checkbox(&mut ed.rc_bass_on, "Mono bass below").help("editor.recenter_mono_bass");
                ui.add_enabled(
                    ed.rc_bass_on,
                    egui::DragValue::new(&mut ed.rc_bass_hz).range(20.0..=500.0).speed(1.0).suffix(" Hz"),
                )
                .accessible_name("Mono bass below, frequency")
                .help("editor.recenter_mono_bass");
            });
            if ed.recenter_on {
                ui.separator();
                let status = ed.player.as_ref().filter(|p| p.is_playing()).and_then(|p| p.recenter_status());
                lean_gauge(ui, status).help("editor.recenter_lean");
                if status.is_some() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        });

        // ---- split tools
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add split (S)").help("editor.add_split").clicked() {
                let at = ed.position();
                ed.add_mark(at);
            }
            let can_delete = ed.selected.is_some_and(|i| i > 0);
            if ui.add_enabled(can_delete, egui::Button::new("Delete split (Del)")).help("editor.delete_split").clicked()
            {
                ed.delete_selected();
            }
            if ui
                .add_enabled(ed.selected.is_some(), egui::Button::new("Hear split (P)"))
                .help("editor.hear_split")
                .clicked()
            {
                hear_split(ed, &popts, &key, ctx);
            }
            if ui.add_enabled(!ed.undo.is_empty(), egui::Button::new("Undo")).help("editor.undo").clicked() {
                ed.undo();
            }
            if ui.add_enabled(!ed.redo.is_empty(), egui::Button::new("Redo")).help("editor.redo").clicked() {
                ed.redo();
            }
            ui.checkbox(&mut ed.snap, "Snap to CD frames").help("editor.snap");
            ui.separator();
            if ui.button("Trim start ([)").help("editor.trim_start").clicked() {
                let at = ed.position();
                ed.trim_at(true, at, rate);
            }
            if ui.button("Trim end (])").help("editor.trim_end").clicked() {
                let at = ed.position();
                ed.trim_at(false, at, rate);
            }
            if ed.trim.is_set(total) && ui.button("Clear trims").help("editor.clear_trims").clicked() {
                ed.checkpoint();
                ed.trim = Trim::default();
            }
            let in_cut = ed.cut_at(ed.position()).is_some();
            let label = if in_cut { "Put back set break (B)" } else { "Cut set break (B)" };
            if ui.add_enabled(ed.file.is_some(), egui::Button::new(label)).help("editor.cut_set_break").clicked() {
                ed.cut_or_restore_at_playhead();
            }
            ui.separator();
            if ui
                .add_enabled(ed.file.is_some() && ed.marks.len() > 1, egui::Button::new("Split into shows…"))
                .help("editor.split_into_shows")
                .on_disabled_hover_text("Put a split where one band's set ends and the next begins first.")
                .clicked()
            {
                open_divide = true;
            }
            ui.separator();
            if ui.button("Import cue…").help("editor.import_cue").clicked() {
                let dir = ed.rec.first().and_then(|p| p.parent().map(Path::to_path_buf));
                let mut d = rfd::FileDialog::new().filter("Cue sheet", &["cue"]);
                if let Some(dir) = dir {
                    d = d.set_directory(dir);
                }
                if let Some(p) = d.pick_file() {
                    ed.import_cue(&p);
                }
            }
            let one_file = ed.rec.files().count() == 1;
            let mut export = None;
            // Kept on one line: at the row's end it moves to the next row
            // instead of breaking its name in two.
            let wrap = ui.style().wrap_mode;
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            let has_file = ed.file.is_some();
            ui.menu_button("Export markers…", |ui| {
                if !ed.suggestions.is_empty() {
                    ui.checkbox(&mut ed.export_suggested, "Include the suggested splits").help("editor.export_suggested");
                    ui.separator();
                }
                for format in MarkerFormat::ALL {
                    let cue = format == MarkerFormat::Cue;
                    let r = ui
                        .add_enabled(has_file && (one_file || !cue), egui::Button::new(format.label()))
                        .on_disabled_hover_text(if has_file {
                            "A cue sheet for the recording's own file needs a one-file recording. Render can write one for the tracks."
                        } else {
                            "Open a recording first."
                        });
                    if r.clicked() {
                        export = Some(format);
                        ui.close();
                    }
                }
            })
            .response
            .help("editor.export_markers");
            ui.style_mut().wrap_mode = wrap;
            if let Some(format) = export {
                let planned = ed.planned_tracks();
                let sets: Vec<Option<String>> =
                    show.info(profile, &planned, Default::default()).tracks.into_iter().map(|t| t.set).collect();
                if let Some(m) = ed.markers(show.album_title(), &show.artist, &sets, ed.export_suggested && !ed.suggestions.is_empty()) {
                    ed.export_markers(&m, format);
                }
            }
            ui.label(&ed.message);
        });
        // ---- gaps between songs: suggestions to accept or dismiss
        ui.horizontal_wrapped(|ui| {
            let ready = ed.file.is_some() && !ed.finding;
            if ui.add_enabled(ready, egui::Button::new("Find gaps")).help("editor.find_gaps").clicked() {
                ed.find_gaps(ctx);
            }
            if ed.finding {
                ui.spinner();
            }
            let marks = ed.file.as_ref().map_or(0, |f| f.markers.len());
            if marks > 0
                && ui
                    .add_enabled(ready, egui::Button::new(format!("Recorder marks ({marks})")))
                    .help("editor.recorder_marks")
                    .clicked()
            {
                ed.suggest_markers();
            }
            let l = ui.label("sensitivity");
            ui.add(egui::Slider::new(&mut ed.gap_sens, 1.0..=10.0).step_by(1.0).fixed_decimals(0))
                .labelled_by(l.id)
                .help("editor.gap_sensitivity");
            let l = ui.label("gaps of at least");
            ui.add(egui::DragValue::new(&mut ed.gap_secs).range(0.5..=30.0).speed(0.05).suffix(" s"))
                .labelled_by(l.id)
                .help("editor.gap_length");
            let l = ui.label("tracks of at least");
            ui.add(egui::DragValue::new(&mut ed.gap_track_secs).range(4.0..=600.0).speed(0.5).suffix(" s"))
                .labelled_by(l.id)
                .help("editor.gap_track");
            if !show.songs().is_empty() {
                ui.checkbox(&mut ed.gap_setlist, "as many as the setlist").help("editor.gap_setlist");
            }
        });
        if !ed.suggestions.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let n = ed.suggestions.len();
                let cur = ed.suggested.filter(|&i| i < n);
                let text = match cur {
                    Some(i) => {
                        let g = ed.suggestions[i];
                        let why = match ed.marker_label(g.split) {
                            Some("") => " (the recorder's mark)".to_string(),
                            Some(l) => format!(" (the recorder's mark “{l}”)"),
                            None if g.bass_only => " (crowd or talk, the band stopped)".into(),
                            None => " (quiet)".into(),
                        };
                        format!("Suggested split {} of {n} at {}{why}", i + 1, clock(g.split, rate))
                    }
                    None => format!("{n} suggested split{}", if n == 1 { "" } else { "s" }),
                };
                ui.colored_label(crate::theme::desk().suggest, text).help("editor.suggestions");
                if ui
                    .add_enabled(cur.is_some_and(|i| i > 0), egui::Button::new("Previous"))
                    .help("editor.suggestions")
                    .clicked()
                {
                    ed.go_to_suggestion(cur.unwrap_or(0).saturating_sub(1));
                }
                if ui
                    .add_enabled(cur.map_or(true, |i| i + 1 < n), egui::Button::new("Next"))
                    .help("editor.suggestions")
                    .clicked()
                {
                    ed.go_to_suggestion(cur.map_or(0, |i| i + 1));
                }
                if ui.add_enabled(cur.is_some(), egui::Button::new("Hear (P)")).help("editor.hear_suggestion").clicked()
                {
                    hear_split(ed, &popts, &key, ctx);
                }
                if ui
                    .add_enabled(cur.is_some(), egui::Button::new("Accept (Enter)"))
                    .help("editor.accept_suggestion")
                    .clicked()
                {
                    ed.answer_suggestion(true);
                }
                if ui
                    .add_enabled(cur.is_some(), egui::Button::new("Dismiss (X)"))
                    .help("editor.dismiss_suggestion")
                    .clicked()
                {
                    ed.answer_suggestion(false);
                }
                ui.separator();
                if ui.button("Accept all").help("editor.accept_all_suggestions").clicked() {
                    ed.accept_all_suggestions();
                }
                if ui.button("Dismiss all").help("editor.dismiss_all_suggestions").clicked() {
                    ed.clear_suggestions();
                    ed.message = "Suggestions dismissed".into();
                }
            });
        }

        // ---- the mixer dock (bottom) and the split list (right)
        let mut setlist_now = false;
        let mut name_op: Option<(usize, NameOp)> = None;
        let mut jump = None;
        let mut delete = None;
        // A track to cut out as a set break (true), or the set break before
        // a split to put back (false).
        let mut cut_op: Option<(usize, bool)> = None;
        let mut title_focus = None;
        let mut open_fx = None;
        let mut mix_changed = false;
        // Clicks and right-clicks that pick tracks, from the lanes and strips.
        let mut picks: Vec<(usize, egui::Response)> = Vec::new();
        {
            layout.show(ui, &panes::MIXER, |ui| {
                // Dark in both themes, like a mixing desk (see theme.rs),
                // and packed like one (see typography.rs).
                crate::theme::dark_inside(ui);
                crate::typography::compact(ui);
                // One row, whatever the width: the note is shortened with
                // "…" (whole on hover) so the strips keep their height.
                ui.horizontal(|ui| {
                    ui.strong("Mixer").help("mixer.show");
                    let note = if mix.mixer_on {
                        "what you set here is written when you render"
                    } else {
                        "touch a control to turn the mixer on (as recorded until then)"
                    };
                    ui.add(egui::Label::new(egui::RichText::new(note).weak()).truncate());
                });
                // The strips fit the dock's height, down to the shortest
                // they can be with nothing covering anything; below that
                // they keep that height and the dock scrolls.
                let h = ui.available_height().max(crate::mixer::STRIP_MIN_H);
                egui::ScrollArea::both().id_salt("mixer-strips").show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let mono_before = mix.mono;
                        let master = crate::mixer::MasterStrip {
                            gain_db: &mut mix.gain,
                            mono: &mut mix.mono,
                            fx_on: &mut mix.master_fx_on,
                            fx_count: mix.plugins.len(),
                            fx_open: mix.fx_open == Some(crate::processing::FxTarget::Master),
                        };
                        let act = crate::mixer::master_strip(ui, master, &mut ed.meter, h);
                        if act.open_fx {
                            open_fx = Some(crate::processing::FxTarget::Master);
                        }
                        if mix.mono != mono_before {
                            mix_changed = true;
                        }
                        ui.add_space(6.0);
                        let n = mix.tracks.len();
                        for i in 0..n {
                            let label = mix.labels.get(i).cloned().unwrap_or_default();
                            let target = fx_target(&mix.tracks[i], mix.groups.len(), i);
                            let look = crate::mixer::TrackLook {
                                index: i,
                                label: &label,
                                total: n_ch,
                                fx_open: mix.fx_open == Some(target),
                                selected: mix.selected.contains(&i),
                                group: mix.tracks[i].group.and_then(|g| Some((g, mix.groups.get_mut(g)?))),
                            };
                            let act =
                                crate::mixer::track_strip(ui, &mut mix.tracks[i], look, &mut ed.track_meters[i], h);
                            mix_changed |= act.changed;
                            if act.open_fx {
                                open_fx = Some(target);
                            }
                            picks.extend(act.pick.map(|r| (i, r)));
                        }
                    });
                });
            });
        }
        {
            layout.show(ui, &panes::SPLITS, |ui| {
                ui.strong("Splits: the tracks Render will write").help("editor.show_splits");
                ui.horizontal_wrapped(|ui| {
                    let who = [show.artist.trim(), show.date.trim(), show.venue.trim()]
                        .iter()
                        .filter(|v| !v.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(", ");
                    ui.label(if who.is_empty() {
                        "Show: not filled in yet".to_string()
                    } else {
                        format!("Show: {who}")
                    })
                    .help("editor.show");
                    let looking = show.looking();
                    if ui.add_enabled(!looking, egui::Button::new("Get setlist")).help("editor.get_setlist").clicked() {
                        setlist_now = true;
                    }
                    if looking {
                        ui.spinner();
                    }
                });
                if !show.setlist_note.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&show.setlist_note).weak().small()).wrap());
                }
                let songs = show.songs();
                if !songs.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        let n = ed.marks.len();
                        ed.fill_from = ed.fill_from.min(n.saturating_sub(1));
                        if ui.button("Fill names").help("editor.fill_names").clicked() {
                            ed.checkpoint();
                            let placed = fill_titles(&mut ed.marks, ed.fill_from, &songs);
                            ed.message = format!(
                                "Named {placed} split{} from the setlist{}",
                                if placed == 1 { "" } else { "s" },
                                if placed < songs.len() { "; some songs are left over (see below)" } else { "" }
                            );
                        }
                        let l = ui.label("from split").help("editor.fill_names");
                        egui::ComboBox::from_id_salt("fill-from")
                            .selected_text(format!("{:02}", ed.fill_from + 1))
                            .width(48.0)
                            .show_ui(ui, |ui| {
                                for i in 0..n {
                                    let label = match ed.marks[i].title.trim() {
                                        "" => format!("{:02}", i + 1),
                                        t => format!("{:02} {t}", i + 1),
                                    };
                                    ui.selectable_value(&mut ed.fill_from, i, label);
                                }
                            })
                            .response
                            .labelled_by(l.id)
                            .help("editor.fill_names");
                    });
                    let left = unplaced(&songs, &ed.marks);
                    let mut name_song = None;
                    if !left.is_empty() {
                        // Kept to about two rows so the track list keeps its room.
                        egui::ScrollArea::vertical().id_salt("unplaced-songs").max_height(54.0).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak(format!("Not on a split yet ({}):", left.len())).help("editor.unplaced");
                                for song in left {
                                    let r = ui.small_button(&song).help("editor.unplaced");
                                    if r.clicked() {
                                        name_song = Some(song.clone());
                                    }
                                }
                            });
                        });
                    }
                    if let Some(song) = name_song {
                        name_split(ed, song);
                    }
                }
                // After deleting named splits: their names, and the offer to
                // put them back in order, right above the names they affect.
                if let Some(o) = ed.name_offer() {
                    let names = o.titles.iter().map(|t| format!("\"{}\"", t.trim())).collect::<Vec<_>>().join(", ");
                    let what = if o.titles.len() == 1 {
                        format!("Went with the deleted split: {names}")
                    } else {
                        format!("Went with the deleted splits: {names}")
                    };
                    let mut keep = false;
                    ui.horizontal_wrapped(|ui| {
                        keep = ui.button("Keep names in order").help("editor.keep_names_in_order").clicked();
                        ui.weak(what);
                    });
                    if keep {
                        ed.keep_names_in_order();
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    let n = ed.marks.len();
                    ui.label(format!("{n} track{}", if n == 1 { "" } else { "s" })).help("editor.split");
                    if n > 99 {
                        ui.colored_label(crate::theme::error(ui), "A CD holds at most 99 tracks.");
                    }
                    ui.weak(
                        "Double-click the waveform or press S while playing to add a split; drag a split to move it.",
                    );
                });
                // Each track's set as the info file shows it: picked by hand
                // or from the setlist (the same as Show info's Sets column).
                let planned = ed.planned_tracks();
                let shown_sets: Vec<Option<String>> =
                    show.info(profile, &planned, Default::default()).tracks.into_iter().map(|t| t.set).collect();
                // What each track's ↺ would give back (none where it would
                // change nothing).
                let back_sets = show.sets_from_setlist(&planned, &shown_sets);
                let mut set_pick: Option<(usize, String)> = None;
                // Scroll bars beside the list, not floating over it, so one
                // never covers the trash cans at the right end of the rows.
                ui.spacing_mut().scroll.floating = false;
                egui::ScrollArea::both().id_salt("editor-tracks").auto_shrink(false).show(ui, |ui| {
                    // Title takes what the other columns leave (#, Set with
                    // its ↺, Start, Length, the … menu, the trash can and the
                    // gaps), down to 130 px.
                    let fixed = 385.0;
                    let title_w = (ui.available_width() - fixed).max(130.0);
                    egui::Grid::new("editor-track-grid").striped(true).num_columns(6).show(ui, |ui| {
                        ui.strong("#");
                        ui.strong("Set").help("editor.split_set");
                        ui.strong("Start");
                        ui.strong("Length");
                        ui.strong("Title");
                        ui.label("");
                        ui.end_row();
                        // After the trims: track 1 starts at the trimmed start.
                        let spans: Vec<(u64, u64)> = (0..ed.marks.len()).map(|i| ed.track_span(i)).collect();
                        let songs = &songs;
                        let last = ed.marks.len().saturating_sub(1);
                        for (i, m) in ed.marks.iter_mut().enumerate() {
                            let (start, end) = spans[i];
                            // A set break cut out before this track: a row
                            // of its own, with no number (it's no track).
                            if let Some(c) = m.cut_from {
                                ui.weak("cut");
                                ui.weak("");
                                ui.label(egui::RichText::new(clock(c, rate)).monospace().weak());
                                ui.label(
                                    egui::RichText::new(clock(m.frame.saturating_sub(c), rate)).monospace().weak(),
                                );
                                ui.weak("set break, cut out (not rendered)").help("editor.cut_set_break");
                                if ui
                                    .small_button("Put back")
                                    .help("editor.cut_set_break")
                                    .on_hover_text("Make the set break a track again")
                                    .clicked()
                                {
                                    cut_op = Some((i, false));
                                }
                                ui.end_row();
                            }
                            let sel = ed.selected == Some(i);
                            // Named in full for screen readers, which read
                            // the row a control at a time.
                            let len = end - start;
                            let about = format!(
                                "Track {:02}, starts at {}, {} long",
                                i + 1,
                                clock(start, rate),
                                clock(len, rate)
                            );
                            if ui.selectable_label(sel, format!("{:02}", i + 1)).accessible_name(about).clicked() {
                                jump = Some(i);
                            }
                            let shown = shown_sets.get(i).cloned().flatten();
                            if let Some(set) = crate::show::set_picker(
                                ui,
                                ("editor-set", i),
                                shown.as_deref(),
                                back_sets.get(i).and_then(|b| b.as_ref()).map(|b| b.as_deref()),
                                "editor.split_set",
                                i,
                            ) {
                                set_pick = Some((i, set));
                            }
                            ui.monospace(clock(start, rate));
                            let r = if len < 4 * rate as u64 {
                                ui.label(
                                    egui::RichText::new(clock(len, rate)).monospace().color(crate::theme::error(ui)),
                                )
                                .help("editor.short_track")
                            } else {
                                ui.monospace(clock(len, rate))
                            };
                            if m.fade_in > 0.0 || m.fade_out > 0.0 {
                                r.on_hover_text(format!(
                                    "Fades in over {:.2} s and out over {:.2} s (drag the squares beside its splits)",
                                    m.fade_in, m.fade_out
                                ));
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let r = ui
                                    .add_sized(
                                        [title_w, 18.0],
                                        // Its own id, so the box keeps the
                                        // focus when typing over a song's name
                                        // puts the song under Not on a split
                                        // yet, above the list.
                                        egui::TextEdit::singleline(&mut m.title)
                                            .id_salt(("split-title", i))
                                            .hint_text("name"),
                                    )
                                    .accessible_name(format!("Track {:02} name", i + 1))
                                    .help("editor.split_name");
                                // Clicking in a name selects its split, so a
                                // song under Not on a split yet goes there.
                                if r.has_focus() && !sel {
                                    title_focus = Some(i);
                                }
                                ui.menu_button("…", |ui| {
                                    if ui
                                        .button("Insert a name here (the rest move down)")
                                        .help("editor.name_shift")
                                        .clicked()
                                    {
                                        name_op = Some((i, NameOp::Insert));
                                        ui.close();
                                    }
                                    if ui
                                        .button("Remove this name (the rest move up)")
                                        .help("editor.name_shift")
                                        .clicked()
                                    {
                                        name_op = Some((i, NameOp::Remove));
                                        ui.close();
                                    }
                                    if ui
                                        .add_enabled(i > 0 && i < last, egui::Button::new("Cut out as a set break"))
                                        .help("editor.cut_set_break")
                                        .on_disabled_hover_text(
                                            "The first and last tracks are trimmed instead: Trim start and Trim end.",
                                        )
                                        .clicked()
                                    {
                                        cut_op = Some((i, true));
                                        ui.close();
                                    }
                                    ui.separator();
                                    for name in EXTRA_NAMES {
                                        if ui.button(name).clicked() {
                                            name_op = Some((i, NameOp::Set(name.to_string())));
                                            ui.close();
                                        }
                                    }
                                    if !songs.is_empty() {
                                        ui.separator();
                                        ui.menu_button("Setlist song", |ui| {
                                            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                                                for song in songs.iter() {
                                                    if ui.button(song).clicked() {
                                                        name_op = Some((i, NameOp::Set(song.clone())));
                                                        ui.close();
                                                    }
                                                }
                                            });
                                        });
                                    }
                                })
                                .response
                                .accessible_name(format!("Track {:02} name menu", i + 1))
                                .help("editor.name_menu");
                            });
                            if i > 0
                                && crate::icons::delete(ui, "Delete this split")
                                    .help("editor.delete_split_row")
                                    .clicked()
                            {
                                delete = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                });
                if let Some((i, set)) = set_pick {
                    ed.checkpoint();
                    taper_core::project::pick_set(&mut ed.marks, &shown_sets, i, &set);
                }
            });
        }

        // ---- track lanes: controls on the left, the waveform on the right
        // Dark in both themes, like the mixer (see theme.rs).
        crate::theme::dark_inside(ui);
        // The headers' width, the overview's height and each lane's height
        // are the user's: drag the lines between them (panes::Divider, Stack).
        let area = ui.available_rect_before_wrap();
        let header_w = layout.divider_fit(&panes::TRACK_HEADERS, area.width());
        let overview_h = layout.divider_fit(&panes::OVERVIEW, area.height());
        let (ov_row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), overview_h), Sense::hover());
        let ov_rect = Rect::from_min_max(Pos2::new(ov_row.left() + header_w, ov_row.top()), ov_row.max);
        let ov_resp =
            ui.interact(ov_rect, ui.scope_id().with("overview"), Sense::click_and_drag()).help("editor.overview");
        let lanes_h = (ui.available_height() - 2.0).max(40.0);
        let (lanes, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), lanes_h), Sense::hover());
        let rect = Rect::from_min_max(Pos2::new(lanes.left() + header_w, lanes.top()), lanes.max);
        ed.wave_rect = rect;
        let resp = ui.interact(rect, ui.scope_id().with("wave"), Sense::click_and_drag());
        ed.wave_id = Some(resp.id);
        describe_wave(ed, ui, &resp, total, rate);
        describe_overview(ed, &ov_resp, total, rate, rect.width());
        let headers = Rect::from_min_max(lanes.min, Pos2::new(rect.left() - 2.0, lanes.bottom()));
        // The lines, after the waveform so they're what the pointer finds:
        // between the headers and the waveform, under the overview, and
        // between each two lanes (below the ruler).
        let ruler_h = 16.0;
        let lane_area = Rect::from_min_max(Pos2::new(lanes.left(), lanes.top() + ruler_h), lanes.max);
        let lane_edges = layout.stack(ui, &panes::LANES, n_ch.max(1), lane_area);
        let gap = (lanes.top() - ov_row.bottom()) / 2.0;
        layout.divider(ui, &panes::OVERVIEW, ov_row.top(), ov_row.bottom() + gap, ov_row.x_range(), area.height());
        layout.divider(
            ui,
            &panes::TRACK_HEADERS,
            lanes.left(),
            rect.left() - 1.0,
            egui::Rangef::new(ov_row.top(), lanes.bottom()),
            area.width(),
        );
        let width = rect.width();
        if (width - ed.last_width).abs() > 0.5 {
            ed.last_width = width;
            ed.clamp_view(width);
        }
        if std::mem::take(&mut ed.fit_pending) {
            ed.fit(width);
        }
        ed.clamp_view(width);

        // Overview: click or drag (any button) to move the view.
        if ov_resp.clicked() || ov_resp.dragged() {
            if let Some(p) = ov_resp.interact_pointer_pos() {
                let at = (p.x - ov_rect.left()) as f64 / ov_rect.width() as f64 * total as f64;
                ed.view_start = at - ed.fpp * width as f64 / 2.0;
                ed.clamp_view(width);
                ed.follow_paused = true;
            }
        }

        // Zoom (wheel, pinch, Ctrl/Cmd+wheel) and pan (horizontal scroll:
        // a trackpad's sideways swipe, a tilt wheel, or Shift+wheel, which
        // egui turns sideways). Without a wheel: right- or middle-drag to
        // pan (below), the overview strip, and the Zoom buttons and keys.
        if resp.contains_pointer() {
            // F1 over the waveform opens the guide at zooming and moving
            // (no tooltip: it would follow the pointer around the lanes).
            crate::help::mark_hovered(ctx, "editor.waveform");
        }
        if resp.hovered() {
            let (scroll, zoom, pointer) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            let ax = pointer.map_or(width / 2.0, |p| p.x - rect.left());
            if zoom != 1.0 {
                ed.zoom(1.0 / zoom as f64, ax, width);
            }
            if scroll.y != 0.0 {
                ed.zoom((-(scroll.y as f64) / 200.0).exp(), ax, width);
            }
            if scroll.x != 0.0 {
                ed.pan_by(-(scroll.x as f64) * ed.fpp, width);
            }
        }

        let x_of = |ed: &EditorState, frame: f64| rect.left() + ((frame - ed.view_start) / ed.fpp) as f32;
        let frame_at = |ed: &EditorState, x: f32| ed.view_start + (x - rect.left()) as f64 * ed.fpp;
        let near_mark = |ed: &EditorState, x: f32| -> Option<usize> {
            ed.marks
                .iter()
                .enumerate()
                .skip(1)
                .map(|(i, m)| (i, (x_of(ed, m.frame as f64) - x).abs()))
                .filter(|&(_, d)| d <= 5.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        };

        // Trim brackets and fade squares: a fade's square first (it sits
        // beside a split), then a split, then a trim.
        let fade_square = |ed: &EditorState, p: Pos2| -> Option<Handle> {
            ed.handles(rate).into_iter().find_map(|(h, _, at)| {
                let r = handle_rect(h, x_of(ed, at), rect)?;
                r.expand(2.0).contains(p).then_some(h)
            })
        };
        let near_trim = |ed: &EditorState, p: Pos2| -> Option<Handle> {
            ed.handles(rate)
                .into_iter()
                .filter(|(h, _, _)| matches!(h, Handle::TrimStart | Handle::TrimEnd | Handle::CutStart(_)))
                .map(|(h, _, at)| (h, (x_of(ed, at) - p.x).abs()))
                .filter(|&(_, d)| d <= 5.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(h, _)| h)
        };
        let handle_at = |ed: &EditorState, p: Pos2| -> Option<Handle> {
            fade_square(ed, p).or_else(|| if near_mark(ed, p.x).is_some() { None } else { near_trim(ed, p) })
        };

        // Right- or middle-drag grabs the view and moves it, like a hand on
        // the page, for a mouse without a wheel (or a sideways scroll).
        // A right-click that doesn't move is left for right-click menus.
        let pan_button = resp.drag_started_by(PointerButton::Secondary) || resp.drag_started_by(PointerButton::Middle);
        if pan_button && ed.dragging.is_none() && ed.dragging_handle.is_none() {
            ed.panning = true;
        }
        let panned = ed.panning;
        if ed.panning {
            if resp.dragged() {
                ed.pan_by(-(resp.drag_delta().x as f64) * ed.fpp, width);
            }
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            if resp.drag_stopped() || !resp.dragged() {
                ed.panning = false;
            }
        } else if resp.drag_started() {
            // Where the button went down, not where the drag was noticed.
            let origin = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            if let Some(p) = origin {
                if let Some(h) = handle_at(ed, p) {
                    ed.checkpoint();
                    ed.dragging_handle = Some(h);
                } else {
                    match near_mark(ed, p.x) {
                        Some(i) => {
                            ed.checkpoint();
                            ed.dragging = Some(i);
                            ed.selected = Some(i);
                        }
                        None => {
                            ed.selected = None;
                            let f = frame_at(ed, p.x).clamp(0.0, total as f64) as u64;
                            ed.seek(f);
                            if prefs.scrub {
                                scrub_start(ed, f, &popts, &key, ctx);
                            }
                        }
                    }
                }
            }
        }
        if resp.dragged() && !ed.panning {
            if let Some(p) = resp.interact_pointer_pos() {
                let f = frame_at(ed, p.x);
                match (ed.dragging_handle, ed.dragging) {
                    (Some(h), _) => ed.drag_handle(h, f, rate),
                    (None, Some(i)) if i > 0 && i < ed.marks.len() => {
                        let (lo, hi) = ed.split_range(i, rate);
                        ed.marks[i].frame = ed.snap_frame(f.clamp(lo, hi), rate);
                    }
                    _ => {
                        // Move the playhead (the seek happens on release),
                        // and with Scrub on, the sound follows.
                        let f = f.clamp(0.0, total as f64);
                        ed.cursor = f as u64;
                        if ed.scrub_resume.is_some() {
                            if let Some(p) = &ed.player {
                                p.scrub_to(f);
                            }
                        }
                    }
                }
            }
        }
        if resp.drag_stopped() && !panned {
            let moved_something = ed.dragging.take().is_some() | ed.dragging_handle.take().is_some();
            if moved_something {
                // A drag that ended where it began leaves nothing to undo.
                if ed.undo.last() == Some(&ed.snapshot()) {
                    ed.undo.pop();
                }
            } else {
                let c = ed.cursor;
                let resume = scrub_end(ed);
                ed.seek(c);
                if resume {
                    if let Some(p) = &ed.player {
                        p.play();
                    }
                }
            }
        }
        let on_fade = resp.interact_pointer_pos().and_then(|p| fade_square(ed, p));
        if resp.clicked() && on_fade.is_none() {
            if let Some(p) = resp.interact_pointer_pos() {
                match near_mark(ed, p.x) {
                    Some(i) => ed.selected = Some(i),
                    None => {
                        ed.selected = None;
                        let f = frame_at(ed, p.x).clamp(0.0, total as f64) as u64;
                        ed.seek(f);
                    }
                }
            }
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                // On a trim or a fade: put it back (no trim, no fade).
                match handle_at(ed, p) {
                    Some(h) => {
                        ed.checkpoint();
                        ed.reset_handle(h);
                    }
                    None => {
                        let f = frame_at(ed, p.x).clamp(0.0, total as f64) as u64;
                        ed.add_mark(f);
                    }
                }
            }
        }
        let hovered_handle = resp.hover_pos().and_then(|p| handle_at(ed, p));
        if let Some(p) = resp.hover_pos() {
            if hovered_handle.is_some()
                || near_mark(ed, p.x).is_some()
                || ed.dragging.is_some()
                || ed.dragging_handle.is_some()
            {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }

        // Follow the playhead while playing, unless the view was moved
        // away by hand: then from when the playhead is back in view.
        let pos = ed.position();
        let playing = ed.player.as_ref().is_some_and(|p| p.is_playing());
        if playing && !ed.panning {
            let span = ed.fpp * width as f64;
            let in_view = (ed.view_start..=ed.view_start + span).contains(&(pos as f64));
            if in_view {
                ed.follow_paused = false;
            }
            if !in_view && !ed.follow_paused {
                ed.view_start = pos as f64 - span * 0.05;
                ed.clamp_view(width);
            }
            ctx.request_repaint();
        } else {
            // Play again and the view goes to the playhead.
            ed.follow_paused = false;
        }

        ed.want_detail(width);
        let painter = ui.painter_at(rect.union(ov_rect));
        draw_overview(ed, &painter, ov_rect, total, pos);
        draw_wave(ed, &painter, rect, &lane_edges, rate, pos);
        draw_edits(ed, &painter, rect, &lane_edges, rate, mix.curve, ed.dragging_handle.or(hovered_handle));
        draw_joins(ed, &painter, rect);

        // Lane headers, one per channel, lined up with the waveform's lanes.
        {
            let hp = ui.painter_at(ov_row.union(headers));
            hp.rect_filled(
                Rect::from_min_max(ov_row.min, Pos2::new(headers.right(), ov_row.bottom())),
                2.0,
                crate::theme::desk().gray(30),
            );
            // The track count only where the overview row has room for it,
            // so it's never drawn under the ruler of a squeezed editor.
            if ov_row.height() >= 14.0 {
                ui.painter_at(Rect::from_min_max(ov_row.min, Pos2::new(headers.right(), ov_row.bottom()))).text(
                    Pos2::new(ov_row.left() + 8.0, ov_row.center().y),
                    Align2::LEFT_CENTER,
                    match mix.tracks.len() {
                        n if n == n_ch => format!("{n} track{}", if n == 1 { "" } else { "s" }),
                        n => format!("{n} track{}, {n_ch} ch", if n == 1 { "" } else { "s" }),
                    },
                    FontId::proportional(12.0),
                    crate::theme::desk().gray(170),
                );
            }
            hp.rect_filled(
                Rect::from_min_size(headers.min, Vec2::new(headers.width(), ruler_h)),
                0.0,
                crate::theme::desk().gray(16),
            );
            for c in 0..n_ch {
                let top = lane_edges[c];
                let lane_h = lane_edges[c + 1] - top;
                let r = Rect::from_min_size(Pos2::new(headers.left(), top), Vec2::new(headers.width(), lane_h));
                let wave_lane = |c: usize| {
                    Rect::from_min_max(
                        Pos2::new(rect.left(), lane_edges[c]),
                        Pos2::new(rect.right(), lane_edges[c + 1]),
                    )
                };
                if let Some(i) = mix.tracks.iter().position(|t| t.channel == c) {
                    let label = mix.labels.get(i).cloned().unwrap_or_default();
                    let target = fx_target(&mix.tracks[i], mix.groups.len(), i);
                    let fx_open = mix.fx_open == Some(target);
                    let selected = mix.selected.contains(&i);
                    let t = &mut mix.tracks[i];
                    // A stereo track's header covers its right lane too, when
                    // that's the next one down.
                    let r = match t.right {
                        Some(rc) if rc == c + 1 => Rect::from_min_max(r.min, Pos2::new(r.right(), lane_edges[c + 2])),
                        _ => r,
                    };
                    let heard = !t.mute && (!any_solo || t.solo);
                    let look = crate::mixer::TrackLook {
                        index: i,
                        label: &label,
                        total: n_ch,
                        fx_open,
                        selected,
                        group: t.group.and_then(|g| Some((g, mix.groups.get_mut(g)?))),
                    };
                    let act = crate::mixer::lane_header(ui, r, t, look, !heard);
                    mix_changed |= act.changed;
                    if act.open_fx {
                        open_fx = Some(target);
                    }
                    picks.extend(act.pick.map(|r| (i, r)));
                    if !heard {
                        for ch in t.channels() {
                            painter.rect_filled(wave_lane(ch), 0.0, Color32::from_black_alpha(140));
                        }
                    }
                } else if let Some(i) = mix.tracks.iter().position(|t| t.right == Some(c)) {
                    if mix.tracks[i].channel + 1 == c {
                        continue; // under its track's header
                    }
                    // The right side of a stereo track whose left is
                    // further away: a note naming the track, which picks
                    // it like its header does.
                    let name = mix.labels.get(i).filter(|l| !l.is_empty()).cloned().unwrap_or_default();
                    let fill = if mix.selected.contains(&i) {
                        crate::theme::desk().gray(54)
                    } else {
                        crate::theme::desk().gray(30)
                    };
                    hp.rect_filled(r, 0.0, fill);
                    hp.rect_filled(
                        Rect::from_min_size(r.min, Vec2::new(5.0, r.height())),
                        0.0,
                        crate::mixer::track_color(i),
                    );
                    hp.text(
                        r.left_center() + Vec2::new(10.0, 0.0),
                        Align2::LEFT_CENTER,
                        format!("{}  right side of {} {name}", c + 1, mix.tracks[i].channel_text()),
                        FontId::proportional(12.0),
                        crate::theme::desk().gray(170),
                    );
                    let resp =
                        ui.interact(r, ui.scope_id().with(("lane-right", c)), egui::Sense::click()).help("tracks.pick");
                    picks.push((i, resp));
                } else {
                    hp.rect_filled(r, 0.0, crate::theme::desk().gray(30));
                    hp.text(
                        r.left_center() + Vec2::new(10.0, 0.0),
                        Align2::LEFT_CENTER,
                        format!("{}  not in the mix", c + 1),
                        FontId::proportional(12.0),
                        crate::theme::desk().gray(140),
                    );
                }
            }
        }
        // Picking tracks, and their right-click menu.
        let mut track_op = None;
        for (i, resp) in &picks {
            if resp.clicked() {
                let m = ui.input(|inp| inp.modifiers);
                crate::tracks::click(mix, *i, m);
            }
            if resp.secondary_clicked() {
                crate::tracks::right_click(mix, *i);
            }
            resp.context_menu(|ui| {
                if let Some(op) = crate::tracks::menu(ui, mix) {
                    track_op = Some(op);
                }
            });
        }
        if let Some(op) = track_op {
            let msg = crate::tracks::apply(mix, op, n_ch);
            if !msg.is_empty() {
                ed.message = msg;
            }
        }
        if mix_changed {
            mix.mixer_on = true;
        }
        if let Some(t) = open_fx {
            mix.fx_open = if mix.fx_open == Some(t) { None } else { Some(t) };
        }

        if let Some(i) = jump {
            ed.selected = Some(i);
            let f = ed.marks[i].frame;
            ed.seek(f);
            let span = ed.fpp * width as f64;
            if (f as f64) < ed.view_start || (f as f64) > ed.view_start + span {
                ed.view_start = f as f64 - span * 0.1;
                ed.clamp_view(width);
            }
        }
        if setlist_now {
            show.start_setlist(keys.clone(), ctx);
        }
        if let Some((i, op)) = name_op {
            ed.checkpoint();
            match op {
                NameOp::Insert => {
                    if let Some(lost) = insert_title(&mut ed.marks, i) {
                        ed.message = format!("\"{lost}\" fell off the last split: add a split for it");
                    }
                }
                NameOp::Remove => remove_title(&mut ed.marks, i),
                NameOp::Set(name) => ed.marks[i].title = name,
            }
        }
        if let Some(i) = delete {
            ed.selected = Some(i);
            ed.delete_selected();
        }
        match cut_op {
            Some((i, true)) => ed.cut_track(i),
            Some((i, false)) => ed.restore_cut(i),
            None => {}
        }
        if let Some(i) = title_focus {
            ed.selected = Some(i);
        }
        if ShowFades::of(mix) != ed.show_fades {
            ed.show_fades.put(mix);
        }
        if open_divide {
            self.open_divide();
        }
        self.divide_window(ctx);
    }
}

/// The FX chain a track's FX button opens: its group's, when it's in one.
fn fx_target(t: &taper_core::effects::Track, groups: usize, i: usize) -> crate::processing::FxTarget {
    match t.group.filter(|&g| g < groups) {
        Some(g) => crate::processing::FxTarget::Group(g),
        None => crate::processing::FxTarget::Track(i),
    }
}

fn toggle_play(ed: &mut EditorState, opts: &ProcessOptions, key: &str, ctx: &egui::Context) {
    if !ensure_player(ed, opts, key, ctx) {
        return;
    }
    let p = ed.player.as_ref().unwrap();
    if p.is_playing() {
        p.pause();
        ed.cursor = p.position();
    } else {
        let total = ed.file.as_ref().map_or(0, |f| f.frames);
        let from = if ed.cursor >= total { 0 } else { ed.cursor };
        // Resuming where it paused carries on from the buffered audio.
        if from != p.position() || from == 0 {
            p.seek(from);
        }
        ed.cursor = from;
        p.play();
    }
}

/// The player, made if there isn't one yet. `false` if it can't be.
fn ensure_player(ed: &mut EditorState, opts: &ProcessOptions, key: &str, ctx: &egui::Context) -> bool {
    if ed.player.is_none() {
        let Some(f) = &ed.file else { return false };
        match Player::new(&f.rec, f.format.sample_rate, f.frames, opts.clone(), ctx.clone()) {
            Ok(p) => {
                ed.options_key = key.to_string();
                ed.player = Some(p);
            }
            Err(e) => {
                ed.message = format!("Can't play: {e}");
                return false;
            }
        }
    }
    true
}

/// The playhead was grabbed at `frame` with Scrub on: pause if playing and
/// let the sound follow the drag (see [`scrub`]).
fn scrub_start(ed: &mut EditorState, frame: u64, opts: &ProcessOptions, key: &str, ctx: &egui::Context) {
    if !ensure_player(ed, opts, key, ctx) {
        return;
    }
    let p = ed.player.as_ref().unwrap();
    let was_playing = p.is_playing();
    p.pause();
    p.scrub_start(frame);
    ed.scrub_resume = Some(was_playing);
}

/// The playhead was let go: stop scrubbing. `true` if it was playing when
/// grabbed, to play on from where it was dropped (seek there first).
fn scrub_end(ed: &mut EditorState) -> bool {
    let Some(resume) = ed.scrub_resume.take() else { return false };
    if let Some(p) = &ed.player {
        p.scrub_end();
    }
    resume
}

/// Stop playing (the Space bar while playing, or the Stop button). With
/// `back`, the playhead goes back to where playing started (the playhead
/// isn't moved while it plays, so it still holds that point), so the next
/// Space plays the same passage again; without, it stays where the audio
/// stopped.
fn stop(ed: &mut EditorState, back: bool) {
    let Some(p) = &ed.player else { return };
    let was_playing = p.is_playing();
    p.pause();
    if back {
        p.seek(ed.cursor);
    } else if was_playing {
        ed.cursor = p.position();
    }
}

/// Start playing from `frame`.
fn play_from(ed: &mut EditorState, frame: u64, opts: &ProcessOptions, key: &str, ctx: &egui::Context) {
    if !ensure_player(ed, opts, key, ctx) {
        return;
    }
    ed.cursor = frame;
    let p = ed.player.as_ref().unwrap();
    p.seek(frame);
    p.play();
}

/// Play the lead-in to the selected split, to check where it falls.
/// With no split selected, the suggested split you're on.
fn hear_split(ed: &mut EditorState, opts: &ProcessOptions, key: &str, ctx: &egui::Context) {
    let at = match (ed.selected, ed.suggested) {
        (Some(i), _) => ed.marks.get(i).map(|m| m.frame),
        (None, Some(i)) => ed.suggestions.get(i).map(|g| g.split),
        _ => None,
    };
    let Some(at) = at else { return };
    let Some(rate) = ed.file.as_ref().map(|f| f.format.sample_rate) else { return };
    let from = at.saturating_sub(3 * rate as u64);
    play_from(ed, from, opts, key, ctx);
}

/// A small left/right gauge: the grey mark is where the recording leans, the
/// green one where it sits after recentering, with a line for the middle.
/// When one side looks polarity-flipped, an orange note says so.
fn lean_gauge(ui: &mut egui::Ui, status: Option<Status>) -> egui::Response {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(110.0, 14.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        p.line_segment([rect.center_top(), rect.center_bottom()], Stroke::new(1.0, ui.visuals().weak_text_color()));
        // Louder on the left puts the mark left of the middle.
        let x = |db: f64| {
            let t = (-db / MAX_CORRECTION_DB).clamp(-1.0, 1.0) as f32;
            rect.center().x + t * (rect.width() / 2.0 - 3.0)
        };
        let mark = |db: f64, color: Color32| {
            p.rect_filled(Rect::from_center_size(Pos2::new(x(db), rect.center().y), Vec2::new(4.0, 12.0)), 1.0, color)
        };
        let text = match status.map(|s| (s.lean_db, s.correction_db)) {
            None => "play to see the lean".to_string(),
            Some((None, _)) => "too quiet to tell".to_string(),
            Some((Some(lean), corr)) => {
                mark(lean, crate::theme::desk().gray(160));
                mark(lean + corr, crate::theme::desk().playhead);
                let side = |db: f64| if db > 0.0 { "left" } else { "right" };
                if lean.abs() < 0.5 {
                    "centered".to_string()
                } else {
                    format!("leans {:.1} dB {}", lean.abs(), side(lean))
                }
            }
        };
        ui.weak(text);
        if status.is_some_and(|s| s.looks_flipped()) {
            ui.colored_label(
                crate::theme::warn(ui),
                "one side sounds flipped: press Ø (polarity) on that track's lane",
            );
        }
    })
    .response
}

/// Per channel levels and clip counts, for a hover.
fn clip_details(r: &taper_core::clip::ClipReport) -> String {
    let mut s = String::new();
    for (c, ch) in r.channels.iter().enumerate() {
        s += &format!(
            "Channel {}: {} clip{}, peak {:+.1} dBFS, true peak {:+.1} dBTP\n",
            c + 1,
            ch.clips,
            if ch.clips == 1 { "" } else { "s" },
            ch.peak_db(),
            ch.true_peak_db()
        );
    }
    if r.overs() > 0 {
        s += &format!(
            "\n{} sample{} go over 0 dBTP between samples (true peak). That doesn't clip the file, \
             but it can clip a player or an MP3 made from it.",
            r.overs(),
            if r.overs() == 1 { "" } else { "s" }
        );
    }
    if r.truncated {
        s += &format!("\nOnly the first {} clips are marked.", taper_core::clip::MAX_EVENTS);
    }
    s
}

/// Dashed lines where one of the recording's files ends and the next one
/// on its track begins (where the recorder split the take). Nothing is added
/// or dropped there; any gap is the recorder's own.
/// What a screen reader reads for the waveform: where the playhead is,
/// in which track, and how many tracks there are.
fn wave_reading(ed: &EditorState, total: u64, rate: u32) -> String {
    let pos = ed.position();
    let mut text = format!("playhead at {} of {}", clock(pos, rate), clock(total, rate));
    let n = ed.marks.len();
    if let Some(i) = (0..n).rev().find(|&i| ed.track_span(i).0 <= pos) {
        text += &format!(", in track {:02} of {n}", i + 1);
        let title = ed.marks[i].title.trim();
        if !title.is_empty() {
            text += &format!(", {title}");
        }
    }
    text
}

/// The waveform for screen readers: a slider named "Waveform" whose value
/// is the playhead (seconds, read out by [`wave_reading`]). A screen
/// reader's Increment and Decrement go to the next and previous split, as
/// Alt+arrows do, and setting its value moves the playhead there. With the
/// keyboard focus on it, the arrow keys stay with the Editor's keys rather
/// than moving the focus.
fn describe_wave(ed: &mut EditorState, ui: &egui::Ui, resp: &egui::Response, total: u64, rate: u32) {
    use egui::accesskit::{Action, ActionData};
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() },
            )
        });
    }
    let (next, back, set) = ui.input(|i| {
        let set = i
            .accesskit_action_requests(resp.id, Action::SetValue)
            .filter_map(|r| match r.data {
                Some(ActionData::NumericValue(v)) => Some(v),
                _ => None,
            })
            .last();
        (
            i.num_accesskit_action_requests(resp.id, Action::Increment),
            i.num_accesskit_action_requests(resp.id, Action::Decrement),
            set,
        )
    });
    for _ in 0..next {
        ed.jump_to_split(true, rate);
    }
    for _ in 0..back {
        ed.jump_to_split(false, rate);
    }
    if let Some(secs) = set {
        let to = (secs.max(0.0) * rate.max(1) as f64).min(total as f64) as u64;
        ed.seek(to);
        ed.reveal(to);
    }
    let r = rate.max(1) as f64;
    let secs = ed.position() as f64 / r;
    let text = wave_reading(ed, total, rate);
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::slider(true, secs, "Waveform");
        info.current_text_value = Some(text.clone());
        info
    });
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(total as f64 / r);
        node.add_action(Action::SetValue);
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
    });
}

/// The overview strip for screen readers: a scroll bar over the whole
/// recording, read as the stretch the waveform shows.
fn describe_overview(ed: &EditorState, resp: &egui::Response, total: u64, rate: u32, width: f32) {
    let from = ed.view_start.max(0.0) as u64;
    let to = ((ed.view_start + ed.fpp * width as f64).max(0.0) as u64).min(total);
    let text = format!("showing {} to {} of {}", clock(from, rate), clock(to, rate), clock(total, rate));
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::accesskit::Role::ScrollBar, true, "Overview");
        info.current_text_value = Some(text.clone());
        info
    });
}

fn draw_joins(ed: &EditorState, painter: &egui::Painter, rect: Rect) {
    let Some(f) = &ed.file else { return };
    let color = Color32::from_rgb(170, 130, 230);
    for &j in &f.joins {
        let x = rect.left() + ((j as f64 - ed.view_start) / ed.fpp) as f32;
        if x < rect.left() || x > rect.right() {
            continue;
        }
        let mut y = rect.top() + 16.0;
        while y < rect.bottom() {
            painter
                .line_segment([Pos2::new(x, y), Pos2::new(x, (y + 5.0).min(rect.bottom()))], Stroke::new(1.0, color));
            y += 9.0;
        }
        painter.text(
            Pos2::new(x + 3.0, rect.top() + 17.0),
            Align2::LEFT_TOP,
            "join",
            FontId::proportional(10.0),
            color,
        );
    }
}

fn draw_overview(ed: &EditorState, painter: &egui::Painter, rect: Rect, total: u64, pos: u64) {
    let Some(f) = &ed.file else { return };
    painter.rect_filled(rect, 2.0, crate::theme::desk().gray(24));
    let peaks = f.peaks.peaks.lock().unwrap_or_else(|e| e.into_inner());
    let w = rect.width().max(1.0);
    let per = total as f64 / w as f64;
    let mid = rect.center().y;
    let half = rect.height() / 2.0 - 2.0;
    for x in 0..w as usize {
        let a = x as f64 * per;
        let mut lo = 0f32;
        let mut hi = 0f32;
        for c in 0..peaks.channels {
            if let Some((l, h)) = peaks.range(c, a, a + per) {
                lo = lo.min(l);
                hi = hi.max(h);
            }
        }
        let px = rect.left() + x as f32 + 0.5;
        painter.line_segment(
            [Pos2::new(px, mid - hi.clamp(-1.0, 1.0) * half), Pos2::new(px, mid - lo.clamp(-1.0, 1.0) * half)],
            Stroke::new(1.0, crate::theme::desk().overview),
        );
    }
    drop(peaks);
    let fx = |frame: f64| rect.left() + (frame / total.max(1) as f64 * w as f64) as f32;
    // The trimmed head and tail, and the set breaks cut out, darkened.
    let cuts = ed.cuts().into_iter().map(|(_, a, b)| (a, b));
    for (a, b) in [(0, ed.trim.start), (ed.trim.end_in(total), total)].into_iter().chain(cuts) {
        if b > a {
            let r = Rect::from_min_max(Pos2::new(fx(a as f64), rect.top()), Pos2::new(fx(b as f64), rect.bottom()));
            painter.rect_filled(r, 0.0, Color32::from_black_alpha(170));
        }
    }
    // Clips: red ticks along the top.
    if let Some(Ok(r)) = f.clips.result.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let mut last = f32::NEG_INFINITY;
        for e in &r.events {
            let x = fx(e.start as f64).floor() + 0.5;
            if x > last {
                painter.line_segment(
                    [Pos2::new(x, rect.top()), Pos2::new(x, rect.top() + 6.0)],
                    Stroke::new(1.0, CLIP_RED),
                );
                last = x;
            }
        }
    }
    for g in &ed.suggestions {
        let x = fx(g.split as f64);
        painter.line_segment(
            [Pos2::new(x, rect.bottom() - 8.0), Pos2::new(x, rect.bottom())],
            Stroke::new(1.0, crate::theme::desk().suggest),
        );
    }
    for m in ed.marks.iter().skip(1) {
        let x = fx(m.frame as f64);
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.0, crate::theme::desk().mark),
        );
    }
    let v0 = fx(ed.view_start);
    let v1 = fx(ed.view_start + ed.fpp * ed.last_width as f64).max(v0 + 2.0);
    painter.rect_stroke(
        Rect::from_min_max(Pos2::new(v0, rect.top()), Pos2::new(v1, rect.bottom())),
        0.0,
        Stroke::new(1.0, crate::theme::desk().gray(255)),
        egui::StrokeKind::Inside,
    );
    let x = fx(pos as f64);
    painter.line_segment(
        [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
        Stroke::new(1.0, crate::theme::desk().playhead),
    );
}

/// The square a fade handle is grabbed by, for a handle at `x`: beside
/// the edge it fades from, on the side the fade is (`None` for a trim).
/// They sit in a row just under the split labels.
fn handle_rect(h: Handle, x: f32, rect: Rect) -> Option<Rect> {
    const SIZE: f32 = 9.0;
    let top = rect.top() + 16.0 + 16.0;
    let left = match h {
        Handle::ShowIn | Handle::TrackIn(_) => x,
        Handle::ShowOut | Handle::TrackOut(_) => x - SIZE,
        Handle::TrimStart | Handle::TrimEnd | Handle::CutStart(_) => return None,
    };
    Some(Rect::from_min_size(Pos2::new(left, top), Vec2::splat(SIZE)))
}

/// The trims and fades over the lanes: the trimmed head and tail darkened
/// behind a bracket, and each fade as its gain curve with the part it
/// turns down shaded, plus the squares that drag them. `active` (hovered
/// or dragged) gets a label saying what it is.
#[allow(clippy::too_many_arguments)]
fn draw_edits(
    ed: &EditorState,
    painter: &egui::Painter,
    rect: Rect,
    edges: &[f32],
    rate: u32,
    curve: taper_core::effects::FadeCurve,
    active: Option<Handle>,
) {
    let Some(f) = &ed.file else { return };
    let wave = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 16.0), rect.max);
    let x_of = |frame: f64| rect.left() + ((frame - ed.view_start) / ed.fpp) as f32;
    let frame_at = |x: f32| ed.view_start + (x - rect.left()) as f64 * ed.fpp;
    let ch = f.format.channels.max(1) as usize;
    let end = ed.trim.end_in(f.frames);

    // The trimmed parts, and the set breaks cut out.
    let cuts = ed.cuts();
    let parts = [(0, ed.trim.start, "trimmed"), (end, f.frames, "trimmed")]
        .into_iter()
        .chain(cuts.iter().map(|&(_, a, b)| (a, b, "set break")));
    for (a, b, label) in parts {
        let (xa, xb) = (x_of(a as f64).max(wave.left()), x_of(b as f64).min(wave.right()));
        if b > a && xb > xa {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(xa, wave.top()), Pos2::new(xb, wave.bottom())),
                0.0,
                Color32::from_black_alpha(170),
            );
            if xb - xa > 60.0 {
                painter.text(
                    Pos2::new((xa + xb) / 2.0, wave.top() + 4.0),
                    Align2::CENTER_TOP,
                    label,
                    FontId::proportional(11.0),
                    crate::theme::desk().trim.gamma_multiply(0.7),
                );
            }
        }
    }

    let handles = ed.handles(rate);
    for &(h, edge, at) in &handles {
        // The fade's span: from the edge to the handle, or back.
        let (a, b, rising) = match h {
            Handle::ShowIn | Handle::TrackIn(_) => (edge, at, true),
            Handle::ShowOut | Handle::TrackOut(_) => (at, edge, false),
            Handle::TrimStart | Handle::TrimEnd | Handle::CutStart(_) => {
                // A bracket: [ at the start, ] at the end and where a set
                // break cut out starts (the track before ends there).
                let x = x_of(at);
                if x < rect.left() - 10.0 || x > rect.right() + 10.0 {
                    continue;
                }
                let w = if active == Some(h) { 3.0 } else { 2.0 };
                let stroke = Stroke::new(w, crate::theme::desk().trim);
                let inward = if h == Handle::TrimStart { 6.0 } else { -6.0 };
                painter.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, wave.bottom())], stroke);
                for y in [wave.top() + 1.0, wave.bottom() - 1.0] {
                    painter.line_segment([Pos2::new(x, y), Pos2::new(x + inward, y)], stroke);
                }
                continue;
            }
        };
        let (xa, xb) = (x_of(a), x_of(b));
        if b > a && xb >= wave.left() && xa <= wave.right() {
            let gain = |x: f32| {
                let t = ((frame_at(x) - a) / (b - a)).clamp(0.0, 1.0);
                curve.gain(if rising { t } else { 1.0 - t }) as f32
            };
            let (x0, x1) = (xa.max(wave.left()), xb.min(wave.right()));
            for c in 0..ch {
                let (top, lane_h) = lane(edges, wave, c, ch);
                let y = |x: f32| top + lane_h - gain(x) * (lane_h - 2.0) - 1.0;
                let mut pts = Vec::new();
                let mut x = x0;
                while x <= x1 {
                    let yy = y(x);
                    painter.line_segment(
                        [Pos2::new(x, top), Pos2::new(x, yy)],
                        Stroke::new(1.0, Color32::from_black_alpha(110)),
                    );
                    pts.push(Pos2::new(x, yy));
                    x += 1.0;
                }
                pts.push(Pos2::new(x1, y(x1)));
                painter.add(egui::Shape::line(pts, Stroke::new(1.5, crate::theme::desk().fade)));
            }
        }
        // The square to drag it by: filled when there's a fade.
        let Some(r) = handle_rect(h, x_of(at), rect) else { continue };
        if r.right() < rect.left() || r.left() > rect.right() {
            continue;
        }
        if active == Some(h) {
            painter.rect_filled(r.expand(1.0), 1.0, crate::theme::desk().gray(255));
        } else if b > a {
            painter.rect_filled(r, 1.0, crate::theme::desk().fade);
        } else {
            painter.rect_stroke(
                r,
                1.0,
                Stroke::new(1.0, crate::theme::desk().fade.gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
        }
    }

    // What the hovered or dragged handle is, and its setting.
    let Some(h) = active else { return };
    let Some(&(_, edge, at)) = handles.iter().find(|(k, _, _)| *k == h) else { return };
    let secs = (at - edge).abs() / rate.max(1) as f64;
    let text = match h {
        Handle::TrimStart => format!("show starts at {} (drag; double-click to clear)", clock(at as u64, rate)),
        Handle::TrimEnd => format!("show ends at {} (drag; double-click to clear)", clock(at as u64, rate)),
        Handle::ShowIn => format!("show fades in over {secs:.2} s"),
        Handle::ShowOut => format!("show fades out over {secs:.2} s"),
        Handle::TrackIn(i) => format!("track {} fades in over {secs:.2} s", i + 1),
        Handle::TrackOut(i) => format!("track {} fades out over {secs:.2} s", i + 1),
        Handle::CutStart(i) => format!(
            "set break cut out from {} to {} (drag; double-click to put it back)",
            clock(at as u64, rate),
            clock(ed.marks.get(i).map_or(0, |m| m.frame), rate)
        ),
    };
    let x = x_of(at);
    let right_side = matches!(h, Handle::TrimStart | Handle::ShowIn | Handle::TrackIn(_));
    let (pos, align) = if right_side {
        (Pos2::new(x + 12.0, wave.top() + 30.0), Align2::LEFT_TOP)
    } else {
        (Pos2::new(x - 12.0, wave.top() + 30.0), Align2::RIGHT_TOP)
    };
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), Color32::WHITE);
    let r = align.anchor_size(pos, galley.size()).expand(3.0);
    painter.rect_filled(r, 3.0, Color32::from_black_alpha(200));
    painter.galley(r.min + Vec2::splat(3.0), galley, Color32::WHITE);
}

/// A tick spacing in seconds that gives labels roughly `min_px` apart.
fn tick_step(secs_per_px: f64, min_px: f64) -> f64 {
    let want = secs_per_px * min_px;
    for s in [
        0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0,
        600.0, 900.0, 1800.0,
    ] {
        if s >= want {
            return s;
        }
    }
    3600.0
}

/// Lane `c` of `ch`'s top and height: from `edges` (each lane's top, then
/// the last one's bottom, as the user sized them), or `wave` shared equally.
fn lane(edges: &[f32], wave: Rect, c: usize, ch: usize) -> (f32, f32) {
    if edges.len() == ch + 1 && c < ch {
        (edges[c], edges[c + 1] - edges[c])
    } else {
        let h = wave.height() / ch.max(1) as f32;
        (wave.top() + c as f32 * h, h)
    }
}

fn draw_wave(ed: &EditorState, painter: &egui::Painter, rect: Rect, edges: &[f32], rate: u32, pos: u64) {
    let Some(f) = &ed.file else { return };
    painter.rect_filled(rect, 2.0, crate::theme::desk().gray(16));
    let ruler_h = 16.0;
    let wave = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + ruler_h), rect.max);

    // Alternate the shade of every other track.
    let x_of = |frame: f64| rect.left() + ((frame - ed.view_start) / ed.fpp) as f32;
    for (i, m) in ed.marks.iter().enumerate() {
        if i % 2 == 1 {
            let end = ed.marks.get(i + 1).map_or(f.frames, |n| n.frame);
            let a = x_of(m.frame as f64).max(wave.left());
            let b = x_of(end as f64).min(wave.right());
            if b > a {
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(a, wave.top()), Pos2::new(b, wave.bottom())),
                    0.0,
                    crate::theme::desk().gray(26),
                );
            }
        }
    }

    // Time ruler.
    let secs_per_px = ed.fpp / rate as f64;
    let step = tick_step(secs_per_px, 90.0);
    let first = (ed.view_start / rate as f64 / step).floor() as i64;
    let mut k = first;
    loop {
        let t = k as f64 * step;
        let x = x_of(t * rate as f64);
        if x > rect.right() {
            break;
        }
        if x >= rect.left() {
            painter.line_segment(
                [Pos2::new(x, rect.top() + ruler_h - 5.0), Pos2::new(x, rect.top() + ruler_h)],
                Stroke::new(1.0, crate::theme::desk().gray(160)),
            );
            painter.text(
                Pos2::new(x + 2.0, rect.top() + 1.0),
                Align2::LEFT_TOP,
                if step < 0.01 { format!("{:.3}s", t) } else { clock((t * rate as f64).round() as u64, rate) },
                FontId::monospace(10.0),
                crate::theme::desk().gray(160),
            );
        }
        k += 1;
    }

    // Channels, one lane each.
    let peaks = f.peaks.peaks.lock().unwrap_or_else(|e| e.into_inner());
    let ch = peaks.channels.max(1);
    let detail = ed.detail.as_ref().filter(|_| ed.fpp < peaks.finest_bucket() as f64);
    for c in 0..ch {
        let (top, lane_h) = lane(edges, wave, c, ch);
        let mid = top + lane_h / 2.0;
        let half = lane_h / 2.0 - 1.0;
        painter.line_segment(
            [Pos2::new(wave.left(), mid), Pos2::new(wave.right(), mid)],
            Stroke::new(1.0, crate::theme::desk().gray(50)),
        );
        if c > 0 {
            painter.line_segment(
                [Pos2::new(wave.left(), top), Pos2::new(wave.right(), top)],
                Stroke::new(1.0, crate::theme::desk().gray(40)),
            );
        }
        let y = |v: f32| mid - v.clamp(-1.0, 1.0) * half;
        // Close up with samples: a line through them.
        if let Some(d) = detail {
            if ed.fpp < 2.0 {
                let a = (ed.view_start.floor() as u64).max(d.start);
                let b = ((ed.view_start + ed.fpp * wave.width() as f64).ceil() as u64 + 1).min(d.start + d.frames());
                if b > a {
                    let pts: Vec<Pos2> = (a..b)
                        .map(|fr| Pos2::new(x_of(fr as f64), y(d.samples[(fr - d.start) as usize * d.channels + c])))
                        .collect();
                    painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.0, crate::theme::desk().wave)));
                    if ed.fpp < 0.15 {
                        for p in pts {
                            painter.circle_filled(p, 2.0, crate::theme::desk().wave);
                        }
                    }
                    continue;
                }
            }
        }
        for x in 0..wave.width() as usize {
            let a = ed.view_start + x as f64 * ed.fpp;
            let b = a + ed.fpp;
            let mm = match detail {
                Some(d) if a >= d.start as f64 && b <= (d.start + d.frames()) as f64 => {
                    let i0 = (a as u64 - d.start) as usize;
                    let i1 = ((b.ceil() as u64 - d.start) as usize).max(i0 + 1).min(d.frames() as usize);
                    let mut lo = f32::MAX;
                    let mut hi = f32::MIN;
                    for i in i0..i1 {
                        let v = d.samples[i * d.channels + c];
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                    (i1 > i0).then_some((lo, hi))
                }
                _ => peaks.range(c, a, b),
            };
            if let Some((lo, hi)) = mm {
                let px = wave.left() + x as f32 + 0.5;
                let (y0, y1) = (y(hi), y(lo));
                painter.line_segment(
                    [Pos2::new(px, y0), Pos2::new(px, y1.max(y0 + 1.0))],
                    Stroke::new(1.0, crate::theme::desk().wave),
                );
            }
        }
    }
    drop(peaks);

    // Clips: a red band over the channel, with its edges marked, where the
    // waveform is cut off at full scale.
    if let Some(Ok(r)) = f.clips.result.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let vs = ed.view_start;
        let ve = vs + ed.fpp * wave.width() as f64;
        // Clips are short; start a little before the view for one that runs into it.
        let first = r.events.partition_point(|e| (e.start as f64) < vs - (1 << 16) as f64);
        let mut last_x = vec![f32::NEG_INFINITY; ch];
        for e in &r.events[first..] {
            if e.start as f64 > ve {
                break;
            }
            let c = e.channel as usize;
            if c >= ch {
                continue;
            }
            let x0 = x_of(e.start as f64);
            let x1 = x_of((e.start + e.len as u64) as f64).max(x0 + 2.0);
            if x1 < wave.left() || x1 <= last_x[c] + 0.5 {
                continue;
            }
            last_x[c] = x1;
            let (top, lane_h) = lane(edges, wave, c, ch);
            let band =
                Rect::from_min_max(Pos2::new(x0.max(wave.left()), top), Pos2::new(x1.min(wave.right()), top + lane_h));
            painter.rect_filled(band, 0.0, CLIP_RED.gamma_multiply(0.3));
            for y in [band.top() + 1.0, band.bottom() - 1.0] {
                painter
                    .line_segment([Pos2::new(band.left(), y), Pos2::new(band.right(), y)], Stroke::new(2.0, CLIP_RED));
            }
        }
    }

    // Suggested splits: the gap shaded, a dashed line where the split would go.
    for (i, g) in ed.suggestions.iter().enumerate() {
        let (a, b) = (x_of(g.start as f64), x_of(g.end as f64));
        if b < rect.left() - 20.0 || a > rect.right() + 20.0 {
            continue;
        }
        let current = ed.suggested == Some(i);
        let band = Rect::from_min_max(
            Pos2::new(a.max(wave.left()), wave.top()),
            Pos2::new(b.min(wave.right()), wave.bottom()),
        );
        if band.width() > 0.0 {
            painter.rect_filled(
                band,
                0.0,
                crate::theme::desk().suggest.gamma_multiply(if current { 0.16 } else { 0.08 }),
            );
        }
        let x = x_of(g.split as f64);
        let stroke = Stroke::new(if current { 2.0 } else { 1.0 }, crate::theme::desk().suggest);
        let mut y = wave.top() + 14.0;
        while y < wave.bottom() {
            painter.line_segment([Pos2::new(x, y), Pos2::new(x, (y + 6.0).min(wave.bottom()))], stroke);
            y += 10.0;
        }
        let r = Rect::from_min_size(Pos2::new(x, wave.top()), Vec2::new(14.0, 13.0));
        if current {
            painter.rect_filled(r, 2.0, crate::theme::desk().suggest);
            painter.text(r.center(), Align2::CENTER_CENTER, "?", FontId::monospace(10.0), Color32::BLACK);
        } else {
            painter.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Inside);
            painter.text(r.center(), Align2::CENTER_CENTER, "?", FontId::monospace(10.0), crate::theme::desk().suggest);
        }
    }

    // Split points.
    for (i, m) in ed.marks.iter().enumerate().skip(1) {
        let x = x_of(m.frame as f64);
        if x < rect.left() - 20.0 || x > rect.right() + 20.0 {
            continue;
        }
        let color = if ed.selected == Some(i) { crate::theme::desk().selected } else { crate::theme::desk().mark };
        painter.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, wave.bottom())], Stroke::new(1.5, color));
        let label = format!("{:02}", i + 1);
        let r = Rect::from_min_size(Pos2::new(x, wave.top()), Vec2::new(20.0, 13.0));
        painter.rect_filled(r, 2.0, color);
        painter.text(r.center(), Align2::CENTER_CENTER, label, FontId::monospace(10.0), Color32::BLACK);
    }

    // Playhead.
    let x = x_of(pos as f64);
    if x >= rect.left() && x <= rect.right() {
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.5, crate::theme::desk().playhead),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An editor with a silent one-minute recording at 44.1 kHz open.
    fn opened(dir: &Path) -> EditorState {
        use taper_core::audio::PcmWrite;
        let path = dir.join("show.wav");
        let f = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
        let mut w: Box<dyn PcmWrite> = Box::new(taper_core::wav::WavWriter::create(&path, f).unwrap());
        w.write(&vec![0u8; 44100 * 60 * 4]).unwrap();
        w.finish().unwrap();
        let mut ed = EditorState::default();
        ed.set_recording(Recording::file(&path));
        let ctx = egui::Context::default();
        ed.load(&ctx);
        // It opens in the background.
        for _ in 0..500 {
            ed.poll_open(&ctx);
            if !ed.is_opening() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(ed.file.is_some(), "{}", ed.message);
        ed
    }

    #[test]
    fn trims_stop_at_the_splits_and_undo_takes_them_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut ed = opened(dir.path());
        let s = 44100u64;
        ed.marks.push(Mark::at(10 * s));
        ed.marks.push(Mark::at(50 * s));
        ed.checkpoint();
        // Dragged past the first split, the start stops a CD frame short of it.
        ed.drag_handle(Handle::TrimStart, 20.0 * s as f64, 44100);
        assert_eq!(ed.trim.start, 10 * s - 588);
        ed.drag_handle(Handle::TrimStart, 3.0 * s as f64, 44100);
        assert_eq!(ed.trim.start, 3 * s);
        // Dragged to the end, the tail isn't trimmed at all.
        ed.drag_handle(Handle::TrimEnd, 70.0 * s as f64, 44100);
        assert_eq!(ed.trim.end, None);
        ed.drag_handle(Handle::TrimEnd, 55.0 * s as f64, 44100);
        assert_eq!(ed.trim.end, Some(55 * s));
        // Track 1 now runs 3 s to 10 s; the last 50 s to 55 s.
        let planned = ed.planned_tracks();
        assert!((planned[0].seconds - 7.0).abs() < 1e-9 && (planned[2].seconds - 5.0).abs() < 1e-9, "{planned:?}");
        // No split in the trimmed parts, or the trims past a split.
        ed.add_mark(s);
        assert_eq!(ed.marks.len(), 3);
        ed.trim_at(true, 20 * s, 44100);
        assert_eq!(ed.trim.start, 3 * s);
        ed.undo();
        assert_eq!(ed.trim, Trim::default());
        ed.redo();
        assert_eq!(ed.trim, Trim { start: 3 * s, end: Some(55 * s) });
    }

    #[test]
    fn a_set_break_is_cut_out_between_two_splits_and_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut ed = opened(dir.path());
        let s = 44100u64;
        for at in [10, 25, 35, 50] {
            ed.marks.push(Mark::at(at * s));
        }
        ed.marks[2].title = "set break".into();
        // The first and last tracks are the trims' job.
        ed.cut_track(0);
        ed.cut_track(4);
        assert_eq!(ed.marks.len(), 5);
        assert!(ed.message.contains("Trim end"), "{}", ed.message);
        // The playhead in 25-35 s: that track is cut out.
        ed.seek(30 * s);
        ed.cut_or_restore_at_playhead();
        assert_eq!(
            ed.marks.iter().map(|m| (m.frame, m.cut_from)).collect::<Vec<_>>(),
            [(0, None), (10 * s, None), (35 * s, Some(25 * s)), (50 * s, None)]
        );
        assert!(ed.message.contains("set break"), "{}", ed.message);
        // Track 2 ends where the set break starts.
        let planned = ed.planned_tracks();
        assert!((planned[1].seconds - 15.0).abs() < 1e-9, "{planned:?}");
        assert_eq!(ed.cut_at(30 * s), Some(2));
        // No split inside it; the bracket stays between the splits.
        ed.add_mark(30 * s);
        assert_eq!(ed.marks.len(), 4);
        ed.checkpoint();
        ed.drag_handle(Handle::CutStart(2), 5.0 * s as f64, 44100);
        assert_eq!(ed.marks[2].cut_from, Some(10 * s + 588));
        ed.drag_handle(Handle::CutStart(2), 40.0 * s as f64, 44100);
        assert_eq!(ed.marks[2].cut_from, Some(35 * s - 588));
        ed.drag_handle(Handle::CutStart(2), 24.0 * s as f64, 44100);
        assert_eq!(ed.marks[2].cut_from, Some(24 * s));
        // The split after it can't move back into it.
        let (lo, _) = ed.split_range(2, 44100);
        assert_eq!(lo, (24 * s + 588) as f64);
        // Track 2's fade out ends at the bracket.
        let out = ed.handles(44100).into_iter().find(|(h, _, _)| *h == Handle::TrackOut(1)).unwrap();
        assert_eq!(out.1, (24 * s) as f64);
        // B in the set break puts it back, as a track.
        ed.seek(30 * s);
        ed.cut_or_restore_at_playhead();
        assert_eq!(
            ed.marks.iter().map(|m| (m.frame, m.cut_from)).collect::<Vec<_>>(),
            [(0, None), (10 * s, None), (24 * s, None), (35 * s, None), (50 * s, None)]
        );
        ed.undo();
        assert_eq!(ed.marks[2].cut_from, Some(24 * s));
        // Deleting the split after it gives the set break back to the track before.
        ed.selected = Some(2);
        ed.delete_selected();
        assert_eq!(ed.marks.len(), 3);
        assert!(ed.marks.iter().all(|m| m.cut_from.is_none()));
        assert!(ed.message.contains("set break"), "{}", ed.message);
    }

    #[test]
    fn a_cue_sheet_past_the_end_leaves_the_splits() {
        let dir = tempfile::tempdir().unwrap();
        let mut ed = opened(dir.path());
        ed.marks.push(Mark::at(10 * 44100));
        let before = ed.marks.clone();
        // The recording is a minute long; the sheet's tracks start later.
        let cue = dir.path().join("show.cue");
        std::fs::write(
            &cue,
            "FILE \"show.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 02:00:00\n  TRACK 02 AUDIO\n    INDEX 01 03:00:00\n",
        )
        .unwrap();
        ed.import_cue(&cue);
        assert_eq!(ed.marks, before, "{}", ed.message);
        assert!(ed.message.contains("after the end"), "{}", ed.message);
        // With no splits at all, there is no track under the cursor.
        ed.marks.clear();
        assert_eq!(ed.cursor_in_track(), None);
    }

    #[test]
    fn fades_stay_inside_their_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let mut ed = opened(dir.path());
        let s = 44100.0;
        ed.marks.push(Mark::at(10 * 44100));
        ed.marks.push(Mark::at(20 * 44100));
        // Track 2 (10 s to 20 s): fades in over 2.5 s, out over at most its length.
        ed.drag_handle(Handle::TrackIn(1), 12.5 * s, 44100);
        assert_eq!(ed.marks[1].fade_in, 2.5);
        ed.drag_handle(Handle::TrackOut(1), 0.0, 44100);
        assert_eq!(ed.marks[1].fade_out, 10.0);
        // Dragged the wrong way: no fade.
        ed.drag_handle(Handle::TrackIn(1), 5.0 * s, 44100);
        assert_eq!(ed.marks[1].fade_in, 0.0);
        // The show's fades go on the panel's settings, and 0 turns one off.
        ed.drag_handle(Handle::ShowIn, 4.0 * s, 44100);
        assert_eq!((ed.show_fades.in_on, ed.show_fades.fade_in()), (true, 4.0));
        ed.drag_handle(Handle::ShowOut, 59.0 * s, 44100);
        assert_eq!(ed.show_fades.fade_out(), 1.0);
        ed.reset_handle(Handle::ShowIn);
        assert_eq!((ed.show_fades.in_on, ed.show_fades.fade_in), (false, 4.0));
        // Deleting split 3 hands track 3's fade out to track 2, which now
        // ends where track 3 did.
        ed.marks[2].fade_out = 3.0;
        ed.selected = Some(2);
        ed.delete_selected();
        assert_eq!(ed.marks.len(), 2);
        assert_eq!(ed.marks[1].fade_out, 3.0);
        // The handles are where the fades end.
        let h = ed.handles(44100);
        let out = h.iter().find(|(k, _, _)| *k == Handle::TrackOut(0)).unwrap();
        assert_eq!(out.1, 10.0 * s);
    }

    #[test]
    fn keys_go_from_split_to_split_and_to_the_trims() {
        let dir = tempfile::tempdir().unwrap();
        let mut ed = opened(dir.path());
        let s = 44100;
        ed.marks.push(Mark::at(10 * s));
        ed.marks.push(Mark::at(20 * s));
        ed.trim.start = 2 * s;
        ed.trim.end = Some(50 * s);
        // Next split, from before the first track.
        ed.seek(0);
        ed.jump_to_split(true, 44100);
        assert_eq!((ed.cursor, ed.selected), (2 * s, None), "the first track starts at the trim");
        ed.jump_to_split(true, 44100);
        assert_eq!((ed.cursor, ed.selected), (10 * s, Some(1)));
        ed.jump_to_split(true, 44100);
        assert_eq!((ed.cursor, ed.selected), (20 * s, Some(2)));
        // No split after the last: it stays.
        ed.jump_to_split(true, 44100);
        assert_eq!(ed.cursor, 20 * s);
        // Back, from inside a track: that track's start, then the one before.
        ed.seek(15 * s);
        ed.jump_to_split(false, 44100);
        assert_eq!((ed.cursor, ed.selected), (10 * s, Some(1)));
        ed.jump_to_split(false, 44100);
        assert_eq!((ed.cursor, ed.selected), (2 * s, None));
        ed.jump_to_split(false, 44100);
        assert_eq!(ed.cursor, 2 * s);
        // Start and end are the trims; again there, the recording's own.
        ed.seek(30 * s);
        ed.go_to_edge(false, 44100);
        assert_eq!(ed.cursor, 2 * s);
        ed.go_to_edge(false, 44100);
        assert_eq!(ed.cursor, 0);
        ed.go_to_edge(true, 44100);
        assert_eq!(ed.cursor, 50 * s);
        ed.go_to_edge(true, 44100);
        assert_eq!(ed.cursor, 60 * s);
        // Untrimmed, the start is the recording's.
        ed.trim = Trim::default();
        ed.seek(30 * s);
        ed.go_to_edge(false, 44100);
        assert_eq!(ed.cursor, 0);
        // A split far out of view is scrolled to.
        ed.fpp = 100.0;
        ed.last_width = 800.0;
        ed.view_start = 0.0;
        ed.jump_to_split(true, 44100);
        assert!(ed.view_start > 0.0 && (ed.view_start..ed.view_start + 80_000.0).contains(&(10.0 * s as f64)));
    }

    #[test]
    fn clock_formats() {
        assert_eq!(clock(44100 * 61 + 22050, 44100), "1:01.50");
        assert_eq!(clock(48000 * 3725, 48000), "1:02:05.00");
    }

    #[test]
    fn cd_frame_conversion() {
        assert_eq!(from_cd_frames(75, 48000), 48000);
        let mut ed = EditorState::default();
        assert_eq!(ed.snap_frame(600.0, 44100), 588);
        ed.snap = false;
        assert_eq!(ed.snap_frame(600.0, 44100), 600);
    }

    fn named(titles: &[&str]) -> Vec<Mark> {
        titles
            .iter()
            .enumerate()
            .map(|(i, t)| Mark { frame: i as u64, title: t.to_string(), ..Default::default() })
            .collect()
    }

    fn titles(marks: &[Mark]) -> Vec<&str> {
        marks.iter().map(|m| m.title.as_str()).collect()
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn setlist_fills_from_the_chosen_split() {
        // The taper split off the stage banter first, so songs start at split 2.
        let mut marks = named(&["Banter", "", "", "", "old"]);
        let placed = fill_titles(&mut marks, 1, &strings(&["Bertha", "Sugaree", "Jack Straw"]));
        assert_eq!(placed, 3);
        assert_eq!(titles(&marks), ["Banter", "Bertha", "Sugaree", "Jack Straw", "old"]);
        // More songs than splits: the extra ones are left over.
        let mut marks = named(&["", ""]);
        assert_eq!(fill_titles(&mut marks, 0, &strings(&["A", "B", "C"])), 2);
        assert_eq!(titles(&marks), ["A", "B"]);
    }

    #[test]
    fn inserting_a_name_shifts_the_rest_down() {
        // A story mid-show that isn't on the setlist.
        let mut marks = named(&["A", "B", "C", ""]);
        assert_eq!(insert_title(&mut marks, 1), None);
        assert_eq!(titles(&marks), ["A", "", "B", "C"]);
        // The last name falls off the end and is handed back.
        assert_eq!(insert_title(&mut marks, 0), Some("C".to_string()));
        assert_eq!(titles(&marks), ["", "A", "", "B"]);
        assert_eq!(insert_title(&mut marks, 9), None);
    }

    #[test]
    fn removing_a_name_shifts_the_rest_up() {
        let mut marks = named(&["A", "B", "C", "D"]);
        remove_title(&mut marks, 1);
        assert_eq!(titles(&marks), ["A", "C", "D", ""]);
        remove_title(&mut marks, 3);
        assert_eq!(titles(&marks), ["A", "C", "D", ""]);
        remove_title(&mut marks, 9);
        assert_eq!(titles(&marks), ["A", "C", "D", ""]);
    }

    #[test]
    fn shifting_names_in_moves_the_rest_down() {
        let mut marks = named(&["A", "D", "E", "F"]);
        let lost = shift_in_titles(&mut marks, 1, &strings(&["B", "C"]));
        assert_eq!(titles(&marks), ["A", "B", "C", "D"]);
        assert_eq!(lost, ["E", "F"]);
        // Empty names that fall off aren't lost names.
        let mut marks = named(&["A", "C", ""]);
        assert!(shift_in_titles(&mut marks, 1, &strings(&["B"])).is_empty());
        assert_eq!(titles(&marks), ["A", "B", "C"]);
        // Past the end: the names have nowhere to go.
        assert_eq!(shift_in_titles(&mut marks, 9, &strings(&["X", ""])), ["X"]);
    }

    #[test]
    fn deleting_named_splits_offers_to_keep_the_order() {
        // Delete split 3 (B), then split 2 (A): one offer, A then B.
        let mut ed =
            EditorState { marks: named(&["Banter", "A", "B", "C", "D"]), selected: Some(2), ..Default::default() };
        ed.delete_selected();
        ed.selected = Some(1);
        ed.delete_selected();
        assert_eq!(titles(&ed.marks), ["Banter", "C", "D"]);
        ed.keep_names_in_order();
        assert_eq!(titles(&ed.marks), ["Banter", "A", "B"]);
        assert!(ed.name_offer().is_none());
        // A delete after another change starts a new offer.
        ed.undo();
        ed.marks[2].title = "typed".into();
        ed.selected = Some(1);
        ed.delete_selected();
        assert_eq!(ed.name_offer().map(|o| o.titles.clone()), Some(strings(&["C"])));
        // An unnamed split, or the last one, has nothing to offer.
        ed.marks = named(&["A", "", "B"]);
        ed.name_offer = None;
        ed.selected = Some(1);
        ed.delete_selected();
        assert!(ed.name_offer().is_none());
        ed.selected = Some(1);
        ed.delete_selected();
        assert!(ed.name_offer().is_none());
        // Any change to the splits takes the offer away.
        ed.marks = named(&["A", "B", "C"]);
        ed.selected = Some(1);
        ed.delete_selected();
        assert!(ed.name_offer().is_some());
        ed.marks[1].frame += 1;
        assert!(ed.name_offer().is_none());
    }

    #[test]
    fn unplaced_lists_songs_no_split_has() {
        let songs = strings(&["Bertha", "Playing in the Band >", "Drums", "Playing in the Band"]);
        let marks = named(&["Intro", "bertha", "Playing in the Band", "Story"]);
        assert_eq!(unplaced(&songs, &marks), ["Drums", "Playing in the Band"]);
    }
}
