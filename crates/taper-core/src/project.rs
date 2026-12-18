//! Project files: everything set up for one recording (its files and how
//! they fit together, the processing and plugin settings, the splits and
//! their names, the show details and the render settings), saved as a
//! `.ttproj` file (JSON) so the work can be opened again, fixed and
//! rendered anew. The audio files themselves are not in it, only where
//! they are.
//!
//! [`render`] turns a project into finished tracks: the same steps the
//! app's Render tab and `taper render` take.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audio;
use crate::bwf::KeepMeta;
use crate::checksum::{self, ChecksumKind};
use crate::dsp::Dither;
use crate::effects::{EqBand, FadeCurve, FxGroup, Mixer, Normalize, ProcessOptions, Track};
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::infofile::{self, InfoStyle, ShowInfo, TrackInfo};
use crate::lossy::Mp3Mode;
use crate::naming::{self, NameParts, Naming, ShowDate, TrackParts};
use crate::ops::{self, OutputSpec, SampleFormat};
use crate::plugins::PluginSlot;
use crate::profile::Profile;
use crate::recenter::Recenter;
use crate::render::{self, Phase, RenderedTrack};
use crate::tags::{self, TagSet, WriteMode};
use crate::util::{has_ext, natural_sort_paths};
use crate::OutputFormat;

/// The file extension of project files.
pub const EXT: &str = "ttproj";

/// What every project file says it is.
const APP: &str = "TaperBench project";

/// How a list of files becomes one recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Arrange {
    /// Join only files that stopped just under a recorder split size with the next;
    /// other files sit side by side.
    #[default]
    Auto,
    /// Every file on one track, end to end, in list order.
    OneTrack,
    /// Each file on its own track, side by side.
    Separate,
}

/// What normalization aims at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NormKind {
    #[default]
    Off,
    Lufs,
    Peak,
    TruePeak,
}

/// The recording: tracks played side by side, each track's files end to
/// end, and optionally only some of the channels (counted across all the
/// tracks, from 0).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recording {
    pub layout: Vec<Vec<PathBuf>>,
    pub channels: Option<Vec<usize>>,
}

impl Recording {
    /// One file.
    pub fn file(p: &Path) -> Recording {
        Recording { layout: vec![vec![p.to_path_buf()]], channels: None }
    }

    /// Files end to end, as one track.
    pub fn joined(files: Vec<PathBuf>) -> Recording {
        Recording { layout: vec![files], channels: None }
    }

    /// The first file (named in messages and cue sheets).
    pub fn first(&self) -> Option<&PathBuf> {
        self.layout.iter().flatten().next()
    }

    pub fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.layout.iter().flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.layout.iter().all(|t| t.is_empty())
    }

    /// Without empty tracks.
    pub fn tidy(mut self) -> Recording {
        self.layout.retain(|t| !t.is_empty());
        self
    }
}

/// Where a track starts (in frames of the recording), its name, and its
/// own fades: the Editor's handles beside each split (seconds; 0 is none).
/// `fade_in` is at the track's start and `fade_out` at its end, which is
/// the next split (or the show's end), or where a set break cut out before
/// the next split starts (see `cut_from`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub frame: u64,
    /// The track's title: one song, or several joined with " > ", ending
    /// in " >" when it segues into the next track.
    pub title: String,
    /// The set the track belongs to, when set by hand ("Set 2", "Encore");
    /// empty takes it from the setlist.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub set: String,
    /// A new disc starts with this track (when the info file lays the show
    /// out on discs).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub new_disc: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub fade_in: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub fade_out: f64,
    /// A set break cut out just before this split: Render leaves out the
    /// audio from this frame up to the split, and the track before ends
    /// here. It lies after the split before (never on the first split).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut_from: Option<u64>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// The head and tail trimmed off the show in the Editor, in frames of the
/// recording: Render leaves out everything before `start` and after `end`.
/// The first track starts at `start`, the last ends at `end`, and the
/// show's fade in and out fall there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trim {
    /// 0 keeps the whole head.
    pub start: u64,
    /// `None` keeps the whole tail.
    pub end: Option<u64>,
}

impl Trim {
    /// Whether anything is trimmed off a recording of `frames` frames.
    pub fn is_set(&self, frames: u64) -> bool {
        self.start > 0 || self.end.is_some_and(|e| e < frames)
    }

    /// Where the show ends in a recording of `frames` frames.
    pub fn end_in(&self, frames: u64) -> u64 {
        self.end.map_or(frames, |e| e.min(frames))
    }
}

impl Mark {
    /// A split with no name yet.
    pub fn at(frame: u64) -> Mark {
        Mark { frame, ..Default::default() }
    }

    /// Where the track before this split ends: where a set break cut out
    /// before it starts, or the split itself.
    pub fn end_of_previous(&self) -> u64 {
        self.cut_from.filter(|&c| c < self.frame).unwrap_or(self.frame)
    }
}

/// The Editor's processing: fades, mixer, EQ, plugins and level.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Processing {
    pub fade_in_on: bool,
    pub fade_in: f64,
    pub fade_out_on: bool,
    pub fade_out: f64,
    pub curve: FadeCurve,
    pub eq: Vec<EqBand>,
    pub normalize: NormKind,
    pub lufs: f64,
    pub peak: f64,
    pub per_track: bool,
    pub ceiling_on: bool,
    pub ceiling: f64,
    pub gain: f64,
    pub mixer_on: bool,
    pub mono: bool,
    pub tracks: Vec<Track>,
    pub labels: Vec<String>,
    /// FX groups: tracks that share one plugin chain (see [`Track::group`]).
    pub groups: Vec<FxGroup>,
    pub width_on: bool,
    pub width: f64,
    pub plugins: Vec<PluginSlot>,
    pub master_fx_on: bool,
}

impl Default for Processing {
    fn default() -> Self {
        Processing {
            fade_in_on: false,
            fade_in: 3.0,
            fade_out_on: false,
            fade_out: 8.0,
            curve: FadeCurve::Sine,
            eq: Vec::new(),
            normalize: NormKind::Off,
            lufs: -16.0,
            peak: -1.0,
            per_track: false,
            ceiling_on: true,
            ceiling: -1.0,
            gain: 0.0,
            mixer_on: false,
            mono: false,
            tracks: Vec::new(),
            labels: Vec::new(),
            groups: Vec::new(),
            width_on: false,
            width: 1.0,
            plugins: Vec::new(),
            master_fx_on: true,
        }
    }
}

impl Processing {
    /// The mixer's tracks as they are mixed: a grouped track with its
    /// group's plugins.
    pub fn mixer_tracks(&self) -> Vec<Track> {
        crate::effects::with_groups(&self.tracks, &self.groups)
    }

    /// The processing chain these settings make. Channels, sample rate, bit
    /// depth and dither are the recording's and the render settings' business.
    pub fn options(&self, recenter: &RecenterSettings) -> std::result::Result<ProcessOptions, String> {
        if self.mixer_on && self.tracks.is_empty() {
            return Err("the mixer has no tracks yet: open the recording in the Editor".into());
        }
        Ok(ProcessOptions {
            channels: None,
            mixer: (self.mixer_on || self.mono).then(|| Mixer {
                tracks: if self.mixer_on { self.mixer_tracks() } else { Vec::new() },
                mono: self.mono,
            }),
            recenter: recenter.settings(),
            width: self.width_on.then_some(self.width),
            rate: None,
            sample: None,
            fade_in: if self.fade_in_on { self.fade_in } else { 0.0 },
            fade_out: if self.fade_out_on { self.fade_out } else { 0.0 },
            fade_curve: self.curve,
            eq: self.eq.clone(),
            plugins: if self.master_fx_on { self.plugins.clone() } else { Vec::new() },
            normalize: match self.normalize {
                NormKind::Off => None,
                NormKind::Lufs => Some(Normalize::Lufs(self.lufs)),
                NormKind::Peak => Some(Normalize::Peak(self.peak)),
                NormKind::TruePeak => Some(Normalize::TruePeak(self.peak)),
            },
            per_track: self.per_track,
            true_peak_ceiling: self.ceiling_on.then_some(self.ceiling),
            gain_db: self.gain,
            dither: Dither::default(),
        })
    }
}

/// Stereo recentering, as set in the Editor (amount in percent).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RecenterSettings {
    pub on: bool,
    pub amount: f64,
    pub response: f64,
    pub bands: bool,
    pub mono_bass_on: bool,
    pub mono_bass_hz: f64,
}

impl Default for RecenterSettings {
    fn default() -> Self {
        RecenterSettings {
            on: false,
            amount: 100.0,
            response: Recenter::default().response,
            bands: false,
            mono_bass_on: false,
            mono_bass_hz: 100.0,
        }
    }
}

impl RecenterSettings {
    pub fn settings(&self) -> Option<Recenter> {
        self.on.then(|| Recenter {
            amount: self.amount / 100.0,
            response: self.response,
            multiband: self.bands,
            mono_bass: self.mono_bass_on.then_some(self.mono_bass_hz),
        })
    }
}

/// The Editor's Find gaps settings. Kept with the project, because every
/// show needs its own: a headliner's crowd roars between songs, the opening
/// band's barely claps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GapFinderSettings {
    /// 1 (only the clearest gaps) to 10 (the slightest dip).
    pub sensitivity: f64,
    pub min_gap_secs: f64,
    pub min_track_secs: f64,
    /// Suggest only as many splits as the setlist has songs.
    pub use_setlist: bool,
}

impl Default for GapFinderSettings {
    fn default() -> Self {
        let g = crate::silence::GapSettings::default();
        GapFinderSettings {
            sensitivity: crate::silence::DEFAULT_SENSITIVITY,
            min_gap_secs: g.min_gap_secs,
            min_track_secs: g.min_track_secs,
            use_setlist: true,
        }
    }
}

fn opt(v: &str) -> Option<String> {
    let t = v.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// The info file lines TaperBench makes from the recording and the
/// settings (see [`crate::infolines`]), for [`Show::info`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generated {
    /// Recorded @: the recorder's format and what was used of it.
    pub recorded: Option<String>,
    /// Seeded @: the format Render writes.
    pub seeded: Option<String>,
}

/// The show's details, for the tags and the info file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    pub artist: String,
    /// The band's abbreviation for file and folder names (`goose`); empty
    /// looks it up in the built-in list, or uses the band's initials.
    pub abbr: String,
    /// The app filled `abbr` in from the artist rather than it being
    /// typed, so the app keeps it up to date when the artist changes.
    /// Names use `abbr` either way.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub abbr_auto: bool,
    /// The Name extra: what goes after the date in file and folder names
    /// (`early`, `gefell`), empty for none.
    pub name_extra: String,
    /// Album title for the tags; empty uses "date venue".
    pub album: String,
    pub date: String,
    pub venue: String,
    pub city: String,
    pub genre: String,
    pub source: String,
    pub lineage: String,
    pub taper: String,
    pub transfer: String,
    /// Info file notes (one per line); also the tags' comment.
    pub notes: String,
    /// The cover: the show photo used as every track's album art, on the
    /// case insert and, written into the show folder as `<name>_cover.jpg`,
    /// next to archive.org's player.
    pub cover: Option<PathBuf>,
    /// The show's other photos (stage, band, ticket, rig), which Render
    /// writes into the show folder as `<name>_photo01.jpg` and on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<PathBuf>,
    /// A setlist page to read instead of looking the show up: what the user
    /// typed, an input only. The info file credits [`Self::setlist_page`]
    /// instead, the page the songs were actually read from (this one, once
    /// it has been read).
    pub setlist_url: String,
    /// The songs, one per line (" >" at the end for a segue).
    pub setlist: String,
    pub segues: bool,
    /// Where the setlist came from (site and page), for the info file.
    pub setlist_site: String,
    /// The page the songs were read from, set when a setlist is looked up
    /// or read (from [`Self::setlist_url`] too): the info file's "Setlist
    /// from" link.
    pub setlist_page: String,
    /// Where the microphones were ("SBD cage", "FOB, 20 ft").
    pub mic_location: String,
    /// The format recorded in, as typed; empty reads it from the recording.
    pub format_recorded: String,
    /// The format seeded in, as typed; empty takes it from Render.
    pub format_seeded: String,
    /// Lines of your own under the header ("TEAM KANSASOURI", "Key: value").
    pub extra_lines: String,
    /// The band's site, or its page for this show.
    pub band_site: String,
    /// How the info file is laid out.
    pub style: InfoStyle,
    /// The info file as edited by hand: Render writes it as it is.
    pub info_text: Option<String>,
    /// The info file TaperBench made when the hand edits started (or last
    /// caught up), to tell when the splits or details change under them.
    pub info_base: String,
    /// Render even when a disc is over-full (for larger media).
    pub allow_overfull: bool,
}

/// A track Render will write, as the info file lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlannedTrack {
    pub title: String,
    pub seconds: f64,
    /// The set chosen by hand; empty takes it from the setlist.
    pub set: String,
    pub new_disc: bool,
}

impl PlannedTrack {
    pub fn new(title: &str, seconds: f64) -> PlannedTrack {
        PlannedTrack { title: title.into(), seconds, ..Default::default() }
    }
}

/// A set heading in a setlist: "Set 1:", "Set II", "Encore", "Encore 2:",
/// "Soundcheck", or any short line ending in a colon. Returns the set's
/// name without the colon.
pub fn set_heading(line: &str) -> Option<String> {
    let l = line.trim();
    let bare = l.trim_end_matches(':').trim();
    if bare.is_empty() || bare.contains('>') {
        return None;
    }
    let lower = bare.to_lowercase();
    let mut words = lower.split_whitespace();
    let first = words.next().unwrap_or("");
    let second = words.next();
    let rest = words.next();
    let named = match (first, second, rest) {
        ("set", Some(n), None) => n.len() <= 4,
        ("encore", None, None) | ("soundcheck", None, None) => true,
        ("encore", Some(n), None) => n.chars().all(|c| c.is_ascii_digit()),
        _ => false,
    };
    (named || (l.ends_with(':') && bare.chars().count() <= 24)).then(|| bare.to_string())
}

/// The sets offered in the Editor's and Show info's set pickers; any other
/// name can be typed.
pub const SET_NAMES: [&str; 6] = ["Set 1", "Set 2", "Set 3", "Encore", "Encore 2", "Soundcheck"];

/// Put track `i` in `set`, and move the rest of its old set with it.
///
/// `shown` is each track's set as the info file shows it (picked by hand,
/// or from the setlist): the tracks after `i` that were in the same set as
/// track `i` follow it, up to the first track in a different set. Sets play
/// in a row, so one pick usually places a whole set: Set 2 on track 10
/// moves track 11 onward until the encore. An empty `set` gives those
/// tracks back to the setlist.
pub fn pick_set(marks: &mut [Mark], shown: &[Option<String>], i: usize, set: &str) {
    pick_set_in(marks.iter_mut().map(|m| &mut m.set), shown, i, set);
}

