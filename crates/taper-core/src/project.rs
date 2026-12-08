//! Project files: everything set up for one recording (its files and how
//! they fit together, the processing and plugin settings, the splits and
//! their names, the show details and the render settings), saved as a
//! `.ttproj` file (JSON) so the work can be opened again, fixed and
//! rendered anew. The audio files themselves are not in it, only where
//! they are.
//!
//! [`render`] turns a project into finished tracks: the same steps the
//! app's Render tab and `taper render` take.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audio;
use crate::bwf::KeepMeta;
use crate::checksum::{self, ChecksumKind};
use crate::dsp::Dither;
use crate::effects::{EqBand, FadeCurve, Mixer, Normalize, ProcessOptions, Track};
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::infofile::{self, ShowInfo, TrackInfo};
use crate::lossy::Mp3Mode;
use crate::naming::ShowDate;
use crate::ops::{self, OutputSpec, SampleFormat, SplitNames};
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
const APP: &str = "TaperTools project";

/// How a list of files becomes one recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Arrange {
    /// Join only files that stopped at the 2 GB / 4 GB limit with the next;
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
/// the next split (or the show's end).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub frame: u64,
    pub title: String,
    pub performer: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub fade_in: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub fade_out: f64,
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
            width_on: false,
            width: 1.0,
            plugins: Vec::new(),
            master_fx_on: true,
        }
    }
}

