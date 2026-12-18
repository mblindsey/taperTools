//! TaperBench desktop app: the `taper` command-line features in a window,
//! with drag and drop, a file list and background jobs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;
use taper_core::audio::{self, AudioKind, AUDIO_EXTENSIONS};
use taper_core::checksum::{self, ChecksumKind};
use taper_core::lossy::Mp3Mode;
use taper_core::naming::ShowDate;
use taper_core::ops::{self, BreakShift, FixOptions, OutputSpec};
use taper_core::profile::{Profile, Store};
use taper_core::progress::{Tracker, Unit};
use taper_core::tags::{self, TagSet, WriteMode};
use taper_core::util::{expand_inputs, natural_sort_paths};
use taper_core::{infofile, OutputFormat};

mod about;
mod announce;
mod art;
mod burn;
mod cd;
mod disc_import;
mod editor;
mod glfix;
#[cfg(test)]
mod gui_tests;
mod help;
mod ia_download;
mod icons;
mod inserts;
mod meta;
mod mixer;
mod panes;
mod pick;
mod precheck;
mod processing;
mod progress;
mod project;
mod render_tab;
mod rightclick;
mod secrets;
mod setlist_sources;
mod settings;
mod shntool;
mod show;
mod show_photos;
mod theme;
mod tracks;
mod typography;
mod updates;
mod upload_tab;
mod verify;
use help::HelpExt;
use processing::{PolyChannel, PolyState, ProcessState};
use render_tab::RenderState;
use shntool::ShnState;
use show::ShowState;

fn main() -> eframe::Result {
    // Started by the plugin scanner to look at one plugin in isolation.
    // (It ends the process itself and never returns.)
    taper_core::plugins::run_scan_child();
    // Pane sizes and the window's size, as the user left them.
    let layout = panes::Layout::load();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(layout.window_size())
            .with_min_inner_size([760.0, 480.0])
            .with_drag_and_drop(true)
            .with_icon(about::window_icon())
            // Matches taperbench.desktop, so Wayland desktops show its icon.
            .with_app_id("taperbench"),
        ..Default::default()
    };
    // Files given on the command line (or dropped on the app icon) start in
    // the list; a right-click menu item names its job with --action.
    let (args, menu) = match rightclick::parse_args(std::env::args_os().skip(1).collect()) {
        rightclick::Launch::Paths(p) => (p, None),
        rightclick::Launch::Menu(m) => (Vec::new(), Some(m)),
        // Another start of the same menu item has these files.
        rightclick::Launch::Quit => return Ok(()),
    };
    let result = eframe::run_native(
        "TaperBench",
        options,
        Box::new(move |cc| {
            // Previews of album art (file:// pictures).
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let mut app = App::new();
            app.layout = layout;
            app.appearance.watch_system(&cc.egui_ctx);
            app.appearance.apply(&cc.egui_ctx);
            // Plugins that must be created on the main thread get there
            // through the frame loop (see App::ui).
            let (tx, rx) = channel::<Box<dyn FnOnce() + Send>>();
            let ctx = cc.egui_ctx.clone();
            taper_core::plugins::set_main_thread_runner(move |task| {
                let _ = tx.send(task);
                ctx.request_repaint();
            });
            app.main_tasks = Some(rx);
            // A project file opens the project; anything else joins the list.
            let (projects, files): (Vec<PathBuf>, Vec<PathBuf>) =
                args.into_iter().partition(|p| taper_core::util::has_ext(p, &[project::EXT]));
            if !files.is_empty() {
                app.add_paths(files);
            }
            if let Some(p) = projects.first() {
                app.open_project(p, &cc.egui_ctx);
            }
            if let Some(m) = menu {
                app.run_menu_launch(&cc.egui_ctx, m);
            }
            Ok(Box::new(app))
        }),
    );
    // Some plugins crash in their own clean-up code when a program quits
    // normally. Settings are saved and files closed by now, so skip it.
    if result.is_ok() && taper_core::plugins::any_loaded() {
        taper_core::plugins::exit_now(0);
    }
    result
}

// ---------------------------------------------------------------- jobs

enum Msg {
    Line(String),
    /// Done and total, in a unit.
    Progress(u64, u64, Unit),
    /// What the job is doing now, such as a second pass.
    Stage(String),
    /// What Stop would cost from now on (a burn ruins a CD-R), or `None`
    /// when stopping is safe again.
    StopWarning(Option<String>),
    Done {
        ok: bool,
    },
    /// Text for the info-file preview.
    InfoText(String),
    /// Channel list of a polywav file: path, format, channels.
    Poly(PathBuf, String, Vec<PolyChannel>),
    /// Plugins found by a scan.
    Plugins(Vec<taper_core::plugins::PluginInfo>),
    /// What Read disc found in a CD drive.
    Disc(Box<cd::DiscPreview>),
    /// A drive's read offset, found from a reference rip: drive name and offset.
    DriveOffset(String, i32),
    /// The write offset checking a burn found: burner name and offset.
    WriteOffset(String, i32),
    /// Files to add to the Files tab (a rip's tracks).
    AddFiles(Vec<PathBuf>),
    /// What's on a data disc, for Import from disc.
    ImportScan(taper_core::discimport::DiscScan),
    /// A rip's log that lists problem spots (for Repair problem spots).
    RipProblems(PathBuf),
    /// One checksum file's results, for Tools › Checksums and checks.
    Checked(verify::ChecksumCheck),
    /// The projects Split into shows saved, to offer to open one.
    Divided(Vec<PathBuf>),
    /// The track files a render wrote.
    Rendered(Vec<PathBuf>),
}

struct Job {
    name: String,
    rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
    /// Percent, amounts, rate and time left, for the progress window and
    /// the log.
    progress: Tracker,
    /// The progress window is hidden (its job then shows only in the bar
    /// above the log).
    hidden: bool,
    /// Set while Stop would do harm; Stop then asks first.
    stop_warning: Option<String>,
    /// Stop was pressed and is waiting for the user to confirm the warning.
    confirm_stop: bool,
}

impl Job {
    fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    fn stopping(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Draws one section of the Tools tab.
type ToolSection = fn(&mut App, &mut egui::Ui, &egui::Context);

/// What a background job can use to report back.
#[derive(Clone)]
struct Reporter {
    tx: Sender<Msg>,
    ctx: egui::Context,
    cancel: Arc<AtomicBool>,
    /// The progress last sent: see [`PROGRESS_EVERY`].
    last: Arc<Mutex<Option<LastProgress>>>,
}

/// When progress was last sent, its unit and total, and the done count
/// last reported (sent or not).
type LastProgress = (Instant, Unit, u64, u64);

/// Progress goes to the app at most this often. A fast copy, download or
/// upload reports thousands of times a second, and every message wakes the
/// app to draw a frame; the window shows nothing finer anyway. The end of a
/// pass, a new pass and a change of unit always go at once.
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

impl Reporter {
    fn line(&self, s: impl Into<String>) {
        let _ = self.tx.send(Msg::Line(s.into()));
        self.ctx.request_repaint();
    }
    /// Progress in steps with no unit of their own: the window shows the
    /// percent and the time left.
    fn progress(&self, done: usize, total: usize) {
        self.send_progress(done as u64, total as u64, Unit::Steps);
    }
    /// Progress in files.
    fn files(&self, done: usize, total: usize) {
        self.send_progress(done as u64, total as u64, Unit::FILES);
    }
    /// Progress in tracks.
    fn tracks(&self, done: usize, total: usize) {
        self.send_progress(done as u64, total as u64, Unit::TRACKS);
    }
    /// Progress in bytes.
    fn bytes(&self, done: u64, total: u64) {
        self.send_progress(done, total, Unit::Bytes);
    }
    /// Progress in CD audio sectors.
    fn sectors(&self, done: u64, total: u64) {
        self.send_progress(done, total, Unit::Sectors);
    }
    /// Progress in audio frames at `rate`.
    fn frames(&self, done: u64, total: u64, rate: u32) {
        self.send_progress(done, total, Unit::Frames(rate));
    }
    /// What the job is doing now ("Writing track 3 of 12"), shown above
    /// the window's progress bar.
    fn stage(&self, name: impl Into<String>) {
        self.send(Msg::Stage(name.into()));
    }
    /// From now on, Stop asks first and shows `why` (or, with `None`,
    /// stopping is safe again).
    fn stop_warning(&self, why: Option<&str>) {
        self.send(Msg::StopWarning(why.map(str::to_string)));
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }
    /// Send progress, but not more often than [`PROGRESS_EVERY`].
    fn send_progress(&self, done: u64, total: u64, unit: Unit) {
        let now = Instant::now();
        {
            let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
            let due = match *last {
                None => true,
                Some((sent, u, seen, t)) => {
                    u != unit
                        || t != total
                        || done < seen
                        || (total > 0 && done >= total)
                        || now.duration_since(sent) >= PROGRESS_EVERY
                }
            };
            if !due {
                if let Some(l) = last.as_mut() {
                    l.2 = done;
                }
                return;
            }
            *last = Some((now, unit, done, total));
        }
        self.send(Msg::Progress(done, total, unit));
    }
}

/// Run `f` over each file, reporting "OK"/"FAILED" lines and progress.
fn each(r: &Reporter, files: &[PathBuf], mut f: impl FnMut(&Path) -> Result<String, String>) -> bool {
    let mut ok = true;
    for (i, p) in files.iter().enumerate() {
        if r.cancelled() {
            r.line("Stopped.");
            return false;
        }
        match f(p) {
            Ok(m) => r.line(format!("OK      {}  {m}", p.display())),
            Err(e) => {
                ok = false;
                r.line(format!("FAILED  {}: {e}", p.display()));
            }
        }
        r.files(i + 1, files.len());
    }
    ok
}

fn s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---------------------------------------------------------------- state

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Files,
    Editor,
    Render,
    Upload,
    Show,
    Tools,
}

/// The keys that go to each tab (with Cmd, or Ctrl off a Mac), in [`Tab::ALL`]'s order.
const TAB_KEYS: [egui::Key; 6] =
    [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6];

impl Tab {
    /// The tabs, in the order the tab bar shows them.
    const ALL: [Tab; 6] = [Tab::Files, Tab::Show, Tab::Editor, Tab::Render, Tab::Upload, Tab::Tools];

    /// The tab's name in the tab bar: the workflow's tabs are numbered
    /// steps, in the order a show goes through them; Tools has no number.
    fn label(self) -> &'static str {
        match self {
            Tab::Files => "1 Files",
            Tab::Show => "2 Show info",
            Tab::Editor => "3 Editor",
            Tab::Render => "4 Render",
            Tab::Upload => "5 Upload",
            Tab::Tools => "Tools",
        }
    }

