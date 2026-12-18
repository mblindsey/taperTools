//! Project files in the app: the shared project model
//! ([`taper_core::project`]) filled from what is set up now, and set up
//! again from a project file. The audio files themselves are not in a
//! project, only where they are.

use std::path::{Path, PathBuf};

use super::*;
use crate::pick::FilterExt;
use crate::processing::ProcessState;
use crate::render_tab::RenderState;
use crate::show::ShowState;
pub(crate) use taper_core::project::EXT;
use taper_core::project::{
    self as shared, Processing as SavedProcessing, Project, RecenterSettings as SavedRecenter,
    RenderSettings as SavedRender, Show as SavedShow,
};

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
            groups: p.groups.clone(),
            width_on: p.width_on,
            width: p.width,
            plugins: p.plugins.clone(),
            master_fx_on: p.master_fx_on,
        }
    }
}

/// Set the processing up as saved.
fn apply_processing(s: SavedProcessing, p: &mut ProcessState) {
    p.reset_live();
    p.fade_in_on = s.fade_in_on;
    p.fade_in = s.fade_in;
    p.fade_out_on = s.fade_out_on;
    p.fade_out = s.fade_out;
    p.curve = s.curve;
    p.eq = s.eq;
    p.norm = s.normalize;
    p.lufs = s.lufs;
    p.peak = s.peak;
    p.per_track = s.per_track;
    p.ceiling_on = s.ceiling_on;
    p.ceiling = s.ceiling;
    p.gain = s.gain;
    p.mixer_on = s.mixer_on;
    p.mono = s.mono;
    p.tracks = s.tracks;
    p.labels = s.labels;
    p.groups = s.groups;
    p.selected.clear();
    p.width_on = s.width_on;
    p.width = s.width;
    p.plugins = s.plugins;
    p.master_fx_on = s.master_fx_on;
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

impl From<&ShowState> for SavedShow {
    fn from(s: &ShowState) -> Self {
        SavedShow {
            artist: s.artist.clone(),
            abbr: s.abbr.clone(),
            abbr_auto: s.abbr_auto,
            name_extra: s.name_extra.clone(),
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
            photos: s.photos.clone(),
            setlist_url: s.setlist_url.clone(),
            setlist: s.setlist_text.clone(),
            segues: s.segues,
            setlist_site: s.setlist_site.clone(),
            setlist_page: s.setlist_page.clone(),
            mic_location: s.mic_location.clone(),
            format_recorded: s.format_recorded.clone(),
            format_seeded: s.format_seeded.clone(),
            extra_lines: s.extra_lines.clone(),
            band_site: s.band_site.clone(),
            style: s.style.clone(),
            info_text: s.info_text.clone(),
            info_base: s.info_base.clone(),
            allow_overfull: s.allow_overfull,
        }
    }
}

impl From<SavedShow> for ShowState {
    fn from(v: SavedShow) -> Self {
        let mut s = ShowState::default();
        s.artist = v.artist;
        // Projects from before 0.1.11 don't say: an empty one is filled in.
        s.abbr_auto = v.abbr_auto || v.abbr.trim().is_empty();
        s.abbr = v.abbr;
        s.name_extra = v.name_extra;
        s.album = v.album;
        s.date = v.date;
        s.venue = v.venue;
        s.city = v.city;
        s.genre = v.genre;
        s.source = v.source;
        s.lineage = v.lineage;
        s.taper = v.taper;
        s.transfer = v.transfer;
        s.notes = v.notes;
        s.cover = v.cover;
        s.photos = v.photos;
        s.setlist_url = v.setlist_url;
        s.setlist_text = v.setlist;
        s.segues = v.segues;
        s.setlist_site = v.setlist_site;
        s.setlist_page = v.setlist_page;
        s.mic_location = v.mic_location;
        s.format_recorded = v.format_recorded;
        s.format_seeded = v.format_seeded;
        s.extra_lines = v.extra_lines;
        s.band_site = v.band_site;
        s.style = v.style;
        s.info_text = v.info_text;
        s.info_base = v.info_base;
        s.allow_overfull = v.allow_overfull;
        s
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
            aac_kbps: r.aac_kbps,
            bits: r.bits.clone(),
            rate: r.rate.clone(),
            dither: r.dither,
            out_dir: r.out_dir.clone(),
            save_in: r.save_in.clone(),
            naming: r.naming.clone(),
            ffp: r.ffp,
            md5: r.md5,
            cue: r.cue,
            info: r.info,
            tags: r.tags,
            save_project: r.save_project,
            overwrite: r.overwrite,
            bwf_wav: r.bwf_wav,
            photos: r.photos,
            photos_full_size: r.photos_full_size,
            photos_keep_location: r.photos_keep_location,
        }
    }
}

