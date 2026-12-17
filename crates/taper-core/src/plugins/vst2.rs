//! VST2 plugins: finding, listing, loading and running them, and showing
//! their windows.
//!
//! Steinberg no longer licenses the VST2 SDK, so TaperBench doesn't use it:
//! the interface (the numbers and memory layouts a host and a plugin must
//! agree on) is written out in the [`abi`] module, and this host is written
//! from that, for TaperBench, by Claude (an AI model). No code from the SDK
//! or from any other project was copied, translated or adapted into
//! either; a line-by-line review against two other implementations checked
//! that none had slipped in. See `docs/src/vst2-provenance.md`.
//!
//! What a VST2 plugin is: a shared library (`.dll` on Windows, a `.vst`
//! bundle on macOS, `.so` on Linux) exporting one function that makes a
//! plugin instance, an [`abi::Effect`]. The host then talks to the instance
//! through its `dispatch` function (requests numbered in [`abi::op`]) and
//! calls its `process` function for audio; the plugin talks back through
//! the host callback given when it was made ([`host_callback`]).
//!
//! Not supported: "shell" libraries that hold many plugins (Waves'
//! WaveShell, for one: install those plugins' VST3 versions instead),
//! plugins without the replacing `process` call (from the format's first
//! version) and instruments.

use std::ffi::{c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[path = "vst2_abi.rs"]
pub mod abi;

use super::window as native;
use super::{Format, ParamInfo, Plugin, PluginInfo, PluginUi};
use crate::error::{Error, Result};

use abi::{op, Effect};

// ---------------------------------------------------------------- finding

/// The library file inside a plugin bundle (a `.vst` folder, as on macOS
/// and for some Linux plugins), or the path itself for a plain library.
fn binary_path(path: &Path) -> Result<PathBuf> {
    if path.is_file() {
        return Ok(path.to_path_buf());
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (dir, want) = if cfg!(target_os = "macos") {
        (path.join("Contents/MacOS"), None)
    } else {
        (path.to_path_buf(), Some(if cfg!(windows) { "dll" } else { "so" }))
    };
    let named = match want {
        None => dir.join(&stem),
        Some(ext) => dir.join(format!("{stem}.{ext}")),
    };
    if named.is_file() {
        return Ok(named);
    }
    // The bundle was renamed: take its one library, if it has exactly one.
    let files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file() && want.is_none_or(|x| super::has_ext(p, x)))
                .collect()
        })
        .unwrap_or_default();
    match files.as_slice() {
        [only] => Ok(only.clone()),
        _ => Err(Error::msg(format!("{} has no plugin library for this computer", path.display()))),
    }
}

/// Whether `path` could be a VST2 plugin by its name: a `.vst` bundle, or a
/// library with this system's extension.
pub fn is_candidate(path: &Path) -> bool {
    super::has_ext(path, "vst")
        || (cfg!(windows) && super::has_ext(path, "dll"))
        || (cfg!(target_os = "linux") && super::has_ext(path, "so"))
}

/// The possible VST2 plugins under `dirs`, up to six folders deep. Other
/// formats' bundles aren't looked inside (a VST3 bundle holds a `.so` on
/// Linux), nor are `.vst` bundles themselves.
pub fn find(dirs: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if is_candidate(&p) {
                out.push(p);
            } else if p.is_dir()
                && depth < 6
                && !["vst3", "clap", "component", "app", "lv2"].iter().any(|x| super::has_ext(&p, x))
            {
                walk(&p, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for d in dirs {
        walk(d, 0, &mut out);
    }
    out
}

/// The VST2 folder Windows programs share, from the registry
/// (`HKEY_LOCAL_MACHINE\SOFTWARE\VST`, value `VSTPluginsPath`), which
/// installers and recording programs set.
#[cfg(windows)]
pub fn registry_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }
    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    // Text values; REG_EXPAND_SZ ones come back expanded.
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide("SOFTWARE\\VST"), wide("VSTPluginsPath"));
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        )
    };
    if r != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = std::ffi::OsString::from_wide(&buf[..len]);
    (!s.is_empty()).then(|| PathBuf::from(s))
}

// ---------------------------------------------------------------- module