    /// The tab's name, as its page title and the Next buttons say it.
    fn name(self) -> &'static str {
        match self {
            Tab::Files => "Files",
            Tab::Show => "Show info",
            Tab::Editor => "Editor",
            Tab::Render => "Render",
            Tab::Upload => "Upload",
            Tab::Tools => "Tools",
        }
    }

    /// The tab's entry in help/tooltips.toml.
    fn help_key(self) -> &'static str {
        match self {
            Tab::Files => "tab.files",
            Tab::Editor => "tab.editor",
            Tab::Render => "tab.render",
            Tab::Upload => "tab.upload",
            Tab::Show => "tab.show",
            Tab::Tools => "tab.tools",
        }
    }
}

struct FileRow {
    path: PathBuf,
    /// Length, format and problems; `None` until read in the background.
    meta: Option<meta::Details>,
    selected: bool,
}

impl FileRow {
    fn new(path: PathBuf) -> FileRow {
        FileRow { path, meta: None, selected: false }
    }

    /// The file's format, when TaperBench reads it. Asks the file itself
    /// only while its details are still being read.
    fn kind(&self) -> Option<AudioKind> {
        match &self.meta {
            Some(m) => m.kind,
            None => audio::detect(&self.path).ok(),
        }
    }

    /// The lossy format the file is (or a listening WAV was decoded from).
    fn lossy(&self) -> Option<String> {
        match &self.meta {
            Some(m) => m.lossy.clone(),
            None => match audio::source(&self.path) {
                Ok(audio::Source::Lossy(k)) => Some(k.name().into()),
                Ok(audio::Source::Listening(o)) => Some(o),
                _ => None,
            },
        }
    }

    /// A lossless PCM file TaperBench reads, edits and processes.
    fn is_lossless(&self) -> bool {
        self.kind().is_some_and(|k| !k.is_dsd()) && self.lossy().is_none()
    }

    /// A file Convert takes: lossless PCM, DSD or lossy (the last two only
    /// ever converted).
    fn is_convertible(&self) -> bool {
        self.kind().is_some() || self.lossy().is_some()
    }

    /// DSD, which Convert turns into PCM.
    fn is_dsd(&self) -> bool {
        self.kind().is_some_and(|k| k.is_dsd())
    }
}

struct ConvertState {
    format: OutputFormat,
    out_dir: Option<PathBuf>,
    flac_level: u32,
    mp3: String,
    vorbis_q: f32,
    opus_kbps: u32,
    aac_kbps: u32,
    ffp: bool,
    md5: bool,
    overwrite: bool,
    /// The PCM rate DSD becomes; `None`: the usual one for its rate.
    dsd_rate: Option<u32>,
}

struct TagState {
    artist: String,
    album: String,
    date: String,
    genre: String,
    venue: String,
    location: String,
    source: String,
    lineage: String,
    taper: String,
    comment: String,
    number: bool,
    cover: Option<PathBuf>,
    clear: bool,
}

/// How the Files tab's files become the Editor's recording.
use taper_core::project::Arrange;

/// Tools › Info file for a finished folder.
#[derive(Default)]
struct InfoState {
    folder: Option<PathBuf>,
    use_setlist: bool,
    checksums: bool,
    write_tags: bool,
    preview: String,
}

struct ToolState {
    rate: String,
    bits: String,
    rename_pattern: String,
    trackers: String,
    private: bool,
    /// Repair clicks at: times, "1:23.450" or "1:23.450+3" (milliseconds).
    repair_at: String,
}

struct App {
    tab: Tab,
    files: Vec<FileRow>,
    /// Reads the Files list's details in the background.
    meta: meta::MetaReader,
    /// Counts details arriving, so what is worked out from them is redone.
    meta_gen: u64,
    log: Vec<String>,
    /// New log lines and the job's progress, for screen readers.
    announcer: announce::Announcer,
    job: Option<Job>,
    convert: ConvertState,
    checksum_kind: ChecksumKind,
    /// Tools › Checksums and checks: the last check's results.
    verify: verify::VerifyState,
    fix_shift: BreakShift,
    fix_dir: Option<PathBuf>,
    tags: TagState,
    info: InfoState,
    tools: ToolState,
    shn: ShnState,
    process: ProcessState,
    poly: PolyState,
    editor: editor::EditorState,
    show: ShowState,
    render: RenderState,
    upload: upload_tab::UploadState,
    arrange: Arrange,
    /// The Files list's files grouped into recordings (parts split at the size limit joined),
    /// for the list they were worked out from.
    groups: (Vec<PathBuf>, Vec<Vec<PathBuf>>, u64),
    /// The project file this session was opened from or saved to.
    project_path: Option<PathBuf>,
    /// Work that must run on the main thread (plugin creation).
    main_tasks: Option<Receiver<Box<dyn FnOnce() + Send>>>,
    store: Store,
    profile_edit: Profile,
    selected_profile: Option<String>,
    status: String,
    /// Whether the right-click menus are installed (worked out when the
    /// Tools section is first drawn, and again after a change).
    menus_status: Option<taper_core::integrate::Status>,
    cd: cd::CdState,
    burn: burn::BurnState,
    dimport: disc_import::ImportState,
    inserts: inserts::InsertsState,
    iadl: ia_download::DownloadState,
    /// A Tools section to open when the tab is next drawn (a right-click
    /// launch that needs one).
    open_section: Option<String>,
    /// Pane sizes, which panes are open and the window's size (see [`panes`]).
    layout: panes::Layout,
    /// Light, dark or the system's setting (see [`theme`]).
    appearance: theme::Appearance,
    /// The Settings window and what it keeps (text size, new projects).
    settings: settings::Settings,
    /// The pre-render check's pop-up (see [`precheck`]).
    precheck: precheck::Popup,
    /// Checking for a newer TaperBench (see [`updates`]).
    updates: updates::Updates,
    /// The editor's own settings, such as Return on stop (see [`editor::Prefs`]).
    editor_prefs: editor::Prefs,
    /// Hides the mouse from egui while another app is in front, so no
    /// tooltips pop up behind it.
    background_pointer: help::BackgroundPointer,
    /// The About window (Help › About TaperBench).
    about: about::AboutState,
    /// The Editor's Split into shows window, while it's open.
    divide: Option<editor::DivideForm>,
    /// The shows Split into shows saved, while it offers to open one.
    divided: Option<editor::Divided>,
}

impl App {
    fn new() -> App {
        App::with_store(Store::load().unwrap_or_default())
    }

    /// A new window's state, with `store`'s default profile chosen and its
    /// info file style and names in use, as when it is picked by hand.
    fn with_store(store: Store) -> App {
        let selected_profile = store.default.clone().or_else(|| store.profiles.first().map(|p| p.name.clone()));
        let profile_edit = selected_profile.as_deref().and_then(|n| store.get(n)).cloned().unwrap_or_default();
        // Open on a given tab (handy for screenshots and docs).
        let tab = match std::env::var("TAPERBENCH_TAB").unwrap_or_default().to_ascii_lowercase().as_str() {
            "editor" => Tab::Editor,
            "render" => Tab::Render,
            "upload" => Tab::Upload,
            "show" => Tab::Show,
            "tools" => Tab::Tools,
            _ => Tab::Files,
        };
        let mut app = App {
            tab,
            files: Vec::new(),
            meta: meta::MetaReader::default(),
            meta_gen: 0,
            log: Vec::new(),
            announcer: Default::default(),
            job: None,
            convert: ConvertState {
                format: OutputFormat::Flac,
                out_dir: None,
                flac_level: 8,
                mp3: "V0".into(),
                vorbis_q: 6.0,
                opus_kbps: 160,
                aac_kbps: taper_core::aac::DEFAULT_KBPS,
                ffp: true,
                md5: false,
                overwrite: false,
                dsd_rate: None,
            },
            checksum_kind: ChecksumKind::Ffp,
            verify: Default::default(),
            fix_shift: BreakShift::Backward,
            fix_dir: None,
            tags: TagState {
                artist: String::new(),
                album: String::new(),
                date: String::new(),
                genre: String::new(),
                venue: String::new(),
                location: String::new(),
                source: String::new(),
                lineage: String::new(),
                taper: String::new(),
                comment: String::new(),
                number: false,
                cover: None,
                clear: false,
            },
            info: InfoState { use_setlist: true, ..Default::default() },
            tools: ToolState {
                rate: "44100".into(),
                bits: "16".into(),
                rename_pattern: "%f".into(),
                trackers: String::new(),
                private: false,
                repair_at: String::new(),
            },
            shn: ShnState::default(),
            process: ProcessState::default(),
            poly: PolyState::with_flac(),
            editor: editor::EditorState::default(),
            show: ShowState::default(),
            render: RenderState::default(),
            upload: Default::default(),
            arrange: Arrange::Auto,
            groups: (Vec::new(), Vec::new(), 0),
            project_path: None,
            main_tasks: None,
            store,
            profile_edit,
            selected_profile,
            status: String::new(),
            menus_status: None,
            cd: Default::default(),
            burn: Default::default(),
            dimport: Default::default(),
            inserts: Default::default(),
            iadl: Default::default(),
            open_section: None,
            layout: Default::default(),
            appearance: theme::Appearance::load(),
            settings: settings::Settings::load(),
            precheck: Default::default(),
            updates: Default::default(),
            editor_prefs: editor::Prefs::load(),
            background_pointer: Default::default(),
            about: Default::default(),
            divide: None,
            divided: None,
        };
        // A new project starts from the Settings window's New projects
        // values (the profile's names still win, as before).
        app.start_new_project(app.settings.saved.new_project.clone());
        // Archive.org keys found in plain text in the settings (and removed).
        if let Some(warning) = app.store.warning.take() {
            app.log.push(format!("Warning: {warning}"));
            app.status = warning;
        }
        app
    }

