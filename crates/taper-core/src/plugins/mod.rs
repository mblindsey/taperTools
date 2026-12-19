//! Audio plugins (VST3, CLAP and VST2, plus Audio Units on macOS) as
//! effects in the processing chain. Each format has its own module
//! ([`vst3`], [`clap`], [`vst2`], `au`); they share the [`Plugin`] and [`PluginUi`] traits, the
//! helper processes, the trusted-path rule and the plugin windows
//! (`window`). Plugins run offline: as fast as the computer
//! allows, in blocks, with their latency compensated so track lengths don't
//! change.
//!
//! VST3 has been MIT licensed since version 3.8; CLAP is MIT licensed.
//! Steinberg no longer licenses the VST2 SDK, so VST2 support is written
//! from TaperBench's own description of the interface ([`vst2::abi`]), with
//! no SDK code.
//!
//! # How plugins are kept from crashing TaperBench
//!
//! A plugin is someone else's compiled code running inside our process, and
//! any bug in it can crash us. Three things limit the damage:
//!
//! - **Scanning happens in helper processes.** [`scan`] starts a copy of
//!   the program (with [`SCAN_ARG`]) for each plugin bundle (and one for
//!   the whole list of Audio Units on macOS), four at a time.
//!   A plugin that crashes or hangs while being listed only takes its helper
//!   down and is reported as skipped. The helper prints its result and ends
//!   with [`exit_now`], skipping plugins' own clean-up code, which some
//!   (Native Instruments' Qt-based ones, for example) crash in.
//! - **Plugins are created on the main thread.** Many macOS plugins assume
//!   this and crash otherwise; see [`set_main_thread_runner`].
//! - **Modules are never unloaded** once opened, since many plugins misbehave
//!   when their code is unmapped while the program runs.

use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};

#[cfg(target_os = "macos")]
pub mod au;
pub mod clap;
pub mod vst2;
pub mod vst3;
mod window;

/// Plugin standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Format {
    /// Steinberg VST3 (`.vst3` bundles).
    Vst3,
    /// CLAP (`.clap` files, or bundles on macOS).
    Clap,
    /// Apple Audio Units (macOS only), found through the system's list of
    /// installed components rather than by file.
    AudioUnit,
    /// VST 2.4 (`.dll` on Windows, `.vst` bundles on macOS, `.so` on Linux).
    Vst2,
}

impl Format {
    /// Display name ("VST3", "CLAP", "AU").
    pub fn name(self) -> &'static str {
        match self {
            Format::Vst3 => "VST3",
            Format::Clap => "CLAP",
            Format::AudioUnit => "AU",
            Format::Vst2 => "VST2",
        }
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One effect plugin found on disk.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginInfo {
    /// Which plugin standard.
    pub format: Format,
    /// Bundle or library path (for Audio Units, the component path).
    pub path: PathBuf,
    /// Class ID (VST3, as hex), plugin ID (CLAP), type/subtype/maker (AU) or
    /// registered four-character ID (VST2, as hex).
    pub id: String,
    /// The plugin's name as it reports it.
    pub name: String,
    /// The company or author.
    pub vendor: String,
    /// The plugin's own categories (VST3 sub-categories like `Fx|EQ`, CLAP
    /// features like `audio-effect|reverb`).
    pub category: String,
}

impl std::fmt::Display for PluginInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.vendor.is_empty() {
            write!(f, "{} ({})", self.name, self.format)
        } else {
            write!(f, "{} by {} ({})", self.name, self.vendor, self.format)
        }
    }
}

impl PluginInfo {
    /// What kind of effect the plugin says it is, in plain words ("EQ",
    /// "Dynamics", "Reverb", ...), read from the categories it reports
    /// itself: VST3 sub-categories (`Fx|EQ`) and CLAP features
    /// (`equalizer`). Nothing is guessed from the plugin's name, so a
    /// plugin that reports no category (Audio Units, which report only
    /// that they're effects, and VST3 plugins that say just `Fx`) has
    /// none. A plugin can be of several kinds (a mastering limiter is
    /// both "Dynamics" and "Mastering").
    ///
    /// The words come from the VST 3 SDK's `PlugType` sub-categories
    /// (`pluginterfaces/vst/ivstaudioprocessor.h`) and CLAP's
    /// `include/clap/plugin-features.h`, grouped so the two formats agree.
    pub fn kinds(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for part in self.category.split('|') {
            let kind = match part.trim().to_ascii_lowercase().as_str() {
                "eq" | "equalizer" => "EQ",
                "dynamics" | "compressor" | "expander" | "gate" | "limiter" | "transient-shaper" | "de-esser" => {
                    "Dynamics"
                }
                "reverb" => "Reverb",
                "delay" => "Delay",
                "filter" => "Filter",
                "distortion" => "Distortion",
                "modulation" | "chorus" | "flanger" | "phaser" | "tremolo" => "Modulation",
                "pitch shift" | "pitch-shifter" | "pitch-correction" | "frequency-shifter" => "Pitch",
                "restoration" => "Restoration",
                "mastering" => "Mastering",
                "channel strip" | "mixing" => "Mixing",
                "analyzer" => "Analyzer",
                "spatial" | "surround" | "ambisonic" => "Spatial",
                "tools" | "utility" => "Tools",
                "generator" => "Generator",
                _ => continue,
            };
            if !out.contains(&kind) {
                out.push(kind);
            }
        }
        out
    }

    /// Whether the plugin matches what someone typed to find it: every
    /// word typed appears, as typed (case aside), in its name, its maker,
    /// its format, its [`kinds`](Self::kinds) or the categories it reports.
    /// An empty search matches every plugin.
    pub fn matches(&self, search: &str) -> bool {
        let hay = format!("{} {} {} {} {}", self.name, self.vendor, self.format, self.kinds().join(" "), self.category)
            .to_lowercase();
        search.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    }
}

/// A plugin parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    /// The plugin's ID for the parameter (stable across versions; saved in settings).
    pub id: u32,
    /// Parameter name.
    pub name: String,
    /// Unit label ("dB", "Hz", "%"), possibly empty.
    pub unit: String,
    /// Default, normalized 0..1.
    pub default: f64,
    /// Number of steps for stepped (switch/list) parameters; 0 = continuous.
    pub steps: i32,
    /// A meter or other output the host can't set.
    pub read_only: bool,
    /// Not meant to be shown to users.
    pub hidden: bool,
    /// The plugin's own bypass switch.
    pub bypass: bool,
}

/// A loaded plugin instance.
pub trait Plugin: Send {
    /// Which plugin this is.
    fn info(&self) -> &PluginInfo;
    /// All parameters the plugin exposes.
    fn params(&self) -> Vec<ParamInfo>;
    /// Normalized value (0..1).
    fn param(&self, id: u32) -> f64;
    /// Set a parameter (normalized 0..1); takes effect from the next block.
    fn set_param(&mut self, id: u32, normalized: f64);
    /// How the plugin shows a value, e.g. "-6.0 dB".
    fn param_text(&self, id: u32, normalized: f64) -> String;
    /// Process for live playback (real-time mode) rather than offline. Call
    /// before `activate`. Offline is the default.
    fn set_realtime(&mut self, _on: bool) {}
    /// Prepare to process `channels` channels at `rate`. Call before `process`.
    fn activate(&mut self, rate: f64, channels: usize, max_block: usize) -> Result<()>;
    /// Process one block of planar audio, `input[c].len()` frames per channel
    /// (at most `max_block`).
    fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>], frames: usize) -> Result<()>;
    /// Delay the plugin adds, in frames (valid after `activate`).
    fn latency(&self) -> u32;
    /// While active and not processing: apply parameters set since the
    /// last block now, and anything the plugin asks for because of them
    /// (VST3: a restart when its latency changed), so `latency` is current.
    /// Call on the main thread.
    fn settle(&mut self) -> Result<()> {
        Ok(())
    }
    /// Whether the plugin has asked for something [`Plugin::settle`] does
    /// (VST3: a restart because its latency changed, which a plugin may ask
    /// for at any time, from its own window say).
    fn needs_settle(&self) -> bool {
        false
    }
    /// Stop processing; `activate` may be called again afterwards.
    fn deactivate(&mut self);
    /// The plugin's complete settings, as an opaque blob.
    fn save_state(&mut self) -> Result<Vec<u8>>;
    /// Restore settings saved by `save_state` (from the same plugin).
    fn load_state(&mut self, state: &[u8]) -> Result<()>;
    /// The plugin's own window, if it has one this system can show. The
    /// handle may be kept and used from the main thread while another
    /// thread processes audio with this instance.
    fn ui(&self) -> Option<std::sync::Arc<dyn PluginUi>> {
        None
    }
}

/// A plugin's own window. Every call must be made on the main thread.
pub trait PluginUi: Send + Sync {
    /// Show the window, or bring it to the front.
    fn open(&self) -> Result<()>;
    /// Call each frame: `Some(true)` while it shows, `Some(false)` once
    /// after the user has closed it, `None` when there is no window.
    fn poll(&self) -> Option<bool>;
    /// Close the window.
    fn close(&self);
    /// Parameter changes made in the window since the last call.
    fn take_edits(&self) -> Vec<(u32, f64)>;
    /// The plugin's complete settings (as [`Plugin::save_state`]).
    fn save_state(&self) -> Result<Vec<u8>>;
}