/// A loaded plugin library, kept loaded for the rest of the run (many
/// plugins misbehave when unloaded).
struct Module {
    entry: abi::EntryPoint,
}

impl Module {
    /// Open the library at `path` once per run; later calls share it.
    /// `Ok(None)`: it isn't a VST2 plugin (it exports no entry point), as
    /// many libraries in plugin folders are not.
    fn open(path: &Path) -> Result<Option<Arc<Module>>> {
        static CACHE: Mutex<Vec<(PathBuf, Arc<Module>)>> = Mutex::new(Vec::new());
        if let Some((_, m)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| p == path) {
            return Ok(Some(m.clone()));
        }
        let bin = binary_path(path)?;
        let lib = unsafe { libloading::Library::new(&bin) }
            .map_err(|e| Error::msg(format!("{}: can't load ({e})", path.display())))?;
        super::LOADED.store(true, Ordering::Relaxed);
        let entry =
            abi::ENTRY_NAMES.iter().find_map(|name| unsafe { lib.get::<abi::EntryPoint>(*name).ok().map(|f| *f) });
        let Some(entry) = entry else {
            std::mem::forget(lib);
            return Ok(None);
        };
        std::mem::forget(lib);
        let m = Arc::new(Module { entry });
        CACHE.lock().unwrap_or_else(|e| e.into_inner()).push((path.to_path_buf(), m.clone()));
        Ok(Some(m))
    }

    /// A new instance, or an error saying why there isn't one.
    fn instance(&self, path: &Path) -> Result<*mut Effect> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", path.display()));
        let effect = unsafe { (self.entry)(host_callback) };
        if effect.is_null() {
            return Err(fail("the plugin didn't start"));
        }
        if unsafe { (*effect).id_tag } != abi::ID_TAG {
            return Err(fail("not a VST2 plugin"));
        }
        Ok(effect)
    }
}

/// Send `effect` a request.
unsafe fn dispatch(effect: *mut Effect, opcode: i32, index: i32, value: isize, ptr: *mut c_void, opt: f32) -> isize {
    match (*effect).dispatch {
        Some(d) => d(effect, opcode, index, value, ptr, opt),
        None => 0,
    }
}

/// Text a plugin writes into a buffer of ours. The interface's own limits
/// are short (8 to 64 bytes); plugins often write more, so the buffer is
/// far bigger and always ends with a zero.
unsafe fn text(effect: *mut Effect, opcode: i32, index: i32) -> String {
    let mut buf = [0u8; 512];
    dispatch(effect, opcode, index, 0, buf.as_mut_ptr() as *mut c_void, 0.0);
    buf[511] = 0;
    CStr::from_bytes_until_nul(&buf).map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default()
}

/// The words for a VST2 category that [`PluginInfo::kinds`] understands
/// (VST3's), so VST2 plugins group with the rest.
fn category_words(category: isize) -> &'static str {
    match category {
        abi::category::ANALYSIS => "Fx|Analyzer",
        abi::category::MASTERING => "Fx|Mastering",
        abi::category::SPATIAL => "Fx|Spatial",
        abi::category::ROOM => "Fx|Reverb",
        abi::category::SURROUND => "Fx|Surround",
        abi::category::RESTORATION => "Fx|Restoration",
        abi::category::GENERATOR => "Fx|Generator",
        _ => "Fx",
    }
}

/// The ID TaperBench keeps for a VST2 plugin: its registered
/// four-character code, in hex.
fn id_text(registered_id: i32) -> String {
    format!("{:08X}", registered_id as u32)
}