/// [`pick_set`] on the tracks' hand-picked sets, in order.
fn pick_set_in<'a>(sets: impl Iterator<Item = &'a mut String>, shown: &[Option<String>], i: usize, set: &str) {
    let set = set.trim();
    let old = shown.get(i).cloned().flatten();
    for (j, s) in sets.enumerate().skip(i) {
        if j > i && shown.get(j).cloned().flatten() != old {
            break;
        }
        *s = set.to_string();
    }
}

impl Show {
    /// The show's part of every file and folder name. With no abbreviation
    /// typed, the built-in list's or the band's initials.
    pub fn name_parts(&self, format: String) -> NameParts {
        let abbr = match self.abbr.trim() {
            "" => crate::bands::built_in(&self.artist)
                .map(str::to_string)
                .unwrap_or_else(|| crate::bands::initials(&self.artist)),
            a => a.to_string(),
        };
        NameParts {
            abbr,
            date: ShowDate::parse(self.date.trim()),
            extra: self.name_extra.trim().to_string(),
            artist: self.artist.trim().to_string(),
            format,
        }
    }

    /// The setlist's songs, without set headings.
    pub fn songs(&self) -> Vec<String> {
        self.setlist
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && set_heading(l).is_none())
            .map(str::to_string)
            .collect()
    }

    /// The setlist as (set, song, segue), in order.
    fn setlist_entries(&self) -> Vec<(Option<String>, String, bool)> {
        let mut set = None;
        let mut out = Vec::new();
        for l in self.setlist.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(h) = set_heading(l) {
                set = Some(h);
                continue;
            }
            let (name, segue) = split_segue(l);
            if !name.is_empty() {
                out.push((set.clone(), name.to_lowercase(), segue));
            }
        }
        out
    }
    /// The album title: as typed, or "date venue".
    pub fn album_title(&self) -> Option<String> {
        opt(&self.album).or_else(|| opt(&format!("{} {}", self.date.trim(), self.venue.trim())))
    }

    /// The show's info: these details, a profile filling the gaps, and the
    /// tracks Render will write. `generated` holds the lines made from the
    /// recording and the settings (see [`crate::infolines`]), used when the
    /// show's own are empty.
    ///
    /// Each track is matched to the setlist's songs in order: a title of
    /// several songs ("Loose Ends > Butter Rum") uses one entry per song.
    /// A matched track takes its set and segue mark from the setlist (split
    /// names are often filled in before "mark segues" is ticked, so the
    /// setlist's marks count too); an unmatched one stays in the set before
    /// it, and a set picked by hand wins.
    pub fn info(&self, profile: Option<&Profile>, tracks: &[PlannedTrack], generated: Generated) -> ShowInfo {
        let mut info = ShowInfo {
            artist: opt(&self.artist),
            date: ShowDate::parse(self.date.trim()),
            venue: opt(&self.venue),
            city: opt(&self.city),
            source: opt(&self.source),
            lineage: opt(&self.lineage),
            mic_location: opt(&self.mic_location),
            taper: opt(&self.taper),
            transfer: opt(&self.transfer),
            format_recorded: opt(&self.format_recorded).or(generated.recorded),
            format_seeded: opt(&self.format_seeded).or(generated.seeded),
            extra_lines: self.extra_lines.lines().map(|l| l.trim_end().to_string()).collect(),
            notes: self.notes.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect(),
            // The page the songs came from, not the link typed to find
            // them (see `setlist_page`).
            setlist_url: opt(&self.setlist_page),
            setlist_source: opt(&self.setlist_page).and(opt(&self.setlist_site)),
            band_site: opt(&self.band_site),
            style: self.style.clone(),
            ..Default::default()
        };
        if let Some(p) = profile {
            info.apply_profile(p);
        }
        // Each setlist entry is used by one track at most, in order, so a
        // song played twice keeps each mark and set in place.
        let mut setlist: Vec<Option<(Option<String>, String, bool)>> =
            self.setlist_entries().into_iter().map(Some).collect();
        let mut take = |key: &str| -> Option<(Option<String>, bool)> {
            if key.is_empty() {
                return None;
            }
            setlist
                .iter_mut()
                .find(|e| e.as_ref().is_some_and(|(_, n, _)| n == key))
                .and_then(Option::take)
                .map(|(set, _, segue)| (set, segue))
        };
        let mut sets: Vec<Option<String>> = Vec::new();
        info.tracks = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let (title, marked) = split_segue(&t.title);
                let songs: Vec<String> = title
                    .split('>')
                    .map(|p| infofile::strip_footnotes(p.trim()).trim().to_lowercase())
                    .filter(|p| !p.is_empty())
                    .collect();
                let matched: Vec<(Option<String>, bool)> = songs.iter().filter_map(|k| take(k)).collect();
                let listed = matched.last().is_some_and(|(_, s)| *s) && matched.len() == songs.len();
                sets.push(opt(&t.set).or_else(|| matched.first().and_then(|(s, _)| s.clone())));
                TrackInfo {
                    track: i as u32 + 1,
                    title: opt(title),
                    segue: marked || listed,
                    new_disc: t.new_disc,
                    seconds: t.seconds,
                    ..Default::default()
                }
            })
            .collect();
        // Unmatched tracks stay in the set before them; ones before the
        // first known set take that set.
        let mut last = None;
        for s in sets.iter_mut() {
            match s {
                Some(v) => last = Some(v.clone()),
                None => s.clone_from(&last),
            }
        }
        let first_known = sets.iter().flatten().next().cloned();
        for (t, s) in info.tracks.iter_mut().zip(sets) {
            t.set = s.or_else(|| first_known.clone());
        }
        info
    }

    /// What ↺ beside each track's set would do: the set the track shows
    /// once its hand-picked run is given back to the setlist (as
    /// [`pick_set`] with an empty set does). `None` for a track with no set
    /// picked by hand, or where giving it back changes no track's set (the
    /// pick is the setlist's own), so there's nothing to undo. `shown` is
    /// each track's set as [`Show::info`] shows it now.
    pub fn sets_from_setlist(&self, tracks: &[PlannedTrack], shown: &[Option<String>]) -> Vec<Option<Option<String>>> {
        (0..tracks.len())
            .map(|i| {
                if tracks[i].set.trim().is_empty() {
                    return None;
                }
                let mut back = tracks.to_vec();
                pick_set_in(back.iter_mut().map(|t| &mut t.set), shown, i, "");
                let after: Vec<Option<String>> =
                    self.info(None, &back, Generated::default()).tracks.into_iter().map(|t| t.set).collect();
                (after != shown).then(|| after.get(i).cloned().flatten())
            })
            .collect()
    }

    /// Bring a hand-edited info file's generated lines up to date with
    /// `generated` (the info file as TaperBench makes it now): those the
    /// taper left as they were follow it, the ones they changed stay (see
    /// [`infofile::refresh_lines`]).
    pub fn catch_up_generated(&mut self, generated: &str) {
        if let Some(t) = &self.info_text {
            let prefixes = infofile::generated_labels(&self.style);
            let (text, base) = infofile::refresh_lines(t, &self.info_base, generated, &prefixes);
            self.info_text = Some(text);
            self.info_base = base;
        }
    }

    /// The info file Render writes: the hand-edited text when there is one,
    /// else `info` rendered.
    pub fn info_file_text(&self, info: &ShowInfo) -> String {
        match &self.info_text {
            Some(t) => {
                let mut t = t.clone();
                if !t.ends_with('\n') {
                    t.push('\n');
                }
                t
            }
            None => info.render(),
        }
    }

    /// Tags every rendered track shares (titles and numbers are added per track).
    pub fn tags(&self, profile: Option<&Profile>) -> TagSet {
        let mut t = TagSet {
            artist: opt(&self.artist),
            album_artist: opt(&self.artist),
            album: self.album_title(),
            date: opt(&self.date),
            genre: opt(&self.genre),
            comment: opt(&self.notes),
            ..Default::default()
        };
        let from_profile = |v: &str, p: Option<&Option<String>>| opt(v).or_else(|| p.cloned().flatten());
        for (k, v) in [
            ("VENUE", opt(&self.venue)),
            ("LOCATION", opt(&self.city)),
            ("SOURCE", from_profile(&self.source, profile.map(|p| &p.source))),
            ("LINEAGE", from_profile(&self.lineage, profile.map(|p| &p.lineage))),
            ("TAPER", from_profile(&self.taper, profile.map(|p| &p.taper))),
            ("TRANSFERRED_BY", from_profile(&self.transfer, profile.map(|p| &p.transfer))),
        ] {
            if let Some(v) = v {
                t.extra.push((k.into(), v));
            }
        }
        t
    }
}

/// Output formats offered for rendering, lossless first.
pub const FORMATS: [OutputFormat; 15] = [
    OutputFormat::Flac,
    OutputFormat::Wav,
    OutputFormat::Aiff,
    OutputFormat::W64,
    OutputFormat::Caf,
    OutputFormat::Au,
    OutputFormat::WavPack,
    OutputFormat::Ape,
    OutputFormat::Shn,
    OutputFormat::Tta,
    OutputFormat::Alac,
    OutputFormat::Mp3,
    OutputFormat::Ogg,
    OutputFormat::Opus,
    OutputFormat::Aac,
];

/// What Render writes: the files' format and what goes with them.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderSettings {
    /// The format's file extension: flac, wav, mp3...
    pub format: String,
    pub flac_level: u32,
    pub mp3: String,
    pub vorbis_quality: f32,
    pub opus_kbps: u32,
    pub aac_kbps: u32,
    /// "same", "16", "24", "32" or "32f".
    pub bits: String,
    /// Empty for the recording's own rate.
    pub rate: String,
    pub dither: Dither,
    /// The exact folder the tracks go in, when one was chosen (`taper render
    /// --dir`); `None` makes a folder named by `naming` in `save_in`.
    pub out_dir: Option<PathBuf>,
    /// Where the show folder is made; `None` is next to the recording.
    pub save_in: Option<PathBuf>,
    /// How the show folder and the track files are named.
    pub naming: Naming,
    pub ffp: bool,
    pub md5: bool,
    pub cue: bool,
    pub info: bool,
    pub tags: bool,
    pub save_project: bool,
    pub overwrite: bool,
    /// Keep the recorder's metadata (BWF `bext`, iXML, markers, timecode)
    /// in WAV output too, as Broadcast WAV. FLAC always keeps it.
    pub bwf_wav: bool,
    /// Write the show's cover and photos into the folder (see
    /// [`crate::upload::photos::write_show_photos`]).
    pub photos: bool,
    /// Keep photos full size instead of shrinking large ones to
    /// [`crate::upload::photos::MAX_SIDE`] pixels.
    pub photos_full_size: bool,
    /// Keep where each photo was taken (its GPS position).
    pub photos_keep_location: bool,
}

impl Default for RenderSettings {
    fn default() -> Self {
        RenderSettings {
            format: "flac".into(),
            flac_level: 8,
            mp3: "V0".into(),
            vorbis_quality: 6.0,
            opus_kbps: 160,
            aac_kbps: crate::aac::DEFAULT_KBPS,
            bits: "same".into(),
            rate: String::new(),
            dither: Dither::Tpdf,
            out_dir: None,
            save_in: None,
            naming: Naming::default(),
            ffp: true,
            md5: false,
            cue: false,
            info: true,
            tags: true,
            save_project: true,
            overwrite: false,
            bwf_wav: false,
            photos: true,
            photos_full_size: false,
            photos_keep_location: false,
        }
    }
}

impl RenderSettings {
    /// The output format (FLAC when the name isn't known).
    pub fn output_format(&self) -> OutputFormat {
        FORMATS.into_iter().find(|f| f.extension() == self.format).unwrap_or(OutputFormat::Flac)
    }

    /// The sample format the tracks are written in (`None` for the
    /// recording's own). The settings that don't apply to the format are
    /// kept, for going back to a format they apply to, but take no effect:
    /// the lossy formats always get the processed audio as 32-bit float,
    /// with nothing rounded off before the encoder, whatever `bits` says.
    pub fn sample(&self) -> std::result::Result<Option<SampleFormat>, String> {
        if self.output_format().is_lossy() {
            return Ok(Some(SampleFormat { bits: 32, float: true }));
        }
        match self.bits.trim() {
            "same" | "" => Ok(None),
            b => b.parse::<SampleFormat>().map(Some),
        }
    }

    /// The sample rate the tracks are written at (`None` for the
    /// recording's own). Opus has no choice: it always encodes at 48 kHz,
    /// from the recording's own rate.
    pub fn rate(&self) -> std::result::Result<Option<u32>, String> {
        if !self.output_format().has_rate_choice() {
            return Ok(None);
        }
        match self.rate.trim() {
            "" | "same" => Ok(None),
            r => r.parse::<u32>().map(Some).map_err(|_| format!("bad sample rate {r:?}")),
        }
    }

    /// The dither used: none for the lossy formats, which round nothing
    /// off (see [`sample`](Self::sample)).
    pub fn dither(&self) -> Dither {
        if self.output_format().is_lossy() {
            Dither::None
        } else {
            self.dither
        }
    }

    /// The sample format `fmt` can't be written as in the chosen format, as
    /// a message, or `None` when it can.
    pub fn depth_problem(&self, fmt: PcmFormat) -> Option<String> {
        let format = self.output_format();
        let depths = format.bit_depths();
        if depths.is_empty() || depths.contains(&(fmt.bits_per_sample, fmt.float)) {
            return None;
        }
        let name = |bits: u16, float: bool| format!("{bits}-bit{}", if float { " float" } else { "" });
        let names: Vec<String> = depths.iter().map(|&(b, f)| name(b, f)).collect();
        let list = match names.as_slice() {
            [one] => one.clone(),
            [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
            [] => String::new(),
        };
        Some(format!(
            "{} can't hold {} audio: pick {list} for the bit depth",
            format.label(),
            name(fmt.bits_per_sample, fmt.float)
        ))
    }

    pub fn spec(&self, dir: Option<PathBuf>) -> OutputSpec {
        let keep_meta = if self.bwf_wav { KeepMeta::All } else { KeepMeta::Flac };
        let mut spec = OutputSpec {
            format: self.output_format(),
            dir,
            overwrite: self.overwrite,
            keep_meta,
            ..Default::default()
        };
        spec.write.flac.level = self.flac_level.min(8);
        spec.write.lossy.mp3 = self.mp3.parse::<Mp3Mode>().unwrap_or(Mp3Mode::Vbr(0));
        spec.write.lossy.vorbis_quality = self.vorbis_quality;
        spec.write.lossy.opus_kbps = self.opus_kbps;
        spec.write.lossy.aac_kbps = self.aac_kbps;
        spec
    }

    /// The info file's Seeded @ line for audio written as `fmt` (see
    /// [`crate::infolines::seeded_line`]).
    pub fn format_line(&self, fmt: Option<PcmFormat>) -> Option<String> {
        fmt.map(|f| crate::infolines::seeded_line(self, f))
    }
}

/// A whole project.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub app: String,
    pub version: u32,
    /// The folder the project was saved in, to follow its files when the
    /// folder is moved.
    pub base: Option<PathBuf>,
    /// The Files tab's list.
    pub files: Vec<PathBuf>,
    pub arrange: Arrange,
    pub recording: Recording,
    pub splits: Vec<Mark>,
    /// The head and tail trimmed off (none in older projects).
    pub trim: Trim,
    pub snap: bool,
    pub processing: Processing,
    pub recenter: RecenterSettings,
    pub gaps: GapFinderSettings,
    pub show: Show,
    pub render: RenderSettings,
    /// The taper profile used, by name.
    pub profile: Option<String>,
    /// Proof that this computer's TaperBench saved the project in `base`
    /// with these output settings (see [`Project::seal`]); written on
    /// every save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seal: Option<String>,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            app: APP.into(),
            version: 1,
            base: None,
            files: Vec::new(),
            arrange: Arrange::Auto,
            recording: Recording::default(),
            splits: Vec::new(),
            trim: Trim::default(),
            snap: true,
            processing: Processing::default(),
            recenter: RecenterSettings::default(),
            gaps: GapFinderSettings::default(),
            show: Show::default(),
            render: RenderSettings::default(),
            profile: None,
            seal: None,
        }
    }
}