impl From<SavedRender> for RenderState {
    fn from(v: SavedRender) -> Self {
        RenderState {
            format: v.output_format(),
            flac_level: v.flac_level.min(8),
            mp3: v.mp3,
            vorbis_q: v.vorbis_quality,
            opus_kbps: v.opus_kbps,
            aac_kbps: v.aac_kbps,
            bits: v.bits,
            rate: v.rate,
            dither: v.dither,
            out_dir: v.out_dir,
            save_in: v.save_in,
            naming: v.naming,
            ffp: v.ffp,
            md5: v.md5,
            cue: v.cue,
            info: v.info,
            tags: v.tags,
            save_project: v.save_project,
            overwrite: v.overwrite,
            bwf_wav: v.bwf_wav,
            photos: v.photos,
            photos_full_size: v.photos_full_size,
            photos_keep_location: v.photos_keep_location,
            pick: false,
            picked: Default::default(),
            written: Default::default(),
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
            splits: self.editor.marks.clone(),
            trim: self.editor.trim,
            snap: self.editor.snap,
            processing: SavedProcessing::from(&self.process),
            recenter: SavedRecenter::from(&self.editor),
            gaps: self.editor.gap_settings(),
            show: SavedShow::from(&self.show),
            render: SavedRender::from(&self.render),
            profile: self.selected_profile.clone(),
            ..Default::default()
        }
    }

    /// A name for the project file, from the show.
    pub(crate) fn project_file_name(&self) -> String {
        shared::file_name(&SavedShow::from(&self.show), self.editor.recording().first().map(PathBuf::as_path))
    }