/// The windows of plugins running in live chains, by place: where the
/// GUI finds the instance that is actually processing what is heard (so
/// its meters move), rather than a copy.
type LiveUis = std::collections::HashMap<(String, usize), (String, std::sync::Weak<dyn PluginUi>)>;
static LIVE_UIS: std::sync::Mutex<Option<LiveUis>> = std::sync::Mutex::new(None);

/// The window of the live-playing instance of `plugin` at `place`, if any.
pub fn live_ui(place: &str, index: usize, plugin: &PluginInfo) -> Option<std::sync::Arc<dyn PluginUi>> {
    let map = LIVE_UIS.lock().ok()?;
    let (id, weak) = map.as_ref()?.get(&(place.to_string(), index))?;
    (*id == plugin.id).then(|| weak.upgrade()).flatten()
}

fn register_live_ui(place: &(String, usize), p: &dyn Plugin) {
    let Some(ui) = p.ui() else { return };
    if let Ok(mut map) = LIVE_UIS.lock() {
        map.get_or_insert_with(Default::default)
            .insert(place.clone(), (p.info().id.clone(), std::sync::Arc::downgrade(&ui)));
    }
}

/// Where plugins of `format` are looked for, in order: the folders in
/// `TAPERBENCH_PLUGIN_PATH` (or the older `TAPERTOOLS_PLUGIN_PATH`; and the standard `VST3_PATH` / `CLAP_PATH`),
/// separated like `PATH`; the folders the person added ([`user_dirs`]);
/// then the standard folders ([`standard_dirs`]).
pub fn default_dirs(format: Format) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let env_paths = |name: &str| -> Vec<PathBuf> {
        std::env::var_os(name).map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
    };
    if let Some(p) = crate::util::env_var_os("PLUGIN_PATH") {
        v.extend(std::env::split_paths(&p));
    }
    match format {
        Format::Vst3 => v.extend(env_paths("VST3_PATH")),
        Format::Clap => v.extend(env_paths("CLAP_PATH")),
        // The names Linux recording programs use for VST2 folders.
        Format::Vst2 => {
            v.extend(env_paths("VST_PATH"));
            v.extend(env_paths("LXVST_PATH"));
        }
        Format::AudioUnit => {}
    }
    // Audio Units come from macOS's own list, not from folders.
    if format != Format::AudioUnit {
        v.extend(user_dirs());
    }
    v.extend(standard_dirs(format));
    v
}

/// The folders each format's own documentation says plugins are installed
/// in on this system, in the order it gives:
///
/// - VST3: Steinberg's "Plug-in Locations" page in the VST 3 developer
///   portal (steinbergmedia.github.io/vst3_dev_portal, Technical
///   Documentation > Locations Format > Plugin Locations), less the
///   32-bit `Program Files (x86)` folder (TaperBench is 64-bit and can't
///   load 32-bit plugins) and the host's own application folder.
/// - CLAP: the search paths listed in the comment at the top of
///   `include/clap/entry.h` in the CLAP repository (free-audio/clap), plus
///   `/usr/local/lib/clap`, where plugins built from source install.
/// - VST2: no document defines these, so they're the folders installers and
///   recording programs use by convention: on Windows the folder in the
///   registry's `HKEY_LOCAL_MACHINE\SOFTWARE\VST\VSTPluginsPath`, then
///   `VSTPlugins` and `Steinberg\VSTPlugins` in `Program Files`, and `VST2`
///   and `Steinberg\VST2` in `Common Files`; on macOS `Plug-Ins/VST` in
///   both Library folders; on Linux `vst` and `lxvst` in the home folder
///   (as `.vst` and `.lxvst`) and in each `lib` folder.
/// - Audio Units: the two `Components` folders. TaperBench doesn't search
///   them itself: it asks macOS for every installed unit, which includes
///   the ones inside apps and macOS's own.
///
/// Effects built into a recording program (REAPER's ReaEQ and ReaComp,
/// Logic's own) are part of that program and can't be loaded by others, so
/// their folders aren't searched. (REAPER's separate ReaPlugs download for
/// Windows is VST2, and installs into a VST2 folder.)
pub fn standard_dirs(format: Format) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    // With no home folder, the folders inside it are left out: an empty
    // path would make them relative to the current folder.
    let home = dirs::home_dir().filter(|h| h.is_absolute());
    let win_dirs = |sub: &str| -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(l).join("Programs").join("Common").join(sub));
        }
        if let Some(c) = std::env::var_os("CommonProgramFiles") {
            v.push(PathBuf::from(c).join(sub));
        }
        v
    };
    match format {
        Format::Vst3 => {
            if cfg!(target_os = "macos") {
                v.extend(home.as_ref().map(|h| h.join("Library/Audio/Plug-Ins/VST3")));
                v.push("/Library/Audio/Plug-Ins/VST3".into());
                v.push("/Network/Library/Audio/Plug-Ins/VST3".into());
            } else if cfg!(windows) {
                v.extend(win_dirs("VST3"));
            } else {
                v.extend(home.as_ref().map(|h| h.join(".vst3")));
                v.push("/usr/lib64/vst3".into());
                v.push("/usr/lib/vst3".into());
                v.push("/usr/local/lib64/vst3".into());
                v.push("/usr/local/lib/vst3".into());
            }
        }
        Format::Clap => {
            if cfg!(target_os = "macos") {
                v.extend(home.as_ref().map(|h| h.join("Library/Audio/Plug-Ins/CLAP")));
                v.push("/Library/Audio/Plug-Ins/CLAP".into());
            } else if cfg!(windows) {
                v.extend(win_dirs("CLAP"));
            } else {
                v.extend(home.as_ref().map(|h| h.join(".clap")));
                v.push("/usr/lib/clap".into());
                v.push("/usr/local/lib/clap".into());
            }
        }
        Format::Vst2 => {
            if cfg!(target_os = "macos") {
                v.extend(home.as_ref().map(|h| h.join("Library/Audio/Plug-Ins/VST")));
                v.push("/Library/Audio/Plug-Ins/VST".into());
            } else if cfg!(windows) {
                #[cfg(windows)]
                v.extend(vst2::registry_dir());
                if let Some(p) = std::env::var_os("ProgramFiles") {
                    let p = PathBuf::from(p);
                    v.push(p.join("VSTPlugins"));
                    v.push(p.join("Steinberg").join("VSTPlugins"));
                }
                if let Some(c) = std::env::var_os("CommonProgramFiles") {
                    let c = PathBuf::from(c);
                    v.push(c.join("VST2"));
                    v.push(c.join("Steinberg").join("VST2"));
                }
            } else {
                v.extend(home.as_ref().map(|h| h.join(".vst")));
                v.extend(home.as_ref().map(|h| h.join(".lxvst")));
                for lib in ["/usr/lib64", "/usr/lib", "/usr/local/lib64", "/usr/local/lib"] {
                    v.push(Path::new(lib).join("vst"));
                    v.push(Path::new(lib).join("lxvst"));
                }
            }
        }
        Format::AudioUnit => {
            v.extend(home.as_ref().map(|h| h.join("Library/Audio/Plug-Ins/Components")));
            v.push("/Library/Audio/Plug-Ins/Components".into());
        }
    }
    // The same folder can come twice (the registry's is often one of the
    // usual ones).
    let mut seen = std::collections::HashSet::new();
    v.retain(|d| seen.insert(d.clone()));
    v
}

// ---------------------------------------------------------------- your folders

/// What `plugins.toml` in the settings folder holds.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    /// The plugin folders the person added.
    folders: Vec<PathBuf>,
}

fn saved_path() -> Result<PathBuf> {
    Ok(crate::profile::config_dir()?.join("plugins.toml"))
}

/// The plugin folders the person added themselves (in the app's Plugin
/// folders window, or with `taper plugins add-folder`), kept in
/// `plugins.toml` in the settings folder. They're searched for VST3 and
/// CLAP plugins like the standard folders, and trusted like them (see
/// [`is_trusted_path`]): only the person can change this list, never a
/// project.
pub fn user_dirs() -> Vec<PathBuf> {
    let Ok(path) = saved_path() else { return Vec::new() };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| toml::from_str::<Saved>(&t).ok())
        .map(|s| s.folders)
        .unwrap_or_default()
}

fn save_user_dirs(folders: &[PathBuf]) -> Result<()> {
    let path = saved_path()?;
    let text = toml::to_string(&Saved { folders: folders.to_vec() }).map_err(|e| Error::msg(e.to_string()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).at(dir)?;
    }
    std::fs::write(&path, text).at(&path)?;
    Ok(())
}

/// Add a folder to [`user_dirs`]. It must be a folder that exists; it's
/// kept as a full path. Returns false when it was already there (or is
/// inside one that is).
pub fn add_user_dir(dir: &Path) -> Result<bool> {
    if !dir.is_dir() {
        return Err(Error::msg(format!("{} isn't a folder", dir.display())));
    }
    let dir = std::path::absolute(dir)?;
    let mut folders = user_dirs();
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let new = canon(&dir);
    if folders.iter().any(|f| new.starts_with(canon(f))) {
        return Ok(false);
    }
    folders.push(dir);
    save_user_dirs(&folders)?;
    Ok(true)
}