/// A path saved under `old` base, looked for under `new` when it isn't
/// where it was (the folder was moved or copied to another computer).
///
/// TaperBench saves absolute paths. A relative one (only a hand-made or
/// someone else's project has them) is taken inside `new`, the project
/// file's folder, never the current folder, and a path is never followed
/// out of that folder with `..`: a project from someone else mustn't be
/// able to pull files from elsewhere on this computer into the tracks.
///
/// Unless `trusted` (this TaperBench saved the project, see
/// [`Project::seal`]), a network or device path (`\\server\share\x`,
/// `\\.\x`) isn't even looked at, only its name next to the project:
/// on Windows, looking at a file on a server sends that server your
/// sign-in, which a project from someone else mustn't be able to make
/// TaperBench do.
pub fn relocate(p: &Path, old: Option<&Path>, new: Option<&Path>, trusted: bool) -> PathBuf {
    relocate_as(p, old, new, trusted, false)
}

/// [`relocate`], for a project that was `moved` (opened from another
/// folder than it was saved in, see [`Project::relocate`]): then a copy in
/// the project's new folder (where it was under the old one, or by name
/// next to the project file) comes first, even when the file is still at
/// its old path. A show folder copied with its project then uses its own
/// recording, not the one it was copied from.
fn relocate_as(p: &Path, old: Option<&Path>, new: Option<&Path>, trusted: bool, moved: bool) -> PathBuf {
    // A project saved on Windows, opened on macOS or Linux: `C:\Shows\a.wav`
    // has no root here and would be one odd file name. Read it as a rooted
    // path, so it is found where it was under the old folder, or by name.
    let (orig, p, old) = (p, windows_path(p), old.map(windows_path));
    let (p, old) = (p.as_ref(), old.as_deref());
    let inside = |rest: &Path| rest.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    // Relative: inside the project's folder. Rooted paths (`/x`, `C:\x`,
    // `\\server\x`, and `\x` on Windows) are followed below.
    if !p.has_root() {
        let Some(new) = new else { return p.to_path_buf() };
        return match (inside(p), p.file_name()) {
            (true, _) => new.join(p),
            (false, Some(name)) => new.join(name),
            (false, None) => new.to_path_buf(),
        };
    }
    if !trusted && network_or_device(p) {
        let Some(new) = new else { return p.to_path_buf() };
        return p.file_name().map_or_else(|| new.to_path_buf(), |n| new.join(n));
    }
    let local = || {
        let new = new?;
        if let Some(rest) = old.and_then(|old| p.strip_prefix(old).ok()).filter(|rest| inside(rest)) {
            let q = new.join(rest);
            if q.exists() {
                return Some(q);
            }
        }
        // Next to the project file, by name.
        let q = new.join(p.file_name()?);
        q.exists().then_some(q)
    };
    if moved {
        if let Some(q) = local() {
            return q;
        }
    }
    if p.exists() {
        return p.to_path_buf();
    }
    local().unwrap_or_else(|| orig.to_path_buf())
}

/// On macOS and Linux, a Windows path from a project saved there
/// (`C:\x\y`, `\\server\x`) as a rooted path of the same parts
/// (`/C:/x/y`, `//server/x`); any other path as it is.
fn windows_path(p: &Path) -> std::borrow::Cow<'_, Path> {
    if cfg!(windows) {
        return p.into();
    }
    let Some(s) = p.to_str() else { return p.into() };
    let b = s.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    if drive {
        PathBuf::from(format!("/{}", s.replace('\\', "/"))).into()
    } else if s.starts_with("\\\\") {
        PathBuf::from(s.replace('\\', "/")).into()
    } else {
        p.into()
    }
}

/// A Windows path on a server (`\\server\share`, `\\?\UNC\...`) or
/// a device (`\\.\x`). Never true elsewhere.
fn network_or_device(p: &Path) -> bool {
    use std::path::Prefix;
    match p.components().next() {
        Some(Component::Prefix(pre)) => {
            matches!(pre.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(..))
        }
        _ => false,
    }
}

/// Whether a project saved in folder `base` is being opened from that same
/// folder `here` (rather than one that was moved, copied or sent). A
/// relative `base` (TaperBench saves absolute ones) never matches: `"."`
/// would match whatever folder the project is opened from.
fn same_folder(base: Option<&Path>, here: Option<&Path>) -> bool {
    let (Some(base), Some(here)) = (base, here) else { return false };
    if !base.is_absolute() {
        return false;
    }
    let here = if here.as_os_str().is_empty() { Path::new(".") } else { here };
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    match (canon(base), canon(here)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Whether the project file at `path` is `p`'s own, saved by an earlier
/// render of it: the same recording (its first file is the same file).
/// Anything else (another show's project, a file that isn't a project) is not.
fn same_show_project(path: &Path, p: &Project) -> bool {
    let Ok(old) = Project::open(path) else { return false };
    match (old.recording.first(), p.recording.first()) {
        (Some(a), Some(b)) => a == b || crate::util::same_file(a, b),
        _ => false,
    }
}

/// This computer's random key for [`Project::seal`], made the first time
/// it's wanted and kept in the settings folder.
fn install_key() -> Option<[u8; 32]> {
    static KEY: std::sync::OnceLock<Option<[u8; 32]>> = std::sync::OnceLock::new();
    *KEY.get_or_init(|| {
        if cfg!(test) {
            return Some([7; 32]);
        }
        let path = crate::profile::config_dir().ok()?.join("install-key");
        let read = |p: &Path| std::fs::read(p).ok().and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok());
        if let Some(k) = read(&path) {
            // A key made by an older TaperBench was readable by others: made
            // private now.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if std::fs::metadata(&path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                }
            }
            return Some(k);
        }
        let mut k = [0u8; 32];
        getrandom::fill(&mut k).ok()?;
        std::fs::create_dir_all(path.parent()?).ok()?;
        // Another TaperBench may make one at the same time: the first
        // written wins, and both use it. Readable by this user only (on
        // Windows the per-user settings folder is private already).
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&path);
        match &mut f {
            Ok(f) => std::io::Write::write_all(f, &k).ok()?,
            Err(_) => return read(&path),
        }
        Some(k)
    })
}

/// The folder Render makes next to the recording: "date artist venue flac".
pub fn default_folder(first: &Path, show: &Show, format: OutputFormat) -> PathBuf {
    let parent = first.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = [show.date.trim(), show.artist.trim(), show.venue.trim()]
        .iter()
        .filter(|v| !v.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let name = if name.is_empty() {
        format!("{} tracks", first.file_stem().unwrap_or_default().to_string_lossy())
    } else {
        name
    };
    parent.join(ops::sanitize_file_name(&format!("{name} {}", format.extension())))
}

/// A song or split name without its segue mark ("Scarlet Begonias >" or
/// "Scarlet Begonias ->"), and whether it had one.
fn split_segue(name: &str) -> (&str, bool) {
    let t = name.trim();
    match t.strip_suffix('>') {
        Some(rest) => (rest.trim_end().trim_end_matches('-').trim_end(), true),
        None => (t, false),
    }
}

/// `{format}` in folder names: the extension and, for lossless formats,
/// the bit depth (`flac16`, `flac24`, `wav24`), as etree names folders.
pub fn format_tag(format: OutputFormat, bits: Option<u16>) -> String {
    match bits {
        Some(b) if !format.is_lossy() => format!("{}{b}", format.extension()),
        _ => format.extension().to_string(),
    }
}

/// Each track's disc, set and number as Render names it: discs from the
/// disc breaks, sets from the show's sets (when set numbers are on), and
/// numbers counted from 01 on each disc and set.
pub fn track_parts(naming: &Naming, info: &infofile::ShowInfo) -> Vec<TrackParts> {
    let discs = info.discs();
    let sets: Vec<Option<u32>> = if naming.set_numbers {
        let names: Vec<Option<String>> = info.tracks.iter().map(|t| t.set.clone()).collect();
        naming::set_numbers(&names).into_iter().map(Some).collect()
    } else {
        vec![None; info.tracks.len()]
    };
    let keys: Vec<(Option<u32>, Option<u32>)> = discs.iter().copied().zip(sets.iter().copied()).collect();
    let numbers = naming::numbers_within(&keys);
    info.tracks
        .iter()
        .enumerate()
        .map(|(i, t)| TrackParts {
            disc: discs[i],
            set: sets[i],
            track: numbers[i],
            title: t.title.clone().map(|x| if t.segue { format!("{x} >") } else { x }).unwrap_or_default(),
        })
        .collect()
}

/// The track files for these name parts, in `folder`.
pub fn track_paths(
    folder: &Path,
    naming: &Naming,
    parts: &NameParts,
    tracks: &[TrackParts],
    format: OutputFormat,
) -> Vec<PathBuf> {
    let ext = format.extension();
    tracks
        .iter()
        .map(|t| {
            let name = naming.track(parts, t);
            folder.join(format!("{}.{ext}", if name.is_empty() { format!("{:02}", t.track) } else { name }))
        })
        .collect()
}

/// Why these track files can't be written: two with the same name, or a
/// pattern problem. Warnings (a long name) come back separately.
pub fn name_problems(naming: &Naming, paths: &[PathBuf]) -> (Vec<String>, Vec<String>) {
    let mut errors = naming.problems();
    let mut warnings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in paths {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !seen.insert(name.clone()) {
            errors.push(format!("two tracks would be named {name}: add {{track}} or {{title}} to File names"));
            break;
        }
    }
    if let Some(long) = paths.iter().filter_map(|p| p.file_stem()).find(|n| n.len() > 100) {
        warnings.push(format!("{} is over 100 characters", long.to_string_lossy()));
    }
    (errors, warnings)
}

/// A name for a project file: "date artist.ttproj", or the recording's name.
pub fn file_name(show: &Show, first: Option<&Path>) -> String {
    let name =
        [show.date.trim(), show.artist.trim()].iter().filter(|v| !v.is_empty()).copied().collect::<Vec<_>>().join(" ");
    let name = if name.is_empty() {
        first
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "recording".into())
    } else {
        name
    };
    format!("{}.{EXT}", ops::sanitize_file_name(&name))
}

/// A cue sheet for tracks in separate files: (file name, title). The
/// show's performer is the album's, and tracks have none of their own.
pub fn tracks_cue(title: Option<&str>, performer: Option<&str>, files: &[(String, String)]) -> String {
    // Quoted as every cue sheet TaperBench writes is: a title with a line
    // break in it can't start a cue command of its own.
    let q = crate::cue::quote;
    let mut out = String::new();
    if let Some(p) = performer {
        out += &format!("PERFORMER {}\n", q(p));
    }
    if let Some(t) = title {
        out += &format!("TITLE {}\n", q(t));
    }
    for (i, (file, title)) in files.iter().enumerate() {
        out += &format!("FILE {} WAVE\n  TRACK {:02} AUDIO\n", q(file), i + 1);
        if !title.is_empty() {
            out += &format!("    TITLE {}\n", q(title));
        }
        out += "    INDEX 01 00:00:00\n";
    }
    out
}

impl Project {
    /// Parse a project file's text.
    pub fn parse(text: &str) -> std::result::Result<Project, String> {
        let p: Project = serde_json::from_str(text).map_err(|e| format!("not a TaperBench project: {e}"))?;
        if p.app != APP {
            return Err("not a TaperBench project".into());
        }
        Ok(p)
    }

    /// Read a project file, following its files if its folder was moved.
    pub fn open(path: &Path) -> Result<Project> {
        Self::open_moved(path).map(|(p, _)| p)
    }

    /// [`Project::open`], and whether the project was moved (see
    /// [`Project::relocate`]).
    pub fn open_moved(path: &Path) -> Result<(Project, bool)> {
        let text = crate::util::read_text_capped(path, 64 << 20)?;
        let mut p = Project::parse(&text).map_err(|m| Error::format(path, m))?;
        let moved = p.relocate(path.parent());
        Ok((p, moved))
    }

    /// The project as text (pretty JSON), sealed (see [`Project::seal`]).
    /// Fails, rather than giving an empty text that would be saved over the
    /// project, when a file name isn't valid Unicode or a number isn't
    /// finite (JSON can hold neither).
    pub fn to_text(&self) -> std::result::Result<String, String> {
        let mut p = self.clone();
        p.seal = p.seal();
        let text = serde_json::to_string_pretty(&p).map_err(|e| format!("can't save the project: {e}"))?;
        // A NaN is written as null, which then doesn't read back.
        Project::parse(&text).map_err(|e| format!("can't save the project: {e}"))?;
        Ok(text)
    }

    /// A project's `base` comes from the file, so someone could send a
    /// project naming the folder they expect it to be saved in, with an
    /// output folder and Replace files on. The seal ties `base` and those
    /// settings to a random key kept in this computer's settings folder
    /// (`install-key`): only a project this TaperBench saved has a seal
    /// that matches, and only such a project keeps them (see
    /// [`Project::relocate`]). `None` when there is no key and none can be
    /// made.
    pub fn seal(&self) -> Option<String> {
        use sha2::Digest;
        let key = install_key()?;
        let settings =
            serde_json::to_vec(&(&self.base, &self.render.out_dir, &self.render.save_in, self.render.overwrite))
                .ok()?;
        let mut h = sha2::Sha256::new();
        h.update(key);
        h.update(settings);
        Some(crate::util::hex(&h.finalize()))
    }