    fn write_project(&mut self, path: &Path) {
        self.capture_plugin_states();
        // Through a temporary file: a failed save keeps the last good one.
        let written = self
            .project(path.parent())
            .to_text()
            .and_then(|text| taper_core::util::write_file_replacing(path, text.as_bytes()).map_err(|e| e.to_string()));
        match written {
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
        let mut d = rfd::FileDialog::new().filter("TaperBench project", &[EXT]).set_file_name(self.project_file_name());
        if let Some(dir) = self.editor.recording().first().and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        if let Some(p) = d.save_file() {
            let p = if p.extension().is_some() { p } else { p.with_extension(EXT) };
            self.write_project(&p);
        }
    }

    pub(crate) fn open_project_dialog(&mut self, ctx: &egui::Context) {
        if let Some(p) = rfd::FileDialog::new().filter("TaperBench project", &[EXT]).pick_file() {
            self.open_project(&p, ctx);
        }
    }

    /// Open a project file: its files, recording, processing, splits, show
    /// details and render settings replace what is set up now.
    pub(crate) fn open_project(&mut self, path: &Path, _ctx: &egui::Context) {
        let text = match taper_core::util::read_text_capped(path, 64 << 20) {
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
        let had_output = p.render.out_dir.is_some() || p.render.save_in.is_some() || p.render.overwrite;
        // A project saved in another folder (moved, copied or from someone
        // else) doesn't keep the output folder or Replace files.
        let moved = p.relocate(path.parent());
        let outside = if moved { p.files_outside(path.parent()) } else { Vec::new() };
        let wanted_profile = p.profile.clone();
        self.apply_project(p);
        self.project_path = Some(path.to_path_buf());
        let missing: Vec<String> =
            self.editor.recording().files().filter(|f| !f.exists()).map(|f| f.display().to_string()).collect();
        self.status = if missing.is_empty() {
            format!("Opened the project {}", path.display())
        } else {
            format!("Opened {}, but can't find: {}", path.display(), missing.join(", "))
        };
        if moved && had_output {
            self.status += ". It was saved in another folder, so its output folder and Replace files already \
                            there weren't kept: check them on Render";
        }
        if !outside.is_empty() {
            // A copied show folder's project could still name the recording
            // it was copied from: say which, so it's never used unnoticed.
            self.status += &format!(
                ". It was saved in another folder, and uses a recording from outside this one: {}",
                outside.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", ")
            );
        }
        if let Some(name) = wanted_profile.filter(|n| self.store.get(n).is_none()) {
            self.status += &format!(
                ". Its taper profile \"{name}\" isn't on this computer, so {}",
                match &self.selected_profile {
                    Some(d) => format!("your default profile \"{d}\" is used"),
                    None => "no profile is used".to_string(),
                }
            );
        }
        self.tab = Tab::Editor;
    }

    fn apply_project(&mut self, p: Project) {
        self.files.clear();
        self.files_removed();
        let existing: Vec<PathBuf> = p.files.iter().filter(|f| f.exists()).cloned().collect();
        self.add_paths(existing);
        self.arrange = p.arrange;
        self.editor = editor::EditorState::default();
        self.editor.set_recording(p.recording.clone());
        self.editor.marks = p.marks();
        self.editor.trim = p.trim;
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
        self.editor.set_gap_settings(&p.gaps);
        apply_processing(p.processing, &mut self.process);
        // Saved mixer tracks that fit the recording are kept; the Editor
        // makes new ones only when they don't (say, an older project).
        self.show = p.show.into();
        self.render = p.render.into();
        // The project's own profile, or else the default one (as the command
        // line does), never the profile the last show happened to use: its
        // name and email would go into this show's info file and tags.
        self.selected_profile = p
            .profile
            .filter(|name| self.store.get(name).is_some())
            .or_else(|| self.store.default.clone().filter(|d| self.store.get(d).is_some()));
        // Nor anything of the last show's upload (its folder, band, identifier
        // or confirmations).
        self.upload.new_show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{Mark, Recording};
    use crate::processing::NormKind;
    use taper_core::dsp::Dither;
    use taper_core::effects::EqBand;

    #[test]
    fn the_default_profile_brings_its_style_and_names_at_startup() {
        let naming = taper_core::naming::Naming { two_digit_year: true, ..Default::default() };
        let style = taper_core::infofile::InfoStyle { discs: true, ..Default::default() };
        let profile = taper_core::profile::Profile {
            name: "rig".into(),
            naming: Some(naming.clone()),
            info_style: Some(style.clone()),
            ..Default::default()
        };
        let store =
            taper_core::profile::Store { profiles: vec![profile], default: Some("rig".into()), ..Default::default() };
        let app = App::with_store(store);
        assert_eq!(app.selected_profile.as_deref(), Some("rig"));
        assert_eq!(app.render.naming, naming);
        assert_eq!(app.show.style, style);
    }

    /// Opening a project never keeps the last show's taper or upload
    /// (review TB-11): its own profile, else the default, else none.
    #[test]
    fn a_project_never_inherits_the_last_shows_taper_or_upload() {
        let profile = |name: &str| taper_core::profile::Profile { name: name.into(), ..Default::default() };
        let store = taper_core::profile::Store { profiles: vec![profile("A"), profile("B")], ..Default::default() };
        let mut app = App::with_store(store);
        app.selected_profile = Some("A".into());
        app.upload.folder = Some("/shows/show-A".into());
        app.upload.confirmed.insert("I may upload this".into());
        app.apply_project(Project::default());
        assert_eq!(app.selected_profile, None, "no profile and no default");
        assert_eq!(app.upload.folder, None);
        assert!(app.upload.confirmed.is_empty());

        app.selected_profile = Some("A".into());
        app.store.default = Some("B".into());
        app.apply_project(Project { profile: Some("Gone".into()), ..Default::default() });
        assert_eq!(app.selected_profile.as_deref(), Some("B"), "the default, for a profile not here");
        app.apply_project(Project { profile: Some("A".into()), ..Default::default() });
        assert_eq!(app.selected_profile.as_deref(), Some("A"), "the project's own");
    }

    /// A made-up setlist as a setlist site would answer.
    fn found_setlist(date: &str) -> taper_core::online::Setlist {
        taper_core::online::Setlist {
            source: "setlist.fm".into(),
            artist: "The Fieldstone Ramblers".into(),
            date: taper_core::naming::ShowDate::parse(date).unwrap(),
            venue: Some("Grange Hall".into()),
            city: None,
            tour: None,
            sets: vec![taper_core::online::Set {
                name: "Set 1".into(),
                songs: ["Lantern Road", "Night Ferry"]
                    .map(|n| taper_core::online::Song {
                        name: n.into(),
                        segue: false,
                        cover_of: None,
                        guest: None,
                        info: None,
                    })
                    .into(),
            }],
            info: None,
            url: format!("https://www.setlist.fm/setlist/fieldstone-{date}.html"),
            guessed: false,
        }
    }

    /// setlist.fm asks for a credit wherever its setlists are used: a
    /// looked-up setlist keeps "Setlist from setlist.fm" and its page in the
    /// project and the info file, and so do another night's songs used as a
    /// guide; songs pasted by the user carry no site's credit.
    #[test]
    fn a_looked_up_setlist_keeps_its_credit() {
        let mut app = App::new();
        app.show.answer_lookup(vec![found_setlist("2024-08-17")], false);
        assert_eq!(app.show.setlist_site, "setlist.fm");
        let text = app.project(Some(Path::new("/rec"))).to_text().unwrap();
        let mut back = App::new();
        back.apply_project(Project::parse(&text).unwrap());
        assert_eq!(back.show.setlist_page, "https://www.setlist.fm/setlist/fieldstone-2024-08-17.html");
        assert!(
            back.info_preview()
                .contains("Setlist from setlist.fm: https://www.setlist.fm/setlist/fieldstone-2024-08-17.html"),
            "{}",
            back.info_preview()
        );

        let mut app = App::new();
        app.show.answer_lookup(vec![found_setlist("2024-08-16")], true);
        assert_eq!(app.show.songs(), ["Lantern Road", "Night Ferry"]);
        assert!(
            app.info_preview().contains(
                "Setlist from setlist.fm (songs of 2024-08-16, a nearby show): \
                 https://www.setlist.fm/setlist/fieldstone-2024-08-16.html"
            ),
            "{}",
            app.info_preview()
        );

        app.show.setlist_text = "Set 1:\nd1t01 - Lantern Road\nd1t02 - Night Ferry\n".into();
        app.show.read_pasted();
        assert!(app.show.setlist_page.is_empty() && app.show.setlist_site.is_empty());
        assert!(!app.info_preview().contains("Setlist from"), "{}", app.info_preview());
    }

    #[test]
    fn an_auto_filled_abbreviation_stays_auto_in_a_project() {
        let mut app = App::new();
        app.show.artist = "Tea Leaf Green".into();
        app.show.abbr = "tlg".into();
        app.show.abbr_auto = true;
        let saved = SavedShow::from(&app.show);
        assert!(saved.abbr_auto && saved.abbr == "tlg");
        let back = ShowState::from(saved);
        assert!(back.abbr_auto, "a filled-in abbreviation reopened as typed");
        // A typed one stays typed.
        app.show.abbr_auto = false;
        assert!(!ShowState::from(SavedShow::from(&app.show)).abbr_auto);
    }

    #[test]
    fn a_project_survives_saving_and_opening() {
        let mut app = App::new();
        app.editor.set_recording(Recording {
            layout: vec![vec!["/rec/ZOOM0001.WAV".into(), "/rec/ZOOM0001_002.WAV".into()]],
            channels: Some(vec![0, 1]),
        });
        app.editor.marks = vec![
            Mark { frame: 0, title: "Intro".into(), ..Default::default() },
            Mark {
                frame: 44100 * 90,
                title: "Scarlet Begonias >".into(),
                set: "Set 2".into(),
                new_disc: true,
                fade_in: 1.5,
                fade_out: 0.0,
                cut_from: Some(44100 * 80),
            },
        ];
        app.show.style.discs = true;
        app.show.info_text = Some("typed by hand\n".into());
        app.editor.trim = taper_core::project::Trim { start: 44100 * 12, end: Some(44100 * 600) };
        app.process.eq.push(EqBand::new(taper_core::effects::EqKind::HighPass, 40.0, 0.0));
        app.process.fade_out_on = true;
        app.process.norm = NormKind::Lufs;
        app.process.lufs = -18.0;
        app.editor.set_gap_settings(&taper_core::project::GapFinderSettings {
            sensitivity: 8.0,
            min_gap_secs: 4.0,
            min_track_secs: 60.0,
            use_setlist: false,
        });
        app.show.artist = "The Band".into();
        app.show.setlist_text = "Intro\nScarlet Begonias >".into();
        app.render.format = OutputFormat::Mp3;
        app.render.bits = "16".into();
        app.render.dither = Dither::Shaped;
        let text = app.project(Some(Path::new("/rec"))).to_text().unwrap();

        let mut back = App::new();
        back.apply_project(Project::parse(&text).unwrap());
        assert_eq!(back.editor.recording(), app.editor.recording());
        assert_eq!(back.editor.marks, app.editor.marks);
        assert_eq!(back.editor.marks[1].fade_in, 1.5);
        assert_eq!(back.editor.trim, app.editor.trim);
        assert_eq!(back.process.eq, app.process.eq);
        assert!(back.process.fade_out_on);
        assert!(back.process.norm == NormKind::Lufs && back.process.lufs == -18.0);
        assert_eq!(back.editor.gap_settings(), app.editor.gap_settings());
        assert_eq!(back.editor.gap_settings().sensitivity, 8.0);
        assert_eq!(back.show.artist, "The Band");
        assert_eq!(back.show.songs(), ["Intro", "Scarlet Begonias >"]);
        assert!(back.show.style.discs);
        assert_eq!(back.show.info_text.as_deref(), Some("typed by hand\n"));
        assert_eq!(back.editor.marks[1].set, "Set 2");
        assert_eq!(back.editor.marks[1].cut_from, Some(44100 * 80), "the set break cut out");
        assert_eq!(back.render.format, OutputFormat::Mp3);
        assert_eq!(back.render.dither, Dither::Shaped);
    }

    /// A short stereo WAV of silence.
    fn wav(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        let fmt = taper_core::PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
        let mut w = Box::new(taper_core::wav::WavWriter::create(&p, fmt).unwrap());
        taper_core::audio::PcmWrite::write(w.as_mut(), &vec![0u8; 44100 * 4]).unwrap();
        taper_core::audio::PcmWrite::finish(w).unwrap();
        p
    }

    /// Call `step` until `done` holds (or give up after ten seconds).
    fn wait(mut step: impl FnMut() -> bool) -> bool {
        for _ in 0..1000 {
            if step() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn the_files_list_is_filled_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let a = wav(dir.path(), "a.wav");
        let mut app = App::new();
        let ctx = egui::Context::default();
        app.add_paths(vec![a.clone()]);
        // The row is there at once; its details follow.
        assert_eq!(app.files.len(), 1);
        assert!(wait(|| {
            app.poll_meta(&ctx);
            app.files[0].meta.is_some()
        }));
        let m = app.files[0].meta.clone().unwrap();
        assert_eq!(m.kind, Some(taper_core::audio::AudioKind::Wav));
        assert!(m.summary.starts_with("0:01"), "{}", m.summary);
        assert_eq!(app.lossless_targets(), vec![a.clone()]);
        assert_eq!(app.file_groups(), vec![vec![a]]);
    }

    #[test]
    fn the_editor_opens_a_recording_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let a = wav(dir.path(), "a.wav");
        let mut app = App::new();
        let ctx = egui::Context::default();
        app.editor.set_recording(Recording { layout: vec![vec![a]], channels: None });
        app.ensure_recording(&ctx);
        assert!(app.editor.is_opening() || app.editor.source_format().is_some());
        assert!(wait(|| {
            app.ensure_recording(&ctx);
            app.editor.source_format().is_some()
        }));
        assert!(!app.editor.is_opening());
        assert_eq!(app.editor.source_format().unwrap().channels, 2);

        // A recording that can't be opened says so, once.
        app.editor.set_recording(Recording { layout: vec![vec![dir.path().join("gone.wav")]], channels: None });
        assert!(wait(|| {
            app.ensure_recording(&ctx);
            !app.editor.is_opening() && app.editor.source_format().is_none()
        }));
    }
}