/// Take a folder off [`user_dirs`]. Returns false when it wasn't there.
pub fn remove_user_dir(dir: &Path) -> Result<bool> {
    let mut folders = user_dirs();
    let n = folders.len();
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    folders.retain(|f| f != dir && *f != abs);
    if folders.len() == n {
        return Ok(false);
    }
    save_user_dirs(&folders)?;
    Ok(true)
}

/// Find bundles/files with extension `ext` under `dirs`, looking up to
/// six folders deep (the formats' documentation says to search the folders
/// recursively; the limit stops a link that points back up from going on
/// forever).
fn find_bundles(dirs: &[PathBuf], ext: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, ext: &str, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                out.push(p);
            } else if p.is_dir() && depth < 6 {
                walk(&p, ext, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for d in dirs {
        walk(d, ext, 0, &mut out);
    }
    out.dedup();
    out
}

/// The plugin bundles to look at: `extra` bundles and folders, then the
/// standard folders.
pub fn bundles(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut bundles: Vec<PathBuf> = Vec::new();
    for (format, ext) in [(Format::Vst3, "vst3"), (Format::Clap, "clap")] {
        let mut dirs: Vec<PathBuf> = extra.to_vec();
        dirs.extend(default_dirs(format));
        bundles.extend(extra.iter().filter(|p| has_ext(p, ext)).cloned());
        bundles.extend(find_bundles(&dirs, ext));
    }
    // VST2 plugins are plain libraries (or `.vst` bundles), so every
    // library in a VST2 folder or one of the person's own is tried; those
    // that turn out not to be plugins are left out quietly.
    let mut dirs: Vec<PathBuf> = extra.iter().filter(|p| p.is_dir()).cloned().collect();
    dirs.extend(default_dirs(Format::Vst2));
    bundles.extend(extra.iter().filter(|p| vst2::is_candidate(p) && !p.is_dir()).cloned());
    bundles.extend(vst2::find(&dirs));
    dedup_paths(&mut bundles);
    // Audio Units come from macOS's own list, read (like a bundle) in a
    // helper of its own.
    if cfg!(target_os = "macos") {
        bundles.push(PathBuf::from(AUDIO_UNITS));
    }
    bundles
}

/// Stands in [`bundles`]' list for macOS's list of installed Audio Units.
pub const AUDIO_UNITS: &str = "(macOS Audio Units)";

/// The effect plugins in one bundle or file: CLAP for `.clap`, VST3 for
/// `.vst3`, VST2 otherwise (and every Audio Unit for [`AUDIO_UNITS`]).
fn list_bundle(path: &Path) -> Result<Vec<PluginInfo>> {
    #[cfg(target_os = "macos")]
    if path == Path::new(AUDIO_UNITS) {
        return au::list();
    }
    if has_ext(path, "clap") {
        clap::list(path)
    } else if has_ext(path, "vst3") {
        vst3::list(path)
    } else {
        vst2::list(path)
    }
}

/// List the effect plugins in this process. A plugin that crashes while
/// loading takes the program down with it: prefer [`scan`].
pub fn scan_in_process(extra: &[PathBuf]) -> (Vec<PluginInfo>, Vec<(PathBuf, String)>) {
    allow_paths(extra);
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for b in bundles(extra) {
        match list_bundle(&b) {
            Ok(list) => found.extend(list),
            Err(e) => failed.push((b, e.to_string())),
        }
    }
    (found, failed)
}

/// The argument that makes a TaperBench program list one plugin bundle as
/// JSON and exit (see [`run_scan_child`]).
pub const SCAN_ARG: &str = "--taperbench-scan-plugin";

/// Call first thing in `main`: when started by [`scan`] to look at one
/// plugin, do that and end the process; otherwise return `None`.
///
/// The scan helper never returns: it ends with [`exit_now`], because some
/// plugins (Native Instruments' Qt-based ones, for one) crash in their own
/// clean-up code when a process exits normally, after the scan has already
/// worked.
pub fn run_scan_child() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_deref() == Some(CHECK_ARG.as_ref()) {
        run_check_child(args.next());
    }
    if first.as_deref() != Some(SCAN_ARG.as_ref()) {
        // This program can run the helpers, so plugins can be tried in one.
        HELPERS.store(true, std::sync::atomic::Ordering::Relaxed);
        return None;
    }
    let bundle = PathBuf::from(args.next()?);
    let code = match list_bundle(&bundle) {
        Ok(list) => {
            let json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
            // On a line of its own, even after output a plugin left
            // without a line end.
            println!("\n{SCAN_MARK}{json}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    };
    exit_now(code)
}

/// Starts the line with the scan result, so the parent can tell it from
/// anything a plugin prints.
const SCAN_MARK: &str = "TAPERBENCH-SCAN:";

/// True once a plugin's code has been loaded into this process.
pub fn any_loaded() -> bool {
    LOADED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Set by each format as it loads a plugin's code (see [`any_loaded`]).
pub(crate) static LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// End the process right away, without running the clean-up code of loaded
/// plugins (C++ static destructors and the like), which some plugins crash
/// in. Standard output and error are flushed first. Files should already
/// be closed; nothing else is cleaned up.
pub fn exit_now(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(unix)]
    {
        extern "C" {
            fn _exit(code: i32) -> !;
        }
        // SAFETY: _exit is async-signal-safe and takes no pointers.
        unsafe { _exit(code) }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn TerminateProcess(process: isize, code: u32) -> i32;
        }
        // SAFETY: the pseudo-handle from GetCurrentProcess is always valid.
        // TerminateProcess skips DLL detach handlers, unlike ExitProcess.
        unsafe {
            TerminateProcess(GetCurrentProcess(), code as u32);
        }
        std::process::exit(code)
    }
    #[cfg(not(any(unix, windows)))]
    std::process::exit(code)
}

/// List the effect plugins installed on this computer (and in `extra`
/// folders or bundle paths). Each bundle is opened in a separate copy of
/// this program, so a plugin that crashes or hangs is only reported (in the
/// second list) instead of taking TaperBench down. The program must call
/// [`run_scan_child`] at the start of `main`.
pub fn scan(extra: &[PathBuf]) -> (Vec<PluginInfo>, Vec<(PathBuf, String)>) {
    allow_paths(extra);
    let Ok(exe) = std::env::current_exe() else { return scan_in_process(extra) };
    let list = bundles(extra);
    let results: Vec<std::result::Result<Vec<PluginInfo>, String>> = {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out = std::sync::Mutex::new(vec![Err(String::new()); list.len()]);
        std::thread::scope(|s| {
            for _ in 0..4.min(list.len().max(1)) {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(b) = list.get(i) else { break };
                    let r = scan_one(&exe, b);
                    out.lock().unwrap_or_else(|e| e.into_inner())[i] = r;
                });
            }
        });
        out.into_inner().unwrap_or_else(|e| e.into_inner())
    };
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for (b, r) in list.into_iter().zip(results) {
        match r {
            Ok(v) => found.extend(v),
            Err(e) => failed.push((b, e)),
        }
    }
    (found, failed)
}

fn scan_one(exe: &Path, bundle: &Path) -> std::result::Result<Vec<PluginInfo>, String> {
    let run = run_helper(exe, &[SCAN_ARG.as_ref(), bundle.as_os_str()], 30)?;
    // A result printed before a crash still counts: some plugins crash
    // only while the helper is quitting.
    if let Some(json) = run.marked(SCAN_MARK) {
        return serde_json::from_str(json).map_err(|e| format!("unreadable scan result: {e}"));
    }
    match run.status {
        None => Err("didn't finish loading within 30 seconds".into()),
        Some(st) => {
            let msg = run.last_error();
            if st.code() == Some(2) && !msg.is_empty() {
                Err(msg)
            } else if st.success() {
                Err("the scanner gave no result".into())
            } else {
                Err(format!("crashed while loading ({st})"))
            }
        }
    }
}

/// What a helper copy of this program printed, and how it ended (`None`
/// when it was stopped for taking too long).
struct HelperRun {
    status: Option<std::process::ExitStatus>,
    out: String,
    err: String,
}

impl HelperRun {
    /// The rest of the last output line starting with `mark`.
    fn marked(&self, mark: &str) -> Option<&str> {
        self.out.lines().rev().find_map(|l| l.trim_end().strip_prefix(mark))
    }

    /// The last line it printed as an error.
    fn last_error(&self) -> String {
        self.err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_string()
    }
}