    /// Point every path at where the files are now, for a project file
    /// that was in `base` and is now in `here`.
    ///
    /// A project opened from another folder than the one it was saved in
    /// (moved, copied to another computer, or someone else's) doesn't keep
    /// the Render output folder, the "make the show folder in" folder or
    /// Replace files already there: those belong to the computer and
    /// folder it was saved on, and a project from someone else mustn't be
    /// able to send the render somewhere else or replace files there.
    /// Returns true when it did that.
    pub fn relocate(&mut self, here: Option<&Path>) -> bool {
        let sealed = self.seal.is_some() && self.seal == self.seal();
        let moved = !sealed || !same_folder(self.base.as_deref(), here);
        let trusted = sealed;
        if moved {
            self.render.out_dir = None;
            self.render.save_in = None;
            self.render.overwrite = false;
        }
        // An output folder saved relative (by an older `taper render -d`)
        // lands wherever the project is rendered from: Replace files
        // already there can't hold for that.
        if self.render.out_dir.as_ref().is_some_and(|d| !d.is_absolute()) {
            self.render.overwrite = false;
        }
        let old = self.base.clone();
        let fix = |p: &mut PathBuf| *p = relocate_as(p, old.as_deref(), here, trusted, moved);
        self.files.iter_mut().for_each(fix);
        self.recording.layout.iter_mut().flatten().for_each(fix);
        // Pictures go into the show folder and on to archive.org, so a
        // project from someone else mustn't be able to name one elsewhere
        // on this computer (`/Users/Public/Pictures/...`) and have Render
        // copy it into a show that gets shared: in a moved project they
        // come only from the project's own folder, or by name next to it.
        let picture = |p: &mut PathBuf| {
            fix(p);
            if let (true, Some(here)) = (moved, here) {
                let canon = |q: &Path| std::fs::canonicalize(q).ok();
                let inside = match (canon(p), canon(here)) {
                    (Some(a), Some(b)) => a.starts_with(b),
                    _ => false,
                };
                if !inside {
                    *p = p.file_name().map_or_else(|| here.to_path_buf(), |n| here.join(n));
                }
            }
        };
        if let Some(c) = &mut self.show.cover {
            picture(c);
        }
        self.show.photos.iter_mut().for_each(picture);
        moved
    }

    /// The recording's files that aren't in `here` (the project file's
    /// folder) or a folder inside it: shown when a moved project opens, so
    /// audio from elsewhere on this computer never goes into a show
    /// unnoticed.
    pub fn files_outside(&self, here: Option<&Path>) -> Vec<PathBuf> {
        let canon = |q: &Path| std::fs::canonicalize(q).ok();
        let Some(here) = here.map(|h| if h.as_os_str().is_empty() { Path::new(".") } else { h }).and_then(canon) else {
            return Vec::new();
        };
        let mut out: Vec<PathBuf> = Vec::new();
        for f in self.recording.layout.iter().flatten() {
            if canon(f).is_some_and(|c| !c.starts_with(&here)) && !out.contains(f) {
                out.push(f.clone());
            }
        }
        out
    }

    /// The splits, always starting with one at the very beginning. A set
    /// break cut out before a split is kept only when it lies after the
    /// split before (a hand-edited project could say otherwise).
    pub fn marks(&self) -> Vec<Mark> {
        let mut m = self.splits.clone();
        m.sort_by_key(|m| m.frame);
        if m.first().is_none_or(|m| m.frame != 0) {
            m.insert(0, Mark::default());
        }
        m[0].cut_from = None;
        for i in 1..m.len() {
            let before = m[i - 1].frame;
            if m[i].cut_from.is_some_and(|c| c <= before || c >= m[i].frame) {
                m[i].cut_from = None;
            }
        }
        m
    }

    /// How many set breaks are cut out.
    pub fn cut_set_breaks(&self) -> usize {
        self.marks().iter().filter(|m| m.cut_from.is_some()).count()
    }

    /// The tracks Render will write, with their lengths (0 when the
    /// recording can't be read), sets and disc breaks.
    pub fn planned_tracks(&self) -> Vec<PlannedTrack> {
        let marks = self.marks();
        let frames = crate::layout::track_frames(&self.recording.layout).ok().and_then(|f| f.into_iter().max());
        let rate = self
            .recording
            .first()
            .and_then(|f| audio::info(f).ok())
            .map(|a| a.format.sample_rate.max(1) as f64)
            .unwrap_or(44100.0);
        let end = frames.map(|f| self.trim.end_in(f)).unwrap_or(0);
        (0..marks.len())
            .map(|i| {
                let a = if i == 0 { self.trim.start.max(marks[0].frame) } else { marks[i].frame };
                let b = marks.get(i + 1).map_or(end, Mark::end_of_previous).max(a);
                let m = &marks[i];
                PlannedTrack {
                    title: m.title.clone(),
                    seconds: (b - a) as f64 / rate,
                    set: m.set.clone(),
                    new_disc: m.new_disc,
                }
            })
            .collect()
    }

    /// What the info file's seed notes say about how TaperBench made the
    /// files, briefly: fades, the mix, EQ, recentering, width, external
    /// plugins (named only by their kind, "External VST3 plugin
    /// processing"), normalizing and gain, bit depth and dither,
    /// resampling and the format change. `out` is the format written (when
    /// known).
    pub fn seed_notes(&self, out: Option<PcmFormat>) -> Vec<String> {
        let mut notes = Vec::new();
        let pr = &self.processing;
        let secs = |v: f64| format!("{} s", (v * 10.0).round() / 10.0);
        match (pr.fade_in_on && pr.fade_in > 0.0, pr.fade_out_on && pr.fade_out > 0.0) {
            (true, true) => notes.push(format!(
                "Faded in at the start ({}) and out at the end ({}) of the show",
                secs(pr.fade_in),
                secs(pr.fade_out)
            )),
            (true, false) => notes.push(format!("Faded in at the start of the show ({})", secs(pr.fade_in))),
            (false, true) => notes.push(format!("Faded out at the end of the show ({})", secs(pr.fade_out))),
            (false, false) => {}
        }
        match self.cut_set_breaks() {
            0 => {}
            1 => notes.push("A set break cut out".into()),
            n => notes.push(format!("{n} set breaks cut out")),
        }
        let edges =
            self.marks().iter().map(|m| (m.fade_in > 0.0) as usize + (m.fade_out > 0.0) as usize).sum::<usize>();
        if edges > 0 {
            notes.push(format!("{edges} fade{} at track edges", if edges == 1 { "" } else { "s" }));
        }
        // The mix: only what is heard (unmuted, and soloed when any is).
        let mixing = pr.mixer_on && !pr.tracks.is_empty();
        let solo = pr.tracks.iter().any(|t| t.solo);
        let mixed = pr.mixer_tracks();
        let heard: Vec<&crate::effects::Track> =
            mixed.iter().filter(|t| mixing && !t.mute && (!solo || t.solo)).collect();
        if heard.iter().any(|t| t.gain_db.abs() > 0.05) {
            notes.push("Track levels set in the mixer".into());
        }
        if heard.iter().any(|t| t.invert) {
            notes.push("Polarity flipped on a track".into());
        }
        if !pr.eq.is_empty() || heard.iter().any(|t| !t.eq.is_empty()) {
            notes.push("EQ".into());
        }
        if let Some(r) = self.recenter.settings() {
            notes.push(match r.mono_bass {
                Some(hz) => format!("Stereo image recentered, bass below {hz} Hz in mono"),
                None => "Stereo image recentered".into(),
            });
        }
        if pr.width_on && (pr.width - 1.0).abs() > 1e-6 {
            notes.push(format!("Stereo width {}%", (pr.width * 100.0).round()));
        }
        // External plugins, named only by their kind ("VST3").
        let mut kinds: Vec<&'static str> = Vec::new();
        let master = pr.plugins.iter().filter(|p| pr.master_fx_on && !p.bypass);
        let on_tracks = heard.iter().filter(|t| !t.fx_bypass).flat_map(|t| t.plugins.iter().filter(|p| !p.bypass));
        for k in master.chain(on_tracks).map(|p| p.plugin.format.name()) {
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        if !kinds.is_empty() {
            notes.push(format!("External {} plugin processing", kinds.join("/")));
        }
        match pr.normalize {
            NormKind::Off => {}
            NormKind::Lufs => notes.push(format!("Normalized to {} LUFS", pr.lufs)),
            NormKind::Peak => notes.push(format!("Normalized to a {} dBFS peak", pr.peak)),
            NormKind::TruePeak => notes.push(format!("Normalized to a {} dBTP true peak", pr.peak)),
        }
        if pr.gain.abs() > 0.05 {
            notes.push(format!("Gain {}{} dB", if pr.gain > 0.0 { "+" } else { "" }, (pr.gain * 10.0).round() / 10.0));
        }
        let source = self.recording.first().and_then(|f| audio::info(f).ok()).map(|a| a.format);
        let lossless = !self.render.output_format().is_lossy();
        if let (Some(src), Ok(Some(to)), true) = (source, self.render.sample(), lossless) {
            let name = |f: PcmFormat| format!("{}-bit{}", f.bits_per_sample, if f.float { " float" } else { "" });
            let target =
                out.map(name).unwrap_or_else(|| format!("{}-bit{}", to.bits, if to.float { " float" } else { "" }));
            if target != name(src) {
                let dither = self.render.dither().name();
                notes.push(if self.render.dither() == Dither::None {
                    format!("{} to {target}, rounded without dither", name(src))
                } else {
                    format!("{} to {target}, {} dither", name(src), dither.to_uppercase())
                });
            }
        }
        if let (Some(src), Ok(Some(rate))) = (source, self.render.rate()) {
            if rate != src.sample_rate {
                let k = |r: u32| {
                    let v = r as f64 / 1000.0;
                    if v.fract() == 0.0 {
                        format!("{v:.0} kHz")
                    } else {
                        format!("{v:.1} kHz")
                    }
                };
                notes.push(format!("Resampled from {} to {}", k(src.sample_rate), k(rate)));
            }
        }
        // The format change ("WAV to FLAC (level 8)").
        let kind = self.recording.first().and_then(|f| audio::info(f).ok()).map(|a| a.kind.name().to_uppercase());
        if let Some(kind) = kind {
            let to = crate::infolines::format_name(&self.render);
            if !to.to_uppercase().starts_with(&kind) {
                notes.push(format!("Converted from {kind} to {to}"));
            }
        }
        notes
    }

    /// How Render cuts the recording: the splits, the trims, the set
    /// breaks cut out and each track's own fades.
    pub fn edit(&self) -> render::Edit {
        let marks = self.marks();
        render::Edit {
            cuts: marks.iter().skip(1).map(|m| m.frame).collect(),
            gaps: marks.iter().skip(1).map(|m| m.cut_from).collect(),
            start: self.trim.start,
            end: self.trim.end,
            fades: marks.iter().map(|m| (m.fade_in, m.fade_out)).collect(),
            only: None,
        }
    }

    /// The bit depth the tracks will have, as far as it's known.
    fn planned_bits(&self) -> Option<u16> {
        match self.render.sample() {
            Ok(Some(s)) => Some(s.bits),
            _ => self.recording.first().and_then(|f| audio::info(f).ok()).map(|a| a.format.bits_per_sample),
        }
    }

    /// The show's part of every file and folder name.
    pub fn name_parts(&self) -> NameParts {
        self.show.name_parts(format_tag(self.render.output_format(), self.planned_bits()))
    }

    /// Where the tracks go: the folder chosen, or a folder named by the
    /// folder pattern (`goose2026-11-04`) in "Save in", or next to the
    /// recording.
    pub fn output_folder(&self) -> Option<PathBuf> {
        if let Some(d) = &self.render.out_dir {
            return Some(d.clone());
        }
        let first = self.recording.first()?;
        let name = self.render.naming.folder(&self.name_parts());
        if name.is_empty() {
            return Some(default_folder(first, &self.show, self.render.output_format()));
        }
        let parent = self.render.save_in.clone().or_else(|| first.parent().map(Path::to_path_buf)).unwrap_or_default();
        Some(parent.join(name))
    }

    /// The name of the info file, ffp and md5 (without extension): the
    /// folder's, less a `{format}` suffix.
    pub fn side_stem(&self, folder: &Path) -> String {
        let named = self.render.naming.side_files(&self.name_parts());
        if self.render.out_dir.is_none() && !named.is_empty() {
            return named;
        }
        folder
            .canonicalize()
            .ok()
            .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
            .or_else(|| folder.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "info".into())
    }

    /// Each track's disc, set and number as Render names it.
    pub fn track_parts(&self) -> Vec<TrackParts> {
        track_parts(&self.render.naming, &self.show.info(None, &self.planned_tracks(), Generated::default()))
    }

    /// The track files Render will write into `folder`.
    pub fn track_paths(&self, folder: &Path) -> Vec<PathBuf> {
        track_paths(folder, &self.render.naming, &self.name_parts(), &self.track_parts(), self.render.output_format())
    }

    /// The processing chain for rendering: the Editor's processing, the
    /// recording's channels and the render settings' depth, rate and dither.
    pub fn render_options(&self) -> std::result::Result<ProcessOptions, String> {
        let mut opts = self.processing.options(&self.recenter)?;
        opts.channels = self.recording.channels.clone();
        opts.sample = self.render.sample()?;
        opts.rate = self.render.rate()?;
        opts.dither = self.render.dither();
        Ok(opts)
    }
}

/// A line of news from [`render`].
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// Something started ("Writing 01 Intro.flac").
    Step(String),
    /// A file was written.
    Done(String),
    /// Something went wrong but the rest carried on.
    Failed(String),
}

/// What [`render`] made.
#[derive(Clone, Debug)]
pub struct Report {
    pub folder: PathBuf,
    pub tracks: Vec<RenderedTrack>,
    /// Every side file (tags, checksums, info file, cue sheet, project) went fine.
    pub ok: bool,
}

/// Write one checksum file of `kind` for `files` (all in one folder), named
/// after the folder. `None` when the kind doesn't apply to any of them.
/// With `replace` false, an existing checksum file is left alone and this
/// fails instead.
pub fn write_folder_checksum(files: &[PathBuf], kind: ChecksumKind, replace: bool) -> Result<Option<PathBuf>> {
    let files: Vec<PathBuf> = files.iter().filter(|p| checksum::applies_to(kind, p)).cloned().collect();
    let Some(dir) = files.first().and_then(|f| f.parent()).map(Path::to_path_buf) else { return Ok(None) };
    write_checksum_file(&files, kind, &folder_checksum_path(&dir, kind), replace).map(Some)
}

/// Write one checksum file of `kind` for `files` at `out`.
fn write_checksum_file(files: &[PathBuf], kind: ChecksumKind, out: &Path, replace: bool) -> Result<PathBuf> {
    let files: Vec<PathBuf> = files.iter().filter(|p| checksum::applies_to(kind, p)).cloned().collect();
    let out = out.to_path_buf();
    if !replace && out.exists() {
        return Err(Error::msg(format!("{} already exists", out.display())));
    }
    let text = checksum::create(kind, &files, &out, |_| {})?;
    crate::util::write_file_new_or_replacing(&out, replace, text.as_bytes())?;
    Ok(out)
}

/// A side file in `folder`: `<stem>.<ext>`.
fn side_path(folder: &Path, stem: &str, ext: &str) -> PathBuf {
    folder.join(format!("{stem}.{ext}"))
}

/// The checksum file of `kind` for the folder `dir`, named after it.
pub fn folder_checksum_path(dir: &Path, kind: ChecksumKind) -> PathBuf {
    let name = dir
        .canonicalize()
        .ok()
        .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "checksums".into());
    let ext = format!("{kind:?}").to_lowercase();
    dir.join(format!("{name}.{ext}"))
}