    /// The bar along the bottom of the window. At the right, the tab's
    /// one main button: Next (the following step), Render or Upload;
    /// Tools, not a step, has none. Then Clear log. At the left, a running
    /// job's progress, or what the main button will do or still needs, or
    /// the last status.
    fn status_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let next = match self.tab {
            Tab::Files => Some(Tab::Show),
            Tab::Show => Some(Tab::Editor),
            Tab::Editor => Some(Tab::Render),
            Tab::Render | Tab::Upload | Tab::Tools => None,
        };
        if self.tab == Tab::Render {
            self.ensure_recording(ctx);
        }
        egui::Panel::bottom("status-bar").show(ui, |ui| {
            let size = egui::vec2(ui.available_width(), typography::TARGET + 10.0);
            ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // What the main button will do, and in which colour.
                let mut note: Option<(String, Option<egui::Color32>)> = None;
                if let Some(next) = next {
                    let text = format!("Next: {}", next.name());
                    if typography::primary(ui, true, &text).help("app.next").clicked() {
                        self.tab = next;
                    }
                } else if self.tab == Tab::Render {
                    let nothing = self.editor.recording().layout.is_empty();
                    let problem = if nothing { None } else { self.render_problem() };
                    let ok = !nothing && problem.is_none() && !self.busy();
                    if typography::primary(ui, ok, "Render").help("render.run").clicked() {
                        self.request_render(ctx);
                    }
                    note = if nothing {
                        Some(("Nothing to render yet: add the recording on the Files tab.".into(), None))
                    } else if let Some(p) = problem {
                        // Tracks this session just rendered are in the way
                        // of rendering them again: a note, since nothing
                        // went wrong.
                        let color = (!self.blocked_by_own_render()).then(|| theme::error(ui));
                        Some((p, color))
                    } else {
                        self.render_folder().map(|f| (format!("Writes into {}", f.display()), None))
                    };
                } else if self.tab == Tab::Upload {
                    if typography::primary(ui, self.upload.ready, "Upload").help("upload.run").clicked() {
                        self.run_upload(ctx);
                    }
                    let does = self.upload.send_to.does();
                    let when = if self.upload.ready { "" } else { ", once everything above is ready" };
                    note = Some((format!("{does}{when}."), None));
                }
                if ui.button("Clear log").help("app.clear_log").clicked() {
                    self.log.clear();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let job = self.job.as_ref().map(|j| (j.name.as_str(), j.progress.fraction()));
                    self.announcer.update(&self.log, job);
                    self.announcer.show(ui);
                    if let Some(job) = &mut self.job {
                        progress::bar(ui, job);
                    } else if let Some((text, color)) = note {
                        let color = color.unwrap_or(ui.visuals().weak_text_color());
                        ui.add(egui::Label::new(egui::RichText::new(text).color(color)).truncate());
                    } else {
                        ui.add(egui::Label::new(&self.status).truncate());
                    }
                });
            });
        });
    }

    /// Render's settings and the Recording choice from the Settings
    /// window's New projects values, then the profile's names and info
    /// file style, as when it's picked by hand.
    fn start_new_project(&mut self, new: settings::NewProject) {
        self.render = new.render.into();
        self.arrange = new.arrange;
        self.apply_profile_layout();
    }

    /// Add files (and the audio files in folders) to the Files list. A
    /// file already in it is left out, even when it's reached another way
    /// (another spelling, a link); a different file with the same name as
    /// one in the list, such as a copy in another folder, is added, with a
    /// warning in the status line and the log.
    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        let mut exts: Vec<&str> = AUDIO_EXTENSIONS.to_vec();
        exts.extend(["mp3", "m4a", "ogg", "opus"]);
        match expand_inputs(&paths, &exts, false) {
            Ok(found) => {
                let mut new: Vec<PathBuf> = Vec::new();
                let mut already = 0;
                for p in found {
                    let listed = |q: &Path| q == p || taper_core::util::same_file(q, &p);
                    if self.files.iter().any(|f| listed(&f.path)) || new.iter().any(|q| listed(q)) {
                        already += 1;
                        continue;
                    }
                    if self.info.folder.is_none() {
                        self.info.folder = p.parent().map(Path::to_path_buf);
                    }
                    new.push(p);
                }
                let listed: Vec<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
                let twins = same_names(&listed, &new);
                // Lengths and formats are read in the background.
                self.files.extend(new.iter().cloned().map(FileRow::new));
                self.meta.request(new);
                self.status = format!("{} files", self.files.len());
                if already > 0 {
                    self.status += &format!(
                        "; {already} {} already in the list, so not added again",
                        if already == 1 { "was" } else { "were" }
                    );
                }
                if !twins.is_empty() {
                    let warning = format!(
                        "Same name as a file already in the list, but a different file (added anyway; \
                         remove it if it's a copy): {}",
                        twins.join(", ")
                    );
                    self.log.push(format!("Warning: {warning}"));
                    self.status = warning;
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// A picture dropped on the window becomes the album art of the spot on
    /// the tab showing: Edit tags on the Tools tab, Show info's (which
    /// Render uses) everywhere else.
    /// A picture dropped on the Tools tab: Edit tags' album art.
    fn drop_cover(&mut self, p: &Path, ctx: &egui::Context) {
        match art::check(p) {
            Ok(p) => {
                self.status = format!("Album art for Edit tags: {}", p.display());
                art::set(ctx, &mut self.tags.cover, Some(p));
            }
            Err(e) => self.status = format!("Not used as album art: {e}"),
        }
    }

    /// Photos dropped on the window: added to Show info's photos.
    pub(crate) fn add_show_photos(&mut self, paths: Vec<PathBuf>) {
        let n = paths.len();
        let s = &mut self.show;
        let problems = show_photos::add(&mut s.cover, &mut s.photos, paths);
        let added = n - problems.len();
        if problems.is_empty() {
            s.photo_problem.clear();
        } else {
            s.photo_problem = format!("Not added: {}", problems.join("; "));
        }
        self.status = match (added, problems.len()) {
            (0, _) => s.photo_problem.clone(),
            (1, 0) => "Added 1 photo to Show info › Photos".into(),
            (a, 0) => format!("Added {a} photos to Show info › Photos"),
            (a, _) => format!("Added {a} photo(s) to Show info › Photos. {}", s.photo_problem),
        };
    }

    /// Selected files, or all of them when none are selected.
    fn targets(&self) -> Vec<PathBuf> {
        let sel: Vec<PathBuf> = self.files.iter().filter(|f| f.selected).map(|f| f.path.clone()).collect();
        if sel.is_empty() {
            self.files.iter().map(|f| f.path.clone()).collect()
        } else {
            sel
        }
    }

    fn lossless_targets(&self) -> Vec<PathBuf> {
        let any = self.files.iter().any(|f| f.selected);
        self.files.iter().filter(|f| (f.selected || !any) && f.is_lossless()).map(|f| f.path.clone()).collect()
    }

    /// What Convert and Test work on: the lossless targets plus DSD files.
    fn convert_targets(&self) -> Vec<PathBuf> {
        let any = self.files.iter().any(|f| f.selected);
        self.files.iter().filter(|f| (f.selected || !any) && f.is_convertible()).map(|f| f.path.clone()).collect()
    }

    /// Whether any of Convert's files is DSD.
    fn converting_dsd(&self) -> bool {
        let any = self.files.iter().any(|f| f.selected);
        self.files.iter().any(|f| (f.selected || !any) && f.is_dsd())
    }

    /// The lossy format of one of Convert's files, if any is lossy.
    fn converting_lossy(&self) -> Option<String> {
        let any = self.files.iter().any(|f| f.selected);
        self.files.iter().filter(|f| f.selected || !any).find_map(|f| f.lossy())
    }

    /// What Test files works on: the files whose format TaperBench reads
    /// (lossless, DSD and listening WAVs; not lossy files).
    fn test_targets(&self) -> Vec<PathBuf> {
        let any = self.files.iter().any(|f| f.selected);
        self.files.iter().filter(|f| (f.selected || !any) && f.kind().is_some()).map(|f| f.path.clone()).collect()
    }

    /// Take in file details read in the background.
    fn poll_meta(&mut self, ctx: &egui::Context) {
        self.meta.attach(ctx);
        for (p, d) in self.meta.poll() {
            if let Some(f) = self.files.iter_mut().find(|f| f.path == p) {
                if f.meta.as_ref() != Some(&d) {
                    f.meta = Some(d);
                    self.meta_gen += 1;
                }
            }
        }
    }

    /// The Files list changed: forget details asked for files no longer in it.
    fn files_removed(&mut self) {
        self.meta.keep_only(self.files.iter().map(|f| f.path.as_path()));
    }

    fn start(&mut self, ctx: &egui::Context, name: &str, f: impl FnOnce(Reporter) -> bool + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let r = Reporter { tx: tx.clone(), ctx: ctx.clone(), cancel: cancel.clone(), last: Default::default() };
        self.log.push(format!("--- {name}"));
        std::thread::spawn(move || {
            // If the job panics (a bug, or a plugin misbehaving), report it
            // and still finish: otherwise the app would wait for this job
            // forever and refuse to start another.
            let ok = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(r.clone()))) {
                Ok(ok) => ok,
                Err(panic) => {
                    let why = panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("unknown error");
                    r.send(Msg::Line(format!("FAILED  internal error: {why}")));
                    false
                }
            };
            r.send(Msg::Done { ok });
        });
        self.job = Some(Job {
            name: name.into(),
            rx,
            cancel,
            progress: Tracker::new(Instant::now()),
            hidden: false,
            stop_warning: None,
            confirm_stop: false,
        });
    }

    fn poll_job(&mut self) {
        let Some(job) = &mut self.job else { return };
        let mut finished = None;
        let mut added = Vec::new();
        while let Ok(m) = job.rx.try_recv() {
            match m {
                Msg::Line(l) => self.log.push(l),
                Msg::Progress(d, t, unit) => {
                    let now = Instant::now();
                    job.progress.update(now, unit, d, t);
                    if let Some(l) = job.progress.log_line(now) {
                        self.log.push(format!("        {l}"));
                    }
                }
                Msg::Stage(name) => job.progress.stage(name),
                Msg::StopWarning(w) => job.stop_warning = w,
                Msg::InfoText(t) => self.info.preview = t,
                Msg::Plugins(list) => {
                    self.process.available = list;
                    self.process.scanned = true;
                }
                Msg::Poly(f, fmt, rows) => {
                    self.poly.file = Some(f);
                    self.poly.format = fmt;
                    self.poly.channels = rows;
                }
                Msg::Disc(p) => self.cd.disc = Some(*p),
                Msg::DriveOffset(name, offset) => {
                    self.store.drive_offsets.insert(name.clone(), offset);
                    let _ = self.store.save();
                    if self.cd.offset_for == name {
                        self.cd.offset = offset;
                    }
                }
                Msg::WriteOffset(name, offset) => self.burn.suggested = Some((name, offset)),
                Msg::AddFiles(paths) => added = paths,
                Msg::ImportScan(scan) => {
                    self.dimport.ticked = vec![true; scan.shows.len()];
                    self.dimport.scan = Some(scan);
                }
                Msg::RipProblems(log) => self.cd.last_problems = Some(log),
                Msg::Checked(c) => self.verify.results.push(c),
                Msg::Divided(projects) => self.divided = Some(editor::Divided { projects }),
                Msg::Rendered(paths) => {
                    self.render.written.extend(paths.iter().filter_map(|p| std::fs::canonicalize(p).ok()))
                }
                Msg::Done { ok } => finished = Some(ok),
            }
        }
        if let Some(ok) = finished {
            let took = job.progress.elapsed(Instant::now());
            if took >= std::time::Duration::from_secs(2) {
                self.log.push(format!("        {}", job.progress.summary(Instant::now())));
            }
            self.status = format!("{}: {}", job.name, if ok { "done" } else { "finished with problems" });
            self.job = None;
            // Lengths and problems may have changed: files whose size or
            // time changed are read again, in the background.
            self.meta.request(self.files.iter().map(|f| f.path.clone()));
        }
        if !added.is_empty() {
            self.add_paths(added);
        }
    }
}