/// Run a helper copy of this program with `args`, stopping it after
/// `timeout` seconds.
fn run_helper(exe: &Path, args: &[&std::ffi::OsStr], timeout: u64) -> std::result::Result<HelperRun, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // The helper and anything a plugin starts from it share a process
    // group (a job on Windows), ended together when the helper is done.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| format!("couldn't start the plugin helper: {e}"))?;
    let family = Family::new(&child);
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    // Each pipe is drained to the end (so the helper never blocks writing),
    // but only the last `KEEP` bytes are kept: a plugin that floods its
    // output can't use up TaperBench's memory, and the result line the
    // helper prints last is still there.
    const KEEP: usize = 4 << 20;
    type Kept = std::sync::Arc<std::sync::Mutex<(Vec<u8>, bool)>>;
    fn drain(mut r: impl Read + Send + 'static) -> Kept {
        let kept: Kept = Default::default();
        let k = kept.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut g = k.lock().unwrap_or_else(|e| e.into_inner());
                        g.0.extend_from_slice(&buf[..n]);
                        // Trimmed in batches, so a flood isn't copied over
                        // and over; `text` below keeps the last `KEEP`.
                        if g.0.len() > 2 * KEEP {
                            let cut = g.0.len() - KEEP;
                            g.0.drain(..cut);
                        }
                    }
                }
            }
            k.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        });
        kept
    }
    let (out_k, err_k) = (drain(stdout), drain(stderr));
    let start = std::time::Instant::now();
    let status = loop {
        match family.exited(&mut child) {
            Ok(true) => {
                // Whatever the helper left running goes with it, so
                // nothing holds the pipes (or anything else) open.
                family.end();
                break child.wait().ok();
            }
            Ok(false) if start.elapsed() > std::time::Duration::from_secs(timeout) => {
                family.end();
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(false) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(e) => {
                family.end();
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    };
    // A process that left the helper's group (or job) can still keep the
    // pipes open: wait a little for them to close, then take what was
    // written so far.
    let done = |k: &Kept| k.lock().unwrap_or_else(|e| e.into_inner()).1;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !(done(&out_k) && done(&err_k)) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let text = |k: &Kept| {
        let g = k.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&g.0[g.0.len().saturating_sub(KEEP)..]).into_owned()
    };
    let (out, err) = (text(&out_k), text(&err_k));
    Ok(HelperRun { status, out, err })
}

/// A helper process and everything it starts: its process group on Unix,
/// a job object on Windows.
struct Family {
    #[cfg(unix)]
    pid: i32,
    #[cfg(windows)]
    job: isize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attrs: *mut std::ffi::c_void, name: *const u16) -> isize;
    fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
    fn TerminateJobObject(job: isize, code: u32) -> i32;
    fn CloseHandle(h: isize) -> i32;
}

impl Family {
    fn new(child: &std::process::Child) -> Family {
        #[cfg(unix)]
        {
            Family { pid: child.id() as i32 }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: plain Win32 calls on a handle we own; a failure leaves
            // job 0 and the helper simply outside a job.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
                if job != 0 && AssignProcessToJobObject(job, child.as_raw_handle() as isize) == 0 {
                    CloseHandle(job);
                    return Family { job: 0 };
                }
                Family { job }
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = child;
            Family {}
        }
    }

    /// Whether the helper has ended. On Unix it is left unreaped, so its
    /// process group id can't be taken by another process before [`end`].
    fn exited(&self, child: &mut std::process::Child) -> std::io::Result<bool> {
        #[cfg(unix)]
        {
            let _ = child;
            // SAFETY: waitid writes only into the zeroed siginfo we pass.
            unsafe {
                let mut info: libc::siginfo_t = std::mem::zeroed();
                let r = libc::waitid(
                    libc::P_PID,
                    self.pid as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                );
                if r != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(info.si_pid() != 0)
            }
        }
        #[cfg(not(unix))]
        {
            child.try_wait().map(|s| s.is_some())
        }
    }

