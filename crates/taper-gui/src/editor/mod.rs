//! The Editor tab: a CD Wave Editor-style view of one recording, with
//! playback, split points (track markers), cue sheets and splitting.

mod clipscan;
pub(crate) mod meter;
mod peaks;
mod player;
mod source;

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};

use super::*;
use clipscan::ClipJob;
use eframe::egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use meter::{Meter, CLIP_RED};
use peaks::PeakJob;
use player::Player;
use source::SeekSource;
use taper_core::cue::{self, CueSheet, CueTrack};
use taper_core::effects::ProcessOptions;
use taper_core::ops::SplitNames;
use taper_core::recenter::{Recenter, Status, MAX_CORRECTION_DB};
use taper_core::PcmFormat;

/// A track start. The first is always at frame 0.
#[derive(Clone, Debug)]
struct Mark {
    frame: u64,
    title: String,
    performer: String,
}

impl Mark {
    fn at(frame: u64) -> Mark {
        Mark { frame, title: String::new(), performer: String::new() }
    }
}

struct Loaded {
    path: PathBuf,
    format: PcmFormat,
    frames: u64,
    peaks: PeakJob,
    /// Clipping found in the file (filled in the background).
    clips: ClipJob,
}

/// A change to the split names from a split's menu.
enum NameOp {
    Insert,
    Remove,
    Set(String),
}

/// A setlist found for the split names.
struct Found {
    /// Each song as a name, in order (segues marked).
    songs: Vec<(String, bool)>,
    /// Where it came from, for the attribution line.
    note: String,
    /// The show's artist and date as the site has them.
    artist: String,
    date: String,
}

/// Names tapers give tracks that aren't songs, offered in each split's menu.
const EXTRA_NAMES: [&str; 7] = ["Intro", "Crowd", "Banter", "Tuning", "Story", "Encore Break", "Outro"];

/// The setlist's song names, with " >" after songs that segue on if asked.
fn song_names(setlist: &[(String, bool)], segues: bool) -> Vec<String> {
    setlist.iter().map(|(n, seg)| if *seg && segues { format!("{n} >") } else { n.clone() }).collect()
}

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
    file: Option<Loaded>,
    /// First frame at the left edge, and frames per pixel.
    view_start: f64,
    fpp: f64,
    cursor: u64,
    marks: Vec<Mark>,
    selected: Option<usize>,
    dragging: Option<usize>,
    snap: bool,
    album_title: String,
    album_performer: String,
    pattern: String,
    audition: bool,
    use_convert_format: bool,
    player: Option<Player>,
    meter: Meter,
    options_key: String,
    detail: Option<Detail>,
    detail_rx: Option<Receiver<Detail>>,
    detail_want: Option<(u64, u64)>,
    message: String,
    last_width: f32,
    undo: Vec<Vec<Mark>>,
    redo: Vec<Vec<Mark>>,
    /// Silence finder: level (dBFS) and shortest gap (seconds).
    gap_db: f64,
    gap_secs: f64,
    /// A meter for each mixer track.
    track_meters: Vec<meter::TrackMeter>,
    /// The mixer dock and the split list are showing.
    show_mixer: bool,
    show_splits: bool,
    /// The file the mixer's tracks were last made for.
    tracks_for: Option<PathBuf>,
    /// Show date, for the tags and the setlist lookup.
    show_date: String,
    /// A setlist link to read instead of looking the show up.
    setlist_url: String,
    /// The setlist being looked up.
    setlist_rx: Option<Receiver<Result<Found, String>>>,
    /// The setlist as found: each song and whether it segues on.
    setlist: Vec<(String, bool)>,
    /// Song names from the setlist, in order (with " >" on segues if asked).
    songs: Vec<String>,
    /// Where the setlist came from, or what went wrong.
    setlist_note: String,
    /// The split the setlist fills from (0-based).
    fill_from: usize,
    /// Add " >" to songs that go straight into the next one.
    segues: bool,
    /// Stereo recentering: on/off, and its settings (amount in percent).
    pub(crate) recenter_on: bool,
    rc_amount: f64,
    rc_response: f64,
    rc_bands: bool,
    rc_bass_on: bool,
    rc_bass_hz: f64,
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState {
            file: None,
            view_start: 0.0,
            fpp: 1000.0,
            cursor: 0,
            marks: vec![Mark::at(0)],
            selected: None,
            dragging: None,
            snap: true,
            album_title: String::new(),
            album_performer: String::new(),
            pattern: "%n %t".into(),
            audition: true,
            use_convert_format: false,
            player: None,
            meter: Meter::default(),
            options_key: String::new(),
            detail: None,
            detail_rx: None,
            detail_want: None,
            message: String::new(),
            last_width: 800.0,
            undo: Vec::new(),
            redo: Vec::new(),
            gap_db: -40.0,
            gap_secs: 2.0,
            track_meters: Vec::new(),
            show_mixer: true,
            show_splits: true,
            tracks_for: None,
            show_date: String::new(),
            setlist_url: String::new(),
            setlist_rx: None,
            setlist: Vec::new(),
            songs: Vec::new(),
            setlist_note: String::new(),
            fill_from: 0,
            segues: false,
            recenter_on: false,
            rc_amount: 100.0,
            rc_response: Recenter::default().response,
            rc_bands: false,
            rc_bass_on: false,
            rc_bass_hz: 100.0,
        }
    }
}

const MARK_COLOR: Color32 = Color32::from_rgb(240, 150, 40);
const SELECTED_COLOR: Color32 = Color32::from_rgb(255, 220, 60);
const PLAYHEAD_COLOR: Color32 = Color32::from_rgb(90, 220, 120);
const WAVE_COLOR: Color32 = Color32::from_rgb(70, 150, 230);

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

/// Frames of one CD frame (1/75 s), the unit of cue sheets.
fn cd_frame(rate: u32) -> f64 {
    rate as f64 / 75.0
}

fn to_cd_frames(frame: u64, rate: u32) -> u64 {
    (frame as f64 / cd_frame(rate)).round() as u64
}

fn from_cd_frames(cd: u64, rate: u32) -> u64 {
    (cd as f64 * cd_frame(rate)).round() as u64
}