// ---------------------------------------------------------------- UI

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.background_pointer.filter(raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Plugins are loaded and called on this thread, within this frame.
        let _gl = glfix::Guard::new();
        if let Some(rx) = &self.main_tasks {
            while let Ok(task) = rx.try_recv() {
                task();
            }
        }
        self.poll_job();
        let ctx = ui.ctx().clone();
        self.poll_meta(&ctx);
        help::begin_frame(&ctx);
        self.appearance.apply(&ctx);
        self.settings.apply(&ctx);
        if let Some(line) = self.updates.poll(&ctx, &mut self.settings) {
            self.log.push(line);
        }
        typography::install(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect()
        });
        let (projects, dropped): (Vec<PathBuf>, Vec<PathBuf>) =
            dropped.into_iter().partition(|p| taper_core::util::has_ext(p, &[project::EXT]));
        // On the Upload tab, dropped pictures (phones' HEIC photos too) are
        // show photos; elsewhere, album art.
        let (photos, dropped): (Vec<PathBuf>, Vec<PathBuf>) = dropped.into_iter().partition(|p| {
            self.tab == Tab::Upload && taper_core::util::has_ext(p, taper_core::upload::photos::PHOTO_EXTENSIONS)
        });
        if !photos.is_empty() {
            self.add_upload_photos(photos);
        }
        // Dropped checksum files are checked at once, with the results in
        // Tools › Checksums and checks.
        let (sums, dropped): (Vec<PathBuf>, Vec<PathBuf>) = dropped
            .into_iter()
            .partition(|p| p.is_file() && taper_core::util::has_ext(p, taper_core::integrate::CHECKSUM_EXTENSIONS));
        if !sums.is_empty() {
            self.tab = Tab::Tools;
            self.open_section = Some("tools.verify".into());
            self.start_verify(&ctx, "Verify checksums", sums);
        }
        // On Tools, a dropped picture is Edit tags' album art; elsewhere,
        // dropped photos join Show info's (the first is the cover).
        let (pictures, dropped): (Vec<PathBuf>, Vec<PathBuf>) = dropped.into_iter().partition(|p| {
            if self.tab == Tab::Tools {
                art::is_image(p)
            } else {
                show_photos::is_photo(p)
            }
        });
        if self.tab == Tab::Tools {
            if let Some(p) = pictures.first() {
                self.drop_cover(p, &ctx);
            }
        } else if !pictures.is_empty() {
            self.add_show_photos(pictures);
        }
        if !dropped.is_empty() {
            self.add_paths(dropped);
        }
        if let Some(p) = projects.first() {
            self.open_project(p, ui.ctx());
        }

        // Cmd+1-6 (Ctrl+1-6 off a Mac) go to the tabs, in their order.
        let picked = ctx.input_mut(|i| {
            Tab::ALL.iter().zip(TAB_KEYS).find_map(|(&t, k)| i.consume_key(egui::Modifiers::COMMAND, k).then_some(t))
        });
        if let Some(t) = picked {
            self.tab = t;
        }

        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for t in Tab::ALL {
                    if t == Tab::Tools {
                        // Tools isn't a step: it stands apart.
                        ui.separator();
                    }
                    // The tab you're on is in bold as well as highlighted.
                    let text = if self.tab == t { typography::bold(t.label()) } else { egui::RichText::new(t.label()) };
                    ui.selectable_value(&mut self.tab, t, text).help(t.help_key());
                }
                // The project buttons, Theme and Help sit at the right end.
                // In a window too narrow for them beside the tabs they wrap
                // to a row of their own, as a toolbar does, rather than
                // being drawn over the last tabs. Their width is last
                // frame's, kept in egui's memory.
                let right_id = ui.scope_id().with("tab-bar-right");
                let right_w = ui.data(|d| d.get_temp::<f32>(right_id)).unwrap_or(0.0);
                if ui.available_size_before_wrap().x < right_w {
                    ui.end_row();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button("Help", |ui| {
                        let guide = if cfg!(target_os = "macos") { "Cmd+?" } else { "F1" };
                        if ui.add(egui::Button::new("TaperBench guide").shortcut_text(guide)).help("app.help").clicked()
                        {
                            help::open(&ctx, self.tab.help_key());
                        }
                        if ui.button("Keyboard shortcuts").help("app.keyboard").clicked() {
                            help::open(&ctx, "app.keyboard");
                        }
                        if ui.button("Report a problem").help("about.issues").clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues")));
                        }
                        ui.separator();
                        if ui.button("About TaperBench").help("app.about").clicked() {
                            self.about.open = true;
                        }
                    })
                    .response
                    .help("app.help_menu");
                    self.appearance.button(ui).help("app.theme");
                    let key = if cfg!(target_os = "macos") { "Cmd+," } else { "Ctrl+," };
                    if ui
                        .selectable_label(self.settings.open, "Settings")
                        .on_hover_text(key)
                        .help("app.settings")
                        .clicked()
                    {
                        self.settings.open = !self.settings.open;
                    }
                    ui.separator();
                    if ui.button("Save project as…").help("project.save_as").clicked() {
                        self.save_project_as();
                    }
                    if ui.button("Save project").help("project.save").clicked() {
                        self.save_project();
                    }
                    if ui.button("Open project…").help("project.open").clicked() {
                        self.open_project_dialog(&ctx);
                    }
                    if let Some(p) = &self.project_path {
                        ui.weak(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                            .on_hover_text(p.display().to_string());
                    }
                    let w = ui.min_rect().width() + ui.spacing().item_spacing.x;
                    ui.data_mut(|d| d.insert_temp(right_id, w));
                });
            });
        });

        self.updates.notice_bar(ui, &mut self.settings);
        self.status_bar(ui, &ctx);
        let mut layout = std::mem::take(&mut self.layout);
        layout.show(ui, &panes::LOG, |ui| {
            egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
                for l in &self.log {
                    // The pre-render check's ERROR:, WARNING: and TIP: lines
                    // in red, amber and blue; failures in red.
                    let color = if let Some(c) = precheck::line_color(ui, l) {
                        c
                    } else if ["FAILED", "LOSSY?", "DAMAGED", "MISMATCH", "MISSING"].iter().any(|w| l.starts_with(w)) {
                        crate::theme::error(ui)
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.label(egui::RichText::new(l).monospace().color(color));
                }
            });
        });
        self.layout = layout;

        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Files => self.files_tab(ui, &ctx),
            Tab::Editor => self.editor_tab(ui, &ctx),
            Tab::Render => self.render_tab(ui, &ctx),
            Tab::Upload => self.upload_tab(ui, &ctx),
            Tab::Show => self.show_tab(ui, &ctx),
            Tab::Tools => self.tools_tab(ui, &ctx),
        });
        self.sync_plugin_windows();
        if cfg!(target_os = "linux") && !self.process.windows.is_empty() {
            // Linux plugins draw and animate (meters) from timers TaperBench
            // runs for them each frame (see taper_core's plugin windows).
            ctx.request_repaint_after(std::time::Duration::from_millis(15));
        }
        self.fx_window(&ctx);
        if let Some(job) = &mut self.job {
            progress::window(&ctx, job);
        }
        about::window(&ctx, &mut self.about);
        self.precheck_window(&ctx);
        let current = || settings::NewProject {
            render: taper_core::project::RenderSettings::from(&self.render),
            arrange: self.arrange,
        };
        self.settings.window(&ctx, &mut self.appearance, &mut self.updates, current);
        self.layout.track_window(&ctx);
        self.layout.save_if_changed();
        help::end_frame(&ctx, self.tab.help_key());
        theme::focus_ring(&ctx);
    }

    /// Quitting with plugins loaded: end the process here, once eframe has
    /// saved. Tearing down normally frees plugins while playback threads
    /// still hand theirs to a main thread that has stopped taking work,
    /// which crashed TaperBench on quit (and some plugins crash in their own
    /// clean-up code anyway).
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if taper_core::plugins::any_loaded() {
            taper_core::plugins::exit_now(0);
        }
    }
}

fn pick_dir_button(ui: &mut egui::Ui, label: &str, key: &str, slot: &mut Option<PathBuf>) {
    pick_dir_button_or(ui, label, key, slot, "next to each file");
}

/// [`pick_dir_button`], saying `default` while no folder is chosen.
fn pick_dir_button_or(ui: &mut egui::Ui, label: &str, key: &str, slot: &mut Option<PathBuf>, default: &str) {
    ui.horizontal(|ui| {
        ui.label(label).help(key);
        let text = slot.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| default.into());
        ui.monospace(text);
        if ui.button("Choose…").help(key).clicked() {
            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                *slot = Some(d);
            }
        }
        if slot.is_some() && ui.button("Reset").clicked() {
            *slot = None;
        }
    });
}

/// Common sample rates.
const RATES: &[u32] = &[22050, 32000, 44100, 48000, 88200, 96000, 176400, 192000];

/// A sample rate picker. With `allow_same`, an empty value means "same as the input".
fn rate_combo(ui: &mut egui::Ui, id: &str, v: &mut String, allow_same: bool) -> egui::Response {
    let shown = if v.trim().is_empty() { "same".to_string() } else { format!("{} Hz", v.trim()) };
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            if allow_same {
                ui.selectable_value(v, String::new(), "same");
            }
            for r in RATES {
                ui.selectable_value(v, r.to_string(), format!("{r} Hz"));
            }
        })
        .response
}

/// A labelled one-line text box in a grid, with the tooltip `key` on both.
fn field(ui: &mut egui::Ui, label: &str, key: &str, v: &mut String) {
    let l = ui.label(label).help(key);
    ui.add(egui::TextEdit::singleline(v).desired_width(f32::INFINITY)).labelled_by(l.id).help(key);
    ui.end_row();
}

/// A one-line box for a list, shown joined with `sep` and split on commas
/// and semicolons. While it's being typed in, the text is kept as typed
/// (in egui's memory), so a space or comma at the end isn't tidied away
/// before the next word; the list follows each change.
fn list_edit(
    ui: &mut egui::Ui,
    id: &str,
    items: &mut Vec<String>,
    sep: &str,
    hint: &str,
    width: f32,
) -> egui::Response {
    let id = ui.make_persistent_id(id);
    let joined = items.join(sep);
    let typing = ui.memory(|m| m.has_focus(id));
    let mut text = if typing { ui.data(|d| d.get_temp::<String>(id)).unwrap_or(joined) } else { joined };
    let r = ui.add(egui::TextEdit::singleline(&mut text).id(id).hint_text(hint).desired_width(width));
    if r.changed() {
        *items = split_list(&text);
    }
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    r
}

/// The items of a comma- or semicolon-separated list, trimmed, empty ones left out.
fn split_list(text: &str) -> Vec<String> {
    text.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect()
}

fn opt(v: &str) -> Option<String> {
    let t = v.trim();
    (!t.is_empty()).then(|| t.to_string())
}

impl App {
    fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// The Files list grouped into recordings: a file that stopped at the
    /// size limit (just under a split size recorders use) joined with the next (worked out when the list changes).
    fn file_groups(&mut self) -> Vec<Vec<PathBuf>> {
        let files: Vec<PathBuf> = self.lossless_targets();
        if self.groups.0 != files || self.groups.2 != self.meta_gen {
            let groups = self.group_parts(&files);
            self.groups = (files, groups, self.meta_gen);
        }
        self.groups.1.clone()
    }