/// The effect plugin in the library or bundle at `path` (none when it
/// isn't a VST2 plugin, or is an instrument).
pub fn list(path: &Path) -> Result<Vec<PluginInfo>> {
    let Some(module) = Module::open(path)? else { return Ok(Vec::new()) };
    let effect = module.instance(path)?;
    unsafe {
        dispatch(effect, op::OPEN, 0, 0, std::ptr::null_mut(), 0.0);
        let category = dispatch(effect, op::CATEGORY, 0, 0, std::ptr::null_mut(), 0.0);
        let e = &*effect;
        let fail = |w: &str| Err(Error::msg(format!("{}: {w}", path.display())));
        let result = if category == abi::category::SHELL {
            fail("holds several plugins in one file (a \"shell\"), which TaperBench can't load; install their VST3 versions")
        } else if category == abi::category::INSTRUMENT
            || e.features & abi::feature::INSTRUMENT != 0
            || e.output_count < 1
        {
            // Instruments, and anything with no audio out, aren't effects.
            Ok(Vec::new())
        } else {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut name = text(effect, op::NAME, 0);
            if name.is_empty() {
                name = text(effect, op::PRODUCT, 0);
            }
            if name.is_empty() {
                name = stem;
            }
            Ok(vec![PluginInfo {
                format: Format::Vst2,
                path: path.to_path_buf(),
                id: id_text(e.registered_id),
                name,
                vendor: text(effect, op::VENDOR, 0),
                category: category_words(category).to_string(),
            }])
        };
        dispatch(effect, op::CLOSE, 0, 0, std::ptr::null_mut(), 0.0);
        result
    }
}

// ---------------------------------------------------------------- host side

/// What the host callback needs to know about one instance. Shared between
/// the instance, its window and the callback.
struct Shared {
    name: String,
    effect: AtomicUsize,
    rate: AtomicUsize,
    block: AtomicIsize,
    level: AtomicIsize,
    /// Parameters changed in the plugin's window, waiting for `take_edits`.
    edits: Mutex<Vec<(u32, f64)>>,
    /// The transport, as the plugin reads it during `process`. Written only
    /// by the thread that processes, just before it calls the plugin.
    time: std::cell::UnsafeCell<abi::Transport>,
    /// The plugin's window (and its handle, for resizing).
    window: Mutex<Option<native::Window>>,
    handle: Mutex<Option<native::Handle>>,
    /// The plugin's window has been opened.
    open: AtomicBool,
}

// The raw parts are only touched as described on each field.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn effect(&self) -> *mut Effect {
        self.effect.load(Ordering::Acquire) as *mut Effect
    }
}

/// Every live instance, by its [`Effect`]'s address, for the host
/// callback. A fixed table of atomics, so the callback (which many plugins
/// call from the audio thread, every block) never waits on a lock.
const SLOTS: usize = 256;
static INSTANCES: [(AtomicUsize, AtomicUsize); SLOTS] = [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; SLOTS];
static INSTANCES_WRITE: Mutex<()> = Mutex::new(());

fn register(effect: *mut Effect, shared: &Arc<Shared>) -> Result<()> {
    let _w = INSTANCES_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    for (e, s) in &INSTANCES {
        if e.load(Ordering::Acquire) == 0 {
            s.store(Arc::as_ptr(shared) as usize, Ordering::Release);
            e.store(effect as usize, Ordering::Release);
            return Ok(());
        }
    }
    Err(Error::msg("too many VST2 plugins open at once"))
}

fn unregister(effect: *mut Effect) {
    let _w = INSTANCES_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    for (e, s) in &INSTANCES {
        if e.load(Ordering::Acquire) == effect as usize {
            e.store(0, Ordering::Release);
            s.store(0, Ordering::Release);
        }
    }
}

/// The instance's shared state. Valid while the instance lives: it's
/// unregistered before its `Shared` can go.
unsafe fn shared_of<'a>(effect: *mut Effect) -> Option<&'a Shared> {
    if effect.is_null() {
        return None;
    }
    INSTANCES.iter().find(|(e, _)| e.load(Ordering::Acquire) == effect as usize).and_then(|(_, s)| {
        let p = s.load(Ordering::Acquire) as *const Shared;
        (!p.is_null()).then(|| &*p)
    })
}

/// Copy `s` into a plugin's text buffer of `len` bytes, ending it with a zero.
unsafe fn put_text(ptr: *mut c_void, len: usize, s: &str) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let n = s.len().min(len - 1);
    std::ptr::copy_nonoverlapping(s.as_ptr(), ptr as *mut u8, n);
    *(ptr as *mut u8).add(n) = 0;
}