/// The settings live playback uses, and a key that changes when they do.
/// Recentering comes from the editor itself, whatever `o` says.
fn preview_options(o: &ProcessOptions, recenter: Option<Recenter>) -> (ProcessOptions, String) {
    let p = ProcessOptions {
        channels: o.channels.clone(),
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
        self.recenter_on.then(|| Recenter {
            amount: self.rc_amount / 100.0,
            response: self.rc_response,
            multiband: self.rc_bands,
            mono_bass: self.rc_bass_on.then_some(self.rc_bass_hz),
        })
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

    /// Remember the splits before a change, for undo.
    fn checkpoint(&mut self) {
        self.undo.push(self.marks.clone());
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn undo(&mut self) {
        if let Some(m) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.marks, m));
            self.selected = None;
        }
    }

    fn redo(&mut self) {
        if let Some(m) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.marks, m));
            self.selected = None;
        }
    }

    fn add_mark(&mut self, frame: u64) {
        let Some(f) = &self.file else { return };
        let frame = self.snap_frame(frame as f64, f.format.sample_rate);
        if frame == 0 || frame >= f.frames || self.marks.iter().any(|m| m.frame == frame) {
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
                // The track's title goes with it; the previous track runs on.
                self.marks.remove(i);
            }
        }
    }

    fn load(&mut self, path: &Path, ctx: &egui::Context) {
        self.player = None;
        self.detail = None;
        self.detail_rx = None;
        self.detail_want = None;
        self.marks = vec![Mark::at(0)];
        self.undo.clear();
        self.redo.clear();
        self.selected = None;
        self.cursor = 0;
        match SeekSource::open(path) {
            Ok(src) => {
                let peaks = PeakJob::start(path.into(), src.format.channels as usize, src.frames, ctx.clone());
                let clips = ClipJob::start(path.into(), ctx.clone());
                self.file = Some(Loaded { path: path.into(), format: src.format, frames: src.frames, peaks, clips });
                self.meter.reset();
                self.fit(self.last_width);
                self.message = String::new();
                self.prefill_show(path);
                // A cue sheet next to the file: load its split points.
                let cue_path = path.with_extension("cue");
                if cue_path.is_file() {
                    self.import_cue(&cue_path);
                }
            }
            Err(e) => {
                self.file = None;
                self.message = format!("Can't open {}: {e}", path.display());
            }
        }
    }

    /// Fill in the band, album and date from the file's tags, or the date
    /// from a taper-style file or folder name, where they're still empty.
    fn prefill_show(&mut self, path: &Path) {
        let tags = taper_core::tags::read(path).unwrap_or_default();
        let fill = |field: &mut String, v: Option<String>| {
            if field.trim().is_empty() {
                if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
                    *field = v.trim().to_string();
                }
            }
        };
        fill(&mut self.album_performer, tags.album_artist.clone().or(tags.artist.clone()));
        fill(&mut self.album_title, tags.album.clone());
        let named = [path.file_stem(), path.parent().and_then(|p| p.file_name())]
            .into_iter()
            .flatten()
            .find_map(|n| taper_core::naming::parse(&n.to_string_lossy()).and_then(|(s, _)| s.date));
        let date = tags.date.as_deref().and_then(taper_core::naming::ShowDate::parse).or(named).map(|d| d.long());
        fill(&mut self.show_date, date);
    }

    /// Look the setlist up in the background (a link if one is given,
    /// otherwise by band and date).
    fn start_setlist(&mut self, keys: taper_core::setlists::Keys, ctx: &egui::Context) {
        let url = self.setlist_url.trim().to_string();
        let artist = self.album_performer.trim().to_string();
        let date = taper_core::naming::ShowDate::parse(self.show_date.trim());
        if url.is_empty() && (artist.is_empty() || date.is_none()) {
            self.setlist_note = "Give the band and the date (or paste the show's setlist link) first.".into();
            return;
        }
        let (tx, rx) = channel();
        self.setlist_rx = Some(rx);
        self.setlist_note = "Looking up the setlist…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let opts = taper_core::setlists::Options { keys, ..Default::default() };
            let res = if url.is_empty() {
                match taper_core::setlists::lookup(&opts, &artist, date.unwrap()) {
                    Ok((Some(s), _)) => Ok(s),
                    Ok((None, report)) => Err(format!("No setlist found. {}", report.lines.join("; "))),
                    Err(e) => Err(e.to_string()),
                }
            } else {
                taper_core::setlists::from_url(&opts, &url).map(|(s, _)| s).map_err(|e| e.to_string())
            };
            let found = res.map(|s| Found {
                songs: s.sets.iter().flat_map(|set| set.songs.iter().map(|g| (g.name.clone(), g.segue))).collect(),
                note: format!(
                    "Setlist from {}{}",
                    if s.source.is_empty() { s.url.clone() } else { format!("{}: {}", s.source, s.url) },
                    if s.guessed { " (read from the page as best it could: check it)" } else { "" }
                ),
                artist: s.artist.clone(),
                date: s.date.long(),
            });
            let _ = tx.send(found);
            ctx.request_repaint();
        });
    }

    fn poll_setlist(&mut self) {
        let Some(rx) = &self.setlist_rx else { return };
        match rx.try_recv() {
            Ok(Ok(f)) => {
                self.setlist = f.songs;
                self.songs = song_names(&self.setlist, self.segues);
                self.setlist_note = format!("{} songs. {}", self.songs.len(), f.note);
                if self.album_performer.trim().is_empty() {
                    self.album_performer = f.artist;
                }
                if self.show_date.trim().is_empty() {
                    self.show_date = f.date;
                }
                self.setlist_rx = None;
            }
            Ok(Err(e)) => {
                self.setlist_note = e;
                self.setlist_rx = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.setlist_rx = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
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
        let ours = f.path.file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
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
                title: t.title.clone().unwrap_or_default(),
                performer: t.performer.clone().unwrap_or_default(),
            })
            .filter(|m| m.frame < frames)
            .collect();
        // Anything before the first track's INDEX 01 stays with it.
        if let Some(m) = marks.first_mut() {
            m.frame = 0;
        }
        marks.dedup_by_key(|m| m.frame);
        self.checkpoint();
        self.marks = marks;
        self.selected = None;
        self.album_title = sheet.title.unwrap_or_default();
        self.album_performer = sheet.performer.unwrap_or_default();
        self.message = format!("Loaded {} tracks from {}", self.marks.len(), cue_path.display());
    }

    /// Add a split in the middle of every quiet gap. Returns how many were added.
    fn split_at_gaps(&mut self) -> usize {
        let Some(f) = &self.file else { return 0 };
        let rate = f.format.sample_rate;
        let frames = f.frames;
        let (runs, bucket) = {
            let p = f.peaks.peaks.lock().unwrap();
            let bucket = p.finest_bucket();
            let min = ((self.gap_secs * rate as f64) / bucket as f64).ceil().max(1.0) as usize;
            (p.quiet_runs(10f64.powf(self.gap_db / 20.0) as f32, min), bucket)
        };
        let near = rate as u64; // a second
        let mut add = Vec::new();
        for (a, b) in runs {
            let (a, b) = (a as u64 * bucket, (b as u64 * bucket).min(frames));
            // Quiet at the very start or end is not between tracks.
            if a == 0 || b >= frames {
                continue;
            }
            let mid = self.snap_frame(((a + b) / 2) as f64, rate);
            if self.marks.iter().any(|m| m.frame.abs_diff(mid) < near) {
                continue;
            }
            add.push(mid);
        }
        if !add.is_empty() {
            self.checkpoint();
            self.marks.extend(add.iter().map(|&f| Mark::at(f)));
            self.selected = None;
            self.sort_marks();
        }
        add.len()
    }

    fn cue_sheet(&self) -> Option<(CueSheet, String)> {
        let f = self.file.as_ref()?;
        let rate = f.format.sample_rate;
        let name = f.path.file_name()?.to_string_lossy().to_string();
        let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        let sheet = CueSheet {
            title: opt(&self.album_title),
            performer: opt(&self.album_performer),
            files: vec![name.clone()],
            tracks: self
                .marks
                .iter()
                .enumerate()
                .map(|(i, m)| CueTrack {
                    number: i as u32 + 1,
                    title: opt(&m.title),
                    performer: opt(&m.performer),
                    index0: None,
                    index1: to_cd_frames(m.frame, rate),
                    file: Some(name.clone()),
                })
                .collect(),
        };
        Some((sheet, name))
    }

    /// Move the playhead to the next (or previous) clip found in the file,
    /// and bring it to the middle of the view.
    fn jump_to_clip(&mut self, forward: bool) {
        let pos = self.position();
        let Some(f) = &self.file else { return };
        let target = {
            let res = f.clips.result.lock().unwrap();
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

    /// Ask for samples around the view when zoomed in past the overview's detail.
    fn want_detail(&mut self, width: f32) {
        let Some(f) = &self.file else { return };
        let bucket = f.peaks.peaks.lock().unwrap().finest_bucket() as f64;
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
        let path = f.path.clone();
        std::thread::spawn(move || {
            if let Ok(mut src) = SeekSource::open(&path) {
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
    pub(crate) fn editor_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let files = self.lossless_targets();
        // Open the first file in the list when the tab is first shown.
        if self.editor.file.is_none() && self.editor.message.is_empty() {
            if let Some(p) = files.first() {
                self.editor.load(p, ctx);
            }
        }
        let options = self.process_options().ok();
        let busy = self.busy();
        let profile = self.selected_profile.as_deref().and_then(|n| self.store.get(n));
        let keys = taper_core::setlists::Keys::from_profile(profile);
        let ed = &mut self.editor;
        let mix = &mut self.process;
        ed.poll_detail();
        ed.poll_setlist();

        // ---- file row
        ui.horizontal(|ui| {
            let current = ed.file.as_ref().map(|f| f.path.clone());
            let label = current
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "(no file)".into());
            let mut pick = None;
            egui::ComboBox::from_id_salt("editor-file")
                .selected_text(label)
                .width(320.0)
                .show_ui(ui, |ui| {
                    for p in &files {
                        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        if ui.selectable_label(current.as_ref() == Some(p), name).clicked() {
                            pick = Some(p.clone());
                        }
                    }
                })
                .response
                .help("editor.file");
            if ui.button("Open…").help("editor.open").clicked() {
                pick = rfd::FileDialog::new().add_filter("Audio", AUDIO_EXTENSIONS).pick_file();
            }
            if let Some(p) = pick {
                ed.load(&p, ctx);
            }
            if let Some(f) = &ed.file {
                let fm = f.format;
                ui.label(format!(
                    "{} Hz, {}-bit{}, {} ch, {}",
                    fm.sample_rate,
                    fm.bits_per_sample,
                    if fm.float { " float" } else { "" },
                    fm.channels,
                    clock(f.frames, fm.sample_rate)
                ));
                if !f.peaks.finished.load(Ordering::Relaxed) {
                    let done = f.peaks.done.load(Ordering::Relaxed) as f32 / f.frames.max(1) as f32;
                    ui.add(egui::ProgressBar::new(done).desired_width(120.0).text("reading"));
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                if let Some(e) = f.peaks.error.lock().unwrap().as_ref() {
                    ui.colored_label(Color32::LIGHT_RED, e);
                }
            }
        });

        let Some(rate) = ed.file.as_ref().map(|f| f.format.sample_rate) else {
            ui.add_space(20.0);
            ui.label(if ed.message.is_empty() {
                "Add a recording on the Files tab, or press Open…, to edit it here."
            } else {
                &ed.message
            });
            return;
        };
        let total = ed.file.as_ref().map_or(0, |f| f.frames);
        let n_ch = ed.file.as_ref().map_or(0, |f| f.format.channels as usize);

        // ---- the mixer's tracks are this file's channels
        if let Some(f) = &ed.file {
            let stale = mix.tracks.is_empty() || (!mix.combine && mix.tracks.iter().any(|t| t.channel >= n_ch));
            if stale && ed.tracks_for.as_ref() != Some(&f.path) {
                ed.tracks_for = Some(f.path.clone());
                crate::process_tab::make_tracks(mix, std::slice::from_ref(&f.path));
            }
        }

        // ---- keep live playback in step with the Process tab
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

        // ---- keys (not while typing in a text box)
        if !ctx.egui_wants_keyboard_input() {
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
            let (space, m, del, left, right, home, end, plus, minus, shift, next_clip) = ctx.input(|i| {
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
                )
            });
            if next_clip {
                ed.jump_to_clip(!shift);
            }
            if space {
                toggle_play(ed, &popts, &key, ctx);
            }
            if m {
                let at = ed.position();
                ed.add_mark(at);
            }
            if del {
                ed.delete_selected();
            }
            let step = if shift { rate as f64 } else { cd_frame(rate) };
            if left || right {
                let d = if left { -step } else { step };
                match ed.selected.filter(|&i| i > 0) {
                    Some(i) => {
                        ed.checkpoint();
                        let lo = ed.marks[i - 1].frame as f64 + cd_frame(rate);
                        let hi = ed.marks.get(i + 1).map_or(total as f64, |n| n.frame as f64) - cd_frame(rate);
                        let f = (ed.marks[i].frame as f64 + d).clamp(lo, hi.max(lo));
                        ed.marks[i].frame = ed.snap_frame(f, rate);
                    }
                    None => {
                        let f = (ed.position() as f64 + d).clamp(0.0, total as f64);
                        ed.seek(f as u64);
                    }
                }
            }
            if home {
                ed.seek(0);
                ed.view_start = 0.0;
            }
            if end {
                ed.seek(total);
            }
            let w = ed.last_width;
            if plus {
                ed.zoom(0.5, w / 2.0, w);
            }
            if minus {
                ed.zoom(2.0, w / 2.0, w);
            }
        }

        // ---- transport
        ui.horizontal(|ui| {
            let playing = ed.player.as_ref().is_some_and(|p| p.is_playing());
            if ui.button("Start").help("editor.start").clicked() {
                ed.seek(0);
                ed.view_start = 0.0;
            }
            if ui.button(if playing { "Pause" } else { "Play" }).help("editor.play").clicked() {
                toggle_play(ed, &popts, &key, ctx);
            }
            if ui.button("Stop").help("editor.stop").clicked() {
                if let Some(p) = &ed.player {
                    p.pause();
                    p.seek(ed.cursor);
                }
            }
            ui.monospace(format!("{} / {}", clock(ed.position(), rate), clock(total, rate)));
            ui.separator();
            let w = ed.last_width;
            if ui.button("Zoom in").help("editor.zoom_in").clicked() {
                ed.zoom(0.5, w / 2.0, w);
            }
            if ui.button("Zoom out").help("editor.zoom_out").clicked() {
                ed.zoom(2.0, w / 2.0, w);
            }
            if ui.button("Fit").help("editor.fit").clicked() {
                ed.fit(w);
            }
            ui.separator();
            ui.checkbox(&mut ed.audition, "Hear Process tab settings").help("editor.audition");
            ui.separator();
            ui.toggle_value(&mut ed.show_mixer, "Mixer").help("mixer.show");
            ui.toggle_value(&mut ed.show_splits, "Split list").help("editor.show_splits");
            if let Some(p) = &ed.player {
                ui.weak(&p.device);
                if let Some(w) = p.warning() {
                    ui.colored_label(Color32::from_rgb(220, 140, 60), w);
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
            let raw = levels.get(t.channel).copied().unwrap_or(0.0);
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
        ui.horizontal(|ui| {
            if !ed.show_mixer {
                ed.meter.show(ui, 240.0);
                ui.separator();
            }
            let Some(f) = ed.file.as_ref() else { return };
            let res = f.clips.result.lock().unwrap();
            match res.as_ref() {
                None => {
                    let done = f.clips.done.load(Ordering::Relaxed) as f32 / f.frames.max(1) as f32;
                    ui.add(egui::ProgressBar::new(done).desired_width(140.0).text("checking for clipping"));
                    ctx.request_repaint_after(std::time::Duration::from_millis(200));
                }
                Some(Err(e)) => {
                    ui.colored_label(Color32::LIGHT_RED, format!("Can't check for clipping: {e}"));
                }
                Some(Ok(r)) => {
                    let text = format!("File: {}", r.verdict());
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
        ui.horizontal(|ui| {
            ui.checkbox(&mut ed.recenter_on, "Recenter stereo").help("editor.recenter");
            ui.add_enabled_ui(ed.recenter_on, |ui| {
                ui.label("amount");
                ui.add(egui::Slider::new(&mut ed.rc_amount, 0.0..=150.0).suffix(" %").fixed_decimals(0))
                    .help("editor.recenter_amount");
                ui.label("reacts over");
                ui.add(
                    egui::DragValue::new(&mut ed.rc_response)
                        .range(0.1..=30.0)
                        .speed(0.05)
                        .fixed_decimals(1)
                        .suffix(" s"),
                )
                .help("editor.recenter_response");
                ui.checkbox(&mut ed.rc_bands, "4 bands").help("editor.recenter_bands");
                ui.checkbox(&mut ed.rc_bass_on, "Mono bass below").help("editor.recenter_mono_bass");
                ui.add_enabled(
                    ed.rc_bass_on,
                    egui::DragValue::new(&mut ed.rc_bass_hz).range(20.0..=500.0).speed(1.0).suffix(" Hz"),
                )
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
            if ui.button("Import cue…").help("editor.import_cue").clicked() {
                let dir = ed.file.as_ref().and_then(|f| f.path.parent().map(Path::to_path_buf));
                let mut d = rfd::FileDialog::new().add_filter("Cue sheet", &["cue"]);
                if let Some(dir) = dir {
                    d = d.set_directory(dir);
                }
                if let Some(p) = d.pick_file() {
                    ed.import_cue(&p);
                }
            }
            if ui.button("Export cue…").help("editor.export_cue").clicked() {
                if let (Some((sheet, name)), Some(f)) = (ed.cue_sheet(), ed.file.as_ref()) {
                    let mut d = rfd::FileDialog::new().add_filter("Cue sheet", &["cue"]).set_file_name(format!(
                        "{}.cue",
                        Path::new(&name).file_stem().unwrap_or_default().to_string_lossy()
                    ));
                    if let Some(dir) = f.path.parent() {
                        d = d.set_directory(dir);
                    }
                    if let Some(p) = d.save_file() {
                        ed.message = match std::fs::write(&p, sheet.to_text(&name)) {
                            Ok(()) => format!("Wrote {}", p.display()),
                            Err(e) => format!("Can't write {}: {e}", p.display()),
                        };
                    }
                }
            }
            ui.separator();
            // ---- silence finder
            let ready = ed.file.as_ref().is_some_and(|f| f.peaks.finished.load(Ordering::Relaxed));
            if ui.add_enabled(ready, egui::Button::new("Find gaps")).help("editor.find_gaps").clicked() {
                let n = ed.split_at_gaps();
                ed.message = match n {
                    0 => "No gaps found: try a higher level or a shorter gap".into(),
                    1 => "Added 1 split".into(),
                    n => format!("Added {n} splits (Undo takes them back)"),
                };
            }
            ui.label("quieter than");
            ui.add(egui::DragValue::new(&mut ed.gap_db).range(-90.0..=-6.0).speed(0.5).suffix(" dBFS"))
                .help("editor.gap_level");
            ui.label("for at least");
            ui.add(egui::DragValue::new(&mut ed.gap_secs).range(0.2..=30.0).speed(0.05).suffix(" s"))
                .help("editor.gap_length");
            ui.label(&ed.message);
        });

        // ---- the mixer dock (bottom) and the split list (right)
        let mut split_now = false;
        let mut setlist_now = false;
        let mut name_op: Option<(usize, NameOp)> = None;
        let mut jump = None;
        let mut delete = None;
        let mut open_fx = None;
        let mut mix_changed = false;
        if ed.show_mixer {
            egui::Panel::bottom("editor-mixer")
                .resizable(true)
                .default_size(250.0)
                .size_range(190.0..=520.0)
                .frame(egui::Frame::new().fill(Color32::from_gray(24)).inner_margin(6.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Mixer").help("mixer.show");
                        ui.weak(if mix.mixer_on {
                            "the Process tab's mixer: what you set here is used when you process or split"
                        } else {
                            "touch a control to turn the mixer on (as recorded until then)"
                        });
                    });
                    let h = ui.available_height().max(180.0);
                    egui::ScrollArea::horizontal().id_salt("mixer-strips").show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let mono_before = mix.mono;
                            let master = crate::mixer::MasterStrip {
                                gain_db: &mut mix.gain,
                                mono: &mut mix.mono,
                                fx_on: &mut mix.master_fx_on,
                                fx_count: mix.plugins.len(),
                                fx_open: mix.fx_open == Some(crate::process_tab::FxTarget::Master),
                            };
                            let act = crate::mixer::master_strip(ui, master, &mut ed.meter, h);
                            if act.open_fx {
                                open_fx = Some(crate::process_tab::FxTarget::Master);
                            }
                            if mix.mono != mono_before {
                                mix_changed = true;
                            }
                            ui.add_space(6.0);
                            let n = mix.tracks.len();
                            for i in 0..n {
                                let label = mix.labels.get(i).cloned().unwrap_or_default();
                                let fx_open = mix.fx_open == Some(crate::process_tab::FxTarget::Track(i));
                                let act = crate::mixer::track_strip(
                                    ui,
                                    i,
                                    &label,
                                    &mut mix.tracks[i],
                                    n_ch,
                                    &mut ed.track_meters[i],
                                    fx_open,
                                    h,
                                );
                                mix_changed |= act.changed;
                                if act.open_fx {
                                    open_fx = Some(crate::process_tab::FxTarget::Track(i));
                                }
                            }
                        });
                    });
                });
        }
        if ed.show_splits {
            egui::Panel::right("editor-splits")
                .resizable(true)
                .default_size(340.0)
                .size_range(240.0..=800.0)
                .show(ui, |ui| {
                    ui.strong("Splits: the CD tracks this file will be cut into").help("editor.show_splits");
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Album").help("editor.album");
                        ui.add(egui::TextEdit::singleline(&mut ed.album_title).hint_text("title").desired_width(150.0))
                            .help("editor.album");
                        ui.add(egui::TextEdit::singleline(&mut ed.album_performer).hint_text("performer").desired_width(110.0))
                            .help("editor.album");
                        ui.separator();
                        ui.label("File names").help("editor.file_names");
                        ui.add(egui::TextEdit::singleline(&mut ed.pattern).desired_width(110.0)).help("editor.file_names");
                        ui.checkbox(&mut ed.use_convert_format, "Convert tab's format and folder")
                            .help("editor.use_convert_format");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Date").help("editor.show_date");
                        ui.add(egui::TextEdit::singleline(&mut ed.show_date).hint_text("yyyy-mm-dd").desired_width(90.0))
                            .help("editor.show_date");
                        ui.add(
                            egui::TextEdit::singleline(&mut ed.setlist_url)
                                .hint_text("setlist link (optional)")
                                .desired_width(170.0),
                        )
                        .help("editor.setlist_url");
                        let looking = ed.setlist_rx.is_some();
                        if ui.add_enabled(!looking, egui::Button::new("Get setlist")).help("editor.get_setlist").clicked() {
                            setlist_now = true;
                        }
                        if looking {
                            ui.spinner();
                        }
                        if ui.checkbox(&mut ed.segues, "mark segues >").help("editor.segues").changed() {
                            ed.songs = song_names(&ed.setlist, ed.segues);
                        }
                    });
                    if !ed.setlist_note.is_empty() {
                        ui.add(egui::Label::new(egui::RichText::new(&ed.setlist_note).weak().small()).wrap());
                    }
                    if !ed.songs.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            let n = ed.marks.len();
                            ed.fill_from = ed.fill_from.min(n.saturating_sub(1));
                            if ui.button("Fill names").help("editor.fill_names").clicked() {
                                ed.checkpoint();
                                let songs = ed.songs.clone();
                                let placed = fill_titles(&mut ed.marks, ed.fill_from, &songs);
                                ed.message = format!(
                                    "Named {placed} split{} from the setlist{}",
                                    if placed == 1 { "" } else { "s" },
                                    if placed < songs.len() { "; some songs are left over (see below)" } else { "" }
                                );
                            }
                            ui.label("from split").help("editor.fill_names");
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
                                .help("editor.fill_names");
                        });
                        let left = unplaced(&ed.songs, &ed.marks);
                        if !left.is_empty() {
                            // Kept to about two rows so the track list keeps its room.
                            egui::ScrollArea::vertical().id_salt("unplaced-songs").max_height(54.0).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.weak(format!("Not on a split yet ({}):", left.len())).help("editor.unplaced");
                                    for song in left {
                                        let r = ui.small_button(&song).help("editor.unplaced");
                                        if r.clicked() {
                                            if let Some(i) = ed.selected {
                                                ed.checkpoint();
                                                ed.marks[i].title = song.clone();
                                            } else {
                                                ed.message = "Select a split (its number in the list) first".into();
                                            }
                                        }
                                    }
                                });
                            });
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        let n = ed.marks.len();
                        if ui
                            .add_enabled(!busy && n > 1, egui::Button::new(format!("Split into {n} tracks")))
                            .help("editor.split")
                            .clicked()
                        {
                            split_now = true;
                        }
                        if n > 99 {
                            ui.colored_label(Color32::from_rgb(220, 90, 70), "A CD holds at most 99 tracks.");
                        }
                        ui.weak("Double-click the waveform or press S while playing to add a split; drag a split to move it.");
                    });
                    egui::ScrollArea::vertical().id_salt("editor-tracks").auto_shrink(false).show(ui, |ui| {
                        egui::Grid::new("editor-track-grid").striped(true).num_columns(6).show(ui, |ui| {
                            ui.strong("#");
                            ui.strong("Start");
                            ui.strong("Length");
                            ui.strong("Title");
                            ui.strong("Performer");
                            ui.label("");
                            ui.end_row();
                            let starts: Vec<u64> = ed.marks.iter().map(|m| m.frame).collect();
                            let songs = &ed.songs;
                            for (i, m) in ed.marks.iter_mut().enumerate() {
                                let end = starts.get(i + 1).copied().unwrap_or(total);
                                let sel = ed.selected == Some(i);
                                if ui.selectable_label(sel, format!("{:02}", i + 1)).clicked() {
                                    jump = Some(i);
                                }
                                ui.monospace(clock(m.frame, rate));
                                let len = end - m.frame;
                                if len < 4 * rate as u64 {
                                    ui.label(
                                        egui::RichText::new(clock(len, rate)).monospace().color(Color32::from_rgb(220, 90, 70)),
                                    )
                                    .help("editor.short_track");
                                } else {
                                    ui.monospace(clock(len, rate));
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    ui.add_sized([150.0, 18.0], egui::TextEdit::singleline(&mut m.title).hint_text("name"))
                                        .help("editor.split_name");
                                    ui.menu_button("…", |ui| {
                                        if ui.button("Insert a name here (the rest move down)").help("editor.name_shift").clicked() {
                                            name_op = Some((i, NameOp::Insert));
                                            ui.close();
                                        }
                                        if ui.button("Remove this name (the rest move up)").help("editor.name_shift").clicked() {
                                            name_op = Some((i, NameOp::Remove));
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
                                    .help("editor.name_menu");
                                });
                                ui.add_sized([90.0, 18.0], egui::TextEdit::singleline(&mut m.performer));
                                if i > 0 && ui.small_button("Remove").on_hover_text("Remove this split").clicked() {
                                    delete = Some(i);
                                }
                                ui.end_row();
                            }
                        });
                    });
                });
        }

        // ---- track lanes: controls on the left, the waveform on the right
        const HEADER_W: f32 = 236.0;
        let overview_h = 36.0;
        let (ov_row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), overview_h), Sense::hover());
        let ov_rect = Rect::from_min_max(Pos2::new(ov_row.left() + HEADER_W, ov_row.top()), ov_row.max);
        let ov_resp = ui.interact(ov_rect, ui.scope_id().with("overview"), Sense::click_and_drag());
        let lanes_h = (ui.available_height() - 2.0).max(40.0);
        let (lanes, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), lanes_h), Sense::hover());
        let rect = Rect::from_min_max(Pos2::new(lanes.left() + HEADER_W, lanes.top()), lanes.max);
        let resp = ui.interact(rect, ui.scope_id().with("wave"), Sense::click_and_drag());
        let headers = Rect::from_min_max(lanes.min, Pos2::new(rect.left() - 2.0, lanes.bottom()));
        let width = rect.width();
        if (width - ed.last_width).abs() > 0.5 {
            ed.last_width = width;
            ed.clamp_view(width);
        }
        ed.clamp_view(width);

        // Overview: click or drag to move the view.
        if ov_resp.clicked() || ov_resp.dragged() {
            if let Some(p) = ov_resp.interact_pointer_pos() {
                let at = (p.x - ov_rect.left()) as f64 / ov_rect.width() as f64 * total as f64;
                ed.view_start = at - ed.fpp * width as f64 / 2.0;
                ed.clamp_view(width);
            }
        }

        // Zoom (wheel, pinch, ctrl/cmd+wheel) and pan (horizontal scroll).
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
                ed.view_start -= scroll.x as f64 * ed.fpp;
                ed.clamp_view(width);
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

        if resp.drag_started() {
            // Where the button went down, not where the drag was noticed.
            let origin = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            if let Some(p) = origin {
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
                    }
                }
            }
        }
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                let f = frame_at(ed, p.x);
                match ed.dragging {
                    Some(i) if i > 0 && i < ed.marks.len() => {
                        let unit = cd_frame(rate);
                        let lo = ed.marks[i - 1].frame as f64 + unit;
                        let hi = ed.marks.get(i + 1).map_or(total as f64, |n| n.frame as f64) - unit;
                        ed.marks[i].frame = ed.snap_frame(f.clamp(lo, hi.max(lo)), rate);
                    }
                    _ => {
                        // Scrub: move the playhead (the seek happens on release).
                        ed.cursor = f.clamp(0.0, total as f64) as u64;
                    }
                }
            }
        }
        if resp.drag_stopped() && ed.dragging.take().is_none() {
            let c = ed.cursor;
            ed.seek(c);
        }
        if resp.clicked() {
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
                let f = frame_at(ed, p.x).clamp(0.0, total as f64) as u64;
                ed.add_mark(f);
            }
        }
        if let Some(p) = resp.hover_pos() {
            if near_mark(ed, p.x).is_some() || ed.dragging.is_some() {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }

        // Follow the playhead while playing.
        let pos = ed.position();
        let playing = ed.player.as_ref().is_some_and(|p| p.is_playing());
        if playing {
            let span = ed.fpp * width as f64;
            if (pos as f64) > ed.view_start + span || (pos as f64) < ed.view_start {
                ed.view_start = pos as f64 - span * 0.05;
                ed.clamp_view(width);
            }
            ctx.request_repaint();
        }

        ed.want_detail(width);
        let painter = ui.painter_at(rect.union(ov_rect));
        draw_overview(ed, &painter, ov_rect, total, pos);
        draw_wave(ed, &painter, rect, rate, pos);

        // Lane headers, one per channel, lined up with the waveform's lanes.
        {
            let hp = ui.painter_at(ov_row.union(headers));
            hp.rect_filled(
                Rect::from_min_max(ov_row.min, Pos2::new(headers.right(), ov_row.bottom())),
                2.0,
                Color32::from_gray(30),
            );
            hp.text(
                Pos2::new(ov_row.left() + 8.0, ov_row.center().y),
                Align2::LEFT_CENTER,
                format!("{} track{}", n_ch, if n_ch == 1 { "" } else { "s" }),
                FontId::proportional(12.0),
                Color32::from_gray(170),
            );
            let ruler_h = 16.0;
            hp.rect_filled(
                Rect::from_min_size(headers.min, Vec2::new(headers.width(), ruler_h)),
                0.0,
                Color32::from_gray(16),
            );
            let lane_h = (headers.height() - ruler_h) / n_ch.max(1) as f32;
            for c in 0..n_ch {
                let top = headers.top() + ruler_h + c as f32 * lane_h;
                let r = Rect::from_min_size(Pos2::new(headers.left(), top), Vec2::new(headers.width(), lane_h));
                let wave_lane = Rect::from_min_max(Pos2::new(rect.left(), top), Pos2::new(rect.right(), top + lane_h));
                match mix.tracks.iter().position(|t| t.channel == c) {
                    Some(i) => {
                        let label = mix.labels.get(i).cloned().unwrap_or_default();
                        let fx_open = mix.fx_open == Some(crate::process_tab::FxTarget::Track(i));
                        let t = &mut mix.tracks[i];
                        let heard = !t.mute && (!any_solo || t.solo);
                        let act = crate::mixer::lane_header(ui, r, i, &label, t, n_ch, fx_open, !heard);
                        mix_changed |= act.changed;
                        if act.open_fx {
                            open_fx = Some(crate::process_tab::FxTarget::Track(i));
                        }
                        if !heard {
                            painter.rect_filled(wave_lane, 0.0, Color32::from_black_alpha(140));
                        }
                    }
                    None => {
                        hp.rect_filled(r, 0.0, Color32::from_gray(30));
                        hp.text(
                            r.left_center() + Vec2::new(10.0, 0.0),
                            Align2::LEFT_CENTER,
                            format!("{}  not in the mix", c + 1),
                            FontId::proportional(12.0),
                            Color32::from_gray(140),
                        );
                    }
                }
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
            ed.start_setlist(keys.clone(), ctx);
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

        if split_now {
            self.split_tracks(ctx);
        }
    }

    fn split_tracks(&mut self, ctx: &egui::Context) {
        let ed = &self.editor;
        let Some(f) = &ed.file else { return };
        let path = f.path.clone();
        let align = f.format.block_align() as u64;
        let points: Vec<u64> = ed.marks.iter().skip(1).map(|m| m.frame * align).collect();
        let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        let names = SplitNames {
            pattern: ed.pattern.clone(),
            titles: ed.marks.iter().map(|m| opt(&m.title)).collect(),
            performers: ed.marks.iter().map(|m| opt(&m.performer).or_else(|| opt(&ed.album_performer))).collect(),
            first: 1,
        };
        let show =
            ops::ShowTags { album: opt(&ed.album_title), artist: opt(&ed.album_performer), date: opt(&ed.show_date) };
        let spec = if ed.use_convert_format { self.spec() } else { (self.spec_like_input())(&path) };
        self.start(ctx, "Split", move |r| match ops::split(&path, &points, &names, &spec) {
            Ok(written) => {
                for w in &written {
                    r.line(format!("OK      {}", w.display()));
                }
                // The names go into each track's tags as well as its file name.
                for p in ops::tag_split(&written, &names, &show) {
                    r.line(format!("NO TAGS {p}"));
                }
                r.line(format!("{} tracks written", written.len()));
                true
            }
            Err(e) => {
                r.line(format!("FAILED  {e}"));
                false
            }
        });
    }
}

fn toggle_play(ed: &mut EditorState, opts: &ProcessOptions, key: &str, ctx: &egui::Context) {
    if ed.player.is_none() {
        let Some(f) = &ed.file else { return };
        match Player::new(&f.path, opts.clone(), ctx.clone()) {
            Ok(p) => {
                ed.options_key = key.to_string();
                ed.player = Some(p);
            }
            Err(e) => {
                ed.message = format!("Can't play: {e}");
                return;
            }
        }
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

/// Start playing from `frame`.
fn play_from(ed: &mut EditorState, frame: u64, opts: &ProcessOptions, key: &str, ctx: &egui::Context) {
    if ed.player.is_none() {
        let Some(f) = &ed.file else { return };
        match Player::new(&f.path, opts.clone(), ctx.clone()) {
            Ok(p) => {
                ed.options_key = key.to_string();
                ed.player = Some(p);
            }
            Err(e) => {
                ed.message = format!("Can't play: {e}");
                return;
            }
        }
    }
    ed.cursor = frame;
    let p = ed.player.as_ref().unwrap();
    p.seek(frame);
    p.play();
}

/// Play the lead-in to the selected split, to check where it falls.
fn hear_split(ed: &mut EditorState, opts: &ProcessOptions, key: &str, ctx: &egui::Context) {
    let Some(i) = ed.selected else { return };
    let Some(rate) = ed.file.as_ref().map(|f| f.format.sample_rate) else { return };
    let from = ed.marks[i].frame.saturating_sub(3 * rate as u64);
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
                mark(lean, Color32::GRAY);
                mark(lean + corr, PLAYHEAD_COLOR);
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
                Color32::from_rgb(220, 140, 60),
                "one side sounds flipped: try the Ø (polarity) button on that track in the Process tab's mixer",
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

fn draw_overview(ed: &EditorState, painter: &egui::Painter, rect: Rect, total: u64, pos: u64) {
    let Some(f) = &ed.file else { return };
    painter.rect_filled(rect, 2.0, Color32::from_gray(24));
    let peaks = f.peaks.peaks.lock().unwrap();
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
            Stroke::new(1.0, Color32::from_rgb(60, 100, 150)),
        );
    }
    drop(peaks);
    let fx = |frame: f64| rect.left() + (frame / total.max(1) as f64 * w as f64) as f32;
    // Clips: red ticks along the top.
    if let Some(Ok(r)) = f.clips.result.lock().unwrap().as_ref() {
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
    for m in ed.marks.iter().skip(1) {
        let x = fx(m.frame as f64);
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, MARK_COLOR));
    }
    let v0 = fx(ed.view_start);
    let v1 = fx(ed.view_start + ed.fpp * ed.last_width as f64).max(v0 + 2.0);
    painter.rect_stroke(
        Rect::from_min_max(Pos2::new(v0, rect.top()), Pos2::new(v1, rect.bottom())),
        0.0,
        Stroke::new(1.0, Color32::WHITE),
        egui::StrokeKind::Inside,
    );
    let x = fx(pos as f64);
    painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, PLAYHEAD_COLOR));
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