    /// [`taper_core::layout::group_parts`] from the details read in the
    /// background, without opening the files here. Files whose details
    /// haven't come yet stand alone.
    fn group_parts(&self, files: &[PathBuf]) -> Vec<Vec<PathBuf>> {
        taper_core::layout::group_parts_by(files, |p| {
            let m = self.files.iter().find(|f| f.path == p)?.meta.as_ref()?;
            Some((m.format?, m.size))
        })
    }

    /// The recording the Files tab's files make, arranged as chosen there.
    fn recording_from_files(&mut self) -> editor::Recording {
        let files = self.lossless_targets();
        let layout = match self.arrange {
            Arrange::Auto => self.file_groups(),
            Arrange::OneTrack if files.is_empty() => Vec::new(),
            Arrange::OneTrack => vec![files],
            Arrange::Separate => files.into_iter().map(|f| vec![f]).collect(),
        };
        editor::Recording { layout, channels: None }
    }

    fn files_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.files.is_empty() {
            let mut layout = std::mem::take(&mut self.layout);
            layout.show(ui, &panes::FILES_RECORDING, |ui| {
                egui::ScrollArea::vertical().id_salt("files-bottom").auto_shrink(false).show(ui, |ui| {
                    self.recording_section(ui, ctx);
                    if !self.polywav_files().is_empty() {
                        ui.separator();
                        self.polywav_panel(ui, ctx);
                    }
                });
            });
            self.layout = layout;
        }
        ui.horizontal(|ui| {
            if ui.button("Add files…").help("files.add_files").clicked() {
                if let Some(v) = rfd::FileDialog::new().pick_files() {
                    self.add_paths(v);
                }
            }
            if ui.button("Add folder…").help("files.add_folder").clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.add_paths(vec![d]);
                }
            }
            if ui.button("Remove selected").help("files.remove_selected").clicked() {
                self.files.retain(|f| !f.selected);
                self.files_removed();
            }
            if ui.button("Clear").help("files.clear").clicked() {
                self.files.clear();
                self.files_removed();
            }
            if ui.button("Sort by name").help("files.sort").clicked() {
                let mut paths: Vec<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
                natural_sort_paths(&mut paths);
                self.files.sort_by_key(|f| paths.iter().position(|p| *p == f.path));
            }
        });
        ui.label("Drop files or folders anywhere in the window. Actions use the selected files, or all files when none are selected.");
        ui.separator();
        if self.files.is_empty() {
            ui.centered_and_justified(|ui| ui.heading("Drop audio files or folders here"));
            return;
        }
        egui_extras::TableBuilder::new(ui)
            .id_salt("files-table")
            .striped(true)
            .column(egui_extras::Column::auto())
            .column(egui_extras::Column::remainder().at_least(240.0))
            .column(egui_extras::Column::auto().at_least(220.0))
            .column(egui_extras::Column::auto().at_least(100.0))
            .header(20.0, |mut h| {
                h.col(|_| {});
                h.col(|ui| {
                    ui.strong("File");
                });
                h.col(|ui| {
                    ui.strong("Length / format").help("files.length");
                });
                h.col(|ui| {
                    ui.strong("Problems").help("files.problems");
                });
            })
            .body(|mut body| {
                for f in &mut self.files {
                    body.row(20.0, |mut row| {
                        row.col(|ui| {
                            let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            ui.checkbox(&mut f.selected, "")
                                .accessible_name(format!("Select {name}"))
                                .help("files.select");
                        });
                        row.col(|ui| {
                            ui.label(f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                                .on_hover_text(f.path.display().to_string());
                        });
                        let (summary, problems) = match &f.meta {
                            Some(m) => (m.summary.as_str(), m.problems.as_str()),
                            None => ("reading…", ""),
                        };
                        row.col(|ui| {
                            ui.monospace(summary);
                        });
                        row.col(|ui| {
                            ui.colored_label(crate::theme::warn(ui), problems);
                        });
                    });
                }
            });
    }

    /// Files tab: how the files become one recording, and opening it in the Editor.
    fn recording_section(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        help::section(ui, "Recording", "files.recording");
        let groups = self.file_groups();
        let n = self.lossless_targets().len();
        let joined: Vec<&Vec<PathBuf>> = groups.iter().filter(|g| g.len() > 1).collect();
        if !joined.is_empty() {
            for g in &joined {
                ui.label(format!(
                    "These look like one recording that the recorder split at its size limit: {}",
                    taper_core::layout::describe_track(g)
                ));
            }
        }
        if n > 1 {
            ui.radio_value(
                &mut self.arrange,
                Arrange::Auto,
                "Join only the files the recorder split at the size limit; anything else gets its own track",
            )
            .help("files.arrange");
            ui.radio_value(
                &mut self.arrange,
                Arrange::OneTrack,
                "Put all the files on one track, end to end, in list order",
            )
            .help("files.arrange");
            ui.radio_value(
                &mut self.arrange,
                Arrange::Separate,
                "Give each file its own track (played side by side, like separate mics)",
            )
            .help("files.arrange");
            ui.weak("You can change this later in the Editor: drag a file onto another track to join it on the end.");
        }
        ui.horizontal(|ui| {
            let label =
                if n == 1 { "Open in the Editor".to_string() } else { format!("Open these {n} files in the Editor") };
            if ui.add_enabled(n > 0, egui::Button::new(label)).help("files.open_in_editor").clicked() {
                let rec = self.recording_from_files();
                self.editor.set_recording(rec);
                self.tab = Tab::Editor;
            }
            ui.weak(
                "Uses the ticked files, or all of them, in list order (Sort by name puts recorder parts in order).",
            );
        });
        if self.files.iter().any(|f| f.is_dsd()) {
            ui.label(
                "DSD files (.dsf, .dff, .wsd) can't be edited: convert them to PCM first in Tools › Convert, \
                 then open the converted copies.",
            )
            .help("files.dsd");
        }
        if self.files.iter().any(|f| f.lossy().is_some()) {
            ui.label(
                "Lossy files (MP3, AAC, Ogg, Opus, and WAVs decoded from them) can't be edited, rendered or \
                 uploaded: Tools › Convert makes other lossy copies of them, or a WAV to listen to.",
            )
            .help("files.lossy");
        }
    }

    fn spec(&self) -> OutputSpec {
        let mut spec = OutputSpec {
            format: self.convert.format,
            dir: self.convert.out_dir.clone(),
            overwrite: self.convert.overwrite,
            ..Default::default()
        };
        spec.write.flac.level = self.convert.flac_level;
        spec.write.lossy.mp3 = self.convert.mp3.parse::<Mp3Mode>().unwrap_or(Mp3Mode::Vbr(0));
        spec.write.lossy.vorbis_quality = self.convert.vorbis_q;
        spec.write.lossy.opus_kbps = self.convert.opus_kbps;
        spec.write.lossy.aac_kbps = self.convert.aac_kbps;
        spec.source.dsd.rate = self.convert.dsd_rate;
        spec
    }

    fn convert_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label("Copies of the Files tab's files in another format: say FLAC you made earlier to MP3 for a phone.");
        let dsd = self.converting_dsd();
        let lossy = self.converting_lossy();
        // Why Convert's files can't become a format, if they can't (the
        // rules in audio::Source::conversion_problem).
        let problem = |f: OutputFormat| -> Option<String> {
            if let Some(why) = f.unavailable() {
                return Some(why.into());
            }
            if let Some(k) = &lossy {
                if let Some(p) = audio::Source::Listening(k.clone()).conversion_problem(f) {
                    return Some(format!("{p}. Untick the lossy files to convert the others."));
                }
            }
            if dsd && f.is_lossy() {
                return Some(
                    "DSD converts to lossless formats only: convert it to FLAC first, then make listening copies \
                     from the FLAC. Untick the DSD files to convert the others."
                        .into(),
                );
            }
            None
        };
        let current_problem = problem(self.convert.format);
        let c = &mut self.convert;
        egui::Grid::new("convert").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            let l = ui.label("Output format").help("convert.format");
            egui::ComboBox::from_id_salt("fmt")
                .selected_text(c.format.label())
                .show_ui(ui, |ui| {
                    for f in taper_core::project::FORMATS {
                        match problem(f) {
                            None => {
                                ui.selectable_value(&mut c.format, f, f.label());
                            }
                            Some(why) => {
                                ui.add_enabled(false, egui::Button::selectable(c.format == f, f.label()))
                                    .on_disabled_hover_text(why);
                            }
                        }
                    }
                })
                .response
                .labelled_by(l.id)
                .help("convert.format");
            ui.end_row();
            match c.format {
                OutputFormat::Flac => {
                    let l = ui.label("FLAC level").help("convert.flac_level");
                    ui.add(egui::Slider::new(&mut c.flac_level, 0..=8)).labelled_by(l.id).help("convert.flac_level");
                    ui.end_row();
                }
                OutputFormat::Mp3 => {
                    let l = ui.label("MP3 mode").help("convert.mp3");
                    egui::ComboBox::from_id_salt("mp3")
                        .selected_text(c.mp3.clone())
                        .show_ui(ui, |ui| {
                            for m in ["V0", "V1", "V2", "V3", "V4", "V5", "320", "256", "192", "128"] {
                                ui.selectable_value(&mut c.mp3, m.to_string(), m);
                            }
                        })
                        .response
                        .labelled_by(l.id)
                        .help("convert.mp3");
                    ui.end_row();
                }
                OutputFormat::Ogg => {
                    let l = ui.label("Vorbis quality").help("convert.vorbis");
                    ui.add(egui::Slider::new(&mut c.vorbis_q, -1.0..=10.0).step_by(0.5))
                        .labelled_by(l.id)
                        .help("convert.vorbis");
                    ui.end_row();
                }
                OutputFormat::Opus => {
                    let l = ui.label("Opus kbps").help("convert.opus");
                    ui.add(egui::Slider::new(&mut c.opus_kbps, 32..=510)).labelled_by(l.id).help("convert.opus");
                    ui.end_row();
                }
                OutputFormat::Aac => {
                    ui.label("AAC kbps").help("convert.aac");
                    render_tab::aac_combo(ui, "aac", &mut c.aac_kbps);
                    ui.end_row();
                }
                _ => {}
            }
            if dsd {
                let l = ui.label("DSD becomes").help("convert.dsd_rate");
                let name = |r: Option<u32>| match r {
                    None => "24-bit PCM at the usual rate",
                    Some(88200) => "24-bit PCM, 88.2 kHz",
                    _ => "24-bit PCM, 176.4 kHz",
                };
                egui::ComboBox::from_id_salt("dsd_rate")
                    .selected_text(name(c.dsd_rate))
                    .show_ui(ui, |ui| {
                        for r in [None, Some(88200), Some(176400)] {
                            ui.selectable_value(&mut c.dsd_rate, r, name(r));
                        }
                    })
                    .response
                    .labelled_by(l.id)
                    .help("convert.dsd_rate");
                ui.end_row();
            }
            ui.label("Checksums").help("convert.md5");
            ui.horizontal(|ui| {
                // .ffp is FLAC's own: hidden for other formats, keeping its tick.
                if c.format == OutputFormat::Flac {
                    ui.checkbox(&mut c.ffp, ".ffp").help("convert.ffp");
                }
                ui.checkbox(&mut c.md5, ".md5").help("convert.md5");
            });
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut c.overwrite, "Replace existing files").help("convert.overwrite");
            ui.end_row();
        });
        pick_dir_button(ui, "Output folder:", "convert.out_dir", &mut self.convert.out_dir);
        ui.add_space(8.0);
        let files = self.convert_targets();
        if let Some(why) = &current_problem {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        if ui
            .add_enabled(
                !self.busy() && !files.is_empty() && current_problem.is_none(),
                egui::Button::new(match files.len() {
                    1 => "Convert 1 file".to_string(),
                    n => format!("Convert {n} files"),
                }),
            )
            .help("convert.run")
            .clicked()
        {
            let spec = self.spec();
            let (ffp, md5) = (self.convert.ffp && spec.format == OutputFormat::Flac, self.convert.md5);
            self.start(ctx, "Convert", move |r| {
                let pairs: Vec<(&[PathBuf], PathBuf)> =
                    files.iter().map(|f| (std::slice::from_ref(f), spec.convert_path(f))).collect();
                if let Err(e) = taper_core::util::check_batch_outputs(&pairs) {
                    r.line(format!("FAILED  {e}"));
                    return false;
                }
                let mut written = Vec::new();
                let ok = each(&r, &files, |f| {
                    let dest = spec.convert_path(f);
                    ops::convert(f, &dest, &spec).map_err(s)?;
                    if spec.format.holds_tags() && !matches!(spec.format, OutputFormat::Wav | OutputFormat::Aiff) {
                        let _ = tags::copy(f, &dest);
                    }
                    written.push(dest.clone());
                    Ok(format!("-> {}", dest.display()))
                });
                write_folder_checksums(&r, &written, ffp, md5) && ok
            });
        }
    }

    fn verify_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let files = self.lossless_targets();
        // Test takes DSD too: it checks the file is complete.
        let testable = self.test_targets();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.busy() && !testable.is_empty(), egui::Button::new("Test files (decode + MD5)"))
                .help("verify.test")
                .clicked()
            {
                let files = testable.clone();
                self.start(ctx, "Test", move |r| rightclick::test_files(&r, &files));
            }
            if ui
                .add_enabled(!self.busy() && !files.is_empty(), egui::Button::new("Check for lossy source"))
                .help("verify.lossy")
                .clicked()
            {
                let files = files.clone();
                self.start(ctx, "Lossy check", move |r| {
                    let mut ok = true;
                    for (i, f) in files.iter().enumerate() {
                        match taper_core::spectrum::analyze(f) {
                            Ok(rep) => {
                                let k = rep.cutoff_hz / 1000.0;
                                if rep.verdict == taper_core::spectrum::Verdict::BrickWall {
                                    ok = false;
                                    r.line(format!(
                                        "LOSSY?  {}: brick-wall cutoff at {k:.1} kHz, typical of {}",
                                        f.display(),
                                        rep.likely_source().unwrap_or("lossy encoding")
                                    ));
                                } else {
                                    r.line(format!(
                                        "OK      {}: content to {k:.1} kHz ({:?})",
                                        f.display(),
                                        rep.verdict
                                    ));
                                }
                            }
                            Err(e) => r.line(format!("FAILED  {}: {e}", f.display())),
                        }
                        r.files(i + 1, files.len());
                    }
                    ok
                });
            }
        });
        ui.separator();
        // Making checksum files and checking against them are separate
        // rows: the kind chosen here is only for Create (checking reads the
        // kind from each file's extension).
        ui.label(egui::RichText::new("Make checksum files").strong()).help("verify.create");
        ui.horizontal_wrapped(|ui| {
            ui.label("Kind:").help("verify.kind");
            for k in [ChecksumKind::Ffp, ChecksumKind::Md5, ChecksumKind::St5, ChecksumKind::Sfv] {
                ui.selectable_value(&mut self.checksum_kind, k, format!("{k:?}").to_lowercase()).help("verify.kind");
            }
            if ui
                .add_enabled(!self.busy() && !files.is_empty(), egui::Button::new("Create, one per folder"))
                .help("verify.create")
                .clicked()
            {
                let (files, kind) = (files.clone(), self.checksum_kind);
                self.start(ctx, "Checksums", move |r| write_folder_checksums_kind(&r, &files, kind));
            }
        });
        ui.separator();
        self.verify_files_ui(ui, ctx, &files);
    }

    fn fix_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label("For CD-quality tracks that play back to back. The files are joined in list order and re-split on CD sector boundaries, like shntool fix.");
        ui.horizontal(|ui| {
            ui.label("Move breaks:").help("fix.shift");
            ui.selectable_value(&mut self.fix_shift, BreakShift::Backward, "backward (default)").help("fix.shift");
            ui.selectable_value(&mut self.fix_shift, BreakShift::Forward, "forward").help("fix.shift");
            ui.selectable_value(&mut self.fix_shift, BreakShift::Nearest, "nearest").help("fix.shift");
        });
        pick_dir_button(ui, "Output folder:", "fix.out_dir", &mut self.fix_dir);
        let files = self.lossless_targets();
        let opts = FixOptions { shift: self.fix_shift, ..Default::default() };
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy() && !files.is_empty(), egui::Button::new("Check")).help("fix.check").clicked()
            {
                let (files, opts) = (files.clone(), opts.clone());
                self.start(ctx, "SBE check", move |r| match ops::plan_fix(&files, &opts) {
                    Ok(plan) => {
                        let n = plan.iter().filter(|p| p.changed).count();
                        for p in &plan {
                            r.line(format!("{}  {}", if p.changed { "SBE    " } else { "OK     " }, p.input.display()));
                        }
                        r.line(format!("{n} of {} files need fixing", plan.len()));
                        n == 0
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                });
            }
            let can_fix = self.fix_dir.is_some();
            if ui
                .add_enabled(!self.busy() && !files.is_empty() && can_fix, egui::Button::new("Fix"))
                .help("fix.fix")
                .on_disabled_hover_text("Choose an output folder first")
                .clicked()
            {
                let spec = OutputSpec { format: self.convert.format, dir: self.fix_dir.clone(), ..Default::default() };
                let spec =
                    if spec.format.is_lossy() { OutputSpec { format: OutputFormat::Flac, ..spec } } else { spec };
                // The originals are never replaced here (the guide promises
                // it): an output folder that is the files' own folder, with
                // the same format, would write over them.
                let originals = files.iter().find(|f| ops::same_path(&spec.path_for(f, &opts.suffix), f)).cloned();
                self.start(ctx, "Fix SBEs", move |r| match originals {
                    Some(f) => {
                        r.line(format!(
                            "FAILED  this would replace {}: choose an output folder other than the files' own",
                            f.display()
                        ));
                        false
                    }
                    None => match ops::fix(&files, &opts, &spec) {
                        Ok(done) => {
                            for (p, out) in done {
                                match out {
                                    Some(o) => r.line(format!("FIXED   {} -> {}", p.input.display(), o.display())),
                                    None => r.line(format!("OK      {} (unchanged)", p.input.display())),
                                }
                            }
                            true
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    },
                });
            }
        });
    }

    fn tags_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Fill in the fields to write; empty fields are left as they are (unless \"Replace all tags\" is ticked).",
        );
        if ui.button("Load from first file").help("tags.load").clicked() {
            if let Some(f) = self.targets().first() {
                if let Ok(t) = tags::read(f) {
                    let g = |o: &Option<String>| o.clone().unwrap_or_default();
                    let x =
                        |k: &str| t.extra.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone()).unwrap_or_default();
                    self.tags = TagState {
                        artist: g(&t.artist),
                        album: g(&t.album),
                        date: g(&t.date),
                        genre: g(&t.genre),
                        venue: x("VENUE"),
                        location: x("LOCATION"),
                        source: x("SOURCE"),
                        lineage: x("LINEAGE"),
                        taper: x("TAPER"),
                        comment: g(&t.comment),
                        ..std::mem::replace(&mut self.tags, empty_tags())
                    };
                }
            }
        }
        let files: Vec<PathBuf> = self.targets().into_iter().filter(|p| tags::supported(p)).collect();
        let busy = self.busy();
        let t = &mut self.tags;
        egui::Grid::new("tags").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            field(ui, "Artist", "tags.artist", &mut t.artist);
            field(ui, "Album", "tags.album", &mut t.album);
            field(ui, "Date", "tags.date", &mut t.date);
            field(ui, "Genre", "tags.genre", &mut t.genre);
            field(ui, "Venue", "tags.venue", &mut t.venue);
            field(ui, "Location", "tags.location", &mut t.location);
            field(ui, "Source", "tags.source", &mut t.source);
            field(ui, "Lineage", "tags.lineage", &mut t.lineage);
            field(ui, "Taper", "tags.taper", &mut t.taper);
            field(ui, "Comment", "tags.comment", &mut t.comment);
            ui.label("Album art").help("tags.cover");
            if let Some(e) = art::spot(ui, &mut t.cover, "tags.cover") {
                self.status = format!("Not used as album art: {e}");
            }
            ui.end_row();
        });
        ui.checkbox(&mut t.number, "Number tracks 1..N in list order").help("tags.number");
        ui.checkbox(&mut t.clear, "Replace all tags (remove fields left empty)").help("tags.clear");
        if ui
            .add_enabled(!busy && !files.is_empty(), egui::Button::new(format!("Write tags to {} files", files.len())))
            .help("tags.write")
            .clicked()
        {
            let mut base = TagSet {
                artist: opt(&t.artist),
                album: opt(&t.album),
                date: opt(&t.date),
                genre: opt(&t.genre),
                comment: opt(&t.comment),
                ..Default::default()
            };
            for (k, v) in [
                ("VENUE", &t.venue),
                ("LOCATION", &t.location),
                ("SOURCE", &t.source),
                ("LINEAGE", &t.lineage),
                ("TAPER", &t.taper),
            ] {
                if let Some(v) = opt(v) {
                    base.extra.push((k.into(), v));
                }
            }
            let cover = t.cover.clone();
            let (number, mode) = (t.number, if t.clear { WriteMode::Replace } else { WriteMode::Merge });
            self.start(ctx, "Write tags", move |r| {
                if let Some(c) = &cover {
                    match tags::Cover::from_file(c) {
                        Ok(c) => base.cover = Some(c),
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            return false;
                        }
                    }
                }
                let n = files.len() as u32;
                let mut ok = true;
                for (i, f) in files.iter().enumerate() {
                    let mut t = base.clone();
                    if number {
                        t.track = Some(i as u32 + 1);
                        t.track_total = Some(n);
                    }
                    match tags::write(f, &t, mode) {
                        Ok(()) => r.line(format!("OK      {}", f.display())),
                        Err(e) => {
                            ok = false;
                            r.line(format!("FAILED  {}: {e}", f.display()));
                        }
                    }
                    r.files(i + 1, files.len());
                }
                ok
            });
        }
    }

    fn info_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label("Render writes the info file with the tracks. This makes one for a folder of tracks you already have, from the Show info tab's details.");
        pick_dir_button(ui, "Show folder:", "info.folder", &mut self.info.folder);
        ui.horizontal(|ui| {
            let l = ui.label("Profile:").help("info.profile");
            let current = self.selected_profile.clone().unwrap_or_else(|| "(none)".into());
            let before = self.selected_profile.clone();
            egui::ComboBox::from_id_salt("infoprof")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected_profile, None, "(none)");
                    for p in &self.store.profiles {
                        ui.selectable_value(&mut self.selected_profile, Some(p.name.clone()), &p.name);
                    }
                })
                .response
                .labelled_by(l.id)
                .help("info.profile");
            // The same choice as on Show info, so it brings the same things.
            if self.selected_profile != before {
                self.apply_profile_layout();
            }
        });
        let i = &mut self.info;
        ui.horizontal(|ui| {
            ui.checkbox(&mut i.use_setlist, "Look up the setlist online").help("info.setlist");
            ui.checkbox(&mut i.checksums, "Include checksum files").help("info.checksums");
            ui.checkbox(&mut i.write_tags, "Write titles and show details to tags").help("info.write_tags");
        });
        let folder = i.folder.clone();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.busy() && folder.is_some(), egui::Button::new("Generate preview"))
                .help("info.generate")
                .clicked()
            {
                let folder = folder.clone().unwrap();
                let profile = self.selected_profile.as_deref().and_then(|n| self.store.get(n)).cloned();
                let keys = taper_core::setlists::Keys::from_profile(profile.as_ref());
                let i = &self.info;
                let sh = &self.show;
                let setlist_url = opt(&sh.setlist_url);
                let (artist, date, venue, city, notes) =
                    (opt(&sh.artist), opt(&sh.date), opt(&sh.venue), opt(&sh.city), sh.notes.clone());
                let (use_setlist, checksums, write_tags) = (i.use_setlist, i.checksums, i.write_tags);
                self.start(ctx, "Info file", move |r| {
                    let files = match expand_inputs(std::slice::from_ref(&folder), AUDIO_EXTENSIONS, false) {
                        Ok(f) if !f.is_empty() => f,
                        _ => {
                            r.line("FAILED  no audio files in that folder");
                            return false;
                        }
                    };
                    let mut info = match infofile::gather(&files) {
                        Ok(i) => i,
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            return false;
                        }
                    };
                    if artist.is_some() {
                        info.artist = artist;
                    }
                    if venue.is_some() {
                        info.venue = venue;
                    }
                    if city.is_some() {
                        info.city = city;
                    }
                    if let Some(d) = date.as_deref().and_then(ShowDate::parse) {
                        info.date = Some(d);
                    }
                    info.notes.extend(notes.lines().filter(|l| !l.trim().is_empty()).map(str::to_string));
                    if let Some(p) = &profile {
                        info.apply_profile(p);
                    }
                    if use_setlist {
                        use taper_core::setlists;
                        let opts = setlists::Options { keys, ..Default::default() };
                        let found = match (&setlist_url, &info.artist, info.date) {
                            (Some(u), _, _) => setlists::from_url(&opts, u).map(|(s, r)| (Some(s), r)),
                            (None, Some(a), Some(d)) => setlists::lookup(&opts, a, d),
                            _ => {
                                r.line("Need an artist and date (or a setlist link) to look up the setlist");
                                Ok((None, Default::default()))
                            }
                        };
                        match found {
                            Ok((sl, report)) => {
                                for l in report.lines {
                                    r.line(format!("Setlist: {l}"));
                                }
                                match sl {
                                    Some(sl) => {
                                        if sl.guessed {
                                            r.line("Setlist read from a page TaperBench doesn't know: check it in the preview");
                                        }
                                        let site = sl.source.clone();
                                        let matched = info.apply_setlist(sl, false);
                                        r.line(if matched {
                                            format!("Setlist from {site} matched to the tracks")
                                        } else {
                                            format!("Setlist from {site} added separately (song and track counts differ)")
                                        });
                                    }
                                    None => r.line("No setlist found"),
                                }
                            }
                            Err(e) => r.line(format!("Setlist lookup failed: {e}")),
                        }
                    }
                    if checksums {
                        if let Ok(rd) = std::fs::read_dir(&folder) {
                            let mut found: Vec<PathBuf> = rd
                                .filter_map(|e| e.ok().map(|e| e.path()))
                                .filter(|p| taper_core::util::has_ext(p, &["ffp", "md5", "st5"]))
                                .collect();
                            natural_sort_paths(&mut found);
                            for p in found {
                                if let Ok(t) = taper_core::util::read_text_capped(&p, 16 << 20) {
                                    info.checksums
                                        .push((p.file_name().unwrap_or_default().to_string_lossy().into_owned(), t));
                                }
                            }
                        }
                    }
                    if write_tags {
                        for t in &info.tracks {
                            let set = TagSet {
                                title: t.title.clone(),
                                artist: info.artist.clone(),
                                date: info.date.map(|d| d.long()),
                                track: Some(t.track),
                                disc: t.disc,
                                extra: [("VENUE", &info.venue), ("LOCATION", &info.city)]
                                    .into_iter()
                                    .filter_map(|(k, v)| v.clone().map(|v| (k.to_string(), v)))
                                    .collect(),
                                ..Default::default()
                            };
                            if tags::supported(&t.path) {
                                if let Err(e) = tags::write(&t.path, &set, WriteMode::Merge) {
                                    r.line(format!("FAILED  tags for {}: {e}", t.path.display()));
                                }
                            }
                        }
                    }
                    r.send(Msg::InfoText(info.render()));
                    r.line("Preview ready; edit it below, then Save.");
                    true
                });
            }
            if ui
                .add_enabled(folder.is_some() && !self.info.preview.is_empty(), egui::Button::new("Save"))
                .help("info.save")
                .clicked()
            {
                let path = infofile::default_path(folder.as_ref().unwrap());
                match taper_core::util::write_file_replacing(&path, self.info.preview.as_bytes()) {
                    Ok(()) => self.status = format!("Saved {}", path.display()),
                    Err(e) => self.status = format!("Could not save {}: {e}", path.display()),
                }
            }
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.info.preview)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(16),
            )
            .accessible_name("Info file text")
            .help("info.text");
        });
    }

    fn tools_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        help::heading(ui, "Tools", "tab.tools");
        ui.label(
            "Quick one-off jobs on the Files tab's files (the ticked ones, or all), separate from the Editor and Render: \
             for example making MP3s from FLACs you made earlier, or checking a download's checksums.",
        );
        egui::ScrollArea::vertical().id_salt("tools").auto_shrink(false).show(ui, |ui| {
            let sections: [(&str, &str, ToolSection); 14] = [
                ("Convert", "tools.convert", App::convert_section),
                ("Checksums and checks", "tools.verify", App::verify_section),
                ("Fix sector boundary errors (SBEs)", "tools.fix", App::fix_section),
                ("Edit tags", "tools.tags", App::tags_section),
                ("Info file for a finished folder", "tools.info", App::info_section),
                ("ReplayGain, de-emphasis, resample, rename", "tools.misc", App::misc_section),
                ("Torrent", "tools.torrent_section", App::torrent_section),
                (
                    "shntool functions (len, info, join, split, cmp, cue, trim, pad, strip)",
                    "tools.shntool",
                    App::shntool_section,
                ),
                ("Right-click menus", "tools.menus", App::menus_section),
                ("Rip a CD", "tools.rip", App::rip_section),
                ("Burn a CD", "tools.burn", App::burn_section),
                ("Import from disc (CD-R, DVD, BD-R of files)", "tools.import", App::import_section),
                ("Download from archive.org", "tools.iadownload_section", App::ia_download_section),
                ("Print case inserts (CD, DVD, cassette and DAT J-cards)", "tools.inserts", App::inserts_section),
            ];
            let open = self.open_section.take();
            for (title, key, f) in sections {
                egui::CollapsingHeader::new(typography::section(title))
                    .id_salt(key)
                    .open((open.as_deref() == Some(key)).then_some(true))
                    .show(ui, |ui| f(self, ui, ctx))
                    .header_response
                    .help(key);
            }
        });
    }

    fn misc_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let files = self.lossless_targets();
        let busy = self.busy();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy && !files.is_empty(), egui::Button::new("ReplayGain (album per folder)"))
                .help("tools.replaygain")
                .clicked()
            {
                let files = files.clone();
                self.start(ctx, "ReplayGain", move |r| replaygain(&r, &files));
            }
            if ui
                .add_enabled(!busy && !files.is_empty(), egui::Button::new("De-emphasize"))
                .help("tools.deemph")
                .clicked()
            {
                let (files, spec) = (files.clone(), self.spec_like_input());
                self.start(ctx, "De-emphasis", move |r| {
                    each(&r, &files, |f| {
                        let spec = spec(f);
                        let dest = spec.path_for(f, "-deemph");
                        ops::deemphasize(f, &dest, &spec).map_err(s)?;
                        Ok(format!("-> {}", dest.display()))
                    })
                });
            }
            if ui
                .add_enabled(!busy && !files.is_empty(), egui::Button::new("Measure DC offset"))
                .help("tools.dc")
                .clicked()
            {
                let files = files.clone();
                self.start(ctx, "Measure DC offset", move |r| {
                    each(&r, &files, |f| {
                        let dc = taper_core::repair::measure_dc(f).map_err(s)?;
                        Ok(dc.iter().map(|&d| taper_core::repair::dc_percent(d)).collect::<Vec<_>>().join("  "))
                    })
                });
            }
            if ui
                .add_enabled(!busy && !files.is_empty(), egui::Button::new("Remove DC offset"))
                .help("tools.dc")
                .clicked()
            {
                let (files, spec) = (files.clone(), self.spec_like_input());
                self.start(ctx, "Remove DC offset", move |r| {
                    each(&r, &files, |f| {
                        let spec = spec(f);
                        let dest = spec.path_for(f, "-dc");
                        let dc = taper_core::repair::remove_dc(f, &dest, &spec).map_err(s)?;
                        let dc: Vec<String> = dc.iter().map(|&d| taper_core::repair::dc_percent(d)).collect();
                        Ok(format!("removed {} -> {}", dc.join("  "), dest.display()))
                    })
                });
            }
        });
        ui.horizontal(|ui| {
            let l = ui.label("Repair clicks at").help("tools.repair");
            ui.add(
                egui::TextEdit::singleline(&mut self.tools.repair_at)
                    .hint_text("1:23.450, 4:56.100+3")
                    .desired_width(200.0),
            )
            .labelled_by(l.id)
            .help("tools.repair");
            let spots = self.tools.repair_at.clone();
            if ui
                .add_enabled(!busy && !files.is_empty() && !spots.trim().is_empty(), egui::Button::new("Repair"))
                .help("tools.repair")
                .clicked()
            {
                let (files, spec) = (files.clone(), self.spec_like_input());
                self.start(ctx, "Repair clicks", move |r| {
                    each(&r, &files, |f| {
                        use taper_core::repair::{self, Spot, SpotResult};
                        let rate = audio::open(f).map_err(s)?.format().sample_rate;
                        let spots = spots
                            .split(',')
                            .filter(|a| !a.trim().is_empty())
                            .map(|a| {
                                let (t, ms) = a.split_once('+').unwrap_or((a, "2"));
                                let start = repair::parse_time(t, rate).ok_or(format!("bad time {:?}", t.trim()))?;
                                let ms: f64 = ms.trim().trim_end_matches("ms").parse().map_err(|_| "bad length")?;
                                Ok(Spot { start, frames: ((ms / 1000.0 * rate as f64).round() as u64).max(1) })
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        let spec = spec(f);
                        let dest = spec.path_for(f, "-repaired");
                        let done = repair::repair_file(f, &dest, &spec, &spots).map_err(s)?;
                        let what: Vec<String> = done
                            .iter()
                            .map(|x| match x {
                                SpotResult::Repaired(p) => format!("repaired {}", repair::describe_spot(p, rate)),
                                SpotResult::TooLong(p) => {
                                    format!("NOT repaired {}: too long", repair::describe_spot(p, rate))
                                }
                            })
                            .collect();
                        Ok(format!("{} -> {}", what.join(", "), dest.display()))
                    })
                });
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            let l = ui.label("Resample to").help("tools.resample");
            rate_combo(ui, "tools-rate", &mut self.tools.rate, false).labelled_by(l.id).help("tools.rate");
            let l = ui.label("at");
            egui::ComboBox::from_id_salt("bits")
                .selected_text(render_tab::bits_label(&self.tools.bits))
                .show_ui(ui, |ui| {
                    for b in render_tab::BIT_DEPTHS {
                        ui.selectable_value(&mut self.tools.bits, b.to_string(), render_tab::bits_label(b));
                    }
                })
                .response
                .labelled_by(l.id)
                .help("tools.bits");
            if ui
                .add_enabled(!busy && !files.is_empty(), egui::Button::new("Resample"))
                .help("tools.resample")
                .clicked()
            {
                let rate = self.tools.rate.trim().parse::<u32>().ok();
                let bits = self.tools.bits.parse::<ops::SampleFormat>().ok();
                let (files, spec) = (files.clone(), self.spec_like_input());
                self.start(ctx, "Resample", move |r| {
                    each(&r, &files, |f| {
                        let spec = spec(f);
                        let dest = spec.path_for(f, "-resampled");
                        ops::resample(f, &dest, rate, bits, &spec).map_err(s)?;
                        Ok(format!("-> {}", dest.display()))
                    })
                });
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            let l = ui.label("Rename pattern").help("tools.rename_pattern");
            ui.add(egui::TextEdit::singleline(&mut self.tools.rename_pattern).desired_width(240.0))
                .labelled_by(l.id)
                .help("tools.rename_pattern");
            if ui
                .add_enabled(!busy && !self.files.is_empty(), egui::Button::new("Rename"))
                .help("tools.rename")
                .clicked()
            {
                match ops::rename_plan(&self.targets(), &self.tools.rename_pattern).and_then(|plan| {
                    ops::rename_apply(&plan)?;
                    Ok(plan)
                }) {
                    Ok(plan) => {
                        for (old, new) in plan {
                            self.log.push(format!("{} -> {}", old.display(), new.display()));
                            if let Some(f) = self.files.iter_mut().find(|f| f.path == old) {
                                f.path = new.clone();
                                f.meta = None;
                                self.meta.request([new]);
                            }
                        }
                    }
                    Err(e) => self.log.push(format!("FAILED  rename: {e}")),
                }
            }
        });
        ui.label("Tokens: %a artist, %b album, %t title, %n track, %d disc, %y date, %i position, %f current name");
    }

    fn torrent_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy();
        let l = ui
            .horizontal(|ui| {
                let l = ui.label("Torrent trackers (one per line)").help("tools.trackers");
                ui.checkbox(&mut self.tools.private, "private").help("tools.private");
                l
            })
            .inner;
        ui.add(egui::TextEdit::multiline(&mut self.tools.trackers).desired_rows(2).desired_width(f32::INFINITY))
            .labelled_by(l.id)
            .help("tools.trackers");
        if ui.add_enabled(!busy, egui::Button::new("Create torrent of a folder…")).help("tools.torrent").clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                self.start_torrent(dir, ctx);
            }
        }
    }

    /// Make a .torrent of `dir` in the background, saved next to it, with
    /// the trackers and "private" setting from Tools.
    pub(crate) fn start_torrent(&mut self, dir: PathBuf, ctx: &egui::Context) {
        let opts = taper_core::torrent::CreateOptions {
            trackers: self.tools.trackers.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(),
            private: self.tools.private,
            comment: None,
            source: None,
            piece_length: None,
            creation_date: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_secs() as i64),
        };
        self.start(ctx, "Torrent", move |r| {
            let out = dir.with_extension("torrent");
            match taper_core::torrent::create(&dir, &opts, |d, t| r.bytes(d, t))
                .and_then(|b| taper_core::util::write_file_replacing(&out, &b))
            {
                Ok(()) => {
                    r.line(format!("OK      wrote {}", out.display()));
                    true
                }
                Err(e) => {
                    r.line(format!("FAILED  {e}"));
                    false
                }
            }
        });
    }

    /// Output spec that keeps each input's own format.
    fn spec_like_input(&self) -> impl Fn(&Path) -> OutputSpec + Send + 'static {
        let base = self.spec();
        move |f: &Path| {
            let format = audio::detect(f).map_or(OutputFormat::Flac, |k| k.output_format());
            OutputSpec { format, ..base.clone() }
        }
    }
}