/// What TaperBench answers when a plugin asks the host something. Requests
/// it doesn't handle get 0, which the interface reads as "not supported".
unsafe extern "C" fn host_callback(
    effect: *mut Effect,
    opcode: i32,
    index: i32,
    value: isize,
    ptr: *mut c_void,
    opt: f32,
) -> isize {
    use abi::host_op as h;
    let shared = shared_of(effect);
    match opcode {
        h::VERSION => abi::HOST_VERSION,
        h::PARAM_CHANGED => {
            if let (Some(s), Ok(i)) = (shared, u32::try_from(index)) {
                let mut edits = s.edits.lock().unwrap_or_else(|e| e.into_inner());
                edits.retain(|(id, _)| *id != i);
                edits.push((i, (opt as f64).clamp(0.0, 1.0)));
            }
            0
        }
        h::IDLE | h::UPDATE_DISPLAY | h::EDIT_START | h::EDIT_END | h::IO_CHANGED => 1,
        h::TIME => match shared {
            Some(s) => s.time.get() as isize,
            None => 0,
        },
        h::SAMPLE_RATE => shared.map_or(0, |s| s.rate.load(Ordering::Relaxed) as isize),
        h::BLOCK_SIZE => shared.map_or(0, |s| s.block.load(Ordering::Relaxed)),
        h::PROCESS_LEVEL => shared.map_or(0, |s| s.level.load(Ordering::Relaxed)),
        h::RESIZE_WINDOW => {
            let Some(s) = shared else { return 0 };
            let handle = *s.handle.lock().unwrap_or_else(|e| e.into_inner());
            match handle {
                Some(win) if index > 0 && value > 0 => {
                    native::resize(win, index as f64, value as f64);
                    1
                }
                _ => 0,
            }
        }
        h::VENDOR => {
            put_text(ptr, 64, "TaperBench");
            1
        }
        h::PRODUCT => {
            put_text(ptr, 64, "TaperBench");
            1
        }
        h::HOST_VERSION => {
            let v = env!("CARGO_PKG_VERSION").split('.').map(|p| p.parse::<isize>().unwrap_or(0)).collect::<Vec<_>>();
            v.first().copied().unwrap_or(0) * 1000
                + v.get(1).copied().unwrap_or(0) * 100
                + v.get(2).copied().unwrap_or(0)
        }
        // Capability questions get "don't know": plugins then do without.
        h::ASK_FEATURE => 0,
        h::LANGUAGE => 1,
        _ => 0,
    }
}

// ---------------------------------------------------------------- instance

/// A VST2 plugin instance.
pub struct Vst2Plugin {
    info: PluginInfo,
    effect: *mut Effect,
    shared: Arc<Shared>,
    /// Parameter changes waiting for the next block (set from the audio
    /// thread, as most plugins expect while processing).
    pending: Vec<(u32, f64)>,
    /// Each parameter's value when the plugin was made, as its default.
    defaults: Vec<f32>,
    active: bool,
    realtime: bool,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
    rate: f64,
    pos: f64,
    _module: Arc<Module>,
}

// One thread at a time uses the instance; its window lives on the main
// thread (see `Shared`).
unsafe impl Send for Vst2Plugin {}