fn draw_wave(ed: &EditorState, painter: &egui::Painter, rect: Rect, rate: u32, pos: u64) {
    let Some(f) = &ed.file else { return };
    painter.rect_filled(rect, 2.0, Color32::from_gray(16));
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
                    Color32::from_gray(26),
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
                Stroke::new(1.0, Color32::GRAY),
            );
            painter.text(
                Pos2::new(x + 2.0, rect.top() + 1.0),
                Align2::LEFT_TOP,
                if step < 0.01 { format!("{:.3}s", t) } else { clock((t * rate as f64).round() as u64, rate) },
                FontId::monospace(10.0),
                Color32::GRAY,
            );
        }
        k += 1;
    }

    // Channels, one lane each.
    let peaks = f.peaks.peaks.lock().unwrap();
    let ch = peaks.channels.max(1);
    let lane_h = wave.height() / ch as f32;
    let detail = ed.detail.as_ref().filter(|_| ed.fpp < peaks.finest_bucket() as f64);
    for c in 0..ch {
        let top = wave.top() + c as f32 * lane_h;
        let mid = top + lane_h / 2.0;
        let half = lane_h / 2.0 - 1.0;
        painter.line_segment(
            [Pos2::new(wave.left(), mid), Pos2::new(wave.right(), mid)],
            Stroke::new(1.0, Color32::from_gray(50)),
        );
        if c > 0 {
            painter.line_segment(
                [Pos2::new(wave.left(), top), Pos2::new(wave.right(), top)],
                Stroke::new(1.0, Color32::from_gray(40)),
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
                    painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.0, WAVE_COLOR)));
                    if ed.fpp < 0.15 {
                        for p in pts {
                            painter.circle_filled(p, 2.0, WAVE_COLOR);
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
                painter
                    .line_segment([Pos2::new(px, y0), Pos2::new(px, y1.max(y0 + 1.0))], Stroke::new(1.0, WAVE_COLOR));
            }
        }
    }
    drop(peaks);

    // Clips: a red band over the channel, with its edges marked, where the
    // waveform is cut off at full scale.
    if let Some(Ok(r)) = f.clips.result.lock().unwrap().as_ref() {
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
            let top = wave.top() + c as f32 * lane_h;
            let band =
                Rect::from_min_max(Pos2::new(x0.max(wave.left()), top), Pos2::new(x1.min(wave.right()), top + lane_h));
            painter.rect_filled(band, 0.0, CLIP_RED.gamma_multiply(0.3));
            for y in [band.top() + 1.0, band.bottom() - 1.0] {
                painter
                    .line_segment([Pos2::new(band.left(), y), Pos2::new(band.right(), y)], Stroke::new(2.0, CLIP_RED));
            }
        }
    }

    // Split points.
    for (i, m) in ed.marks.iter().enumerate().skip(1) {
        let x = x_of(m.frame as f64);
        if x < rect.left() - 20.0 || x > rect.right() + 20.0 {
            continue;
        }
        let color = if ed.selected == Some(i) { SELECTED_COLOR } else { MARK_COLOR };
        painter.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, wave.bottom())], Stroke::new(1.5, color));
        let label = format!("{:02}", i + 1);
        let r = Rect::from_min_size(Pos2::new(x, wave.top()), Vec2::new(20.0, 13.0));
        painter.rect_filled(r, 2.0, color);
        painter.text(r.center(), Align2::CENTER_CENTER, label, FontId::monospace(10.0), Color32::BLACK);
    }

    // Playhead.
    let x = x_of(pos as f64);
    if x >= rect.left() && x <= rect.right() {
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.5, PLAYHEAD_COLOR));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats() {
        assert_eq!(clock(44100 * 61 + 22050, 44100), "1:01.50");
        assert_eq!(clock(48000 * 3725, 48000), "1:02:05.00");
    }

    #[test]
    fn cd_frame_conversion() {
        assert_eq!(to_cd_frames(588 * 75, 44100), 75);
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
            .map(|(i, t)| Mark { frame: i as u64, title: t.to_string(), performer: String::new() })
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
    fn unplaced_lists_songs_no_split_has() {
        let songs = strings(&["Bertha", "Playing in the Band >", "Drums", "Playing in the Band"]);
        let marks = named(&["Intro", "bertha", "Playing in the Band", "Story"]);
        assert_eq!(unplaced(&songs, &marks), ["Drums", "Playing in the Band"]);
    }

    #[test]
    fn segue_marks_follow_the_checkbox() {
        let setlist = vec![("Scarlet Begonias".to_string(), true), ("Fire on the Mountain".to_string(), false)];
        assert_eq!(song_names(&setlist, true), ["Scarlet Begonias >", "Fire on the Mountain"]);
        assert_eq!(song_names(&setlist, false), ["Scarlet Begonias", "Fire on the Mountain"]);
    }
}