fn empty_tags() -> TagState {
    TagState {
        artist: String::new(),
        album: String::new(),
        date: String::new(),
        genre: String::new(),
        venue: String::new(),
        location: String::new(),
        source: String::new(),
        lineage: String::new(),
        taper: String::new(),
        comment: String::new(),
        number: false,
        cover: None,
        clear: false,
    }
}

/// The names of the `new` files that a file in `listed` already has
/// (letter case aside, as macOS and Windows compare names), in order.
fn same_names(listed: &[PathBuf], new: &[PathBuf]) -> Vec<String> {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let mut out: Vec<String> = Vec::new();
    for (k, p) in new.iter().enumerate() {
        let n = name(p);
        let twin = listed.iter().chain(&new[..k]).any(|q| n.is_some() && name(q) == n);
        let shown = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if twin && !out.contains(&shown) {
            out.push(shown);
        }
    }
    out
}

fn by_folder(files: &[PathBuf]) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let mut groups: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for f in files {
        let dir = f.parent().map(Path::to_path_buf).unwrap_or_default();
        match groups.iter_mut().find(|(d, _)| *d == dir) {
            Some((_, v)) => v.push(f.clone()),
            None => groups.push((dir, vec![f.clone()])),
        }
    }
    groups
}

fn write_folder_checksums_kind(r: &Reporter, files: &[PathBuf], kind: ChecksumKind) -> bool {
    folder_checksums(r, files, kind, false)
}