impl Vst2Plugin {
    /// Make and open the plugin `info` describes. Run on the main thread
    /// (see [`super::load`]).
    pub fn load(info: &PluginInfo) -> Result<Vst2Plugin> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", info.name));
        let module = Module::open(&info.path)?.ok_or_else(|| fail("not a VST2 plugin"))?;
        let effect = module.instance(&info.path)?;
        let shared = Arc::new(Shared {
            name: info.name.clone(),
            effect: AtomicUsize::new(effect as usize),
            rate: AtomicUsize::new(48_000),
            block: AtomicIsize::new(1024),
            level: AtomicIsize::new(abi::level::OFFLINE),
            edits: Mutex::new(Vec::new()),
            time: std::cell::UnsafeCell::new(abi::Transport::default()),
            window: Mutex::new(None),
            handle: Mutex::new(None),
            open: AtomicBool::new(false),
        });
        let close = || unsafe {
            dispatch(effect, op::CLOSE, 0, 0, std::ptr::null_mut(), 0.0);
        };
        if let Err(e) = register(effect, &shared) {
            close();
            return Err(e);
        }
        unsafe {
            dispatch(effect, op::OPEN, 0, 0, std::ptr::null_mut(), 0.0);
            let e = &*effect;
            if e.process.is_none() || e.features & abi::feature::REPLACING == 0 {
                unregister(effect);
                close();
                return Err(fail("is too old a VST plugin (it can't replace its output)"));
            }
            if e.output_count < 1 {
                unregister(effect);
                close();
                return Err(fail("has no audio outputs"));
            }
            let defaults = match e.get_param {
                Some(g) => (0..e.param_count.max(0)).map(|i| g(effect, i)).collect(),
                None => Vec::new(),
            };
            Ok(Vst2Plugin {
                info: info.clone(),
                effect,
                shared,
                pending: Vec::new(),
                defaults,
                active: false,
                realtime: false,
                in_bufs: Vec::new(),
                out_bufs: Vec::new(),
                rate: 48_000.0,
                pos: 0.0,
                _module: module,
            })
        }
    }

    fn e(&self) -> &Effect {
        unsafe { &*self.effect }
    }

    /// `id` as a parameter index the plugin has. VST2 parameters are
    /// indexes, and many plugins use one without checking it, so an index
    /// from a project file (someone else's) must be in range first.
    fn index(&self, id: u32) -> Option<i32> {
        i32::try_from(id).ok().filter(|&i| i < self.e().param_count)
    }

    /// Values are normalized (0..1); one from a project (NaN, -5) is kept
    /// in range, and a value that isn't a number isn't passed on.
    fn set_now(&self, id: u32, v: f64) {
        if !v.is_finite() {
            return;
        }
        if let (Some(set), Some(i)) = (self.e().set_param, self.index(id)) {
            unsafe { set(self.effect, i, v.clamp(0.0, 1.0) as f32) };
        }
    }

    /// The plugin's current settings: its own block of data for plugins
    /// that keep one ([`abi::feature::SETTINGS_BLOB`]), otherwise every parameter.
    fn state(effect: *mut Effect) -> Result<Vec<u8>> {
        unsafe {
            let e = &*effect;
            let mut out = Vec::from(STATE_MAGIC);
            if e.features & abi::feature::SETTINGS_BLOB != 0 {
                let mut data: *mut c_void = std::ptr::null_mut();
                let n = dispatch(effect, op::GET_SETTINGS, 0, 0, &mut data as *mut *mut c_void as *mut c_void, 0.0);
                if n > 0 && !data.is_null() {
                    out.push(STATE_BLOB);
                    out.extend_from_slice(std::slice::from_raw_parts(data as *const u8, n as usize));
                    return Ok(out);
                }
            }
            out.push(STATE_PARAMS);
            let program = dispatch(effect, op::GET_PROGRAM, 0, 0, std::ptr::null_mut(), 0.0) as i32;
            out.extend_from_slice(&program.to_le_bytes());
            if let Some(g) = e.get_param {
                for i in 0..e.param_count.max(0) {
                    out.extend_from_slice(&g(effect, i).to_le_bytes());
                }
            }
            Ok(out)
        }
    }
}

/// How TaperBench's saved VST2 settings start, then [`STATE_BLOB`] and the
/// plugin's own data, or [`STATE_PARAMS`], the program number and each
/// parameter's value (little-endian).
const STATE_MAGIC: &[u8; 4] = b"TTv2";
const STATE_BLOB: u8 = 1;
const STATE_PARAMS: u8 = 2;

impl Plugin for Vst2Plugin {
    fn info(&self) -> &PluginInfo {
        &self.info
    }

    fn params(&self) -> Vec<ParamInfo> {
        (0..self.e().param_count.max(0))
            .map(|i| ParamInfo {
                id: i as u32,
                name: unsafe { text(self.effect, op::PARAM_NAME, i) },
                unit: unsafe { text(self.effect, op::PARAM_UNIT, i) },
                default: self.defaults.get(i as usize).copied().unwrap_or(0.0) as f64,
                steps: 0,
                read_only: false,
                hidden: false,
                bypass: false,
            })
            .collect()
    }

    fn param(&self, id: u32) -> f64 {
        if let Some(&(_, v)) = self.pending.iter().rev().find(|(i, _)| *i == id) {
            return v;
        }
        match (self.e().get_param, self.index(id)) {
            (Some(g), Some(i)) => unsafe { g(self.effect, i) as f64 },
            _ => 0.0,
        }
    }

