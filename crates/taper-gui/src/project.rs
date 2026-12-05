//! Project files: everything set up for one recording (its files and how
//! they fit together, the processing and plugin settings, the splits and
//! their names, the show details and the render settings), saved as a
//! `.ttproj` file so the work can be opened again, fixed and rendered anew.
//! The audio files themselves are not in it, only where they are.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::*;
use crate::editor::{Mark, Recording};
use crate::processing::NormKind;
use taper_core::dsp::Dither;
use taper_core::effects::{EqBand, FadeCurve, Track};
use taper_core::plugins::PluginSlot;

/// The file extension of project files.
pub(crate) const EXT: &str = "ttproj";

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Project {
    /// Always "TaperTools project", to recognise the file.
    pub app: String,
    pub version: u32,
    /// The folder the project was saved in: paths under it are looked for
    /// under the project's new folder if it has moved.
    pub base: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub arrange: Arrange,
    pub recording: Recording,
    pub splits: Vec<SavedMark>,
    pub snap: bool,
    pub processing: SavedProcessing,
    pub recenter: SavedRecenter,
    pub show: SavedShow,
    pub render: SavedRender,
    pub profile: Option<String>,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            app: "TaperTools project".into(),
            version: 1,
            base: None,
            files: Vec::new(),
            arrange: Arrange::Auto,
            recording: Recording::default(),
            splits: Vec::new(),
            snap: true,
            processing: SavedProcessing::from(&ProcessState::default()),
            recenter: SavedRecenter::from(&editor::EditorState::default()),
            show: SavedShow::default(),
            render: SavedRender::from(&RenderState::default()),
            profile: None,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub(crate) struct SavedMark {
    pub frame: u64,
    pub title: String,
    pub performer: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedProcessing {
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

impl Default for SavedProcessing {
    fn default() -> Self {
        SavedProcessing::from(&ProcessState::default())
    }
}

impl From<&ProcessState> for SavedProcessing {
    fn from(p: &ProcessState) -> Self {
        SavedProcessing {
            fade_in_on: p.fade_in_on,
            fade_in: p.fade_in,
            fade_out_on: p.fade_out_on,
            fade_out: p.fade_out,
            curve: p.curve,
            eq: p.eq.clone(),
            normalize: p.norm,
            lufs: p.lufs,
            peak: p.peak,
            per_track: p.per_track,
            ceiling_on: p.ceiling_on,
            ceiling: p.ceiling,
            gain: p.gain,
            mixer_on: p.mixer_on,
            mono: p.mono,
            tracks: p.tracks.clone(),
            labels: p.labels.clone(),
            width_on: p.width_on,
            width: p.width,
            plugins: p.plugins.clone(),
            master_fx_on: p.master_fx_on,
        }
    }
}

impl SavedProcessing {
    fn apply(self, p: &mut ProcessState) {
        p.reset_live();
        p.fade_in_on = self.fade_in_on;
        p.fade_in = self.fade_in;
        p.fade_out_on = self.fade_out_on;
        p.fade_out = self.fade_out;
        p.curve = self.curve;
        p.eq = self.eq;
        p.norm = self.normalize;
        p.lufs = self.lufs;
        p.peak = self.peak;
        p.per_track = self.per_track;
        p.ceiling_on = self.ceiling_on;
        p.ceiling = self.ceiling;
        p.gain = self.gain;
        p.mixer_on = self.mixer_on;
        p.mono = self.mono;
        p.tracks = self.tracks;
        p.labels = self.labels;
        p.width_on = self.width_on;
        p.width = self.width;
        p.plugins = self.plugins;
        p.master_fx_on = self.master_fx_on;
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedRecenter {
    pub on: bool,
    pub amount: f64,
    pub response: f64,
    pub bands: bool,
    pub mono_bass_on: bool,
    pub mono_bass_hz: f64,
}

impl Default for SavedRecenter {
    fn default() -> Self {
        SavedRecenter::from(&editor::EditorState::default())
    }
}

impl From<&editor::EditorState> for SavedRecenter {
    fn from(e: &editor::EditorState) -> Self {
        SavedRecenter {
            on: e.recenter_on,
            amount: e.rc_amount,
            response: e.rc_response,
            bands: e.rc_bands,
            mono_bass_on: e.rc_bass_on,
            mono_bass_hz: e.rc_bass_hz,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub(crate) struct SavedShow {
    pub artist: String,
    pub album: String,
    pub date: String,
    pub venue: String,
    pub city: String,
    pub genre: String,
    pub source: String,
    pub lineage: String,
    pub taper: String,
    pub transfer: String,
    pub notes: String,
    pub cover: Option<PathBuf>,
    pub setlist_url: String,
    pub setlist: String,
    pub segues: bool,
    pub setlist_site: String,
    pub setlist_page: String,
}

impl From<&ShowState> for SavedShow {
    fn from(s: &ShowState) -> Self {
        SavedShow {
            artist: s.artist.clone(),
            album: s.album.clone(),
            date: s.date.clone(),
            venue: s.venue.clone(),
            city: s.city.clone(),
            genre: s.genre.clone(),
            source: s.source.clone(),
            lineage: s.lineage.clone(),
            taper: s.taper.clone(),
            transfer: s.transfer.clone(),
            notes: s.notes.clone(),
            cover: s.cover.clone(),
            setlist_url: s.setlist_url.clone(),
            setlist: s.setlist_text.clone(),
            segues: s.segues,
            setlist_site: s.setlist_site.clone(),
            setlist_page: s.setlist_page.clone(),
        }
    }
}

impl SavedShow {
    fn into_state(self) -> ShowState {
        let mut s = ShowState::default();
        s.artist = self.artist;
        s.album = self.album;
        s.date = self.date;
        s.venue = self.venue;
        s.city = self.city;
        s.genre = self.genre;
        s.source = self.source;
        s.lineage = self.lineage;
        s.taper = self.taper;
        s.transfer = self.transfer;
        s.notes = self.notes;
        s.cover = self.cover;
        s.setlist_url = self.setlist_url;
        s.setlist_text = self.setlist;
        s.segues = self.segues;
        s.setlist_site = self.setlist_site;
        s.setlist_page = self.setlist_page;
        s
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedRender {
    /// The format's file extension: flac, wav, mp3...
    pub format: String,
    pub flac_level: u32,
    pub mp3: String,
    pub vorbis_quality: f32,
    pub opus_kbps: u32,
    pub bits: String,
    pub rate: String,
    pub dither: Dither,
    pub out_dir: Option<PathBuf>,
    pub file_names: String,
    pub ffp: bool,
    pub md5: bool,
    pub cue: bool,
    pub info: bool,
    pub tags: bool,
    pub save_project: bool,
    pub overwrite: bool,
}

impl Default for SavedRender {
    fn default() -> Self {
        SavedRender::from(&RenderState::default())
    }
}

impl From<&RenderState> for SavedRender {
    fn from(r: &RenderState) -> Self {
        SavedRender {
            format: r.format.extension().into(),
            flac_level: r.flac_level,
            mp3: r.mp3.clone(),
            vorbis_quality: r.vorbis_q,
            opus_kbps: r.opus_kbps,
            bits: r.bits.clone(),
            rate: r.rate.clone(),
            dither: r.dither,
            out_dir: r.out_dir.clone(),
            file_names: r.pattern.clone(),
            ffp: r.ffp,
            md5: r.md5,
            cue: r.cue,
            info: r.info,
            tags: r.tags,
            save_project: r.save_project,
            overwrite: r.overwrite,
        }
    }
}

impl SavedRender {
    fn into_state(self) -> RenderState {
        let d = RenderState::default();
        RenderState {
            format: render_tab::FORMATS.into_iter().find(|f| f.extension() == self.format).unwrap_or(d.format),
            flac_level: self.flac_level.min(8),
            mp3: self.mp3,
            vorbis_q: self.vorbis_quality,
            opus_kbps: self.opus_kbps,
            bits: self.bits,
            rate: self.rate,
            dither: self.dither,
            out_dir: self.out_dir,
            pattern: self.file_names,
            ffp: self.ffp,
            md5: self.md5,
            cue: self.cue,
            info: self.info,
            tags: self.tags,
            save_project: self.save_project,
            overwrite: self.overwrite,
        }
    }
}

/// A path saved under `old` base, looked for under `new` when it isn't
/// where it was (the folder was moved or copied to another computer).
fn relocate(p: &Path, old: Option<&Path>, new: Option<&Path>) -> PathBuf {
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

impl Project {
    /// Parse a project file's text.
    pub fn parse(text: &str) -> Result<Project, String> {
        let p: Project = serde_json::from_str(text).map_err(|e| format!("not a TaperTools project: {e}"))?;
        if p.app != "TaperTools project" {
            return Err("not a TaperTools project".into());
        }
        Ok(p)
    }

    /// Point every path at where the files are now, for a project file
    /// that was in `base` and is now in `here`.
    fn relocate(&mut self, here: Option<&Path>) {
        let old = self.base.clone();
        let fix = |p: &mut PathBuf| *p = relocate(p, old.as_deref(), here);
        self.files.iter_mut().for_each(fix);
        self.recording.layout.iter_mut().flatten().for_each(fix);
        if let Some(c) = &mut self.show.cover {
            fix(c);
        }
    }
}

impl App {
    /// Everything about the current work, as a project.
    pub(crate) fn project(&self, base: Option<&Path>) -> Project {
        Project {
            base: base.map(Path::to_path_buf),
            files: self.files.iter().map(|f| f.path.clone()).collect(),
            arrange: self.arrange,
            recording: self.editor.recording().clone(),
            splits: self
                .editor
                .marks
                .iter()
                .map(|m| SavedMark { frame: m.frame, title: m.title.clone(), performer: m.performer.clone() })
                .collect(),
            snap: self.editor.snap,
            processing: SavedProcessing::from(&self.process),
            recenter: SavedRecenter::from(&self.editor),
            show: SavedShow::from(&self.show),
            render: SavedRender::from(&self.render),
            profile: self.selected_profile.clone(),
            ..Default::default()
        }
    }

    /// The project as text, for saving next to rendered tracks.
    pub(crate) fn project_text(&mut self) -> String {
        self.capture_plugin_states();
        let base = self.render_folder();
        serde_json::to_string_pretty(&self.project(base.as_deref())).unwrap_or_default()
    }

    /// A name for the project file, from the show.
    pub(crate) fn project_file_name(&self) -> String {
        let s = &self.show;
        let name =
            [s.date.trim(), s.artist.trim()].iter().filter(|v| !v.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let name = if name.is_empty() {
            self.editor
                .recording()
                .first()
                .and_then(|p| p.file_stem())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "recording".into())
        } else {
            name
        };
        format!("{}.{EXT}", ops::sanitize_file_name(&name))
    }

    fn write_project(&mut self, path: &Path) {
        self.capture_plugin_states();
        let text = serde_json::to_string_pretty(&self.project(path.parent())).unwrap_or_default();
        match std::fs::write(path, text) {
            Ok(()) => {
                self.status = format!("Saved the project {}", path.display());
                self.project_path = Some(path.to_path_buf());
            }
            Err(e) => self.status = format!("Could not save {}: {e}", path.display()),
        }
    }

    pub(crate) fn save_project(&mut self) {
        match self.project_path.clone() {
            Some(p) => self.write_project(&p),
            None => self.save_project_as(),
        }
    }

    pub(crate) fn save_project_as(&mut self) {
        let mut d =
            rfd::FileDialog::new().add_filter("TaperTools project", &[EXT]).set_file_name(self.project_file_name());
        if let Some(dir) = self.editor.recording().first().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        if let Some(p) = d.save_file() {
            let p = if p.extension().is_some() { p } else { p.with_extension(EXT) };
            self.write_project(&p);
        }
    }

    pub(crate) fn open_project_dialog(&mut self, ctx: &egui::Context) {
        if let Some(p) = rfd::FileDialog::new().add_filter("TaperTools project", &[EXT]).pick_file() {
            self.open_project(&p, ctx);
        }
    }

    /// Open a project file: its files, recording, processing, splits, show
    /// details and render settings replace what is set up now.
    pub(crate) fn open_project(&mut self, path: &Path, _ctx: &egui::Context) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.status = format!("Can't open {}: {e}", path.display());
                return;
            }
        };
        let mut p = match Project::parse(&text) {
            Ok(p) => p,
            Err(e) => {
                self.status = format!("{}: {e}", path.display());
                return;
            }
        };
        p.relocate(path.parent());
        self.apply_project(p);
        self.project_path = Some(path.to_path_buf());
        let missing: Vec<String> =
            self.editor.recording().files().filter(|f| !f.exists()).map(|f| f.display().to_string()).collect();
        self.status = if missing.is_empty() {
            format!("Opened the project {}", path.display())
        } else {
            format!("Opened {}, but can't find: {}", path.display(), missing.join(", "))
        };
        self.tab = Tab::Editor;
    }

    fn apply_project(&mut self, p: Project) {
        self.files.clear();
        let existing: Vec<PathBuf> = p.files.iter().filter(|f| f.exists()).cloned().collect();
        self.add_paths(existing);
        self.arrange = p.arrange;
        self.editor = editor::EditorState::default();
        self.editor.set_recording(p.recording.clone());
        self.editor.marks =
            p.splits.into_iter().map(|m| Mark { frame: m.frame, title: m.title, performer: m.performer }).collect();
        if self.editor.marks.first().map_or(true, |m| m.frame != 0) {
            self.editor.marks.insert(0, Mark { frame: 0, title: String::new(), performer: String::new() });
        }
        self.editor.snap = p.snap;
        let r = p.recenter;
        (
            self.editor.recenter_on,
            self.editor.rc_amount,
            self.editor.rc_response,
            self.editor.rc_bands,
            self.editor.rc_bass_on,
            self.editor.rc_bass_hz,
        ) = (r.on, r.amount, r.response, r.bands, r.mono_bass_on, r.mono_bass_hz);
        p.processing.apply(&mut self.process);
        // Saved mixer tracks that fit the recording are kept; the Editor
        // makes new ones only when they don't (say, an older project).
        self.show = p.show.into_state();
        self.render = p.render.into_state();
        if let Some(name) = p.profile {
            if self.store.get(&name).is_some() {
                self.selected_profile = Some(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_survives_saving_and_opening() {
        let mut app = App::new();
        app.editor.set_recording(Recording {
            layout: vec![vec!["/rec/ZOOM0001.WAV".into(), "/rec/ZOOM0001_002.WAV".into()]],
            channels: Some(vec![0, 1]),
        });
        app.editor.marks = vec![
            Mark { frame: 0, title: "Intro".into(), performer: String::new() },
            Mark { frame: 44100 * 90, title: "Scarlet Begonias >".into(), performer: String::new() },
        ];
        app.process.eq.push(EqBand::new(taper_core::effects::EqKind::HighPass, 40.0, 0.0));
        app.process.fade_out_on = true;
        app.process.norm = NormKind::Lufs;
        app.process.lufs = -18.0;
        app.show.artist = "The Band".into();
        app.show.setlist_text = "Intro\nScarlet Begonias >".into();
        app.render.format = OutputFormat::Mp3;
        app.render.bits = "16".into();
        app.render.dither = Dither::Shaped;
        let text = serde_json::to_string(&app.project(Some(Path::new("/rec")))).unwrap();

        let mut back = App::new();
        back.apply_project(Project::parse(&text).unwrap());
        assert_eq!(back.editor.recording(), app.editor.recording());
        assert_eq!(back.editor.marks, app.editor.marks);
        assert_eq!(back.process.eq, app.process.eq);
        assert!(back.process.fade_out_on);
        assert!(back.process.norm == NormKind::Lufs && back.process.lufs == -18.0);
        assert_eq!(back.show.artist, "The Band");
        assert_eq!(back.show.songs(), ["Intro", "Scarlet Begonias >"]);
        assert_eq!(back.render.format, OutputFormat::Mp3);
        assert_eq!(back.render.dither, Dither::Shaped);
    }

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
}