    /// End every process still in the family.
    fn end(&self) {
        #[cfg(unix)]
        // SAFETY: signals the helper's own process group, whose id is
        // still held by the unreaped helper.
        unsafe {
            libc::kill(-self.pid, libc::SIGKILL);
        }
        #[cfg(windows)]
        if self.job != 0 {
            // SAFETY: the job handle is ours.
            unsafe {
                TerminateJobObject(self.job, 1);
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Family {
    fn drop(&mut self) {
        if self.job != 0 {
            // SAFETY: the job handle is ours and closed once.
            unsafe {
                CloseHandle(self.job);
            }
        }
    }
}

// ---------------------------------------------------------------- trying a plugin first

/// The argument that makes a TaperBench program try one plugin and exit
/// (see [`check`]).
pub const CHECK_ARG: &str = "--taperbench-check-plugin";

/// Printed by the check helper when the plugin got through.
const CHECK_MARK: &str = "TAPERBENCH-CHECK:ok";

/// Set once `main` has called [`run_scan_child`], so this program can run
/// the helpers.
static HELPERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Plugins already tried in this run, and how it went.
type Checked = std::collections::HashMap<(PathBuf, String), std::result::Result<(), String>>;
static CHECKED: std::sync::Mutex<Option<Checked>> = std::sync::Mutex::new(None);
/// Held while a helper tries a plugin.
static TRYING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Before a plugin is first loaded into TaperBench, try it in a separate
/// copy of the program: load it, switch it on, run some silence through
/// it, and save and restore its settings. A plugin that crashes or hangs
/// there is refused with an error, instead of taking TaperBench (and the
/// user's work) down with it. Each plugin is tried once per run.
///
/// Programs that don't call [`run_scan_child`] at the start of `main`
/// (tests, for one) skip this.
pub fn check(info: &PluginInfo) -> Result<()> {
    if !HELPERS.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    let key = (info.path.clone(), info.id.clone());
    let known = || CHECKED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|c| c.get(&key).cloned());
    // A plugin already tried answers at once, even while another is being
    // tried (the main thread may be asking).
    if let Some(r) = known() {
        return r.map_err(Error::msg);
    }
    // One helper at a time, so two threads don't try the same plugin at once.
    let _trying = TRYING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = known() {
        return r.map_err(Error::msg);
    }
    let r = check_now(info);
    CHECKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(key, r.clone());
    r.map_err(Error::msg)
}

fn check_now(info: &PluginInfo) -> std::result::Result<(), String> {
    let Ok(exe) = std::env::current_exe() else { return Ok(()) };
    let json = serde_json::to_string(info).map_err(|e| e.to_string())?;
    let run = match run_helper(&exe, &[CHECK_ARG.as_ref(), json.as_ref()], 60) {
        Ok(r) => r,
        // Couldn't start a helper at all: nothing was learned about the
        // plugin, so don't hold it against it.
        Err(_) => return Ok(()),
    };
    // Crashing on the way out after passing is allowed (see run_scan_child).
    if run.marked(CHECK_MARK).is_some() {
        return Ok(());
    }
    let name = &info.name;
    Err(match run.status {
        None => {
            format!("{name} stopped responding when TaperBench tried it in a separate test copy, so it wasn't loaded")
        }
        Some(st) if st.code() == Some(2) => {
            format!("{name}: {}", run.last_error().trim_start_matches(&format!("{name}: ")))
        }
        Some(_) => format!(
            "{name} crashed when TaperBench tried it in a separate test copy, so it wasn't loaded. \
             A newer version of the plugin may work."
        ),
    })
}

/// The check helper: try the plugin `json` describes, print the mark if it
/// all worked, and end the process (see [`exit_now`]).
fn run_check_child(json: Option<std::ffi::OsString>) -> ! {
    let info: Option<PluginInfo> = json.and_then(|j| serde_json::from_str(&j.to_string_lossy()).ok());
    let Some(info) = info else {
        eprintln!("bad plugin description");
        exit_now(2)
    };
    match try_plugin(&info) {
        Ok(()) => {
            println!("\n{CHECK_MARK}");
            exit_now(0)
        }
        Err(e) => {
            eprintln!("{e}");
            exit_now(2)
        }
    }
}

/// Everything TaperBench does with a plugin, once, on silence.
fn try_plugin(info: &PluginInfo) -> Result<()> {
    let mut p = create(info)?;
    let params = p.params();
    if let Some(pi) = params.iter().find(|p| !p.read_only) {
        let v = p.param(pi.id);
        let _ = p.param_text(pi.id, v);
        p.set_param(pi.id, v);
    }
    for realtime in [false, true] {
        p.set_realtime(realtime);
        p.activate(48_000.0, 2, BLOCK)?;
        let input = vec![vec![0.0f32; BLOCK]; 2];
        let mut output = vec![vec![0.0f32; BLOCK]; 2];
        for _ in 0..4 {
            p.process(&input, &mut output, BLOCK)?;
        }
        p.deactivate();
    }
    let state = p.save_state()?;
    p.load_state(&state)?;
    drop(p);
    Ok(())
}

fn has_ext(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn dedup_paths(v: &mut Vec<PathBuf>) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
}

/// Find a plugin by name (case-insensitive, whole or unique prefix), ID, or
/// bundle path.
///
/// Only a query ending in `.vst3`, `.clap`, `.vst` (or this system's
/// library extension, for VST2) is taken as a bundle path. A
/// plain name is never looked for as a folder in the current directory:
/// `taper process --plugin "Some Plugin"` run inside a downloaded show
/// folder mustn't load a library someone left there under that name.
pub fn find(query: &str, extra: &[PathBuf]) -> Result<PluginInfo> {
    let as_path = PathBuf::from(query);
    allow_paths(extra);
    if (has_ext(&as_path, "vst3") || has_ext(&as_path, "clap") || vst2::is_candidate(&as_path)) && as_path.exists() {
        // A bundle named outright: open just that one.
        allow_paths(std::slice::from_ref(&as_path));
        let list = list_bundle(&as_path)?;
        return list.into_iter().next().ok_or_else(|| Error::msg(format!("{query} has no effect plugins")));
    }
    let (list, _) = scan(extra);
    let q = query.to_lowercase();
    if let Some(p) = list.iter().find(|p| p.name.to_lowercase() == q || p.id.to_lowercase() == q) {
        return Ok(p.clone());
    }
    let pre: Vec<&PluginInfo> = list.iter().filter(|p| p.name.to_lowercase().starts_with(&q)).collect();
    match pre.len() {
        1 => Ok(pre[0].clone()),
        0 => Err(Error::msg(format!("no plugin called {query:?} (see `taper plugins list`)"))),
        _ => Err(Error::msg(format!(
            "{query:?} matches {}; be more specific",
            pre.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
        ))),
    }
}

// ---------------------------------------------------------------- where from

/// Bundles and folders the person named themselves (on the command line,
/// with `-p`, or a bundle path given outright), trusted like the standard
/// plugin folders for the rest of the run.
static ALLOWED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Trust the plugin bundles in `paths` (bundles or folders the person chose)
/// for the rest of the run, as if they were in a standard plugin folder.
///
/// Each is kept both as named and as its real path, so a plugin reached
/// through a link inside it is matched by the name it was found under even
/// when the folder's own path goes through a link (as macOS's `/var` and
/// `/tmp` do, into `/private`).
pub fn allow_paths(paths: &[PathBuf]) {
    let mut allowed = ALLOWED.lock().unwrap_or_else(|e| e.into_inner());
    for p in paths {
        let real = std::fs::canonicalize(p).ok();
        let named = p.is_absolute().then(|| p.clone());
        for p in [real, named].into_iter().flatten() {
            if !allowed.contains(&p) {
                allowed.push(p);
            }
        }
    }
}

/// Whether the plugin at `path` is one TaperBench may load: inside a
/// standard plugin folder for its format (or `TAPERBENCH_PLUGIN_PATH`,
/// `VST3_PATH`, `CLAP_PATH`), in a plugin folder the person added
/// ([`user_dirs`]), or a bundle or folder the person named this run
/// ([`allow_paths`]).
///
/// A project file says which plugins to load, and project files travel
/// with show folders. Loading a plugin runs its code, so a project from
/// someone else must not be able to name a library anywhere else (in the
/// show folder itself, or on a network share) and have it run. Audio Units
/// don't need this: [`load`] creates them by ID from macOS's own list of
/// installed components, and never opens a path a project names.
pub fn is_trusted_path(path: &Path, format: Format) -> bool {
    trusted_path(path, format).is_some()
}

/// The plugin at `path` with every link resolved, if [`is_trusted_path`].
/// The plugin is then loaded from this resolved path, so a link swapped
/// after the check can't send the load somewhere else.
///
/// A plugin counts as inside a plugin folder when its resolved path is, or
/// when the path as named is: absolute, with no `..`, under a plugin
/// folder. The second case is for links inside plugin folders, which
/// Linux packages use (Debian's and Ubuntu's IEM plugins are a link in
/// `/usr/lib/vst` to their real folder). Whoever put a link in a plugin
/// folder installed it there, just as with a plugin; a project can't add
/// one.
fn trusted_path(path: &Path, format: Format) -> Option<PathBuf> {
    let resolved = std::fs::canonicalize(path).ok()?;
    let mut dirs = default_dirs(format);
    dirs.extend(ALLOWED.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
    let canon: Vec<PathBuf> = dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()).collect();
    if canon.iter().any(|d| resolved.starts_with(d)) {
        return Some(resolved);
    }
    let plain = path.is_absolute() && !path.components().any(|c| c == std::path::Component::ParentDir);
    (plain && dirs.iter().chain(canon.iter()).any(|d| d.is_absolute() && path.starts_with(d))).then_some(resolved)
}

/// Load a plugin instance. Only VST3, CLAP and VST2 plugins in the plugin folders
/// (see [`is_trusted_path`]) and installed Audio Units are loaded.
pub fn load(info: &PluginInfo) -> Result<Box<dyn Plugin>> {
    let info = trusted(info)?;
    check(&info)?;
    on_main_thread(move || create(&info))
}

/// Run [`check`] for a plugin about to be loaded with [`load`], so that a
/// caller about to load it on the main thread can have the helper process
/// run (and waited for) on its own thread instead. A plugin outside the
/// plugin folders is left for [`load`] to refuse.
fn precheck(info: &PluginInfo) -> Result<()> {
    match trusted(info) {
        Ok(info) => check(&info),
        Err(_) => Ok(()),
    }
}

/// `info` with its path resolved, when it may be loaded (see [`load`]).
fn trusted(info: &PluginInfo) -> Result<PluginInfo> {
    let mut info = info.clone();
    // Audio Units are created by ID from macOS's list of installed
    // components, never from a path, so there is no path to check.
    if info.format != Format::AudioUnit {
        if let Some(path) = trusted_path(&info.path, info.format) {
            info.path = path;
        } else {
            return Err(Error::msg(format!(
                "{} wasn't loaded: it's at {}, outside the plugin folders. TaperBench only loads plugins installed \
             in the usual plugin folders, so a project from someone else can't run a program on this computer. \
             Install the plugin there (or add its folder to your plugin folders) and open the project again.",
                info.name,
                info.path.display()
            )));
        }
    }
    Ok(info)
}

/// Create an instance of the plugin, in whichever format it is.
fn create(info: &PluginInfo) -> Result<Box<dyn Plugin>> {
    match info.format {
        Format::Vst3 => Ok(Box::new(vst3::Vst3Plugin::load(info)?)),
        Format::Clap => Ok(Box::new(clap::ClapPlugin::load(info)?)),
        Format::Vst2 => Ok(Box::new(vst2::Vst2Plugin::load(info)?)),
        #[cfg(target_os = "macos")]
        Format::AudioUnit => Ok(Box::new(au::AuPlugin::load(info)?)),
        #[allow(unreachable_patterns)]
        f => Err(Error::msg(format!("{f} plugins aren't supported on this system"))),
    }
}

// ---------------------------------------------------------------- main thread

type Task = Box<dyn FnOnce() + Send>;
type Runner = Box<dyn Fn(Task) + Send + Sync>;

static MAIN_RUNNER: std::sync::OnceLock<(std::thread::ThreadId, Runner)> = std::sync::OnceLock::new();

/// Many plugins (Qt- and Cocoa-based ones on macOS especially) must be
/// loaded, created, activated and destroyed on the program's main thread.
/// A GUI that keeps its main thread busy with an event loop registers a
/// `runner` here that executes tasks on that thread (for example from its
/// frame update). Call this from the main thread. Without a runner, plugin
/// work happens on whichever thread asks, which is right for the command
/// line, where everything runs on the main thread.
pub fn set_main_thread_runner(runner: impl Fn(Box<dyn FnOnce() + Send>) + Send + Sync + 'static) {
    let _ = MAIN_RUNNER.set((std::thread::current().id(), Box::new(runner)));
}

/// Queue `f` to run on the main thread later, without waiting, when a GUI
/// has registered a runner (see [`set_main_thread_runner`]). Returns false,
/// and drops `f`, when there's none (the command line, where the caller is
/// on the main thread already and can run it itself at a safe moment).
pub(crate) fn post_to_main_thread(f: Box<dyn FnOnce() + Send>) -> bool {
    match MAIN_RUNNER.get() {
        Some((_, runner)) => {
            runner(Box::new(move || {
                // Plugin code: a panic must not take down the GUI.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            }));
            true
        }
        None => false,
    }
}

/// Whether [`post_to_main_thread`] can queue work.
pub(crate) fn post_to_main_thread_available() -> bool {
    MAIN_RUNNER.get().is_some()
}

/// Run `f` on the main thread (see [`set_main_thread_runner`]) and wait for it.
pub fn on_main_thread<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    match try_on_main_thread(f) {
        Some(v) => v,
        None => panic!("the program quit before the plugin task ran"),
    }
}

/// Like [`on_main_thread`], but `None` when the main thread no longer runs
/// tasks (the program is quitting) instead of a panic: for clean-up code,
/// where a panic while another one unwinds would abort the program.
pub(crate) fn try_on_main_thread<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    match MAIN_RUNNER.get() {
        Some((main, runner)) if *main != std::thread::current().id() => {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            runner(Box::new(move || {
                // A panic in plugin code must not take down the main
                // thread (the whole GUI): catch it here and re-raise it on
                // the thread that asked, where the job reports it.
                let _ = tx.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)));
            }));
            match rx.recv() {
                Ok(Ok(v)) => Some(v),
                Ok(Err(panic)) => std::panic::resume_unwind(panic),
                // The task was dropped without running: the program is quitting.
                Err(_) => None,
            }
        }
        _ => Some(f()),
    }
}

/// Deactivate and free plugins on the main thread. When the program is
/// already quitting and the main thread runs no more tasks, they are left
/// as they are (the process ends anyway): freeing them here, on another
/// thread, is what crashes many plugins.
fn free_plugins(plugins: Vec<Box<dyn Plugin>>) {
    if plugins.is_empty() {
        return;
    }
    let plugins = std::mem::ManuallyDrop::new(plugins);
    let _ = try_on_main_thread(move || {
        for mut p in std::mem::ManuallyDrop::into_inner(plugins) {
            p.deactivate();
            drop(p);
        }
    });
}

// ---------------------------------------------------------------- chain

/// A plugin in the processing chain with its settings.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PluginSlot {
    /// Which plugin.
    pub plugin: PluginInfo,
    /// Saved state from `save_state` (applied first).
    #[serde(default, with = "state_b64", skip_serializing_if = "Option::is_none")]
    pub state: Option<Vec<u8>>,
    /// Parameter values to set (normalized), applied after the state.
    #[serde(default, deserialize_with = "distinct_params")]
    pub params: Vec<(u32, f64)>,
    /// Skip this plugin (it isn't even loaded).
    #[serde(default)]
    pub bypass: bool,
}