    fn set_param(&mut self, id: u32, v: f64) {
        let v = v.clamp(0.0, 1.0);
        if self.active {
            self.pending.retain(|(i, _)| *i != id);
            self.pending.push((id, v));
        } else {
            self.set_now(id, v);
        }
    }

    fn param_text(&self, id: u32, v: f64) -> String {
        // The plugin only shows its current value as text.
        if (self.param(id) - v).abs() > 1e-6 || !self.pending.is_empty() {
            return format!("{v:.3}");
        }
        let Some(i) = self.index(id) else { return format!("{v:.3}") };
        let shown = unsafe { text(self.effect, op::PARAM_VALUE_TEXT, i) };
        if shown.is_empty() {
            return format!("{v:.3}");
        }
        let unit = unsafe { text(self.effect, op::PARAM_UNIT, i) };
        if unit.is_empty() {
            shown
        } else {
            format!("{shown} {unit}")
        }
    }

    fn set_realtime(&mut self, on: bool) {
        self.realtime = on;
        let level = if on { abi::level::REALTIME } else { abi::level::OFFLINE };
        self.shared.level.store(level, Ordering::Relaxed);
    }

    fn activate(&mut self, rate: f64, _channels: usize, max_block: usize) -> Result<()> {
        if self.active {
            self.deactivate();
        }
        let e = self.effect;
        unsafe {
            self.shared.rate.store(rate.round() as usize, Ordering::Relaxed);
            self.shared.block.store(max_block as isize, Ordering::Relaxed);
            dispatch(e, op::SAMPLE_RATE, 0, 0, std::ptr::null_mut(), rate as f32);
            dispatch(e, op::BLOCK_SIZE, 0, max_block as isize, std::ptr::null_mut(), 0.0);
            dispatch(e, op::POWER, 0, 1, std::ptr::null_mut(), 0.0);
            dispatch(e, op::START, 0, 0, std::ptr::null_mut(), 0.0);
        }
        let (ins, outs) = (self.e().input_count.max(0) as usize, self.e().output_count.max(1) as usize);
        self.in_bufs = vec![vec![0.0; max_block]; ins];
        self.out_bufs = vec![vec![0.0; max_block]; outs];
        self.rate = rate;
        self.pos = 0.0;
        self.active = true;
        // Many plugins only work out their latency (and report it) while
        // processing, but TaperBench needs it now to keep tracks in time.
        // A short block of silence settles it, and changes nothing else:
        // what follows comes out of the plugin delayed the same way.
        if self.e().delay == 0 {
            let frames = max_block.min(256);
            let mut ins: Vec<*mut f32> = self.in_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
            let mut outs: Vec<*mut f32> = self.out_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
            let mut none: [*mut f32; 1] = [std::ptr::null_mut()];
            let ins = if ins.is_empty() { none.as_mut_ptr() } else { ins.as_mut_ptr() };
            if let Some(p) = self.e().process {
                unsafe { p(self.effect, ins, outs.as_mut_ptr(), frames as i32) };
            }
        }
        Ok(())
    }

    fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>], frames: usize) -> Result<()> {
        if !self.active {
            return Err(Error::msg("plugin not active"));
        }
        let max = self.out_bufs.first().map_or(0, Vec::len);
        if input.is_empty() || frames > max {
            return Err(Error::msg(format!(
                "{}: bad block ({frames} frames, {} channels)",
                self.info.name,
                input.len()
            )));
        }
        for (id, v) in std::mem::take(&mut self.pending) {
            self.set_now(id, v);
        }
        // Our channels go to the plugin's inputs, repeated when it has
        // more (so mono feeds both sides of a stereo-only plugin).
        for (c, buf) in self.in_bufs.iter_mut().enumerate() {
            buf[..frames].copy_from_slice(&input[c % input.len()][..frames]);
        }
        for b in &mut self.out_bufs {
            b[..frames].fill(0.0);
        }
        // A steady 120 bpm, 4/4 transport, playing, as the other formats get.
        let secs = self.pos / self.rate;
        let quarters = secs * 2.0;
        unsafe {
            *self.shared.time.get() = abi::Transport {
                position: self.pos,
                rate: self.rate,
                quarter_pos: quarters,
                tempo: 120.0,
                bar_start: (quarters / 4.0).floor() * 4.0,
                time_sig_top: 4,
                time_sig_bottom: 4,
                bits: abi::transport::PLAYING
                    | abi::transport::HAS_BEATS
                    | abi::transport::HAS_TEMPO
                    | abi::transport::HAS_BAR_START
                    | abi::transport::HAS_METER,
                ..Default::default()
            };
        }
        let mut in_ptrs: Vec<*mut f32> = self.in_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        let mut out_ptrs: Vec<*mut f32> = self.out_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        // A plugin without inputs still gets a valid (empty) list.
        let mut none: [*mut f32; 1] = [std::ptr::null_mut()];
        let ins = if in_ptrs.is_empty() { none.as_mut_ptr() } else { in_ptrs.as_mut_ptr() };
        if let Some(p) = self.e().process {
            unsafe { p(self.effect, ins, out_ptrs.as_mut_ptr(), frames as i32) };
        }
        self.pos += frames as f64;
        let src = &self.out_bufs;
        let n = src.len();
        if output.len() == 1 && n > 1 {
            // Mono through a stereo-only plugin: mix its outputs back down.
            let scale = 1.0 / n as f32;
            let out = &mut output[0][..frames];
            out.fill(0.0);
            for b in src {
                for (o, &v) in out.iter_mut().zip(&b[..frames]) {
                    *o += v * scale;
                }
            }
        } else {
            for (c, out) in output.iter_mut().enumerate() {
                out[..frames].copy_from_slice(&src[c.min(n - 1)][..frames]);
            }
        }
        Ok(())
    }

    fn latency(&self) -> u32 {
        self.e().delay.max(0) as u32
    }

    fn deactivate(&mut self) {
        if !self.active {
            return;
        }
        unsafe {
            dispatch(self.effect, op::STOP, 0, 0, std::ptr::null_mut(), 0.0);
            dispatch(self.effect, op::POWER, 0, 0, std::ptr::null_mut(), 0.0);
        }
        self.active = false;
        for (id, v) in std::mem::take(&mut self.pending) {
            self.set_now(id, v);
        }
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        for (id, v) in std::mem::take(&mut self.pending) {
            self.set_now(id, v);
        }
        Vst2Plugin::state(self.effect)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<()> {
        let fail = || Error::msg(format!("{}: couldn't load its settings", self.info.name));
        let rest = state.strip_prefix(STATE_MAGIC.as_slice()).ok_or_else(fail)?;
        let (&kind, data) = rest.split_first().ok_or_else(fail)?;
        match kind {
            // Only a plugin that keeps its settings as a block of data can
            // take one back; others may not check what they're handed.
            STATE_BLOB if self.e().features & abi::feature::SETTINGS_BLOB == 0 => return Err(fail()),
            STATE_BLOB => unsafe {
                let mut copy = data.to_vec();
                dispatch(self.effect, op::SET_SETTINGS, 0, copy.len() as isize, copy.as_mut_ptr() as *mut c_void, 0.0);
            },
            STATE_PARAMS => {
                let program = data.get(..4).ok_or_else(fail)?;
                let program = i32::from_le_bytes(program.try_into().map_err(|_| fail())?);
                // Like parameters, a program number from a project is only
                // passed on when the plugin has that program.
                if (0..self.e().program_count).contains(&program) {
                    unsafe { dispatch(self.effect, op::SET_PROGRAM, 0, program as isize, std::ptr::null_mut(), 0.0) };
                }
                for (i, v) in data[4..].chunks_exact(4).enumerate() {
                    let v = f32::from_le_bytes([v[0], v[1], v[2], v[3]]);
                    self.set_now(i as u32, v as f64);
                }
            }
            _ => return Err(fail()),
        }
        self.pending.clear();
        Ok(())
    }

    fn ui(&self) -> Option<Arc<dyn PluginUi>> {
        (cfg!(any(target_os = "macos", windows, target_os = "linux")) && self.e().features & abi::feature::EDITOR != 0)
            .then(|| self.shared.clone() as Arc<dyn PluginUi>)
    }
}