/// One checksum file of `kind` per folder of `files`. With `merge`, a list
/// already there keeps its entries for the folder's other files (see
/// `checksum::merge_existing`): converting a second batch into a folder
/// adds to its list. False when any list couldn't be written.
fn folder_checksums(r: &Reporter, files: &[PathBuf], kind: ChecksumKind, merge: bool) -> bool {
    let mut ok = true;
    for (dir, group) in by_folder(files) {
        let group: Vec<PathBuf> = group.into_iter().filter(|p| checksum::applies_to(kind, p)).collect();
        if group.is_empty() {
            continue;
        }
        let name = dir
            .canonicalize()
            .ok()
            .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "checksums".into());
        let ext = format!("{kind:?}").to_lowercase();
        let out = dir.join(format!("{name}.{ext}"));
        match checksum::create(kind, &group, &out, |_| {}) {
            Ok(text) => {
                let text = if merge { checksum::merge_existing(kind, &out, &text) } else { text };
                if let Err(e) = taper_core::util::write_file_replacing(&out, text.as_bytes()) {
                    ok = false;
                    r.line(format!("FAILED  {}: {e}", out.display()));
                } else {
                    r.line(format!("OK      wrote {}", out.display()));
                }
            }
            Err(e) => {
                ok = false;
                r.line(format!("FAILED  {}: {e}", out.display()));
            }
        }
    }
    ok
}