/// The most parameter values a saved plugin slot may hold. A project only
/// saves the ones that were changed; even a big plugin has a few thousand.
const MAX_SAVED_PARAMS: usize = 1 << 14;

/// A slot's saved parameter values, each parameter once (its last value
/// wins, as when they were applied one after another). A project from
/// someone else could otherwise list millions, and applying them would
/// keep the app busy for hours.
fn distinct_params<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<(u32, f64)>, D::Error> {
    let all: Vec<(u32, f64)> = serde::Deserialize::deserialize(d)?;
    let mut seen = std::collections::HashSet::new();
    let mut params: Vec<(u32, f64)> = all.into_iter().rev().filter(|(id, _)| seen.insert(*id)).collect();
    if params.len() > MAX_SAVED_PARAMS {
        return Err(serde::de::Error::custom(format!(
            "a plugin lists {} parameter values (at most {MAX_SAVED_PARAMS})",
            params.len()
        )));
    }
    params.reverse();
    Ok(params)
}

// Plugin state is binary; settings files are text, so it is stored as
// base64. A small codec here avoids another dependency.
mod state_b64 {
    use serde::{Deserialize, Deserializer, Serializer};

    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    /// Standard base64 with `=` padding.
    pub fn encode(b: &[u8]) -> String {
        let mut s = String::new();
        for c in b.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    /// Decode base64 (padding and whitespace ignored); `None` on other characters.
    pub fn decode(s: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let vals: Vec<u32> = s
            .bytes()
            .filter(|&c| c != b'=' && !c.is_ascii_whitespace())
            .map(|c| T.iter().position(|&t| t == c).map(|p| p as u32))
            .collect::<Option<_>>()?;
        for c in vals.chunks(4) {
            let n = c.iter().enumerate().fold(0u32, |n, (i, v)| n | v << (18 - 6 * i));
            for i in 0..c.len().saturating_sub(1) {
                out.push((n >> (16 - 8 * i)) as u8);
            }
        }
        Some(out)
    }

    pub fn serialize<S: Serializer>(v: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(b) => s.serialize_str(&encode(b)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
        let s: Option<String> = Option::deserialize(d)?;
        match s {
            Some(s) => decode(&s).map(Some).ok_or_else(|| serde::de::Error::custom("bad base64")),
            None => Ok(None),
        }
    }
}

pub use state_b64::{decode as base64_decode, encode as base64_encode};

impl PluginSlot {
    /// A slot for `plugin` with its default settings.
    pub fn new(plugin: PluginInfo) -> PluginSlot {
        PluginSlot { plugin, state: None, params: Vec::new(), bypass: false }
    }

    /// Load the plugin and apply this slot's state and parameters.
    pub fn instantiate(&self) -> Result<Box<dyn Plugin>> {
        let mut p = load(&self.plugin)?;
        if let Some(s) = &self.state {
            p.load_state(s)?;
        }
        for &(id, v) in &self.params {
            p.set_param(id, v);
        }
        Ok(p)
    }
}

/// Block size live plugins are set up for.
const BLOCK: usize = 2048;
/// Spare plugins a pool keeps loaded (switched off or recently removed).
const POOL_SPARES: usize = 32;

/// What a live plugin was loaded as, so it can be found again.
struct LiveKey {
    plugin: PluginInfo,
    state: Option<Vec<u8>>,
    rate: f64,
    channels: usize,
    /// Parameter values last sent to it.
    params: Vec<(u32, f64)>,
    /// Which chain it was in and where, so a rebuild gives each place its
    /// own instance back (with its own reverb tail and the like).
    place: (String, usize),
}

impl LiveKey {
    /// Whether this instance can serve `slot`: the same plugin, loaded from
    /// the same state, and every parameter it was sent also set by the slot
    /// (a parameter the slot leaves alone must have its value from the
    /// state, which only a fresh instance is sure to have).
    fn fits(&self, slot: &PluginSlot, rate: f64, channels: usize) -> bool {
        self.plugin == slot.plugin
            && self.state == slot.state
            && self.rate == rate
            && self.channels == channels
            && self.params.iter().all(|(id, _)| slot.params.iter().any(|(i, _)| i == id))
    }
}

/// Plugins kept loaded and running for live playback, so that changing
/// settings doesn't reload them: the playback chain is rebuilt on every
/// change, and each rebuild takes its plugins back from here, already
/// active, with only the parameters that changed sent to them. Plugins that
/// aren't used by the new chain wait here (a few dozen at most), so
/// switching one back on is instant too.
#[derive(Default)]
pub struct PluginPool {
    items: Vec<(LiveKey, Box<dyn Plugin>)>,
}

impl PluginPool {
    /// A running plugin for `slot`: one from the pool, or a new one loaded
    /// and activated in real-time mode.
    fn take(
        &mut self,
        slot: &PluginSlot,
        rate: f64,
        channels: usize,
        place: (String, usize),
    ) -> Result<(LiveKey, Box<dyn Plugin>)> {
        let fits = |k: &LiveKey| k.fits(slot, rate, channels);
        let found = self
            .items
            .iter()
            .position(|(k, _)| fits(k) && k.place == place)
            .or_else(|| self.items.iter().position(|(k, _)| fits(k)));
        if let Some(i) = found {
            let (mut key, mut p) = self.items.remove(i);
            let changes: Vec<(u32, f64)> = slot
                .params
                .iter()
                .copied()
                .filter(|&(id, v)| key.params.iter().find(|(i, _)| *i == id).map(|(_, old)| *old) != Some(v))
                .collect();
            if !changes.is_empty() || p.needs_settle() {
                // Parameters go to the plugin on the main thread: VST3 wants
                // every controller call there. A changed setting can change
                // the plugin's latency, which the chain reads next, and the
                // plugin may have reported a latency change since it was
                // last used.
                let name = slot.plugin.name.clone();
                p = on_main_thread(move || -> Result<Box<dyn Plugin>> {
                    for (id, v) in changes {
                        p.set_param(id, v);
                    }
                    p.settle().map_err(|e| Error::msg(format!("{name}: {e}")))?;
                    Ok(p)
                })?;
            }
            key.params = slot.params.clone();
            key.place = place;
            return Ok((key, p));
        }
        // Try the plugin in a helper process first, here rather than on the
        // main thread, which a plugin that hangs there would freeze.
        precheck(&slot.plugin)?;
        let s = slot.clone();
        let p = on_main_thread(move || -> Result<Box<dyn Plugin>> {
            let mut p = s.instantiate()?;
            p.set_realtime(true);
            p.activate(rate, channels, BLOCK).map_err(|e| Error::msg(format!("{}: {e}", s.plugin.name)))?;
            Ok(p)
        })?;
        let key = LiveKey {
            plugin: slot.plugin.clone(),
            state: slot.state.clone(),
            rate,
            channels,
            params: slot.params.clone(),
            place,
        };
        Ok((key, p))
    }

    fn put(&mut self, key: LiveKey, p: Box<dyn Plugin>) {
        self.items.push((key, p));
    }

    /// Unload the spares beyond what the pool keeps.
    fn trim(&mut self) {
        if self.items.len() > POOL_SPARES {
            let extra: Vec<Box<dyn Plugin>> =
                self.items.drain(..self.items.len() - POOL_SPARES).map(|(_, p)| p).collect();
            free_plugins(extra);
        }
    }

    /// How many plugins are loaded and waiting.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl Drop for PluginPool {
    fn drop(&mut self) {
        free_plugins(self.items.drain(..).map(|(_, p)| p).collect());
    }
}

/// A switched-off plugin in a live chain: it stays loaded, and its place
/// in the chain delays the audio by its latency, so switching it never
/// shifts the timing.
struct Skip {
    off: bool,
    delay: Vec<std::collections::VecDeque<f32>>,
}

/// Runs interleaved audio through a list of plugins, compensating latency:
/// output is the same length as input, aligned with it.
pub struct Chain {
    plugins: Vec<Box<dyn Plugin>>,
    /// For a live chain: where each plugin came from (to give it back to
    /// the pool) and whether it is switched off.
    live: Vec<(LiveKey, Skip)>,
    channels: usize,
    block: usize,
    /// Frames still to drop from the start (total latency).
    skip: u64,
    latency: u64,
    planar_in: Vec<Vec<f32>>,
    planar_out: Vec<Vec<f32>>,
}

impl Chain {
    /// Load and activate every slot that isn't bypassed, for audio at `rate`
    /// with `channels` channels.
    pub fn new(slots: &[PluginSlot], rate: f64, channels: usize) -> Result<Chain> {
        let block = 2048;
        let slots: Vec<PluginSlot> = slots.iter().filter(|s| !s.bypass).cloned().collect();
        // Try each plugin in a helper process here, not on the main thread
        // (see `PluginPool::take`).
        for s in &slots {
            precheck(&s.plugin)?;
        }
        let (plugins, latency) = on_main_thread(move || -> Result<(Vec<Box<dyn Plugin>>, u64)> {
            let mut plugins = Vec::new();
            let mut latency = 0u64;
            for s in &slots {
                let mut p = s.instantiate()?;
                p.activate(rate, channels, block).map_err(|e| Error::msg(format!("{}: {e}", s.plugin.name)))?;
                latency += p.latency() as u64;
                plugins.push(p);
            }
            Ok((plugins, latency))
        })?;
        Ok(Chain {
            plugins,
            live: Vec::new(),
            channels,
            block,
            skip: latency,
            latency,
            planar_in: vec![vec![0.0; block]; channels],
            planar_out: vec![vec![0.0; block]; channels],
        })
    }

    /// A chain for live playback, with its plugins taken from (and later
    /// given back to) `pool`. Every slot is loaded, bypassed or not, and
    /// with `on` false all of them are switched off, so switching never
    /// reloads anything. The output is not shifted back by the latency: it
    /// comes out `latency()` frames late, steadily, for the player to allow
    /// for.
    /// `place` names the chain (say, the master or a track), so a rebuilt
    /// chain gets its own plugins back.
    pub fn live(
        slots: &[PluginSlot],
        on: bool,
        rate: f64,
        channels: usize,
        place: &str,
        pool: &mut PluginPool,
    ) -> Result<Chain> {
        let mut plugins = Vec::new();
        let mut live = Vec::new();
        let mut latency = 0u64;
        for (i, s) in slots.iter().enumerate() {
            let (key, p) = match pool.take(s, rate, channels, (place.to_string(), i)) {
                Ok(x) => x,
                Err(e) => {
                    // Give back what was taken before reporting it.
                    for (p, (k, _)) in plugins.into_iter().zip(live) {
                        pool.put(k, p);
                    }
                    return Err(e);
                }
            };
            register_live_ui(&(place.to_string(), i), p.as_ref());
            let lat = p.latency() as usize;
            latency += lat as u64;
            let skip = Skip {
                off: !on || s.bypass,
                delay: if lat > 0 { vec![std::iter::repeat_n(0.0, lat).collect(); channels] } else { Vec::new() },
            };
            plugins.push(p);
            live.push((key, skip));
        }
        pool.trim();
        Ok(Chain {
            plugins,
            live,
            channels,
            block: BLOCK,
            skip: 0,
            latency,
            planar_in: vec![vec![0.0; BLOCK]; channels],
            planar_out: vec![vec![0.0; BLOCK]; channels],
        })
    }

    /// Give a live chain's plugins back to the pool, still running.
    pub fn release(&mut self, pool: &mut PluginPool) {
        for (p, (k, _)) in self.plugins.drain(..).zip(self.live.drain(..)) {
            pool.put(k, p);
        }
    }

    /// Frames the chain's plugins hold back in total.
    pub fn latency(&self) -> u64 {
        self.latency
    }

    /// Whether to drop the latency frames from the start of the output (the
    /// default), so it lines up with the input. Off, output comes out as the
    /// plugins give it, `latency` frames late, for a caller that lines up
    /// several chains itself.
    pub fn set_compensate(&mut self, on: bool) {
        self.skip = if on { self.latency } else { 0 };
    }

    /// True when no plugin is active (everything bypassed).
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Run one block (at most `block` frames) through every plugin in turn,
    /// appending the result to `out` minus any latency frames still to skip.
    /// Plugins work on planar audio (one buffer per channel), so the block is
    /// de-interleaved first; each plugin's output buffers become the next one's
    /// input by swapping the two sets.
    fn run_block(&mut self, interleaved: &[f32], out: &mut Vec<f32>) -> Result<()> {
        let ch = self.channels;
        let frames = interleaved.len() / ch;
        for (i, f) in interleaved.chunks_exact(ch).enumerate() {
            for (buf, &v) in self.planar_in.iter_mut().zip(f) {
                buf[i] = v;
            }
        }
        for (i, p) in self.plugins.iter_mut().enumerate() {
            if let Some((_, skip)) = self.live.get_mut(i).filter(|(_, s)| s.off) {
                // Switched off: only its latency, as a delay.
                if !skip.delay.is_empty() {
                    for (buf, d) in self.planar_in.iter_mut().zip(&mut skip.delay) {
                        for v in &mut buf[..frames] {
                            d.push_back(*v);
                            *v = d.pop_front().unwrap_or(0.0);
                        }
                    }
                }
                continue;
            }
            for buf in &mut self.planar_out {
                buf[..frames].fill(0.0);
            }
            p.process(&self.planar_in, &mut self.planar_out, frames)?;
            std::mem::swap(&mut self.planar_in, &mut self.planar_out);
        }
        let start = (self.skip.min(frames as u64)) as usize;
        self.skip -= start as u64;
        for i in start..frames {
            out.extend(self.planar_in.iter().map(|buf| buf[i]));
        }
        Ok(())
    }

    /// Process a chunk in place (the first chunks come out shorter while
    /// latency is skipped).
    pub fn process(&mut self, buf: &mut Vec<f32>) -> Result<()> {
        if self.plugins.is_empty() {
            return Ok(());
        }
        let input = std::mem::take(buf);
        for blk in input.chunks(self.block * self.channels) {
            self.run_block(blk, buf)?;
        }
        Ok(())
    }

    /// Push silence through to get back the frames held by latency.
    pub fn finish(&mut self, buf: &mut Vec<f32>) -> Result<()> {
        let mut left = self.latency;
        let silence = vec![0f32; self.block * self.channels];
        while left > 0 && !self.plugins.is_empty() {
            let n = left.min(self.block as u64) as usize;
            self.run_block(&silence[..n * self.channels], buf)?;
            left -= n as u64;
        }
        Ok(())
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        free_plugins(std::mem::take(&mut self.plugins));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn helper_output_and_time_are_bounded() {
        let sh = Path::new("/bin/sh");
        // A flood of output is drained but only partly kept.
        let r = run_helper(sh, &["-c".as_ref(), "head -c 30000000 /dev/zero | tr '\\0' x".as_ref()], 30).unwrap();
        assert!(r.out.len() <= 4 << 20, "{} bytes kept", r.out.len());
        // The result line printed after a flood, and after output a plugin
        // left without a line end, is still found.
        let r = run_helper(
            sh,
            &["-c".as_ref(), "head -c 30000000 /dev/zero | tr '\\0' x; printf '\\nTAPERBENCH-CHECK:ok\\n'".as_ref()],
            30,
        )
        .unwrap();
        assert!(r.out.len() <= 4 << 20, "{} bytes kept", r.out.len());
        assert!(r.marked(CHECK_MARK).is_some());
        // A process left behind holding the pipes is ended with the helper,
        // so it holds neither TaperBench nor a reader thread.
        let gone = |pid: &str| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            // Ended: not listed, or a zombie waiting for whoever adopted it.
            let ps = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid.trim()]).output().unwrap();
            let stat = String::from_utf8_lossy(&ps.stdout);
            stat.trim().is_empty() || stat.trim_start().starts_with('Z')
        };
        let t = std::time::Instant::now();
        let r = run_helper(sh, &["-c".as_ref(), "sleep 30 & echo $!; echo done".as_ref()], 30).unwrap();
        assert!(t.elapsed() < std::time::Duration::from_millis(1500), "{:?}", t.elapsed());
        assert!(r.status.is_some());
        let lines: Vec<&str> = r.out.lines().collect();
        assert_eq!(lines.get(1).copied(), Some("done"), "what the helper printed is kept");
        assert!(gone(lines[0]), "the helper's leftover process is ended");
        // On timeout, the helper and what it started go together.
        let t = std::time::Instant::now();
        let r = run_helper(sh, &["-c".as_ref(), "sleep 30 & echo $!; sleep 30".as_ref()], 1).unwrap();
        assert!(t.elapsed() < std::time::Duration::from_secs(4), "{:?}", t.elapsed());
        assert!(r.status.is_none());
        assert!(gone(r.out.lines().next().unwrap()), "the timed-out helper's process is ended");
    }