impl Drop for Vst2Plugin {
    fn drop(&mut self) {
        // The window goes first, on the main thread where windows live.
        let shared = self.shared.clone();
        let _ = super::try_on_main_thread(move || shared.close());
        self.deactivate();
        unregister(self.effect);
        self.shared.effect.store(0, Ordering::Release);
        unsafe { dispatch(self.effect, op::CLOSE, 0, 0, std::ptr::null_mut(), 0.0) };
    }
}

// ---------------------------------------------------------------- window

impl Shared {
    /// The size the plugin's window asks for, if it says.
    unsafe fn editor_size(effect: *mut Effect) -> Option<(f64, f64)> {
        let mut rect: *mut abi::Edges = std::ptr::null_mut();
        dispatch(effect, op::EDITOR_RECT, 0, 0, &mut rect as *mut *mut abi::Edges as *mut c_void, 0.0);
        if rect.is_null() {
            return None;
        }
        let r = *rect;
        let (w, h) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
        (w > 0.0 && h > 0.0).then_some((w, h))
    }
}

impl PluginUi for Shared {
    fn open(&self) -> Result<()> {
        let effect = self.effect();
        if effect.is_null() {
            return Err(Error::msg(format!("{}: the plugin is gone", self.name)));
        }
        let mut win = self.window.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(w) = &*win {
            w.show();
            return Ok(());
        }
        let fail = |w: &str| Error::msg(format!("{}: {w}", self.name));
        unsafe {
            let (w, h) = Shared::editor_size(effect).unwrap_or((600.0, 400.0));
            let window = native::Window::new(&self.name, w.max(100.0), h.max(60.0), false)
                .ok_or_else(|| fail("couldn't make a window for it"))?;
            *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = Some(window.handle());
            if dispatch(effect, op::EDITOR_OPEN, 0, 0, window.content(), 0.0) == 0
                && Shared::editor_size(effect).is_none()
            {
                *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Err(fail("its window wouldn't open"));
            }
            // Many plugins only know their size once the window is open.
            if let Some((w, h)) = Shared::editor_size(effect) {
                native::resize(window.handle(), w, h);
            }
            window.show();
            self.open.store(true, Ordering::Release);
            *win = Some(window);
        }
        Ok(())
    }

    fn poll(&self) -> Option<bool> {
        let mut win = self.window.lock().unwrap_or_else(|e| e.into_inner());
        let w = win.as_ref()?;
        let effect = self.effect();
        if !effect.is_null() {
            unsafe { dispatch(effect, op::EDITOR_IDLE, 0, 0, std::ptr::null_mut(), 0.0) };
        }
        w.pump();
        let open = w.visible();
        if !open {
            if let Some(w) = win.take() {
                drop(win);
                self.close_window(w);
            }
        }
        Some(open)
    }

    fn close(&self) {
        let w = self.window.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(w) = w {
            self.close_window(w);
        }
    }

    fn take_edits(&self) -> Vec<(u32, f64)> {
        self.edits.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }

    fn save_state(&self) -> Result<Vec<u8>> {
        let effect = self.effect();
        if effect.is_null() {
            return Err(Error::msg(format!("{}: the plugin is gone", self.name)));
        }
        Vst2Plugin::state(effect)
    }
}

impl Shared {
    /// The plugin's part of the window first, then ours.
    fn close_window(&self, w: native::Window) {
        let effect = self.effect();
        if self.open.swap(false, Ordering::AcqRel) && !effect.is_null() {
            unsafe { dispatch(effect, op::EDITOR_CLOSE, 0, 0, std::ptr::null_mut(), 0.0) };
        }
        *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
        drop(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_by_name() {
        assert!(is_candidate(Path::new("/x/Plug.vst")));
        assert_eq!(is_candidate(Path::new("/x/Plug.dll")), cfg!(windows));
        assert_eq!(is_candidate(Path::new("/x/Plug.so")), cfg!(target_os = "linux"));
        assert!(!is_candidate(Path::new("/x/Plug.vst3")));
        assert_eq!(id_text(i32::from_be_bytes(*b"TTgn")), "5454676E");
        assert_eq!(category_words(abi::category::RESTORATION), "Fx|Restoration");
    }
}