impl Processing {
    /// The processing chain these settings make. Channels, sample rate, bit
    /// depth and dither are the recording's and the render settings' business.
    pub fn options(&self, recenter: &RecenterSettings) -> std::result::Result<ProcessOptions, String> {
        if self.mixer_on && self.tracks.is_empty() {
            return Err("the mixer has no tracks yet: open the recording in the Editor".into());
        }
        Ok(ProcessOptions {
            channels: None,
            mixer: (self.mixer_on || self.mono).then(|| Mixer {
                tracks: if self.mixer_on { self.tracks.clone() } else { Vec::new() },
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

/// The show's details, for the tags and the info file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    pub artist: String,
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
    pub cover: Option<PathBuf>,
    /// A setlist page to read instead of looking the show up.
    pub setlist_url: String,
    /// The songs, one per line (" >" at the end for a segue).
    pub setlist: String,
    pub segues: bool,
    /// Where the setlist came from (site and page), for the info file.
    pub setlist_site: String,
    pub setlist_page: String,
}

impl Show {
    /// The album title: as typed, or "date venue".
    pub fn album_title(&self) -> Option<String> {
        opt(&self.album).or_else(|| opt(&format!("{} {}", self.date.trim(), self.venue.trim())))
    }

    /// The show's info: these details, a profile filling the gaps, and the
    /// tracks as (title, seconds). A title ending in ">" is a segue, and so
    /// is a track named after a setlist song marked with ">" (split names
    /// are often filled in before "mark segues" is ticked or the setlist is
    /// fixed, so the setlist's marks count too).
    pub fn info(&self, profile: Option<&Profile>, tracks: &[(String, f64)], format: Option<String>) -> ShowInfo {
        let mut info = ShowInfo {
            artist: opt(&self.artist),
            date: ShowDate::parse(self.date.trim()),
            venue: opt(&self.venue),
            city: opt(&self.city),
            source: opt(&self.source),
            lineage: opt(&self.lineage),
            taper: opt(&self.taper),
            transfer: opt(&self.transfer),
            format,
            notes: self.notes.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect(),
            setlist_url: opt(&self.setlist_page),
            setlist_source: opt(&self.setlist_page).and(opt(&self.setlist_site)),
            ..Default::default()
        };
        if let Some(p) = profile {
            info.apply_profile(p);
        }
        // The setlist's songs as (name, segue), each used by one track at
        // most, in order, so a song played twice keeps each mark in place.
        let mut setlist: Vec<Option<(String, bool)>> = self
            .setlist
            .lines()
            .map(split_segue)
            .filter(|(n, _)| !n.is_empty())
            .map(|(n, s)| Some((n.to_lowercase(), s)))
            .collect();
        info.tracks = tracks
            .iter()
            .enumerate()
            .map(|(i, (title, secs))| {
                let (title, marked) = split_segue(title);
                let key = title.to_lowercase();
                let listed = setlist
                    .iter_mut()
                    .find(|e| e.as_ref().is_some_and(|(n, _)| !key.is_empty() && *n == key))
                    .and_then(Option::take)
                    .is_some_and(|(_, s)| s);
                TrackInfo {
                    track: i as u32 + 1,
                    title: opt(title),
                    segue: marked || listed,
                    seconds: *secs,
                    ..Default::default()
                }
            })
            .collect();
        info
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
        ] {
            if let Some(v) = v {
                t.extra.push((k.into(), v));
            }
        }
        t
    }
}

/// Output formats offered for rendering, lossless first.
pub const FORMATS: [OutputFormat; 11] = [
    OutputFormat::Flac,
    OutputFormat::Wav,
    OutputFormat::Aiff,
    OutputFormat::WavPack,
    OutputFormat::Ape,
    OutputFormat::Shn,
    OutputFormat::Tta,
    OutputFormat::Alac,
    OutputFormat::Mp3,
    OutputFormat::Ogg,
    OutputFormat::Opus,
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
    /// "same", "16", "24", "32" or "32f".
    pub bits: String,
    /// Empty for the recording's own rate.
    pub rate: String,
    pub dither: Dither,
    /// Where the tracks go; `None` makes a folder next to the recording.
    pub out_dir: Option<PathBuf>,
    /// File names: %n track number, %t title, %p performer.
    pub file_names: String,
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
}

impl Default for RenderSettings {
    fn default() -> Self {
        RenderSettings {
            format: "flac".into(),
            flac_level: 8,
            mp3: "V0".into(),
            vorbis_quality: 6.0,
            opus_kbps: 160,
            bits: "same".into(),
            rate: String::new(),
            dither: Dither::Tpdf,
            out_dir: None,
            file_names: "%n %t".into(),
            ffp: true,
            md5: false,
            cue: false,
            info: true,
            tags: true,
            save_project: true,
            overwrite: false,
            bwf_wav: false,
        }
    }
}

impl RenderSettings {
    /// The output format (FLAC when the name isn't known).
    pub fn output_format(&self) -> OutputFormat {
        FORMATS.into_iter().find(|f| f.extension() == self.format).unwrap_or(OutputFormat::Flac)
    }

    pub fn sample(&self) -> std::result::Result<Option<SampleFormat>, String> {
        match self.bits.trim() {
            "same" | "" => Ok(None),
            b => b.parse::<SampleFormat>().map(Some),
        }
    }

    pub fn rate(&self) -> std::result::Result<Option<u32>, String> {
        match self.rate.trim() {
            "" | "same" => Ok(None),
            r => r.parse::<u32>().map(Some).map_err(|_| format!("bad sample rate {r:?}")),
        }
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
        spec
    }

    /// The info file's format line for audio written as `fmt`.
    pub fn format_line(&self, fmt: Option<PcmFormat>) -> Option<String> {
        let f = fmt?;
        let format = self.output_format();
        let rate = f.sample_rate as f64 / 1000.0;
        let rate = if rate.fract() == 0.0 { format!("{rate:.0}") } else { format!("{rate:.1}") };
        let depth = if format.is_lossy() {
            String::new()
        } else {
            format!("{}-bit{} / ", f.bits_per_sample, if f.float { " float" } else { "" })
        };
        Some(format!(
            "{}, {depth}{rate} kHz, {} channel{}",
            format.label(),
            f.channels,
            if f.channels == 1 { "" } else { "s" }
        ))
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
        }
    }
}

/// A path saved under `old` base, looked for under `new` when it isn't
/// where it was (the folder was moved or copied to another computer).
pub fn relocate(p: &Path, old: Option<&Path>, new: Option<&Path>) -> PathBuf {
    if p.exists() {
        return p.to_path_buf();
    }
    if let (Some(old), Some(new)) = (old, new) {
        if let Ok(rest) = p.strip_prefix(old) {
            let q = new.join(rest);
            if q.exists() {
                return q;
            }
        }
        // Next to the project file, by name.
        if let Some(name) = p.file_name() {
            let q = new.join(name);
            if q.exists() {
                return q;
            }
        }
    }
    p.to_path_buf()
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

/// The track files for these split names, in `folder`. A segue mark
/// ("Scarlet Begonias >") stays in the tags but not the file name.
pub fn track_paths(
    folder: &Path,
    pattern: &str,
    titles: &[String],
    performers: &[String],
    artist: &str,
    format: OutputFormat,
) -> Vec<PathBuf> {
    let names = SplitNames {
        pattern: if pattern.trim().is_empty() { "%n".into() } else { pattern.to_string() },
        titles: titles.iter().map(|t| opt(t.trim_end().trim_end_matches('>'))).collect(),
        performers: performers.iter().map(|p| opt(p).or_else(|| opt(artist))).collect(),
        first: 1,
    };
    let ext = format.extension();
    (0..titles.len()).map(|i| folder.join(format!("{}.{ext}", names.name(i)))).collect()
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

/// A cue sheet for tracks in separate files: (file name, title, performer
/// when it differs from the show's).
pub fn tracks_cue(title: Option<&str>, performer: Option<&str>, files: &[(String, String, Option<String>)]) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "'"));
    let mut out = String::new();
    if let Some(p) = performer {
        out += &format!("PERFORMER {}\n", q(p));
    }
    if let Some(t) = title {
        out += &format!("TITLE {}\n", q(t));
    }
    for (i, (file, title, performer)) in files.iter().enumerate() {
        out += &format!("FILE {} WAVE\n  TRACK {:02} AUDIO\n", q(file), i + 1);
        if !title.is_empty() {
            out += &format!("    TITLE {}\n", q(title));
        }
        if let Some(p) = performer {
            out += &format!("    PERFORMER {}\n", q(p));
        }
        out += "    INDEX 01 00:00:00\n";
    }
    out
}

impl Project {
    /// Parse a project file's text.
    pub fn parse(text: &str) -> std::result::Result<Project, String> {
        let p: Project = serde_json::from_str(text).map_err(|e| format!("not a TaperTools project: {e}"))?;
        if p.app != APP {
            return Err("not a TaperTools project".into());
        }
        Ok(p)
    }

    /// Read a project file, following its files if its folder was moved.
    pub fn open(path: &Path) -> Result<Project> {
        let text = crate::util::read_text_capped(path, 64 << 20)?;
        let mut p = Project::parse(&text).map_err(|m| Error::format(path, m))?;
        p.relocate(path.parent());
        Ok(p)
    }

    /// The project as text (pretty JSON).
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Point every path at where the files are now, for a project file
    /// that was in `base` and is now in `here`.
    pub fn relocate(&mut self, here: Option<&Path>) {
        let old = self.base.clone();
        let fix = |p: &mut PathBuf| *p = relocate(p, old.as_deref(), here);
        self.files.iter_mut().for_each(fix);
        self.recording.layout.iter_mut().flatten().for_each(fix);
        if let Some(c) = &mut self.show.cover {
            fix(c);
        }
    }

    /// The splits, always starting with one at the very beginning.
    pub fn marks(&self) -> Vec<Mark> {
        let mut m = self.splits.clone();
        m.sort_by_key(|m| m.frame);
        if m.first().map_or(true, |m| m.frame != 0) {
            m.insert(0, Mark::default());
        }
        m
    }

    /// How Render cuts the recording: the splits, the trims and each
    /// track's own fades.
    pub fn edit(&self) -> render::Edit {
        let marks = self.marks();
        render::Edit {
            cuts: marks.iter().skip(1).map(|m| m.frame).collect(),
            start: self.trim.start,
            end: self.trim.end,
            fades: marks.iter().map(|m| (m.fade_in, m.fade_out)).collect(),
        }
    }

    /// Where the tracks go: the folder chosen, or one next to the recording.
    pub fn output_folder(&self) -> Option<PathBuf> {
        if let Some(d) = &self.render.out_dir {
            return Some(d.clone());
        }
        Some(default_folder(self.recording.first()?, &self.show, self.render.output_format()))
    }

    /// The track files Render will write into `folder`.
    pub fn track_paths(&self, folder: &Path) -> Vec<PathBuf> {
        let marks = self.marks();
        let titles: Vec<String> = marks.iter().map(|m| m.title.clone()).collect();
        let performers: Vec<String> = marks.iter().map(|m| m.performer.clone()).collect();
        track_paths(
            folder,
            &self.render.file_names,
            &titles,
            &performers,
            &self.show.artist,
            self.render.output_format(),
        )
    }

    /// The processing chain for rendering: the Editor's processing, the
    /// recording's channels and the render settings' depth, rate and dither.
    pub fn render_options(&self) -> std::result::Result<ProcessOptions, String> {
        let mut opts = self.processing.options(&self.recenter)?;
        opts.channels = self.recording.channels.clone();
        opts.sample = self.render.sample()?;
        opts.rate = self.render.rate()?;
        opts.dither = self.render.dither;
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
    let out = folder_checksum_path(&dir, kind);
    if !replace && out.exists() {
        return Err(Error::msg(format!("{} already exists", out.display())));
    }
    let text = checksum::create(kind, &files, &out, |_| {})?;
    crate::util::write_new_or_replacing(&out, replace, |tmp| std::fs::write(tmp, &text).at(tmp))?;
    Ok(Some(out))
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
    let edit = p.edit();
    let titles: Vec<Option<String>> = marks.iter().map(|m| opt(&m.title)).collect();
    let performers: Vec<Option<String>> =
        marks.iter().map(|m| opt(&m.performer).or_else(|| opt(&p.show.artist))).collect();
    let spec = p.render.spec(Some(folder.clone()));
    let dests = p.track_paths(&folder);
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
    let info_path = p.render.info.then(|| infofile::default_path(&folder));
    if !spec.overwrite {
        // Every file this render writes, checked before anything is written,
        // so a folder's earlier tracks and side files are never replaced
        // without "Replace files already there".
        let sides =
            checksums.iter().map(|&k| folder_checksum_path(&folder, k)).chain(cue_path.clone()).chain(info_path);
        if let Some(d) = dests.iter().cloned().chain(sides).find(|d| d.exists()) {
            return Err(Error::msg(format!("{} already exists", d.display())));
        }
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
    let mut ok = true;
    let mut failed = |note: &mut dyn FnMut(Note), m: String| {
        ok = false;
        note(Note::Failed(m));
    };

    // Tags: the show's details, then each track's own.
    if p.render.tags {
        let mut base = p.show.tags(profile);
        if let Some(c) = &p.show.cover {
            match tags::Cover::from_file(c) {
                Ok(c) => base.cover = Some(c),
                Err(e) => failed(&mut note, format!("album art: {e}")),
            }
        }
        let n = made.len() as u32;
        for (i, t) in made.iter().enumerate() {
            if !tags::supported(&t.path) {
                continue;
            }
            let mut set = base.clone();
            set.title = titles.get(i).cloned().flatten();
            if let Some(a) = performers.get(i).cloned().flatten() {
                set.artist = Some(a);
            }
            set.track = Some(i as u32 + 1);
            set.track_total = Some(n);
            if let Err(e) = tags::write(&t.path, &set, WriteMode::Replace) {
                failed(&mut note, format!("tags for {}: {e}", t.path.display()));
            }
        }
    }

    // Checksums, after the tags (an .md5 covers the whole file).
    let written: Vec<PathBuf> = made.iter().map(|t| t.path.clone()).collect();
    for &kind in &checksums {
        match write_folder_checksum(&written, kind, spec.overwrite) {
            Ok(Some(path)) => note(Note::Done(format!("wrote {}", path.display()))),
            Ok(None) => {}
            Err(e) => failed(&mut note, format!("{kind:?} checksums: {e}")),
        }
    }

    let mut write = |path: PathBuf, text: String, what: &str, note: &mut dyn FnMut(Note)| {
        if path.exists() && !spec.overwrite {
            failed(note, format!("{} already exists", path.display()));
            return;
        }
        match crate::util::write_new_or_replacing(&path, spec.overwrite, |tmp| std::fs::write(tmp, &text).at(tmp)) {
            Ok(()) => note(Note::Done(format!("wrote the {what} {}", path.display()))),
            Err(e) => failed(note, format!("{}: {e}", path.display())),
        }
    };
    if p.render.cue {
        let title = p.show.album_title();
        let performer = opt(&p.show.artist);
        let files: Vec<(String, String, Option<String>)> = made
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    t.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    titles.get(i).cloned().flatten().unwrap_or_default(),
                    performers.get(i).cloned().flatten().filter(|a| Some(a) != performer.as_ref()),
                )
            })
            .collect();
        let path = cue_path.clone().unwrap_or_else(|| folder.join("tracks.cue"));
        write(path, tracks_cue(title.as_deref(), performer.as_deref(), &files), "cue sheet", &mut note);
    }
    if p.render.info {
        let tracks: Vec<(String, f64)> = made
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let secs = audio::info(&t.path)
                    .map(|a| a.data_len as f64 / a.format.bytes_per_sec() as f64)
                    .unwrap_or(t.frames as f64 / t.format.sample_rate.max(1) as f64);
                (titles.get(i).cloned().flatten().unwrap_or_default(), secs)
            })
            .collect();
        let fmt = p.render.format_line(made.first().map(|t| t.format));
        let mut info = p.show.info(profile, &tracks, fmt);
        for t in &mut info.tracks {
            if let Some(m) = made.get(t.track as usize - 1) {
                t.path = m.path.clone();
            }
        }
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
        write(infofile::default_path(&folder), info.render(), "info file", &mut note);
    }
    if p.render.save_project {
        // Always brought up to date: it's how this render is done again.
        let mut saved = p.clone();
        saved.base = Some(folder.clone());
        let path = folder.join(file_name(&p.show, p.recording.first().map(PathBuf::as_path)));
        match crate::util::write_file_replacing(&path, saved.to_text().as_bytes()) {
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
    fn moved_folders_are_followed() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.wav");
        std::fs::write(&f, b"x").unwrap();
        // Saved when the folder was /old/show; now it's here.
        let got = relocate(Path::new("/old/show/a.wav"), Some(Path::new("/old/show")), Some(dir.path()));
        assert_eq!(got, f);
        // Not found anywhere: left as it was.
        let got = relocate(Path::new("/old/show/b.wav"), Some(Path::new("/old/show")), Some(dir.path()));
        assert_eq!(got, Path::new("/old/show/b.wav"));
    }

    #[test]
    fn other_json_is_refused() {
        assert!(Project::parse("{\"app\": \"something else\"}").is_err());
        assert!(Project::parse("not json").is_err());
    }

    #[test]
    fn a_short_project_file_fills_in_the_rest() {
        let p = Project::parse(r#"{"app": "TaperTools project", "render": {"md5": true}}"#).unwrap();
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
        let tracks: Vec<(String, f64)> = ["Butter Rum", "loose ends", "Butter Rum", "Yeti >", "Encore Break"]
            .iter()
            .map(|t| (t.to_string(), 60.0))
            .collect();
        let info = show.info(None, &tracks, None);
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
        assert!(text.contains("t01  Butter Rum >"), "{text}");
        assert!(text.contains("t03  Butter Rum   "), "{text}");
    }

    #[test]
    fn segue_marks_stay_out_of_file_names() {
        let titles = ["Intro".to_string(), "Scarlet Begonias >".to_string(), String::new()];
        let got = track_paths(Path::new("/out"), "%n %t", &titles, &[], "", OutputFormat::Flac);
        assert_eq!(got[0], Path::new("/out/01 Intro.flac"));
        assert_eq!(got[1], Path::new("/out/02 Scarlet Begonias.flac"));
    }

    #[test]
    fn cue_for_separate_files() {
        let text = tracks_cue(
            Some("2024-05-04 The Hall"),
            Some("The Band"),
            &[
                ("01 Intro.flac".into(), "Intro".into(), None),
                ("02 Song.flac".into(), "Song \"A\"".into(), Some("Guest".into())),
            ],
        );
        assert!(text.starts_with("PERFORMER \"The Band\"\nTITLE \"2024-05-04 The Hall\"\n"));
        assert!(text.contains(
            "FILE \"02 Song.flac\" WAVE\n  TRACK 02 AUDIO\n    TITLE \"Song 'A'\"\n    PERFORMER \"Guest\"\n    INDEX 01 00:00:00\n"
        ));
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
    fn a_project_renders_tracks_and_everything_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("part1.wav"), dir.path().join("part2.wav"));
        wav(&a, 44100 * 3, 1);
        wav(&b, 44100 * 2, 2);
        let mut p = Project {
            recording: Recording::joined(vec![a.clone(), b.clone()]),
            splits: vec![
                Mark { frame: 0, title: "Intro".into(), performer: String::new(), ..Default::default() },
                Mark {
                    frame: 44100 * 2,
                    title: "Scarlet Begonias >".into(),
                    performer: String::new(),
                    ..Default::default()
                },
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
        assert_eq!(r.folder, dir.path().join("2024-05-04 The Band flac"));
        let frames: Vec<u64> = r.tracks.iter().map(|t| t.frames).collect();
        assert_eq!(frames, [44100 * 2, 44100 * 3]);
        let names: Vec<String> =
            r.tracks.iter().map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["01 Intro.flac", "02 Scarlet Begonias.flac"]);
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
        let ffp = r.folder.join("2024-05-04 The Band flac.ffp");
        std::fs::write(&ffp, b"sentinel").unwrap();
        let mut renamed = back.clone();
        renamed.splits[0].title = "Tuning".into();
        renamed.splits[1].title = "Jam".into();
        renamed.render.md5 = false;
        renamed.render.cue = false;
        renamed.render.info = false;
        renamed.render.save_project = false;
        let e = render(&renamed, None, |_| {}, |_, _, _| Ok(())).unwrap_err().to_string();
        assert!(e.contains(".ffp already exists"), "{e}");
        assert_eq!(std::fs::read(&ffp).unwrap(), b"sentinel");
        assert!(!r.folder.join("01 Tuning.flac").exists());
        let mut again = back;
        again.render.overwrite = true;
        assert!(render(&again, None, |_| {}, |_, _, _| Ok(())).unwrap().ok);
        // The originals are untouched.
        assert_eq!(audio::info(&a).unwrap().data_len, 44100 * 3 * 4);
    }
}