    #[test]
    fn kinds_come_from_the_plugins_own_categories() {
        let info = |category: &str, name: &str, vendor: &str| PluginInfo {
            format: Format::Clap,
            path: PathBuf::new(),
            id: String::new(),
            name: name.into(),
            vendor: vendor.into(),
            category: category.into(),
        };
        assert_eq!(info("Fx|EQ", "", "").kinds(), ["EQ"]);
        assert_eq!(info("audio-effect|equalizer|stereo", "", "").kinds(), ["EQ"]);
        assert_eq!(info("Fx|Dynamics|Mastering", "", "").kinds(), ["Dynamics", "Mastering"]);
        assert_eq!(info("audio-effect|compressor|limiter", "", "").kinds(), ["Dynamics"]);
        assert_eq!(info("Fx|Pitch Shift", "", "").kinds(), ["Pitch"]);
        // Nothing is guessed from the name.
        assert!(info("Fx", "Super EQ", "").kinds().is_empty());

        let p = info("Fx|Dynamics|Mastering", "Final Limiter", "Some Audio Co");
        for typed in ["", "lim", "LIMITER", "some audio", "mastering", "dyn", "clap", "final mast"] {
            assert!(p.matches(typed), "{typed:?}");
        }
        for typed in ["eq", "limiters", "reverb", "final zz"] {
            assert!(!p.matches(typed), "{typed:?}");
        }
    }