/// The checksum files a conversion asked for, added to any lists already
/// in the folders. False when one couldn't be written, so the job doesn't
/// end as done.
fn write_folder_checksums(r: &Reporter, files: &[PathBuf], ffp: bool, md5: bool) -> bool {
    let a = !ffp || folder_checksums(r, files, ChecksumKind::Ffp, true);
    let b = !md5 || folder_checksums(r, files, ChecksumKind::Md5, true);
    a && b
}

fn replaygain(r: &Reporter, files: &[PathBuf]) -> bool {
    use taper_core::dsp;
    let mut ok = true;
    let total = files.len();
    let mut done = 0;
    for (_, group) in by_folder(files) {
        let scans: Vec<(PathBuf, Option<dsp::Loudness>)> = group
            .iter()
            .map(|f| {
                let l = ops::loudness(f).ok();
                done += 1;
                r.files(done, total);
                (f.clone(), l)
            })
            .collect();
        let good: Vec<&dsp::Loudness> = scans.iter().filter_map(|(_, l)| l.as_ref()).collect();
        let album = dsp::integrated(good.iter().copied())
            .map(|l| (dsp::replaygain_db(l), good.iter().fold(0f32, |m, t| m.max(t.peak))));
        for (f, l) in &scans {
            let Some(l) = l else {
                ok = false;
                r.line(format!("FAILED  {}: could not read", f.display()));
                continue;
            };
            let Some(lufs) = dsp::integrated([l]) else {
                r.line(format!("FAILED  {}: too short or silent", f.display()));
                continue;
            };
            let gain = dsp::replaygain_db(lufs);
            let res = if tags::supported(f) {
                tags::write(f, &tags::replaygain_tags(gain, l.peak, album), WriteMode::Merge).map_err(s)
            } else {
                Err("this format has no tags".into())
            };
            match res {
                Ok(()) => r.line(format!("OK      {}  {lufs:.1} LUFS, track {gain:+.2} dB", f.display())),
                Err(e) => {
                    ok = false;
                    r.line(format!("FAILED  {}: {e}", f.display()));
                }
            }
        }
    }
    ok
}