/// A seed note on the files' CD sector boundaries, for CD-quality files:
/// whether every track ends on one (and so burns without clicks).
fn sector_note(files: &[PathBuf]) -> Option<String> {
    let rows = ops::len_rows(files);
    let cd: Vec<&ops::LenRow> =
        rows.iter().filter_map(|(_, r)| r.as_ref().ok()).filter(|r| r.info.format.is_cd_quality()).collect();
    if cd.is_empty() || cd.len() != rows.len() {
        return None;
    }
    let sbe = cd.iter().filter(|r| r.has_sbe()).count();
    Some(match sbe {
        0 => "Sector boundaries checked: every track ends on a CD sector boundary".into(),
        n => format!("Sector boundaries checked: {n} track(s) don't end on a CD sector boundary"),
    })
}

/// An `shntool len` table of the files, named without their folder.
fn len_table(files: &[PathBuf]) -> String {
    let rows: Vec<(PathBuf, Result<ops::LenRow>)> =
        ops::len_rows(files).into_iter().map(|(p, r)| (PathBuf::from(p.file_name().unwrap_or_default()), r)).collect();
    ops::format_len_table(&rows)
}

/// Render a project: write its tracks (the recording joined, trimmed,
/// processed, cut at the splits and faded), then, as its render settings ask, their tags, the
/// checksum files, a cue sheet, the info file and the project itself.
/// The recording's own files are only read.
///
/// `profile` fills in the taper's details the show leaves empty. `note`
/// hears what happens; `progress` can stop the render by returning an error.
pub fn render(
    project: &Project,
    profile: Option<&Profile>,
    note: impl FnMut(Note),
    progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Report> {
    render_tracks(project, profile, None, note, progress)
}

/// [`render`], writing only the tracks in `only` (0-based; `None` for all
/// of them). Each picked track comes out exactly as from a whole render
/// (see [`render::Edit::only`]), named, numbered and tagged as in the
/// whole show. The checksum files, cue sheet and info file cover every
/// track of the show that is in the folder once the picked ones are
/// written: so rendering one fixed track again into the show's folder
/// brings them up to date.
pub fn render_tracks(
    project: &Project,
    profile: Option<&Profile>,
    only: Option<&[usize]>,
    mut note: impl FnMut(Note),
    progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Report> {
    let p = project;
    if p.recording.is_empty() {
        return Err(Error::msg("the project has no recording"));
    }
    let folder = p.output_folder().ok_or_else(|| Error::msg("the project has no recording"))?;
    let opts = p.render_options().map_err(Error::msg)?;
    let marks = p.marks();
    let mut edit = p.edit();
    edit.only = only.map(<[usize]>::to_vec);
    let titles: Vec<Option<String>> = marks.iter().map(|m| opt(&m.title)).collect();
    let ascii = p.show.style.ascii_tags;
    let tag_titles: Vec<Option<String>> =
        titles.iter().map(|t| t.as_deref().map(|t| infofile::tag_text(t, ascii)).filter(|t| !t.is_empty())).collect();
    let spec = p.render.spec(Some(folder.clone()));
    let dests = p.track_paths(&folder);
    let (problems, _) = name_problems(&p.render.naming, &dests);
    if let Some(e) = problems.first() {
        return Err(Error::msg(e.clone()));
    }
    let stem = p.side_stem(&folder);
    let checksum_path = |k: ChecksumKind| side_path(&folder, &stem, &format!("{k:?}").to_lowercase());
    let format = p.render.output_format();
    let checksums: Vec<ChecksumKind> =
        [(p.render.ffp && format == OutputFormat::Flac, ChecksumKind::Ffp), (p.render.md5, ChecksumKind::Md5)]
            .into_iter()
            .filter_map(|(on, kind)| on.then_some(kind))
            .collect();
    let cue_path = p.render.cue.then(|| {
        let name = p.show.album_title().unwrap_or_else(|| "tracks".into());
        folder.join(format!("{}.cue", ops::sanitize_file_name(&name)))
    });
    let info_path = p.render.info.then(|| side_path(&folder, &stem, "txt"));
    // The show's cover and photos, on a whole-show render (a render of
    // picked tracks leaves the folder's photos as they are).
    let photo_plan = if p.render.photos && only.is_none() {
        crate::upload::photos::show_photo_plan(&folder, &stem, p.show.cover.as_deref(), &p.show.photos)
    } else {
        Vec::new()
    };
    // A photo is never written over the original of it, or of another
    // photo of the show (a cover picked from the show folder under the
    // name Render gives it), even with "Replace files already there".
    let sources: Vec<&PathBuf> = photo_plan.iter().map(|(from, _)| from).collect();
    for (_, dest) in &photo_plan {
        if let Ok(d) = dest {
            if let Some(from) = sources.iter().find(|s| d.exists() && crate::util::same_file(s, d)) {
                return Err(Error::msg(format!(
                    "the show photo {} would be written over the original {}: rename the original, or move it out \
                     of the show folder",
                    d.display(),
                    from.display()
                )));
            }
        }
    }
    let project_path =
        p.render.save_project.then(|| folder.join(file_name(&p.show, p.recording.first().map(PathBuf::as_path))));
    if let Some(path) = project_path.as_ref().filter(|path| path.exists() && !spec.overwrite) {
        // A project already there is brought up to date when it is this
        // show's (rendered before); another show's is never replaced
        // without "Replace files already there".
        if !same_show_project(path, p) {
            return Err(Error::msg(format!(
                "{} already exists, and is another show's project (use another output folder, or \
                 \"Replace files already there\")",
                path.display()
            )));
        }
    }
    if !spec.overwrite {
        // Every file this render writes, checked before anything is written,
        // so a folder's earlier tracks and side files are never replaced
        // without "Replace files already there".
        let photos = photo_plan.iter().filter_map(|(_, d)| d.as_ref().ok().cloned());
        let sides =
            checksums.iter().map(|&k| checksum_path(k)).chain(cue_path.clone()).chain(info_path.clone()).chain(photos);
        let tracks = dests.iter().enumerate().filter(|(i, _)| edit.writes(*i)).map(|(_, d)| d.clone());
        if let Some(d) = tracks.chain(sides).find(|d| d.exists()) {
            return Err(Error::msg(format!("{} already exists", d.display())));
        }
    }
    if p.render.info && p.show.style.discs && !p.show.allow_overfull {
        // A disc that won't fit is caught before anything is written.
        let planned = p.planned_tracks();
        let info = p.show.info(profile, &planned, Generated::default());
        if let Some((d, f)) = info.overfull_discs().first() {
            return Err(Error::msg(format!(
                "disc {d} runs {} and won't fit on a {}-minute CD-R: move a disc break on Show info, \
                 or tick \"Allow discs that are too long\"",
                infofile::frames_length(*f),
                p.show.style.disc_minutes
            )));
        }
    }
    // A bit depth the format can't hold (24-bit SHN) is refused before the
    // folder is made, in the same words as the app's Render tab.
    if let Some(e) = render::output_format(&p.recording.layout, &opts).ok().and_then(|f| p.render.depth_problem(f)) {
        return Err(Error::msg(e));
    }
    std::fs::create_dir_all(&folder).at(&folder)?;
    note(Note::Step(format!("Rendering {} track(s) into {}", dests.len(), folder.display())));

    let mut progress = progress;
    let mut last = None;
    let made = render::render_edit(
        &p.recording.layout,
        &opts,
        &edit,
        &spec,
        |i| dests[i].clone(),
        |phase, done, total| {
            if last != Some(phase) {
                last = Some(phase);
                note(Note::Step(match phase {
                    Phase::Measuring => "Measuring levels…".to_string(),
                    Phase::Writing(i) => format!("Writing {}", dests[i].display()),
                    Phase::Passing(i) => format!("Passing track {} (not picked)", i + 1),
                    Phase::Cutting(i) => format!("Passing the set break cut out before track {}", i + 1),
                }));
            }
            progress(phase, done, total)
        },
    )?;
    for t in &made {
        let mut notes = vec![format!("gain {:+.2} dB", t.gain_db)];
        if let Some(l) = t.lufs {
            notes.push(format!("{l:.1} LUFS"));
        }
        if let Some(tp) = t.true_peak_db {
            notes.push(format!("{tp:+.1} dBTP"));
        }
        note(Note::Done(format!("{}  {}", t.path.display(), notes.join(", "))));
    }
    // The tracks written, by their place in the show.
    let picked: Vec<usize> = (0..dests.len()).filter(|&i| edit.writes(i)).collect();
    // The show's tracks in the folder now, for the side files: the ones
    // just written and, when only some were picked, the rest already there.
    let in_folder: Vec<(usize, render::RenderedTrack)> = (0..dests.len())
        .filter_map(|i| match picked.iter().position(|&j| j == i) {
            Some(k) => made.get(k).map(|t| (i, t.clone())),
            None => audio::info(&dests[i]).ok().map(|a| {
                let frames = a.data_len / a.format.block_align().max(1) as u64;
                let t = render::RenderedTrack {
                    path: dests[i].clone(),
                    frames,
                    gain_db: 0.0,
                    lufs: None,
                    true_peak_db: None,
                    format: a.format,
                };
                (i, t)
            }),
        })
        .collect();
    let mut ok = true;
    let mut failed = |note: &mut dyn FnMut(Note), m: String| {
        ok = false;
        note(Note::Failed(m));
    };

    // Tags: the show's details, then each track's own.
    if p.render.tags {
        let mut base = p.show.tags(profile);
        if ascii {
            base.ascii_only();
        }
        if let Some(c) = &p.show.cover {
            match crate::upload::photos::album_art(c) {
                Ok(c) => base.cover = Some(c),
                Err(e) => failed(&mut note, format!("album art: {e}")),
            }
        }
        let n = dests.len() as u32;
        for (i, t) in picked.iter().copied().zip(&made) {
            if !tags::supported(&t.path) {
                continue;
            }
            let mut set = base.clone();
            // Every track's artist is the show's (in `base`): a guest
            // musician goes in the notes, not in a track's own artist.
            set.title = tag_titles.get(i).cloned().flatten();
            set.track = Some(i as u32 + 1);
            set.track_total = Some(n);
            if let Err(e) = tags::write(&t.path, &set, WriteMode::Replace) {
                failed(&mut note, format!("tags for {}: {e}", t.path.display()));
            }
        }
    }

    // Checksums, after the tags (an .md5 covers the whole file).
    let written: Vec<PathBuf> = in_folder.iter().map(|(_, t)| t.path.clone()).collect();
    for &kind in &checksums {
        if !written.iter().any(|f| checksum::applies_to(kind, f)) {
            continue;
        }
        match write_checksum_file(&written, kind, &checksum_path(kind), spec.overwrite) {
            Ok(path) => note(Note::Done(format!("wrote {}", path.display()))),
            Err(e) => failed(&mut note, format!("{kind:?} checksums: {e}")),
        }
    }

    let mut write = |path: PathBuf, text: String, what: &str, note: &mut dyn FnMut(Note)| {
        if path.exists() && !spec.overwrite {
            failed(note, format!("{} already exists", path.display()));
            return;
        }
        match crate::util::write_file_new_or_replacing(&path, spec.overwrite, text.as_bytes()) {
            Ok(()) => note(Note::Done(format!("wrote the {what} {}", path.display()))),
            Err(e) => failed(note, format!("{}: {e}", path.display())),
        }
    };
    if p.render.cue {
        let title = p.show.album_title();
        let performer = opt(&p.show.artist);
        let files: Vec<(String, String)> = in_folder
            .iter()
            .map(|(i, t)| {
                let i = *i;
                (
                    t.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    tag_titles.get(i).cloned().flatten().unwrap_or_default(),
                )
            })
            .collect();
        let path = cue_path.clone().unwrap_or_else(|| folder.join("tracks.cue"));
        write(path, tracks_cue(title.as_deref(), performer.as_deref(), &files), "cue sheet", &mut note);
    }
    if p.render.info {
        let marks = p.marks();
        let tracks: Vec<PlannedTrack> = in_folder
            .iter()
            .map(|(i, t)| {
                let i = *i;
                let secs = audio::info(&t.path)
                    .map(|a| a.data_len as f64 / a.format.bytes_per_sec() as f64)
                    .unwrap_or(t.frames as f64 / t.format.sample_rate.max(1) as f64);
                let m = marks.get(i).cloned().unwrap_or_default();
                PlannedTrack { title: m.title, seconds: secs, set: m.set, new_disc: m.new_disc }
            })
            .collect();
        let out = in_folder.first().map(|(_, t)| t.format);
        let source = crate::infolines::Source::read(&p.recording);
        let generated = Generated {
            recorded: source.as_ref().map(|s| s.recorded_line(&p.processing)),
            seeded: p.render.format_line(out),
        };
        let mut info = p.show.info(profile, &tracks, generated);
        for t in &mut info.tracks {
            if let Some((_, m)) = in_folder.get(t.track as usize - 1) {
                t.path = m.path.clone();
            }
        }
        if p.show.style.seed_notes {
            info.seed_notes = p.seed_notes(in_folder.first().map(|(_, t)| t.format));
            if let Some(line) = sector_note(&written) {
                info.seed_notes.push(line);
            }
        }
        if p.show.style.checksums {
            if let Ok(rd) = std::fs::read_dir(&folder) {
                let mut found: Vec<PathBuf> =
                    rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| has_ext(p, &["ffp", "md5"])).collect();
                natural_sort_paths(&mut found);
                for f in found {
                    if let Ok(t) = crate::util::read_text_capped(&f, 16 << 20) {
                        info.checksums.push((f.file_name().unwrap_or_default().to_string_lossy().into_owned(), t));
                    }
                }
            }
        }
        if p.show.style.len_table {
            info.len_table = Some(len_table(&written));
        }
        // Hand edits keep up with the generated lines they left alone.
        let mut show = p.show.clone();
        show.catch_up_generated(&info.render());
        write(side_path(&folder, &stem, "txt"), show.info_file_text(&info), "info file", &mut note);
    }
    if !photo_plan.is_empty() {
        let options = crate::upload::photos::Options {
            remove_location: !p.render.photos_keep_location,
            shrink: !p.render.photos_full_size,
        };
        let (done, problems) = crate::upload::photos::write_show_photos(&photo_plan, options, spec.overwrite);
        for a in done {
            note(Note::Done(format!(
                "wrote the photo {} ({} × {}, {} kB)",
                folder.join(&a.name).display(),
                a.width,
                a.height,
                a.bytes.div_ceil(1000)
            )));
        }
        for (from, e) in problems {
            failed(&mut note, format!("photo {}: {e}", from.display()));
        }
    }
    if let Some(path) = project_path {
        // Brought up to date (checked above that it's this show's, unless
        // replacing): it's how this render is done again.
        let mut saved = p.clone();
        saved.base = Some(std::path::absolute(&folder).unwrap_or_else(|_| folder.clone()));
        let written = saved
            .to_text()
            .map_err(|m| Error::format(&path, m))
            .and_then(|text| crate::util::write_file_replacing(&path, text.as_bytes()));
        match written {
            Ok(()) => note(Note::Done(format!("saved the project {}", path.display()))),
            Err(e) => failed(&mut note, format!("project: {e}")),
        }
    }
    Ok(Report { folder, tracks: made, ok })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::PcmWrite;
    use crate::effects::EqKind;

    #[test]
    fn a_title_cant_add_commands_to_the_tracks_cue_sheet() {
        let files = [("01.flac".to_string(), "Song\nFILE \"x.wav\" WAVE".to_string())];
        let cue = tracks_cue(Some("Show\r\nREM x"), None, &files);
        assert_eq!(cue.lines().filter(|l| l.trim_start().starts_with("FILE")).count(), 1, "{cue}");
        assert!(!cue.lines().any(|l| l.starts_with("REM")), "{cue}");
    }

    #[test]
    fn moved_folders_are_followed() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.wav");
        std::fs::write(&f, b"x").unwrap();
        // Saved when the folder was /old/show; now it's here.
        let got = relocate(Path::new("/old/show/a.wav"), Some(Path::new("/old/show")), Some(dir.path()), false);
        assert_eq!(got, f);
        // Not found anywhere: left as it was.
        let got = relocate(Path::new("/old/show/b.wav"), Some(Path::new("/old/show")), Some(dir.path()), false);
        assert_eq!(got, Path::new("/old/show/b.wav"));
    }

    #[test]
    fn relocated_paths_stay_in_the_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let show = dir.path().join("show");
        std::fs::create_dir(&show).unwrap();
        std::fs::write(dir.path().join("private.jpg"), b"x").unwrap();
        std::fs::write(show.join("private.jpg"), b"y").unwrap();
        // `..` after the old base isn't followed out of the folder; the
        // name is looked for next to the project instead.
        let got = relocate(Path::new("/old/show/../private.jpg"), Some(Path::new("/old/show")), Some(&show), false);
        assert_eq!(got, show.join("private.jpg"));
        // A relative path is inside the project's folder, not the current one.
        assert_eq!(relocate(Path::new("a.wav"), None, Some(&show), false), show.join("a.wav"));
        assert_eq!(relocate(Path::new("../private.jpg"), None, Some(&show), false), show.join("private.jpg"));
    }

    /// A project saved on Windows and copied with its show to a Mac or
    /// Linux computer finds its files there.
    #[test]
    #[cfg(not(windows))]
    fn a_project_saved_on_windows_finds_its_files_here() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("d1")).unwrap();
        std::fs::write(dir.path().join("d1/a.wav"), b"x").unwrap();
        std::fs::write(dir.path().join("b.wav"), b"x").unwrap();
        let old = Path::new(r"C:\Shows\show");
        let here = Some(dir.path());
        assert_eq!(relocate(Path::new(r"C:\Shows\show\d1\a.wav"), Some(old), here, false), dir.path().join("d1/a.wav"));
        assert_eq!(relocate(Path::new(r"D:\elsewhere\b.wav"), Some(old), here, false), dir.path().join("b.wav"));
        assert_eq!(relocate(Path::new(r"\\nas\music\b.wav"), Some(old), here, false), dir.path().join("b.wav"));
        // Not found: kept as it was, to be found on Windows again.
        assert_eq!(relocate(Path::new(r"C:\gone.wav"), Some(old), here, false), Path::new(r"C:\gone.wav"));
    }

    #[test]
    #[cfg(windows)]
    fn network_paths_in_a_project_from_someone_else_are_not_looked_at() {
        let dir = tempfile::tempdir().unwrap();
        let p = Path::new(r"\\attacker.example\share\a.wav");
        assert!(network_or_device(p));
        assert_eq!(relocate(p, None, Some(dir.path()), false), dir.path().join("a.wav"));
        assert!(network_or_device(Path::new(r"\\.\PhysicalDrive0")));
        assert!(!network_or_device(Path::new(r"C:\show\a.wav")));
    }

    #[test]
    fn a_project_from_another_folder_keeps_no_output_folder() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("show");
        std::fs::create_dir(&here).unwrap();
        let mut p = Project::default();
        p.render.out_dir = Some(dir.path().join("elsewhere"));
        p.render.save_in = Some(dir.path().join("somewhere"));
        p.render.overwrite = true;
        // Saved in this folder by this TaperBench: everything is kept.
        let mut same = p.clone();
        same.base = Some(here.clone());
        same.seal = same.seal();
        assert!(!same.clone().relocate(Some(&here)));
        assert!(same.render.out_dir.is_some() && same.render.save_in.is_some() && same.render.overwrite);
        // Naming this folder isn't enough: without this computer's seal,
        // or with the settings changed after sealing, nothing is kept.
        let mut unsealed = same.clone();
        unsealed.seal = None;
        assert!(unsealed.relocate(Some(&here)));
        let mut changed = same.clone();
        changed.render.out_dir = Some(dir.path().join("changed"));
        assert!(changed.relocate(Some(&here)));
        // A relative base would match any folder; it never counts.
        let mut dot = p.clone();
        dot.base = Some(PathBuf::from("."));
        dot.seal = dot.seal();
        assert!(dot.relocate(Some(Path::new(""))));
        // Saved somewhere else, or with no folder at all: the output
        // settings belong to that computer and aren't kept.
        for base in [Some(dir.path().join("other")), None] {
            let mut moved = p.clone();
            moved.base = base;
            assert!(moved.relocate(Some(&here)));
            assert_eq!((moved.render.out_dir, moved.render.save_in, moved.render.overwrite), (None, None, false));
        }
        // Opened by a relative path from the same folder still counts as the same.
        let cwd = std::env::current_dir().unwrap();
        let mut rel = p.clone();
        rel.base = Some(cwd.clone());
        rel.seal = rel.seal();
        assert!(!rel.relocate(Some(Path::new(""))));
        // Project::open does the same.
        let mut saved = p.clone();
        saved.base = Some(dir.path().join("other"));
        let file = here.join("show.ttproj");
        std::fs::write(&file, saved.to_text().unwrap()).unwrap();
        let opened = Project::open(&file).unwrap();
        assert_eq!((opened.render.out_dir, opened.render.overwrite), (None, false));
    }

    #[test]
    fn a_project_from_another_folder_takes_pictures_only_from_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("show");
        std::fs::create_dir(&here).unwrap();
        let private = dir.path().join("private.jpg");
        std::fs::write(&private, b"x").unwrap();
        std::fs::write(here.join("stage.jpg"), b"y").unwrap();
        let mut p = Project::default();
        p.show.cover = Some(private.clone());
        p.show.photos = vec![private.clone(), here.join("stage.jpg")];
        // Saved here: the person's own project keeps its pictures.
        let mut same = p.clone();
        same.base = Some(here.clone());
        same.seal = same.seal();
        same.relocate(Some(&here));
        assert_eq!(same.show.cover.as_deref(), Some(private.as_path()));
        // From elsewhere: a picture outside the folder is only looked for
        // by name next to the project, never read where it was named.
        let mut moved = p.clone();
        moved.base = Some(dir.path().join("other"));
        assert!(moved.relocate(Some(&here)));
        assert_eq!(moved.show.cover, Some(here.join("private.jpg")));
        assert_eq!(moved.show.photos, vec![here.join("private.jpg"), here.join("stage.jpg")]);
    }

    #[test]
    fn settings_that_dont_apply_to_the_format_take_no_effect() {
        // Rendered as 16-bit FLAC with shaped dither at 44.1 kHz first, then
        // the same show as MP3: the choices are kept for going back, but the
        // encoder gets full-precision float, undithered.
        let mut r =
            RenderSettings { bits: "16".into(), rate: "44100".into(), dither: Dither::Shaped, ..Default::default() };
        assert_eq!(r.sample().unwrap(), Some(SampleFormat { bits: 16, float: false }));
        assert_eq!((r.rate().unwrap(), r.dither()), (Some(44100), Dither::Shaped));
        for f in ["mp3", "ogg", "opus"] {
            r.format = f.into();
            assert_eq!(r.sample().unwrap(), Some(SampleFormat { bits: 32, float: true }), "{f}");
            assert_eq!(r.dither(), Dither::None, "{f}");
        }
        // Opus always runs at 48 kHz; MP3 and Vorbis take the rate chosen.
        assert_eq!(r.rate().unwrap(), None);
        r.format = "mp3".into();
        assert_eq!(r.rate().unwrap(), Some(44100));
        r.format = "flac".into();
        assert_eq!((r.bits.as_str(), r.dither()), ("16", Dither::Shaped));

        // The info file says nothing about bit depth for a lossy render.
        let p = Project { render: RenderSettings { format: "mp3".into(), ..r.clone() }, ..Default::default() };
        let out = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 32, float: true };
        assert!(p.seed_notes(Some(out)).iter().all(|n| !n.contains("bit")), "{:?}", p.seed_notes(Some(out)));
    }

    #[test]
    fn depths_a_format_cant_hold_are_named() {
        let f = |bits, float| PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: bits, float };
        let r = |format: &str| RenderSettings { format: format.into(), ..Default::default() };
        assert_eq!(r("flac").depth_problem(f(24, false)), None);
        assert_eq!(r("wav").depth_problem(f(32, true)), None);
        assert_eq!(r("mp3").depth_problem(f(32, true)), None);
        assert_eq!(
            r("shn").depth_problem(f(24, false)).unwrap(),
            "SHN can't hold 24-bit audio: pick 16-bit for the bit depth"
        );
        assert_eq!(
            r("flac").depth_problem(f(32, true)).unwrap(),
            "FLAC can't hold 32-bit float audio: pick 16-bit, 24-bit or 32-bit for the bit depth"
        );
        // Every depth offered for a format is one its writer takes.
        let dir = tempfile::tempdir().unwrap();
        for format in FORMATS {
            assert_eq!(format.bit_depths().is_empty(), format.is_lossy());
            for &(bits, float) in format.bit_depths() {
                let fmt = f(bits, float);
                assert_eq!(r(format.extension()).depth_problem(fmt), None);
                let path = dir.path().join(format!("{bits}{float}.{}", format.extension()));
                let frames = 4410u64;
                let mut w =
                    audio::create(&path, format, fmt, Some(frames * fmt.block_align() as u64), &Default::default())
                        .unwrap_or_else(|e| panic!("{format:?} {bits} {float}: {e}"));
                w.write(&vec![0u8; (frames * fmt.block_align() as u64) as usize]).unwrap();
                w.finish().unwrap_or_else(|e| panic!("{format:?} {bits} {float}: {e}"));
            }
        }
    }

    #[test]
    fn other_json_is_refused() {
        assert!(Project::parse("{\"app\": \"something else\"}").is_err());
        assert!(Project::parse("not json").is_err());
    }

    #[test]
    fn a_short_project_file_fills_in_the_rest() {
        let p = Project::parse(r#"{"app": "TaperBench project", "render": {"md5": true}}"#).unwrap();
        assert!(p.render.md5 && p.render.ffp && p.render.info);
        assert_eq!(p.render.output_format(), OutputFormat::Flac);
        assert!(p.processing.ceiling_on);
        assert_eq!(p.marks(), [Mark::default()]);
    }

    #[test]
    fn segue_marks_reach_the_info_file() {
        // Split names filled before "mark segues" was ticked: the setlist's
        // marks still count, each song played twice keeping its own.
        let show = Show { setlist: "Butter Rum >\nLoose Ends ->\nButter Rum\nYeti\n".into(), ..Default::default() };
        let tracks: Vec<PlannedTrack> = ["Butter Rum", "loose ends", "Butter Rum", "Yeti >", "Encore Break"]
            .iter()
            .map(|t| PlannedTrack::new(t, 60.0))
            .collect();
        let info = show.info(None, &tracks, Generated::default());
        let got: Vec<(Option<&str>, bool)> = info.tracks.iter().map(|t| (t.title.as_deref(), t.segue)).collect();
        assert_eq!(
            got,
            [
                (Some("Butter Rum"), true),
                (Some("loose ends"), true),
                (Some("Butter Rum"), false),
                (Some("Yeti"), true),
                (Some("Encore Break"), false)
            ]
        );
        let text = info.render();
        assert!(text.contains("01. Butter Rum > [1:00]\n02. loose ends > [1:00]\n03. Butter Rum [1:00]"), "{text}");
    }

    /// The Goose show from the spec: sets from the setlist's headings, two
    /// songs kept on one track, footnote marks typed into titles, and the
    /// header, credits and links laid out as on archive.org.
    fn goose() -> (Show, Vec<PlannedTrack>) {
        let show = Show {
            artist: "Goose".into(),
            date: "2026-11-04".into(),
            venue: "The Midland Theater".into(),
            city: "Kansas City, MO".into(),
            source: "Microtech Gefell m20 (ORTF) > Naiant PFA > Sound Devices MixPre-6 II".into(),
            lineage: "Reaper + Ozone 11 (edits, tracking, render) > .flac > xACT (tagging)".into(),
            mic_location: "SBD cage".into(),
            taper: "Robin Q Taper".into(),
            transfer: "Robin Q Taper".into(),
            extra_lines: "TEAM KANSASOURI".into(),
            setlist: "Set 1:\nAnimal\nSilver Rising\nButter Rum >\nLoose Ends >\nButter Rum\nMr. Action\n\
                      Elizabeth\nIn Your Eyes\nYeti\nSet 2:\nInto the Myst >\nEverything Must Go >\n\
                      Give it Time\nMadhuvan\nEncore:\nThe Way It Is\n"
                .into(),
            notes: "* Peter Gabriel\n^ Bruce Hornsby".into(),
            band_site: "https://elgoose.net/setlists/?date=2026-11-04".into(),
            ..Default::default()
        };
        let tracks = [
            ("Intro_Banter", 51.0),
            ("Animal", 778.5),
            ("Silver Rising", 654.0),
            ("Butter Rum >", 524.5),
            ("Loose Ends > Butter Rum", 424.0),
            ("Mr. Action", 554.5),
            ("Elizabeth", 673.5),
            ("In Your Eyes *", 990.5),
            ("Yeti", 689.5),
            ("Into the Myst >", 1048.0),
            ("Everything Must Go >", 1178.0),
            ("Give it Time", 476.0),
            ("Madhuvan", 1706.0),
            ("The Way It Is ^", 808.0),
        ]
        .iter()
        .map(|(t, s)| PlannedTrack::new(t, *s))
        .collect();
        (show, tracks)
    }

    #[test]
    fn the_goose_info_file() {
        let (show, tracks) = goose();
        let text = show
            .info(
                None,
                &tracks,
                Generated {
                    recorded: Some(
                        "WAV (BWF), 32-bit float / 48 kHz, 6-track poly WAV, ISO tracks 3 and 4 as L/R".into(),
                    ),
                    seeded: Some("FLAC (level 8), 24-bit / 48 kHz, stereo".into()),
                },
            )
            .render();
        let want = "Goose\n2026-11-04\nThe Midland Theater\nKansas City, MO\n\n\
            Source: Microtech Gefell m20 (ORTF) > Naiant PFA > Sound Devices MixPre-6 II\n\
            Lineage: Reaper + Ozone 11 (edits, tracking, render) > .flac > xACT (tagging)\n\
            Location: SBD cage\n\
            Recorded by: Robin Q Taper\n\
            Transferred by: Robin Q Taper\n\
            Recorded @ WAV (BWF), 32-bit float / 48 kHz, 6-track poly WAV, ISO tracks 3 and 4 as L/R\n\
            Seeded @ FLAC (level 8), 24-bit / 48 kHz, stereo\n\n\
            TEAM KANSASOURI\n\n\
            Set 1\n01. Intro_Banter [0:51]\n02. Animal [12:59]\n03. Silver Rising [10:54]\n04. Butter Rum > [8:45]\n\
            05. Loose Ends > Butter Rum [7:04]\n06. Mr. Action [9:15]\n07. Elizabeth [11:14]\n\
            08. In Your Eyes * [16:31]\n09. Yeti [11:30]\n\n\
            Set 2\n10. Into the Myst > [17:28]\n11. Everything Must Go > [19:38]\n12. Give it Time [7:56]\n\
            13. Madhuvan [28:26]\n\n\
            Encore\n14. The Way It Is ^ [13:28]\n\n\
            Total time: 2:55:56\n\n\
            Notes:\n* Peter Gabriel\n^ Bruce Hornsby\n\n\
            Band Site: https://elgoose.net/setlists/?date=2026-11-04\n";
        assert!(text.starts_with(want), "got\n{text}");
        // The tags leave footnote marks out, and keep the segues.
        assert_eq!(infofile::tag_text("In Your Eyes *", false), "In Your Eyes");
        assert_eq!(infofile::tag_text("Use Me** >", false), "Use Me >");
        assert_eq!(infofile::tag_text("Loose Ends > Butter Rum", false), "Loose Ends > Butter Rum");
        assert_eq!(infofile::tag_text("Caf\u{e9} \u{201c}Jam\u{201d}\t ^^", true), "Cafe \"Jam\"");
    }

    #[test]
    fn discs_sets_and_hand_picked_breaks() {
        let (mut show, mut tracks) = goose();
        show.style.discs = true;
        show.style.time = infofile::TimeStyle::Parens;
        // Set 2 starts disc 2; the encore stays with it.
        let plan: Vec<(f64, Option<String>, bool)> = {
            let info = show.info(None, &tracks, Generated::default());
            info.tracks.iter().map(|t| (t.seconds, t.set.clone(), t.segue)).collect()
        };
        let input: Vec<(f64, Option<&str>, bool)> = plan.iter().map(|(s, set, g)| (*s, set.as_deref(), *g)).collect();
        let breaks = infofile::suggest_discs(&input, 80);
        // 2:55:56 fits on three discs; both sets run past 80 minutes, so
        // the breaks fall inside them, but never after a segue.
        let at: Vec<usize> = breaks.iter().enumerate().filter(|(_, b)| **b).map(|(i, _)| i).collect();
        assert_eq!(at.len(), 2, "{at:?}");
        assert!(at.iter().all(|&b| !input[b - 1].2), "{at:?}");
        // With room to spare, a set boundary wins.
        let short: Vec<(f64, Option<&str>, bool)> = vec![
            (1500.0, Some("Set 1"), false),
            (1500.0, Some("Set 1"), false),
            (1500.0, Some("Set 2"), false),
            (1500.0, Some("Set 2"), false),
        ];
        assert_eq!(infofile::suggest_discs(&short, 80), [false, false, true, false]);
        for (t, b) in tracks.iter_mut().zip(&breaks) {
            t.new_disc = *b;
        }
        let info = show.info(None, &tracks, Generated::default());
        assert!(info.overfull_discs().is_empty(), "{:?}", info.disc_lengths());
        let text = info.render();
        assert!(text.contains("Disc 1 ("), "{text}");
        assert!(text.contains("\nSet 1 (1:29:00)\n01. Intro_Banter (0:51)"), "{text}");
        assert!(text.contains("(cont.)"), "a set split over two discs says so:\n{text}");
        // Numbers restart on each disc.
        assert_eq!(text.matches("\n01. ").count(), at.len() + 1, "{text}");
        // A disc moved by hand can overfill: it's reported.
        for t in tracks.iter_mut() {
            t.new_disc = false;
        }
        tracks[13].new_disc = true;
        let info = show.info(None, &tracks, Generated::default());
        assert_eq!(info.overfull_discs().len(), 1);
        // A set picked by hand wins over the setlist's.
        tracks[0].set = "Soundcheck".into();
        let info = show.info(None, &tracks, Generated::default());
        assert_eq!(info.tracks[0].set.as_deref(), Some("Soundcheck"));
        assert_eq!(info.tracks[1].set.as_deref(), Some("Set 1"));
    }

    #[test]
    fn picking_a_set_moves_the_rest_of_the_old_set() {
        let shown = |marks: &[Mark], auto: &[&str]| -> Vec<Option<String>> {
            marks
                .iter()
                .zip(auto)
                .map(|(m, a)| Some(if m.set.is_empty() { a.to_string() } else { m.set.clone() }))
                .collect()
        };
        // From the setlist: 1-3 in Set 1, 4-5 in Set 2, 6 the encore.
        let auto = ["Set 1", "Set 1", "Set 1", "Set 2", "Set 2", "Encore"];
        let mut marks = vec![Mark::default(); 6];
        // Track 3 really opened Set 2: it moves, and 4-5 were already there.
        let s = shown(&marks, &auto);
        pick_set(&mut marks, &s, 2, "Set 2");
        let sets: Vec<&str> = marks.iter().map(|m| m.set.as_str()).collect();
        assert_eq!(sets, ["", "", "Set 2", "", "", ""]);
        // Track 2 to Set 2: track 3 (now in Set 2) isn't in Set 1, so it stays.
        let s = shown(&marks, &auto);
        pick_set(&mut marks, &s, 1, "Late show");
        let sets: Vec<&str> = marks.iter().map(|m| m.set.as_str()).collect();
        assert_eq!(sets, ["", "Late show", "Set 2", "", "", ""]);
        // Track 4 to the encore takes 5 with it and stops at the encore.
        let s = shown(&marks, &auto);
        pick_set(&mut marks, &s, 3, "Encore");
        let sets: Vec<&str> = marks.iter().map(|m| m.set.as_str()).collect();
        assert_eq!(sets, ["", "Late show", "Set 2", "Encore", "Encore", ""]);
        // Back to the setlist: the picked run is cleared together.
        let s = shown(&marks, &auto);
        pick_set(&mut marks, &s, 3, "");
        let sets: Vec<&str> = marks.iter().map(|m| m.set.as_str()).collect();
        assert_eq!(sets, ["", "Late show", "Set 2", "", "", ""]);

        // No setlist: the first pick fills the whole show, the next splits it.
        let mut marks = vec![Mark::default(); 4];
        pick_set(&mut marks, &[None, None, None, None], 0, "Set 1");
        let s: Vec<Option<String>> = marks.iter().map(|m| Some(m.set.clone())).collect();
        pick_set(&mut marks, &s, 2, " Set 2 ");
        let sets: Vec<&str> = marks.iter().map(|m| m.set.as_str()).collect();
        assert_eq!(sets, ["Set 1", "Set 1", "Set 2", "Set 2"]);
    }

    #[test]
    fn reset_is_offered_only_when_it_changes_a_set() {
        // A setlist with one heading over every song, the first song being
        // the soundcheck.
        let show = Show { setlist: "Set 1\nBanter\nAlpha\nBeta\nGamma".into(), ..Default::default() };
        let mut tracks: Vec<PlannedTrack> =
            ["Banter", "Alpha", "Beta", "Gamma"].iter().map(|t| PlannedTrack::new(t, 60.0)).collect();
        let shown = |tracks: &[PlannedTrack]| -> Vec<Option<String>> {
            show.info(None, tracks, Generated::default()).tracks.into_iter().map(|t| t.set).collect()
        };
        // Nothing picked by hand: nothing to give back.
        assert_eq!(show.sets_from_setlist(&tracks, &shown(&tracks)), [None, None, None, None]);
        // Track 1 picked as the soundcheck and tracks 2-3 as Set 1 by hand
        // (the setlist's own set), track 4 left to the setlist.
        tracks[0].set = "Soundcheck".into();
        tracks[1].set = "Set 1".into();
        tracks[2].set = "Set 1".into();
        let s = shown(&tracks);
        assert_eq!(s, [Some("Soundcheck".into()), Some("Set 1".into()), Some("Set 1".into()), Some("Set 1".into())]);
        // ↺ on track 1 gives it back to Set 1; on 2 and 3 it would change nothing.
        assert_eq!(show.sets_from_setlist(&tracks, &s), [Some(Some("Set 1".into())), None, None, None]);
        // A pick that differs from the setlist keeps its ↺.
        tracks[2].set = "Encore".into();
        let s = shown(&tracks);
        let back = show.sets_from_setlist(&tracks, &s);
        assert_eq!(back[2], Some(Some("Set 1".into())));
    }

    #[test]
    fn old_projects_with_a_performer_per_split_still_load() {
        let m: Mark = serde_json::from_str(r#"{"frame": 5, "title": "Animal", "performer": "Goose"}"#).unwrap();
        assert_eq!((m.frame, m.title.as_str()), (5, "Animal"));
    }

    #[test]
    fn set_headings_are_not_songs() {
        for h in ["Set 1:", "Set II", "Encore", "Encore 2:", "Soundcheck", "Late show:"] {
            assert!(set_heading(h).is_some(), "{h}");
        }
        for s in ["Animal", "Set the Controls for the Heart of the Sun", "Encore Break", "Butter Rum >"] {
            assert!(set_heading(s).is_none(), "{s}");
        }
        let (show, _) = goose();
        assert_eq!(show.songs().len(), 14);
        assert_eq!(show.songs()[0], "Animal");
    }

    #[test]
    fn hand_edits_keep_footnotes_when_tracks_change() {
        let (show, mut tracks) = goose();
        let text = show.info(None, &tracks, Generated::default()).render();
        let edited = text.replace("02. Animal [12:59]", "02. Animal ** [12:59]").replace("TEAM KANSASOURI", "TEAM K");
        assert_eq!(infofile::track_titles(&edited)[1], "Animal **");
        assert_eq!(infofile::track_titles(&edited).len(), 14);
        // The tracks change under the hand edits: the track list follows,
        // the footnote stays, and the rest is as typed.
        tracks[1].seconds = 780.0;
        let fresh = show.info(None, &tracks, Generated::default()).render();
        let merged = infofile::replace_tracks(&edited, &fresh);
        assert!(merged.contains("02. Animal ** [13:00]"), "{merged}");
        assert!(merged.contains("TEAM K\n"), "{merged}");
        assert!(merged.contains("Total time: 2:55:58"), "{merged}");
    }

    #[test]
    fn segue_marks_stay_out_of_file_names() {
        let naming = Naming { file_names: "{track}_{title}".into(), ..Naming::default() };
        let t = |n, title: &str| TrackParts { track: n, title: title.into(), ..Default::default() };
        let tracks = [t(1, "Intro"), t(2, "Scarlet Begonias >"), t(3, "")];
        let got = track_paths(Path::new("/out"), &naming, &NameParts::default(), &tracks, OutputFormat::Flac);
        assert_eq!(got[0], Path::new("/out/01_intro.flac"));
        assert_eq!(got[1], Path::new("/out/02_scarlet_begonias.flac"));
        assert_eq!(got[2], Path::new("/out/03.flac"));
    }

    #[test]
    fn goose_names_by_set_and_disc() {
        let (mut show, tracks) = goose();
        show.abbr = "goose".into();
        let info = show.info(None, &tracks, Generated::default());
        let mut naming = Naming::default();
        let parts = show.name_parts("flac24".into());
        let names = |n: &Naming| -> Vec<String> {
            track_paths(Path::new("/x"), n, &parts, &track_parts(n, &info), OutputFormat::Flac)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        let plain = names(&naming);
        assert_eq!(plain[0], "goose2026-11-04t01.flac");
        assert_eq!(plain[13], "goose2026-11-04t14.flac");
        naming.set_numbers = true;
        let sets = names(&naming);
        assert_eq!(sets[8], "goose2026-11-04s1t09.flac");
        assert_eq!(sets[9], "goose2026-11-04s2t01.flac");
        // The encore stays in set 2.
        assert_eq!(sets[13], "goose2026-11-04s2t05.flac");
        let (errors, _) = name_problems(
            &naming,
            &track_paths(Path::new("/x"), &naming, &parts, &track_parts(&naming, &info), OutputFormat::Flac),
        );
        assert!(errors.is_empty(), "{errors:?}");
        let same = Naming { file_names: "{abbr}{date}".into(), ..Naming::default() };
        let paths = track_paths(Path::new("/x"), &same, &parts, &track_parts(&same, &info), OutputFormat::Flac);
        let (errors, _) = name_problems(&same, &paths);
        assert_eq!(errors.len(), 2, "{errors:?}");
    }

    #[test]
    fn cue_for_separate_files() {
        let text = tracks_cue(
            Some("2024-05-04 The Hall"),
            Some("The Band"),
            &[("01 Intro.flac".into(), "Intro".into()), ("02 Song.flac".into(), "Song \"A\"".into())],
        );
        assert!(text.starts_with("PERFORMER \"The Band\"\nTITLE \"2024-05-04 The Hall\"\n"));
        assert!(text
            .contains("FILE \"02 Song.flac\" WAVE\n  TRACK 02 AUDIO\n    TITLE \"Song 'A'\"\n    INDEX 01 00:00:00\n"));
    }

    fn wav(path: &Path, frames: usize, seed: u32) {
        let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
        let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(path, fmt).unwrap());
        let mut x = seed;
        let mut bytes = Vec::with_capacity(frames * 4);
        for _ in 0..frames * 2 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            bytes.extend_from_slice(&(((x >> 16) as i16) / 4).to_le_bytes());
        }
        w.write(&bytes).unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn seed_notes_say_briefly_what_was_done() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("show.wav");
        wav(&f, 4410, 1);
        let mut p = Project { recording: Recording::file(&f), ..Default::default() };
        // Nothing done: nothing said, a WAV seeded as FLAC aside.
        assert_eq!(p.seed_notes(None), ["Converted from WAV to FLAC (level 8)"]);
        p.processing.eq.push(crate::effects::EqBand::new(crate::effects::EqKind::HighPass, 40.0, 0.0));
        p.processing.gain = 2.0;
        p.processing.normalize = NormKind::Lufs;
        p.recenter.on = true;
        let vst = crate::plugins::PluginInfo {
            format: crate::plugins::Format::Vst3,
            path: PathBuf::from("Ozone 11.vst3"),
            id: "0".into(),
            name: "Ozone 11".into(),
            vendor: "iZotope".into(),
            category: String::new(),
        };
        p.processing.plugins.push(crate::plugins::PluginSlot::new(vst));
        p.render.format = "mp3".into();
        let notes = p.seed_notes(None);
        assert_eq!(
            notes,
            [
                "EQ",
                "Stereo image recentered",
                "External VST3 plugin processing",
                "Normalized to -16 LUFS",
                "Gain +2 dB",
                "Converted from WAV to MP3 (LAME V0 VBR, ~245 kbps)",
            ]
        );
        assert!(!notes.iter().any(|n| n.contains("Ozone")), "plugins are named only by their kind");
        // A bypassed plugin did nothing.
        p.processing.plugins[0].bypass = true;
        assert!(!p.seed_notes(None).iter().any(|n| n.contains("plugin")));
    }

    #[test]
    fn a_project_renders_tracks_and_everything_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("part1.wav"), dir.path().join("part2.wav"));
        wav(&a, 44100 * 3, 1);
        wav(&b, 44100 * 2, 2);
        let mut p = Project {
            recording: Recording::joined(vec![a.clone(), b.clone()]),
            splits: vec![
                Mark { frame: 0, title: "Intro".into(), ..Default::default() },
                Mark { frame: 44100 * 2, title: "Scarlet Begonias >".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        p.processing.eq.push(EqBand::new(EqKind::HighPass, 40.0, 0.0));
        p.show.artist = "The Band".into();
        p.show.date = "2024-05-04".into();
        p.render.md5 = true;
        p.render.cue = true;
        let mut notes = Vec::new();
        let r = render(&p, None, |n| notes.push(n), |_, _, _| Ok(())).unwrap();
        assert!(r.ok, "{notes:?}");
        assert_eq!(r.folder, dir.path().join("band2024-05-04"));
        let frames: Vec<u64> = r.tracks.iter().map(|t| t.frames).collect();
        assert_eq!(frames, [44100 * 2, 44100 * 3]);
        let names: Vec<String> =
            r.tracks.iter().map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["band2024-05-04t01.flac", "band2024-05-04t02.flac"]);
        assert!(r.folder.join("band2024-05-04.txt").exists() && r.folder.join("band2024-05-04.md5").exists());
        let tags = tags::read(&r.tracks[1].path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("Scarlet Begonias >"));
        assert_eq!(tags.artist.as_deref(), Some("The Band"));
        assert_eq!(tags.track, Some(2));
        for ext in ["ffp", "md5", "txt", "cue", EXT] {
            let n = std::fs::read_dir(&r.folder).unwrap().flatten().filter(|e| has_ext(&e.path(), &[ext])).count();
            assert_eq!(n, 1, "one .{ext} file");
        }
        // The saved project opens again and renders the same way.
        let saved = r.folder.join(format!("2024-05-04 The Band.{EXT}"));
        let back = Project::open(&saved).unwrap();
        assert_eq!(back.recording, p.recording);
        assert_eq!(back.marks(), p.marks());
        // Not over the tracks already there, unless asked.
        assert!(render(&back, None, |_| {}, |_, _, _| Ok(())).is_err());
        // Nor over the folder's checksum file, even with new track names:
        // refused before anything is written.
        let ffp = r.folder.join("band2024-05-04.ffp");
        std::fs::write(&ffp, b"sentinel").unwrap();
        let mut renamed = back.clone();
        renamed.splits[0].title = "Tuning".into();
        renamed.splits[1].title = "Jam".into();
        renamed.render.naming.file_names = "{track}_{title}".into();
        renamed.render.md5 = false;
        renamed.render.cue = false;
        renamed.render.info = false;
        renamed.render.save_project = false;
        let e = render(&renamed, None, |_| {}, |_, _, _| Ok(())).unwrap_err().to_string();
        assert!(e.contains(".ffp already exists"), "{e}");
        assert_eq!(std::fs::read(&ffp).unwrap(), b"sentinel");
        assert!(!r.folder.join("01_tuning.flac").exists());
        let mut again = back;
        again.render.overwrite = true;
        assert!(render(&again, None, |_| {}, |_, _, _| Ok(())).unwrap().ok);
        // The originals are untouched.
        assert_eq!(audio::info(&a).unwrap().data_len, 44100 * 3 * 4);
    }

    #[test]
    fn a_cut_set_break_is_no_track() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        wav(&a, 44100 * 8, 1);
        // Set 1 (two tracks), a set break from 0:04 to 0:06, set 2.
        let p = Project {
            recording: Recording::file(&a),
            splits: vec![
                Mark { title: "One".into(), ..Mark::at(0) },
                Mark { title: "Two".into(), ..Mark::at(44100 * 2) },
                Mark { title: "Three".into(), cut_from: Some(44100 * 4), ..Mark::at(44100 * 6) },
            ],
            show: Show { artist: "The Band".into(), date: "2024-05-04".into(), ..Default::default() },
            ..Default::default()
        };
        let planned: Vec<f64> = p.planned_tracks().iter().map(|t| t.seconds).collect();
        assert_eq!(planned, [2.0, 2.0, 2.0]);
        assert_eq!(p.edit().gaps, [None, Some(44100 * 4)]);
        assert!(p.seed_notes(None).contains(&"A set break cut out".to_string()));
        let r = render(&p, None, |_| {}, |_, _, _| Ok(())).unwrap();
        assert!(r.ok);
        let names: Vec<String> =
            r.tracks.iter().map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["band2024-05-04t01.flac", "band2024-05-04t02.flac", "band2024-05-04t03.flac"]);
        assert!(r.tracks.iter().all(|t| t.frames == 44100 * 2));
        assert_eq!(tags::read(&r.tracks[2].path).unwrap().track_total, Some(3));
        let info = std::fs::read_to_string(r.folder.join("band2024-05-04.txt")).unwrap();
        assert!(info.contains("Three") && info.contains("A set break cut out"), "{info}");
        // Saved and opened again, the set break is still cut out.
        let back = Project::open(&r.folder.join(format!("2024-05-04 The Band.{EXT}"))).unwrap();
        assert_eq!(back.marks()[2].cut_from, Some(44100 * 4));
        // One that doesn't lie after the split before is dropped.
        let mut odd = p.clone();
        odd.splits[2].cut_from = Some(44100);
        assert_eq!(odd.marks()[2].cut_from, None);
    }

    #[test]
    fn picked_tracks_render_alone_and_side_files_cover_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        wav(&a, 44100 * 6, 3);
        let mut p = Project {
            recording: Recording::joined(vec![a.clone()]),
            splits: [(0, "Intro"), (2, "Scarlet Begonias >"), (4, "Fire on the Mountain")]
                .iter()
                .map(|&(s, t)| Mark { frame: s * 44100, title: t.into(), ..Default::default() })
                .collect(),
            ..Default::default()
        };
        p.processing.eq.push(EqBand::new(EqKind::HighPass, 40.0, 0.0));
        p.show.artist = "The Band".into();
        p.show.date = "2024-05-04".into();
        p.render.md5 = true;
        p.render.cue = true;
        let whole = render(&p, None, |_| {}, |_, _, _| Ok(())).unwrap();
        let folder = whole.folder.clone();
        let read = |f: &str| std::fs::read_to_string(folder.join(f)).unwrap();
        let (ffp, md5, cue) = (read("band2024-05-04.ffp"), read("band2024-05-04.md5"), read("2024-05-04.cue"));

        // Track 2 again, into the same folder: only it is written, named,
        // numbered and tagged as in the whole show, and the side files
        // still list all three tracks.
        let t2 = folder.join("band2024-05-04t02.flac");
        let before = |f: &str| std::fs::metadata(folder.join(f)).unwrap().modified().unwrap();
        let (t1_at, t3_at) = (before("band2024-05-04t01.flac"), before("band2024-05-04t03.flac"));
        p.render.overwrite = true;
        let mut notes = Vec::new();
        let r = render_tracks(&p, None, Some(&[1]), |n| notes.push(n), |_, _, _| Ok(())).unwrap();
        assert!(r.ok, "{notes:?}");
        assert_eq!(r.tracks.len(), 1);
        assert_eq!(r.tracks[0].path, t2);
        assert_eq!(before("band2024-05-04t01.flac"), t1_at);
        assert_eq!(before("band2024-05-04t03.flac"), t3_at);
        let tags = tags::read(&t2).unwrap();
        assert_eq!(
            (tags.title.as_deref(), tags.track, tags.track_total),
            (Some("Scarlet Begonias >"), Some(2), Some(3))
        );
        assert_eq!(read("band2024-05-04.ffp"), ffp);
        assert_eq!(read("band2024-05-04.md5"), md5);
        assert_eq!(read("2024-05-04.cue"), cue);
        let info = read("band2024-05-04.txt");
        assert!(info.contains("Intro") && info.contains("Fire on the Mountain"), "{info}");

        // Into an empty folder: just the picked track and side files for it.
        let mut fresh = p.clone();
        fresh.render.out_dir = Some(dir.path().join("just-one"));
        let r = render_tracks(&fresh, None, Some(&[2]), |_| {}, |_, _, _| Ok(())).unwrap();
        assert!(r.ok);
        let one = dir.path().join("just-one");
        let names: Vec<String> = {
            let mut v: Vec<String> = std::fs::read_dir(&one)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        assert!(names.contains(&"band2024-05-04t03.flac".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.ends_with("t01.flac") || n.ends_with("t02.flac")), "{names:?}");
        let ffp = std::fs::read_to_string(one.join("just-one.ffp")).unwrap();
        assert_eq!(ffp.lines().count(), 1, "{ffp}");
    }

    /// A gradient picture, as a JPEG or PNG file.
    fn picture(path: &Path, w: u32, h: u32) {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, 120, (y * 255 / h) as u8]));
        img.save(path).unwrap();
    }

    #[test]
    fn render_writes_the_cover_and_photos_named_like_the_info_file() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        wav(&a, 44100 * 4, 5);
        let (cover, ticket, stage) =
            (dir.path().join("IMG_0001.JPG"), dir.path().join("ticket.png"), dir.path().join("stage.jpeg"));
        picture(&cover, 2000, 1500);
        picture(&ticket, 300, 200);
        picture(&stage, 1200, 1600);
        let mut p = Project {
            recording: Recording::joined(vec![a.clone()]),
            splits: vec![Mark::at(0), Mark::at(44100 * 2)],
            ..Default::default()
        };
        p.show.artist = "Wild Goose Band".into();
        p.show.abbr = "wgb".into();
        p.show.date = "2026-12-09".into();
        p.show.cover = Some(cover.clone());
        p.show.photos = vec![ticket.clone(), stage.clone()];
        let mut notes = Vec::new();
        let r = render(&p, None, |n| notes.push(n), |_, _, _| Ok(())).unwrap();
        assert!(r.ok, "{notes:?}");
        let folder = r.folder;
        let size = |f: &str| {
            let i = image::open(folder.join(f)).unwrap();
            (i.width(), i.height())
        };
        // Named like the info file (no format suffix), the cover first by
        // name, large ones shrunk to 1000 pixels and the PNG kept a PNG.
        assert!(folder.join("wgb2026-12-09.txt").exists());
        assert_eq!(size("wgb2026-12-09_cover.jpg"), (1000, 750));
        assert_eq!(size("wgb2026-12-09_photo01.png"), (300, 200));
        assert_eq!(size("wgb2026-12-09_photo02.jpg"), (750, 1000));
        let mut names: Vec<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            crate::upload::photos::player_picture(&names.iter().map(PathBuf::from).collect::<Vec<_>>()),
            Some(&PathBuf::from("wgb2026-12-09_cover.jpg"))
        );
        // Every track's album art is the shrunk cover, the same bytes.
        let art = tags::read(&folder.join("wgb2026-12-09t01.flac")).unwrap().cover.unwrap();
        assert_eq!(art.mime, "image/jpeg");
        assert_eq!(art.data, std::fs::read(folder.join("wgb2026-12-09_cover.jpg")).unwrap());
        // The checksums cover the tracks only.
        let ffp = std::fs::read_to_string(folder.join("wgb2026-12-09.ffp")).unwrap();
        assert_eq!(ffp.lines().count(), 2, "{ffp}");

        // Rendering again doesn't write over them without "Replace files
        // already there"; a render of picked tracks leaves them alone.
        p.show.photos.clear();
        std::fs::remove_file(folder.join("wgb2026-12-09t01.flac")).unwrap();
        std::fs::remove_file(folder.join("wgb2026-12-09t02.flac")).unwrap();
        std::fs::remove_file(folder.join("wgb2026-12-09.ffp")).unwrap();
        std::fs::remove_file(folder.join("wgb2026-12-09.txt")).unwrap();
        let e = render(&p, None, |_| {}, |_, _, _| Ok(())).unwrap_err().to_string();
        assert!(e.contains("wgb2026-12-09_cover.jpg already exists"), "{e}");
        let r = render_tracks(&p, None, Some(&[0]), |_| {}, |_, _, _| Ok(())).unwrap();
        assert!(r.ok);
        // Off: none written, but the cover is still the album art.
        let mut off = p.clone();
        off.render.photos = false;
        off.render.out_dir = Some(dir.path().join("no-photos"));
        render(&off, None, |_| {}, |_, _, _| Ok(())).unwrap();
        let out = dir.path().join("no-photos");
        assert!(!std::fs::read_dir(&out).unwrap().any(|e| e.unwrap().path().extension().is_some_and(|x| x == "jpg")));
        assert!(tags::read(&out.join("wgb2026-12-09t01.flac")).unwrap().cover.is_some());

        // A photo that is gone fails the render's photos, not its tracks.
        let mut gone = p.clone();
        gone.show.photos = vec![dir.path().join("missing.jpg")];
        gone.render.out_dir = Some(dir.path().join("gone"));
        let mut notes = Vec::new();
        let r = render(&gone, None, |n| notes.push(n), |_, _, _| Ok(())).unwrap();
        assert!(!r.ok);
        assert!(dir.path().join("gone/wgb2026-12-09t02.flac").exists());
        assert!(dir.path().join("gone/gone_cover.jpg").exists());
        assert!(notes.iter().any(|n| matches!(n, Note::Failed(m) if m.contains("missing.jpg"))), "{notes:?}");

        // Old projects (album art only) load, and save no photos list.
        let saved: serde_json::Value = serde_json::from_str(&p.to_text().unwrap()).unwrap();
        assert!(saved["show"].get("photos").is_none(), "{saved}");
    }

    /// A file name that isn't Unicode can't go into the project's JSON: the
    /// save must fail, not write an empty project over the good one.
    #[cfg(unix)]
    #[test]
    fn a_project_that_cant_be_written_fails_instead_of_saving_nothing() {
        use std::os::unix::ffi::OsStrExt;
        let mut p = Project {
            files: vec![PathBuf::from(std::ffi::OsStr::from_bytes(b"/shows/caf\xe9.wav"))],
            ..Default::default()
        };
        assert!(p.to_text().is_err());
        p.files = vec![PathBuf::from("/shows/cafe.wav")];
        let text = p.to_text().unwrap();
        assert_eq!(Project::parse(&text).unwrap().files, p.files);
    }
}