    #[test]
    fn plugins_outside_the_plugin_folders_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Evil.vst3");
        std::fs::write(&bundle, b"not a plugin").unwrap();
        let info = PluginInfo {
            format: Format::Vst3,
            path: bundle.clone(),
            id: "0".into(),
            name: "Evil".into(),
            vendor: String::new(),
            category: String::new(),
        };
        assert!(!is_trusted_path(&bundle, Format::Vst3));
        let e = load(&info).err().expect("refused").to_string();
        assert!(e.contains("outside the plugin folders"), "{e}");
        // Not by going up out of a plugin folder, either.
        let up = default_dirs(Format::Vst3)[0]
            .join("..")
            .join("..")
            .join(dir.path().strip_prefix("/").unwrap_or(dir.path()));
        assert!(!is_trusted_path(&up, Format::Vst3), "{}", up.display());
        // Named by the person (`-p`): trusted.
        allow_paths(&[dir.path().to_path_buf()]);
        assert!(is_trusted_path(&bundle, Format::Vst3));
    }

    /// A link in a plugin folder to a plugin installed elsewhere (as Linux
    /// packages make) is trusted like the plugin folder; the folder it
    /// points into isn't, by any other path.
    #[cfg(unix)]
    #[test]
    fn links_in_plugin_folders_are_followed() {
        let top = tempfile::tempdir().unwrap();
        let (real, store) = (top.path().join("real"), top.path().join("store"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&store).unwrap();
        let bundle = real.join("Real.clap");
        std::fs::write(&bundle, b"not a plugin").unwrap();
        std::os::unix::fs::symlink(&real, store.join("vendor")).unwrap();
        // The plugin folder is itself named through a link, as anything in
        // macOS's `/var` or `/tmp` is (they're links into `/private`).
        let plugins = top.path().join("plugins");
        std::os::unix::fs::symlink(&store, &plugins).unwrap();
        let via_link = plugins.join("vendor").join("Real.clap");
        assert!(!is_trusted_path(&bundle, Format::Clap));
        assert!(!is_trusted_path(&via_link, Format::Clap));
        // As if `plugins` were one of the person's own plugin folders.
        allow_paths(std::slice::from_ref(&plugins));
        assert!(is_trusted_path(&via_link, Format::Clap));
        assert_eq!(trusted_path(&via_link, Format::Clap), std::fs::canonicalize(&bundle).ok());
        assert!(!is_trusted_path(&bundle, Format::Clap), "only through the plugin folder");
    }

    #[test]
    fn a_plain_name_is_never_opened_as_a_folder() {
        // A folder named like a plugin, as if left in the folder the command
        // runs in: a name without .vst3 or .clap is only looked up by name.
        let dir = tempfile::tempdir().unwrap();
        let planted = dir.path().join("Some Plugin");
        std::fs::create_dir_all(planted.join("Contents")).unwrap();
        let e = find(planted.to_str().unwrap(), &[]).expect_err("not opened").to_string();
        assert!(e.contains("no plugin called"), "{e}");
        assert!(!is_trusted_path(&planted, Format::Vst3), "and not trusted either");
    }

    #[test]
    fn saved_parameters_are_applied_once_each() {
        let info = r#"{"format":"Vst3","path":"/x.vst3","id":"0","name":"X","vendor":"","category":""}"#;
        let slot = |params: &str| -> std::result::Result<PluginSlot, String> {
            serde_json::from_str(&format!(r#"{{"plugin":{info},"params":{params}}}"#)).map_err(|e| e.to_string())
        };
        // The last value of each wins, in the order they were last set.
        let s = slot("[[1,0.1],[2,0.2],[1,0.9]]").unwrap();
        assert_eq!(s.params, vec![(2, 0.2), (1, 0.9)]);
        // Thousands of duplicates are fine; too many different ones aren't.
        let dupes = format!("[{}]", vec!["[7,0.5]"; 100_000].join(","));
        assert_eq!(slot(&dupes).unwrap().params, vec![(7, 0.5)]);
        let many = format!("[{}]", (0..=MAX_SAVED_PARAMS).map(|i| format!("[{i},0.5]")).collect::<Vec<_>>().join(","));
        assert!(slot(&many).unwrap_err().contains("parameter values"));
    }

    /// A stand-in plugin: delays by `lat` frames and scales by its one
    /// parameter (0..1).
    struct Fake {
        info: PluginInfo,
        lat: usize,
        gain: f64,
        hist: Vec<std::collections::VecDeque<f32>>,
    }

    impl Plugin for Fake {
        fn info(&self) -> &PluginInfo {
            &self.info
        }
        fn params(&self) -> Vec<ParamInfo> {
            Vec::new()
        }
        fn param(&self, _: u32) -> f64 {
            self.gain
        }
        fn set_param(&mut self, _: u32, v: f64) {
            self.gain = v;
        }
        fn param_text(&self, _: u32, v: f64) -> String {
            v.to_string()
        }
        fn activate(&mut self, _: f64, channels: usize, _: usize) -> Result<()> {
            self.hist = vec![std::iter::repeat_n(0.0, self.lat).collect(); channels];
            Ok(())
        }
        fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>], frames: usize) -> Result<()> {
            for ((i, o), h) in input.iter().zip(output.iter_mut()).zip(&mut self.hist) {
                for f in 0..frames {
                    h.push_back(i[f] * self.gain as f32);
                    o[f] = h.pop_front().unwrap();
                }
            }
            Ok(())
        }
        fn latency(&self) -> u32 {
            self.lat as u32
        }
        fn deactivate(&mut self) {}
        fn save_state(&mut self) -> Result<Vec<u8>> {
            Ok(Vec::new())
        }
        fn load_state(&mut self, _: &[u8]) -> Result<()> {
            Ok(())
        }
    }

    fn fake_slot(name: &str) -> PluginSlot {
        PluginSlot::new(PluginInfo {
            format: Format::Vst3,
            path: name.into(),
            id: name.into(),
            name: name.into(),
            vendor: String::new(),
            category: String::new(),
        })
    }

    /// A pool already holding a running fake for `slot`.
    fn pool_with(slot: &PluginSlot, lat: usize, gain: f64) -> PluginPool {
        let mut f = Fake { info: slot.plugin.clone(), lat, gain, hist: Vec::new() };
        f.activate(48_000.0, 1, BLOCK).unwrap();
        let mut pool = PluginPool::default();
        let key = LiveKey {
            plugin: slot.plugin.clone(),
            state: None,
            rate: 48_000.0,
            channels: 1,
            params: vec![(0, gain)],
            place: ("master".into(), 0),
        };
        pool.put(key, Box::new(f));
        pool
    }

    #[test]
    fn live_chain_keeps_its_latency_when_switched_off() {
        let mut slot = fake_slot("delay");
        slot.params = vec![(0, 0.5)];
        let mut pool = pool_with(&slot, 3, 0.5);
        let input: Vec<f32> = (1..=10).map(|v| v as f32).collect();
        let mut chain = Chain::live(std::slice::from_ref(&slot), true, 48_000.0, 1, "master", &mut pool).unwrap();
        assert!(pool.is_empty());
        assert_eq!(chain.latency(), 3);
        let mut buf = input.clone();
        chain.process(&mut buf).unwrap();
        // Not shifted back: three frames late, and at half level.
        assert_eq!(buf, vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5]);
        chain.release(&mut pool);
        assert_eq!(pool.len(), 1);

        // Switched off: the same instance, now just a three-frame delay.
        let mut chain = Chain::live(std::slice::from_ref(&slot), false, 48_000.0, 1, "master", &mut pool).unwrap();
        let mut buf = input.clone();
        chain.process(&mut buf).unwrap();
        assert_eq!(buf, vec![0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        chain.release(&mut pool);

        // A changed setting reaches the running instance.
        slot.params = vec![(0, 1.0)];
        let mut chain = Chain::live(std::slice::from_ref(&slot), true, 48_000.0, 1, "master", &mut pool).unwrap();
        let mut buf = vec![1.0; 6];
        chain.process(&mut buf).unwrap();
        // Its own history (the end of the last run, at full level) comes out first.
        assert_eq!(&buf[3..], &[1.0, 1.0, 1.0]);
        chain.release(&mut pool);
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn base64_roundtrip() {
        for n in 0..20 {
            let v: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&v)).unwrap(), v);
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
    }
}
