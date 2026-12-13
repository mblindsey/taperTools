//! CLAP hosting, through the `clap-sys` crate's bindings of the CLAP C API.
//!
//! A `.clap` file (a bundle folder on macOS) exports one `clap_entry`
//! structure. The host calls its `init` once, asks it for the plugin
//! factory, and the factory lists the plugins inside and creates them. A
//! plugin is one C object (`clap_plugin`) plus optional extensions, found by
//! name: `clap.params`, `clap.state`, `clap.latency`, `clap.audio-ports`,
//! `clap.gui` and `clap.render` are the ones used here. The host hands the
//! plugin a `clap_host` of its own, through which the plugin calls back
//! (asking for its main-thread callback, a flush of parameter changes, a
//! window resize, and on Linux timers and file descriptors for its window).
//!
//! The CLAP threading rules are kept as TaperBench keeps the VST3 ones:
//! plugins are created, activated, saved, restored, shown and destroyed on
//! the main thread ([`super::on_main_thread`]), and process audio on
//! whichever thread runs the chain.
//!
//! Parameters are plain values between a minimum and a maximum in CLAP;
//! TaperBench's [`Plugin`] trait (and project files) use 0..1, so values are
//! mapped onto each parameter's range here.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, Weak};

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    clap_event_header, clap_event_param_value, clap_event_transport, clap_input_events, clap_output_events,
    CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE, CLAP_EVENT_TRANSPORT, CLAP_TRANSPORT_HAS_BEATS_TIMELINE,
    CLAP_TRANSPORT_HAS_SECONDS_TIMELINE, CLAP_TRANSPORT_HAS_TEMPO, CLAP_TRANSPORT_HAS_TIME_SIGNATURE,
    CLAP_TRANSPORT_IS_PLAYING,
};
use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_host_audio_ports, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS,
};
use clap_sys::ext::gui::{
    clap_host_gui, clap_plugin_gui, clap_window, clap_window_handle, CLAP_EXT_GUI, CLAP_WINDOW_API_COCOA,
    CLAP_WINDOW_API_WIN32, CLAP_WINDOW_API_X11,
};
use clap_sys::ext::latency::{clap_host_latency, clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::log::{clap_host_log, clap_log_severity, CLAP_EXT_LOG, CLAP_LOG_ERROR};
use clap_sys::ext::params::{
    clap_host_params, clap_param_clear_flags, clap_param_info, clap_param_rescan_flags, clap_plugin_params,
    CLAP_EXT_PARAMS, CLAP_PARAM_IS_BYPASS, CLAP_PARAM_IS_HIDDEN, CLAP_PARAM_IS_READONLY, CLAP_PARAM_IS_STEPPED,
};
use clap_sys::ext::render::{clap_plugin_render, CLAP_EXT_RENDER, CLAP_RENDER_OFFLINE, CLAP_RENDER_REALTIME};
use clap_sys::ext::state::{clap_host_state, clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::fixedpoint::{CLAP_BEATTIME_FACTOR, CLAP_SECTIME_FACTOR};
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::{clap_process, CLAP_PROCESS_ERROR};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::{clap_version_is_compatible, CLAP_VERSION};

use super::window as native;
use super::{Format, ParamInfo, Plugin, PluginInfo, PluginUi};
use crate::error::{Error, Result};

/// A C string from the plugin, or "" for a null pointer.
unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// A fixed-size C string field.
fn cbuf(b: &[c_char]) -> String {
    let bytes: Vec<u8> = b.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

// ---------------------------------------------------------------- module

/// A loaded .clap file. It is never unloaded, nor its entry's `deinit`
/// called: like VST3 modules, many plugins misbehave when their code goes
/// away while the program runs (see [`super::exit_now`]).
struct Module {
    factory: *const clap_plugin_factory,
}

unsafe impl Send for Module {}
unsafe impl Sync for Module {}

/// The shared library inside a .clap: the file itself on Windows and Linux,
/// `Contents/MacOS/<name>` in a macOS bundle.
fn binary_path(path: &Path) -> Result<PathBuf> {
    if path.is_file() {
        return Ok(path.to_path_buf());
    }
    let dir = path.join("Contents/MacOS");
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if dir.join(&stem).is_file() {
        return Ok(dir.join(stem));
    }
    // A renamed bundle: take the one binary in it.
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let files: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file()).collect();
        if let [only] = files.as_slice() {
            return Ok(only.clone());
        }
    }
    Err(Error::msg(format!("{} has no plugin binary for this computer", path.display())))
}

impl Module {
    /// Open a .clap once per program run; later calls share it.
    fn open(path: &Path) -> Result<Arc<Module>> {
        static CACHE: Mutex<Vec<(PathBuf, Arc<Module>)>> = Mutex::new(Vec::new());
        if let Some((_, m)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| p == path) {
            return Ok(m.clone());
        }
        let m = Arc::new(Module::open_uncached(path)?);
        CACHE.lock().unwrap_or_else(|e| e.into_inner()).push((path.to_path_buf(), m.clone()));
        Ok(m)
    }

    fn open_uncached(path: &Path) -> Result<Module> {
        let bin = binary_path(path)?;
        let fail = |what: &str| Error::msg(format!("{}: {what}", path.display()));
        unsafe {
            let lib = libloading::Library::new(&bin).map_err(|e| fail(&format!("can't load ({e})")))?;
            super::LOADED.store(true, Ordering::Relaxed);
            let entry = *lib.get::<*const clap_plugin_entry>(b"clap_entry\0").map_err(|_| fail("not a CLAP plugin"))?;
            // Kept loaded for the rest of the run (see Module).
            std::mem::forget(lib);
            let e = entry.as_ref().ok_or_else(|| fail("not a CLAP plugin"))?;
            if !clap_version_is_compatible(e.clap_version) {
                return Err(fail(&format!(
                    "made for CLAP {}.{}, which this version of TaperBench can't load",
                    e.clap_version.major, e.clap_version.minor
                )));
            }
            let c_path = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| fail("bad path"))?;
            if !e.init.is_some_and(|init| init(c_path.as_ptr())) {
                return Err(fail("the plugin's start-up (clap_entry.init) failed"));
            }
            let factory = e.get_factory.map_or(std::ptr::null(), |f| f(CLAP_PLUGIN_FACTORY_ID.as_ptr()))
                as *const clap_plugin_factory;
            if factory.is_null() {
                return Err(fail("has no plugin factory"));
            }
            Ok(Module { factory })
        }
    }

    fn factory(&self) -> &clap_plugin_factory {
        // SAFETY: checked non-null when opened; lives as long as the code.
        unsafe { &*self.factory }
    }
}

/// The effect plugins in a .clap.
pub fn list(path: &Path) -> Result<Vec<PluginInfo>> {
    let m = Module::open(path)?;
    let f = m.factory();
    let mut out = Vec::new();
    unsafe {
        let n = f.get_plugin_count.map_or(0, |c| c(f));
        for i in 0..n {
            let Some(d) = f.get_plugin_descriptor.and_then(|g| g(f, i).as_ref()) else { continue };
            if !clap_version_is_compatible(d.clap_version) {
                continue;
            }
            let mut features = Vec::new();
            if !d.features.is_null() {
                let mut p = d.features;
                while !(*p).is_null() && features.len() < 64 {
                    features.push(cstr(*p));
                    p = p.add(1);
                }
            }
            let has = |x: &str| features.iter().any(|f| f == x);
            // Instruments and note effects need MIDI; this is an effects host.
            if (has("instrument") || has("note-effect")) && !has("audio-effect") {
                continue;
            }
            out.push(PluginInfo {
                format: Format::Clap,
                path: path.to_path_buf(),
                id: cstr(d.id),
                name: cstr(d.name),
                vendor: cstr(d.vendor),
                category: features.join("|"),
            });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- host

/// What the plugin can call back into, and what the instance and its
/// window share. `host.host_data` points at this, so it lives in an `Arc`
/// and is never moved; the plugin is destroyed (in `Drop`) before it goes.
struct Instance {
    host: clap_host,
    plugin: AtomicPtr<clap_plugin>,
    name: String,
    /// The plugin's extensions, found once it is initialized.
    exts: std::sync::OnceLock<Exts>,
    /// Set while the plugin is activated (between `activate` and
    /// `deactivate`): parameter flushes must then go through `process`.
    active: AtomicBool,
    /// The plugin asked for its main-thread callback.
    callback_wanted: AtomicBool,
    /// The plugin asked for its parameter changes to be collected.
    flush_wanted: AtomicBool,
    /// Each parameter's range, by ID (min, max).
    ranges: Mutex<Vec<(clap_id, f64, f64)>>,
    /// Parameter changes the plugin made itself (in its window), 0..1.
    edits: Mutex<Vec<(u32, f64)>>,
    /// The plugin's window, when it shows one. Main thread only.
    window: Mutex<Option<Gui>>,
    /// The native window's handle, for the plugin's resize requests.
    handle: Mutex<Option<native::Handle>>,
    /// The plugin closed its own (floating) window.
    gui_closed: AtomicBool,
    #[cfg(target_os = "linux")]
    run_loop: run_loop::RunLoop,
    _module: Arc<Module>,
}

/// The plugin's side of the extensions TaperBench uses (null when it
/// doesn't have one). Tables the plugin owns, valid while it lives.
struct Exts {
    params: *const clap_plugin_params,
    state: *const clap_plugin_state,
    latency: *const clap_plugin_latency,
    ports: *const clap_plugin_audio_ports,
    gui: *const clap_plugin_gui,
    render: *const clap_plugin_render,
}

// The plugin is used as CLAP allows across threads: everything but audio
// from the main thread, audio from the processing thread. The raw pointers
// are the plugin's own tables, valid while it lives.
unsafe impl Send for Instance {}
unsafe impl Sync for Instance {}
unsafe impl Send for Exts {}
unsafe impl Sync for Exts {}

const HOST_NAME: &CStr = c"TaperBench";
const HOST_VENDOR: &CStr = c"TaperBench";
const HOST_URL: &CStr = c"https://github.com/mblindsey/tapertools";
const HOST_VERSION: &CStr = match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
    Ok(s) => s,
    Err(_) => c"0",
};

unsafe fn inst<'a>(host: *const clap_host) -> Option<&'a Instance> {
    host.as_ref().and_then(|h| (h.host_data as *const Instance).as_ref())
}

unsafe extern "C" fn host_get_extension(_host: *const clap_host, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return std::ptr::null();
    }
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_PARAMS {
        &HOST_PARAMS as *const _ as *const c_void
    } else if id == CLAP_EXT_STATE {
        &HOST_STATE as *const _ as *const c_void
    } else if id == CLAP_EXT_LATENCY {
        &HOST_LATENCY as *const _ as *const c_void
    } else if id == CLAP_EXT_GUI {
        &HOST_GUI as *const _ as *const c_void
    } else if id == CLAP_EXT_LOG {
        &HOST_LOG as *const _ as *const c_void
    } else if id == CLAP_EXT_AUDIO_PORTS {
        &HOST_AUDIO_PORTS as *const _ as *const c_void
    } else {
        #[cfg(target_os = "linux")]
        if let Some(p) = run_loop::extension(id) {
            return p;
        }
        std::ptr::null()
    }
}

/// A restart (deactivate and activate again) is how a plugin changes its
/// latency or ports. TaperBench rebuilds its chains often enough (on every
/// change while playing, for every job otherwise) that it waits for that.
unsafe extern "C" fn host_request_restart(_host: *const clap_host) {}

/// TaperBench calls `process` whenever there is audio, so there's nothing
/// to start.
unsafe extern "C" fn host_request_process(_host: *const clap_host) {}

/// The plugin wants its `on_main_thread` called. With a GUI running that is
/// queued for the next frame; otherwise it's done after the next block of
/// audio (the command line has only the one thread).
unsafe extern "C" fn host_request_callback(host: *const clap_host) {
    let Some(i) = inst(host) else { return };
    i.callback_wanted.store(true, Ordering::Release);
    let me = i as *const Instance;
    // Find the Arc this instance lives in, to keep a weak reference to it
    // in the queued task (the plugin may be gone by the time it runs).
    let weak = INSTANCES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|w| w.as_ptr() == me).cloned();
    if let Some(weak) = weak {
        super::post_to_main_thread(Box::new(move || {
            if let Some(i) = weak.upgrade() {
                i.run_callback();
            }
        }));
    }
}

/// Every live instance, so a callback can be queued with a weak reference.
static INSTANCES: Mutex<Vec<Weak<Instance>>> = Mutex::new(Vec::new());

unsafe extern "C" fn params_rescan(host: *const clap_host, _flags: clap_param_rescan_flags) {
    if let Some(i) = inst(host) {
        i.read_ranges();
    }
}

unsafe extern "C" fn params_clear(_host: *const clap_host, _id: clap_id, _flags: clap_param_clear_flags) {}

unsafe extern "C" fn params_request_flush(host: *const clap_host) {
    if let Some(i) = inst(host) {
        i.flush_wanted.store(true, Ordering::Release);
    }
}

static HOST_PARAMS: clap_host_params = clap_host_params {
    rescan: Some(params_rescan),
    clear: Some(params_clear),
    request_flush: Some(params_request_flush),
};

unsafe extern "C" fn state_mark_dirty(_host: *const clap_host) {}

static HOST_STATE: clap_host_state = clap_host_state { mark_dirty: Some(state_mark_dirty) };

unsafe extern "C" fn latency_changed(_host: *const clap_host) {}

static HOST_LATENCY: clap_host_latency = clap_host_latency { changed: Some(latency_changed) };

unsafe extern "C" fn ports_rescan_supported(_host: *const clap_host, _flag: u32) -> bool {
    false
}

unsafe extern "C" fn ports_rescan(_host: *const clap_host, _flags: u32) {}

static HOST_AUDIO_PORTS: clap_host_audio_ports =
    clap_host_audio_ports { is_rescan_flag_supported: Some(ports_rescan_supported), rescan: Some(ports_rescan) };

/// Errors only, and not too much of them: a plugin's log must not fill the
/// terminal (or a job's log).
unsafe extern "C" fn host_log(host: *const clap_host, severity: clap_log_severity, msg: *const c_char) {
    if severity < CLAP_LOG_ERROR {
        return;
    }
    let name = inst(host).map(|i| i.name.as_str()).unwrap_or("CLAP plugin");
    let mut m = cstr(msg);
    if m.len() > 300 {
        let mut cut = 300;
        while !m.is_char_boundary(cut) {
            cut -= 1;
        }
        m.truncate(cut);
        m.push('…');
    }
    eprintln!("{name}: {m}");
}

static HOST_LOG: clap_host_log = clap_host_log { log: Some(host_log) };

unsafe extern "C" fn gui_resize_hints_changed(_host: *const clap_host) {}

/// The plugin wants its window to be `w` x `h` (main thread).
unsafe extern "C" fn gui_request_resize(host: *const clap_host, w: u32, h: u32) -> bool {
    let Some(i) = inst(host) else { return false };
    let handle = *i.handle.lock().unwrap_or_else(|e| e.into_inner());
    match handle {
        Some(win) => {
            native::resize(win, w as f64, h as f64);
            true
        }
        None => false,
    }
}

unsafe extern "C" fn gui_request_show(_host: *const clap_host) -> bool {
    false
}

unsafe extern "C" fn gui_request_hide(_host: *const clap_host) -> bool {
    false
}

unsafe extern "C" fn gui_closed(host: *const clap_host, _was_destroyed: bool) {
    if let Some(i) = inst(host) {
        i.gui_closed.store(true, Ordering::Release);
    }
}

static HOST_GUI: clap_host_gui = clap_host_gui {
    resize_hints_changed: Some(gui_resize_hints_changed),
    request_resize: Some(gui_request_resize),
    request_show: Some(gui_request_show),
    request_hide: Some(gui_request_hide),
    closed: Some(gui_closed),
};

// ---------------------------------------------------------------- event lists

/// Parameter changes going to the plugin.
struct InEvents(Vec<clap_event_param_value>);

unsafe extern "C" fn in_size(list: *const clap_input_events) -> u32 {
    let ev = &*((*list).ctx as *const InEvents);
    ev.0.len() as u32
}

unsafe extern "C" fn in_get(list: *const clap_input_events, i: u32) -> *const clap_event_header {
    let ev = &*((*list).ctx as *const InEvents);
    match ev.0.get(i as usize) {
        Some(e) => &e.header,
        None => std::ptr::null(),
    }
}

impl InEvents {
    fn new(changes: &[(clap_id, f64)]) -> InEvents {
        InEvents(
            changes
                .iter()
                .map(|&(id, value)| clap_event_param_value {
                    header: clap_event_header {
                        size: std::mem::size_of::<clap_event_param_value>() as u32,
                        time: 0,
                        space_id: CLAP_CORE_EVENT_SPACE_ID,
                        type_: CLAP_EVENT_PARAM_VALUE,
                        flags: 0,
                    },
                    param_id: id,
                    cookie: std::ptr::null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    value,
                })
                .collect(),
        )
    }

    /// The C view of the list; valid while `self` is.
    fn list(&self) -> clap_input_events {
        clap_input_events { ctx: self as *const InEvents as *mut c_void, size: Some(in_size), get: Some(in_get) }
    }
}

/// Parameter values the plugin reports (its window's changes), plain.
#[derive(Default)]
struct OutEvents(Vec<(clap_id, f64)>);

unsafe extern "C" fn out_try_push(list: *const clap_output_events, ev: *const clap_event_header) -> bool {
    let (Some(list), Some(h)) = (list.as_ref(), ev.as_ref()) else { return false };
    let out = &mut *(list.ctx as *mut OutEvents);
    if h.space_id == CLAP_CORE_EVENT_SPACE_ID
        && h.type_ == CLAP_EVENT_PARAM_VALUE
        && h.size as usize >= std::mem::size_of::<clap_event_param_value>()
        && out.0.len() < 4096
    {
        let e = &*(ev as *const clap_event_param_value);
        match out.0.iter_mut().find(|(id, _)| *id == e.param_id) {
            Some(slot) => slot.1 = e.value,
            None => out.0.push((e.param_id, e.value)),
        }
    }
    true
}

impl OutEvents {
    fn list(&mut self) -> clap_output_events {
        clap_output_events { ctx: self as *mut OutEvents as *mut c_void, try_push: Some(out_try_push) }
    }
}

// ---------------------------------------------------------------- streams

unsafe extern "C" fn ostream_write(s: *const clap_ostream, buf: *const c_void, size: u64) -> i64 {
    let Some(s) = s.as_ref() else { return -1 };
    let out = &mut *(s.ctx as *mut Vec<u8>);
    if buf.is_null() || out.len() as u64 + size > 512 << 20 {
        return -1;
    }
    out.extend_from_slice(std::slice::from_raw_parts(buf as *const u8, size as usize));
    size as i64
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

unsafe extern "C" fn istream_read(s: *const clap_istream, buf: *mut c_void, size: u64) -> i64 {
    let Some(s) = s.as_ref() else { return -1 };
    let r = &mut *(s.ctx as *mut Reader);
    if buf.is_null() {
        return -1;
    }
    let n = (r.data.len() - r.pos).min(size as usize);
    std::ptr::copy_nonoverlapping(r.data[r.pos..].as_ptr(), buf as *mut u8, n);
    r.pos += n;
    n as i64
}

// ---------------------------------------------------------------- instance

impl Instance {
    fn plugin(&self) -> *const clap_plugin {
        self.plugin.load(Ordering::Acquire)
    }

    fn params_ext(&self) -> Option<&clap_plugin_params> {
        self.exts.get().and_then(|e| unsafe { e.params.as_ref() })
    }

    fn state_ext(&self) -> Option<&clap_plugin_state> {
        self.exts.get().and_then(|e| unsafe { e.state.as_ref() })
    }

    fn latency_ext(&self) -> Option<&clap_plugin_latency> {
        self.exts.get().and_then(|e| unsafe { e.latency.as_ref() })
    }

    fn ports_ext(&self) -> Option<&clap_plugin_audio_ports> {
        self.exts.get().and_then(|e| unsafe { e.ports.as_ref() })
    }

    fn gui_ext(&self) -> Option<&clap_plugin_gui> {
        self.exts.get().and_then(|e| unsafe { e.gui.as_ref() })
    }

    fn render_ext(&self) -> Option<&clap_plugin_render> {
        self.exts.get().and_then(|e| unsafe { e.render.as_ref() })
    }

    unsafe fn ext<T>(plugin: *const clap_plugin, id: &CStr) -> *const T {
        match (*plugin).get_extension {
            Some(f) => f(plugin, id.as_ptr()) as *const T,
            None => std::ptr::null(),
        }
    }

    /// Read every parameter's range (main thread).
    fn read_ranges(&self) {
        let v: Vec<(clap_id, f64, f64)> = self.param_infos().iter().map(|p| (p.id, p.min_value, p.max_value)).collect();
        *self.ranges.lock().unwrap_or_else(|e| e.into_inner()) = v;
    }

    fn param_infos(&self) -> Vec<clap_param_info> {
        let p = self.plugin();
        let Some(params) = self.params_ext() else { return Vec::new() };
        let mut out = Vec::new();
        unsafe {
            let n = params.count.map_or(0, |c| c(p));
            for i in 0..n {
                let mut info: clap_param_info = std::mem::zeroed();
                if params.get_info.is_some_and(|g| g(p, i, &mut info)) {
                    out.push(info);
                }
            }
        }
        out
    }

    fn range(&self, id: clap_id) -> (f64, f64) {
        let r = self.ranges.lock().unwrap_or_else(|e| e.into_inner());
        r.iter().find(|(i, _, _)| *i == id).map_or((0.0, 1.0), |&(_, a, b)| (a, b))
    }

    fn to_norm(&self, id: clap_id, v: f64) -> f64 {
        let (a, b) = self.range(id);
        if b > a {
            ((v - a) / (b - a)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn to_plain(&self, id: clap_id, n: f64) -> f64 {
        let (a, b) = self.range(id);
        a + n.clamp(0.0, 1.0) * (b - a)
    }

    /// Changes the plugin reported, into its window's edit list.
    fn report(&self, out: &OutEvents) {
        if out.0.is_empty() {
            return;
        }
        let vals: Vec<(u32, f64)> = out.0.iter().map(|&(id, v)| (id, self.to_norm(id, v))).collect();
        let mut e = self.edits.lock().unwrap_or_else(|e| e.into_inner());
        for (id, v) in vals {
            e.retain(|(i, _)| *i != id);
            e.push((id, v));
        }
    }

    /// Send parameter changes and collect the plugin's own, outside of
    /// processing (main thread, plugin not active).
    fn flush(&self, changes: &[(clap_id, f64)]) {
        let Some(params) = self.params_ext() else { return };
        let Some(flush) = params.flush else { return };
        let ins = InEvents::new(changes);
        let in_list = ins.list();
        let mut outs = OutEvents::default();
        let out_list = outs.list();
        unsafe { flush(self.plugin(), &in_list, &out_list) };
        self.report(&outs);
    }

    /// The plugin's `on_main_thread`, if it asked for it (main thread).
    fn run_callback(&self) {
        if self.callback_wanted.swap(false, Ordering::AcqRel) {
            let p = self.plugin();
            if let Some(f) = unsafe { p.as_ref() }.and_then(|p| p.on_main_thread) {
                unsafe { f(p) };
            }
        }
    }

    /// Callbacks, flushes and (Linux) timers the plugin is waiting for
    /// (main thread).
    fn service(&self) {
        self.run_callback();
        if !self.active.load(Ordering::Acquire) && self.flush_wanted.swap(false, Ordering::AcqRel) {
            self.flush(&[]);
        }
        #[cfg(target_os = "linux")]
        self.run_loop.run(self.plugin());
    }

    fn save(&self) -> Result<Vec<u8>> {
        let fail = || Error::msg(format!("{}: couldn't save its settings", self.name));
        let st = self.state_ext().ok_or_else(fail)?;
        let mut data: Vec<u8> = Vec::new();
        let s = clap_ostream { ctx: &mut data as *mut Vec<u8> as *mut c_void, write: Some(ostream_write) };
        if !st.save.is_some_and(|f| unsafe { f(self.plugin(), &s) }) {
            return Err(fail());
        }
        Ok(data)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let p = self.plugin.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if let Some(pl) = unsafe { p.as_ref() } {
            unsafe {
                if self.active.swap(false, Ordering::AcqRel) {
                    if let Some(f) = pl.deactivate {
                        f(p);
                    }
                }
                if let Some(f) = pl.destroy {
                    f(p);
                }
            }
        }
        let me = self as *const Instance;
        INSTANCES.lock().unwrap_or_else(|e| e.into_inner()).retain(|w| w.strong_count() > 0 && w.as_ptr() != me);
    }
}

/// A loaded CLAP effect.
pub struct ClapPlugin {
    info: PluginInfo,
    inst: Arc<Instance>,
    /// Changes for the next block (plain values).
    pending: Vec<(clap_id, f64)>,
    realtime: bool,
    /// `start_processing` was called (on the processing thread).
    processing: bool,
    /// Channels of each audio port, and which is the main one.
    in_ports: Vec<usize>,
    out_ports: Vec<usize>,
    main_in: Option<usize>,
    main_out: usize,
    in_bufs: Vec<Vec<Vec<f32>>>,
    out_bufs: Vec<Vec<Vec<f32>>>,
    latency: u32,
    rate: f64,
    pos: i64,
}

// Used from one thread at a time (see Instance).
unsafe impl Send for ClapPlugin {}

impl ClapPlugin {
    /// Create and initialize the plugin `info` describes. Must run on the
    /// main thread (see [`crate::plugins::load`], which ensures it).
    pub fn load(info: &PluginInfo) -> Result<ClapPlugin> {
        let module = Module::open(&info.path)?;
        let fail = |w: &str| Error::msg(format!("{}: {w}", info.name));
        let id = CString::new(info.id.as_bytes()).map_err(|_| fail("bad CLAP plugin ID"))?;
        let inst = Arc::new(Instance {
            host: clap_host {
                clap_version: CLAP_VERSION,
                host_data: std::ptr::null_mut(),
                name: HOST_NAME.as_ptr(),
                vendor: HOST_VENDOR.as_ptr(),
                url: HOST_URL.as_ptr(),
                version: HOST_VERSION.as_ptr(),
                get_extension: Some(host_get_extension),
                request_restart: Some(host_request_restart),
                request_process: Some(host_request_process),
                request_callback: Some(host_request_callback),
            },
            plugin: AtomicPtr::new(std::ptr::null_mut()),
            name: info.name.clone(),
            exts: std::sync::OnceLock::new(),
            active: AtomicBool::new(false),
            callback_wanted: AtomicBool::new(false),
            flush_wanted: AtomicBool::new(false),
            ranges: Mutex::new(Vec::new()),
            edits: Mutex::new(Vec::new()),
            window: Mutex::new(None),
            handle: Mutex::new(None),
            gui_closed: AtomicBool::new(false),
            #[cfg(target_os = "linux")]
            run_loop: Default::default(),
            _module: module.clone(),
        });
        // The host's data is the instance itself; set now its address is fixed.
        let mut inst = inst;
        {
            let i = Arc::get_mut(&mut inst).expect("not shared yet");
            i.host.host_data = i as *mut Instance as *mut c_void;
        }
        INSTANCES.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::downgrade(&inst));
        let f = module.factory();
        let p = unsafe { f.create_plugin.map_or(std::ptr::null(), |c| c(f, &inst.host, id.as_ptr())) };
        if p.is_null() {
            return Err(fail("couldn't create the plugin"));
        }
        inst.plugin.store(p as *mut clap_plugin, Ordering::Release);
        unsafe {
            if !(*p).init.is_some_and(|init| init(p)) {
                // Destroyed (without activation) when `inst` drops.
                return Err(fail("the plugin's initialization failed"));
            }
        }
        // The extensions, now the plugin is initialized (asking before
        // `init` isn't allowed).
        unsafe {
            let _ = inst.exts.set(Exts {
                params: Instance::ext(p, CLAP_EXT_PARAMS),
                state: Instance::ext(p, CLAP_EXT_STATE),
                latency: Instance::ext(p, CLAP_EXT_LATENCY),
                ports: Instance::ext(p, CLAP_EXT_AUDIO_PORTS),
                gui: Instance::ext(p, CLAP_EXT_GUI),
                render: Instance::ext(p, CLAP_EXT_RENDER),
            });
            #[cfg(target_os = "linux")]
            inst.run_loop.attach(p);
        }
        inst.read_ranges();
        inst.service();
        Ok(ClapPlugin {
            info: info.clone(),
            inst,
            pending: Vec::new(),
            realtime: false,
            processing: false,
            in_ports: Vec::new(),
            out_ports: Vec::new(),
            main_in: None,
            main_out: 0,
            in_bufs: Vec::new(),
            out_bufs: Vec::new(),
            latency: 0,
            rate: 48_000.0,
            pos: 0,
        })
    }

    fn ports(&self, input: bool) -> (Vec<usize>, Option<usize>) {
        let p = self.inst.plugin();
        let Some(ports) = self.inst.ports_ext() else { return (Vec::new(), None) };
        let mut chans = Vec::new();
        let mut main = None;
        unsafe {
            let n = ports.count.map_or(0, |c| c(p, input)).min(64);
            for i in 0..n {
                let mut info: clap_audio_port_info = std::mem::zeroed();
                if !ports.get.is_some_and(|g| g(p, i, input, &mut info)) {
                    continue;
                }
                if main.is_none() && info.flags & CLAP_AUDIO_PORT_IS_MAIN != 0 {
                    main = Some(chans.len());
                }
                chans.push(info.channel_count.min(64) as usize);
            }
        }
        // Without a port marked main, the first one is.
        let main = main.or((!chans.is_empty()).then_some(0));
        (chans, main)
    }
}

impl Plugin for ClapPlugin {
    fn info(&self) -> &PluginInfo {
        &self.info
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.inst
            .param_infos()
            .into_iter()
            .map(|p| {
                let stepped = p.flags & CLAP_PARAM_IS_STEPPED != 0;
                let span = p.max_value - p.min_value;
                ParamInfo {
                    id: p.id,
                    name: cbuf(&p.name),
                    unit: String::new(),
                    default: if span > 0.0 { ((p.default_value - p.min_value) / span).clamp(0.0, 1.0) } else { 0.0 },
                    steps: if stepped { span.round().clamp(0.0, i32::MAX as f64) as i32 } else { 0 },
                    read_only: p.flags & CLAP_PARAM_IS_READONLY != 0,
                    hidden: p.flags & CLAP_PARAM_IS_HIDDEN != 0,
                    bypass: p.flags & CLAP_PARAM_IS_BYPASS != 0,
                }
            })
            .collect()
    }

    fn param(&self, id: u32) -> f64 {
        if let Some(&(_, v)) = self.pending.iter().rev().find(|(i, _)| *i == id) {
            return self.inst.to_norm(id, v);
        }
        let Some(params) = self.inst.params_ext() else { return 0.0 };
        let mut v = 0.0;
        if params.get_value.is_some_and(|g| unsafe { g(self.inst.plugin(), id, &mut v) }) {
            self.inst.to_norm(id, v)
        } else {
            0.0
        }
    }

    fn set_param(&mut self, id: u32, normalized: f64) {
        let v = self.inst.to_plain(id, normalized);
        if self.inst.active.load(Ordering::Acquire) {
            // Goes with the next block.
            self.pending.retain(|(i, _)| *i != id);
            self.pending.push((id, v));
        } else {
            self.inst.flush(&[(id, v)]);
        }
    }

    fn param_text(&self, id: u32, normalized: f64) -> String {
        let v = self.inst.to_plain(id, normalized);
        let Some(params) = self.inst.params_ext() else { return format!("{v:.3}") };
        let mut buf = [0 as c_char; 256];
        if params.value_to_text.is_some_and(|f| unsafe { f(self.inst.plugin(), id, v, buf.as_mut_ptr(), 256) }) {
            cbuf(&buf)
        } else {
            format!("{v:.3}")
        }
    }

    fn set_realtime(&mut self, on: bool) {
        self.realtime = on;
    }

    fn activate(&mut self, rate: f64, channels: usize, max_block: usize) -> Result<()> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", self.info.name));
        let p = self.inst.plugin();
        // Changes still waiting go in now, before the plugin is switched on.
        if !self.pending.is_empty() && !self.inst.active.load(Ordering::Acquire) {
            let pending = std::mem::take(&mut self.pending);
            self.inst.flush(&pending);
        }
        if let Some(r) = self.inst.render_ext() {
            let mode = if self.realtime { CLAP_RENDER_REALTIME } else { CLAP_RENDER_OFFLINE };
            if let Some(set) = r.set {
                unsafe { set(p, mode) };
            }
        }
        let (ins, main_in) = self.ports(true);
        let (mut outs, main_out) = self.ports(false);
        let main_out = match main_out {
            Some(m) if outs[m] > 0 => m,
            _ if self.inst.ports_ext().is_none() => {
                // No audio-ports extension: assume our layout.
                outs = vec![channels];
                0
            }
            _ => return Err(fail("has no audio output")),
        };
        let ins = if self.inst.ports_ext().is_none() { vec![channels] } else { ins };
        let main_in = if self.inst.ports_ext().is_none() { Some(0) } else { main_in };
        if !unsafe { (*p).activate.is_some_and(|a| a(p, rate, 1, max_block as u32)) } {
            return Err(fail("couldn't be activated (it may not support this sample rate)"));
        }
        self.inst.active.store(true, Ordering::Release);
        self.latency = self.inst.latency_ext().and_then(|l| l.get).map_or(0, |g| unsafe { g(p) });
        self.in_bufs = ins.iter().map(|&c| vec![vec![0.0; max_block]; c]).collect();
        self.out_bufs = outs.iter().map(|&c| vec![vec![0.0; max_block]; c]).collect();
        self.in_ports = ins;
        self.out_ports = outs;
        self.main_in = main_in;
        self.main_out = main_out;
        self.rate = rate;
        self.pos = 0;
        self.processing = false;
        Ok(())
    }

    fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>], frames: usize) -> Result<()> {
        if !self.inst.active.load(Ordering::Acquire) {
            return Err(Error::msg("plugin not active"));
        }
        let max = self.out_bufs[self.main_out].first().map_or(0, Vec::len);
        if input.is_empty() || frames > max {
            return Err(Error::msg(format!(
                "{}: bad block ({frames} frames, {} channels)",
                self.info.name,
                input.len()
            )));
        }
        let p = self.inst.plugin();
        if !self.processing {
            self.processing = unsafe { (*p).start_processing.map_or(true, |s| s(p)) };
            if !self.processing {
                return Err(Error::msg(format!("{}: couldn't start processing", self.info.name)));
            }
        }
        // Our channels go to the main input (repeated when it has more, so
        // mono feeds both sides of a stereo-only plugin); other inputs
        // (side chains) get silence.
        for (port, bufs) in self.in_bufs.iter_mut().enumerate() {
            for (c, buf) in bufs.iter_mut().enumerate() {
                if Some(port) == self.main_in {
                    buf[..frames].copy_from_slice(&input[c % input.len()][..frames]);
                } else {
                    buf[..frames].fill(0.0);
                }
            }
        }
        for bufs in &mut self.out_bufs {
            for b in bufs {
                b[..frames].fill(0.0);
            }
        }
        let mut in_ptrs: Vec<Vec<*mut f32>> =
            self.in_bufs.iter_mut().map(|p| p.iter_mut().map(|b| b.as_mut_ptr()).collect()).collect();
        let mut out_ptrs: Vec<Vec<*mut f32>> =
            self.out_bufs.iter_mut().map(|p| p.iter_mut().map(|b| b.as_mut_ptr()).collect()).collect();
        let buffer = |ptrs: &mut Vec<*mut f32>| clap_audio_buffer {
            data32: ptrs.as_mut_ptr(),
            data64: std::ptr::null_mut(),
            channel_count: ptrs.len() as u32,
            latency: 0,
            constant_mask: 0,
        };
        let ins: Vec<clap_audio_buffer> = in_ptrs.iter_mut().map(buffer).collect();
        let mut outs: Vec<clap_audio_buffer> = out_ptrs.iter_mut().map(buffer).collect();
        let in_events = InEvents::new(&self.pending);
        self.pending.clear();
        let in_list = in_events.list();
        let mut out_events = OutEvents::default();
        let out_list = out_events.list();
        // A steady 120 bpm, 4/4 transport, playing, as the VST3 host gives.
        let secs = self.pos as f64 / self.rate;
        let transport = clap_event_transport {
            header: clap_event_header {
                size: std::mem::size_of::<clap_event_transport>() as u32,
                time: 0,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_TRANSPORT,
                flags: 0,
            },
            flags: CLAP_TRANSPORT_HAS_TEMPO
                | CLAP_TRANSPORT_HAS_BEATS_TIMELINE
                | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE
                | CLAP_TRANSPORT_HAS_TIME_SIGNATURE
                | CLAP_TRANSPORT_IS_PLAYING,
            song_pos_beats: (secs * 2.0 * CLAP_BEATTIME_FACTOR as f64) as i64,
            song_pos_seconds: (secs * CLAP_SECTIME_FACTOR as f64) as i64,
            tempo: 120.0,
            tempo_inc: 0.0,
            loop_start_beats: 0,
            loop_end_beats: 0,
            loop_start_seconds: 0,
            loop_end_seconds: 0,
            bar_start: ((secs / 2.0).floor() * 4.0 * CLAP_BEATTIME_FACTOR as f64) as i64,
            bar_number: (secs / 2.0).floor() as i32,
            tsig_num: 4,
            tsig_denom: 4,
        };
        let process = clap_process {
            steady_time: self.pos,
            frames_count: frames as u32,
            transport: &transport,
            audio_inputs: ins.as_ptr(),
            audio_outputs: outs.as_mut_ptr(),
            audio_inputs_count: ins.len() as u32,
            audio_outputs_count: outs.len() as u32,
            in_events: &in_list,
            out_events: &out_list,
        };
        let status = unsafe { (*p).process.map_or(CLAP_PROCESS_ERROR, |f| f(p, &process)) };
        self.inst.report(&out_events);
        if super::post_to_main_thread_available() {
            // Queued callbacks run on the GUI's frame.
        } else {
            // Command line: this is the main thread.
            self.inst.service();
        }
        if status == CLAP_PROCESS_ERROR {
            return Err(Error::msg(format!("{}: processing failed", self.info.name)));
        }
        self.pos += frames as i64;
        let src = &self.out_bufs[self.main_out];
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
        self.latency
    }

    fn deactivate(&mut self) {
        if !self.inst.active.load(Ordering::Acquire) {
            return;
        }
        let p = self.inst.plugin();
        unsafe {
            if self.processing {
                if let Some(s) = (*p).stop_processing {
                    s(p);
                }
                self.processing = false;
            }
            if let Some(d) = (*p).deactivate {
                d(p);
            }
        }
        self.inst.active.store(false, Ordering::Release);
        // Anything the plugin queued while active can be collected now.
        if !self.pending.is_empty() {
            let pending = std::mem::take(&mut self.pending);
            self.inst.flush(&pending);
        }
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        self.inst.save()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<()> {
        let fail = || Error::msg(format!("{}: couldn't load its settings", self.info.name));
        let st = self.inst.state_ext().ok_or_else(fail)?;
        let mut r = Reader { data: state, pos: 0 };
        let s = clap_istream { ctx: &mut r as *mut Reader as *mut c_void, read: Some(istream_read) };
        if !st.load.is_some_and(|f| unsafe { f(self.inst.plugin(), &s) }) {
            return Err(fail());
        }
        // Settings loaded replace any change still waiting.
        self.pending.clear();
        self.inst.read_ranges();
        Ok(())
    }

    fn ui(&self) -> Option<Arc<dyn PluginUi>> {
        (cfg!(any(target_os = "macos", windows, target_os = "linux")) && self.inst.gui_ext().is_some())
            .then(|| self.inst.clone() as Arc<dyn PluginUi>)
    }
}

impl Drop for ClapPlugin {
    fn drop(&mut self) {
        // The window goes first, on the main thread where windows live.
        let inst = self.inst.clone();
        let _ = super::try_on_main_thread(move || inst.close());
        self.deactivate();
        // The plugin itself is destroyed when the last reference to the
        // instance goes (normally this one).
    }
}

// ---------------------------------------------------------------- window

/// The platform's window API, in CLAP's words.
#[cfg(target_os = "macos")]
const API: &CStr = CLAP_WINDOW_API_COCOA;
#[cfg(windows)]
const API: &CStr = CLAP_WINDOW_API_WIN32;
#[cfg(target_os = "linux")]
const API: &CStr = CLAP_WINDOW_API_X11;
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
const API: &CStr = c"";

// Only one of these is used on each platform.
const _: [&CStr; 3] = [CLAP_WINDOW_API_COCOA, CLAP_WINDOW_API_WIN32, CLAP_WINDOW_API_X11];

/// The plugin's window: embedded in one of ours, or (for plugins that only
/// make their own) floating.
struct Gui {
    window: Option<native::Window>,
}

impl Instance {
    fn open_gui(&self) -> Result<Gui> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", self.name));
        let g = self.gui_ext().ok_or_else(|| fail("this plugin has no window of its own"))?;
        let p = self.plugin();
        unsafe {
            let supported = |floating: bool| g.is_api_supported.is_some_and(|f| f(p, API.as_ptr(), floating));
            let embedded = supported(false);
            if !embedded && !supported(true) {
                return Err(fail("its window can't be shown on this system yet"));
            }
            if !g.create.is_some_and(|c| c(p, API.as_ptr(), !embedded)) {
                return Err(fail("its window wouldn't open"));
            }
            let title = CString::new(self.name.replace('\0', "")).unwrap_or_default();
            if !embedded {
                // The plugin makes its own window.
                if let Some(t) = g.suggest_title {
                    t(p, title.as_ptr());
                }
                self.gui_closed.store(false, Ordering::Release);
                if !g.show.is_some_and(|s| s(p)) {
                    if let Some(d) = g.destroy {
                        d(p);
                    }
                    return Err(fail("its window wouldn't open"));
                }
                return Ok(Gui { window: None });
            }
            let (mut w, mut h) = (600u32, 400u32);
            if let Some(gs) = g.get_size {
                gs(p, &mut w, &mut h);
            }
            let resizable = g.can_resize.is_some_and(|c| c(p));
            let Some(window) = native::Window::new(&self.name, w.max(100) as f64, h.max(60) as f64, resizable) else {
                if let Some(d) = g.destroy {
                    d(p);
                }
                return Err(fail("couldn't make a window for it"));
            };
            *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = Some(window.handle());
            #[cfg(target_os = "linux")]
            let specific = clap_window_handle { x11: window.content() as usize as std::ffi::c_ulong };
            #[cfg(not(target_os = "linux"))]
            let specific = clap_window_handle { ptr: window.content() };
            let cw = clap_window { api: API.as_ptr(), specific };
            if !g.set_parent.is_some_and(|s| s(p, &cw)) {
                *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if let Some(d) = g.destroy {
                    d(p);
                }
                return Err(fail("its window wouldn't open"));
            }
            #[cfg(any(windows, target_os = "linux"))]
            if resizable {
                let (pp, gg) = (p as usize, g as *const clap_plugin_gui as usize);
                window.set_on_user_resize(Some(Box::new(move |w, h| {
                    let (p, g) = (pp as *const clap_plugin, &*(gg as *const clap_plugin_gui));
                    let (mut nw, mut nh) = (w.max(1) as u32, h.max(1) as u32);
                    if let Some(a) = g.adjust_size {
                        a(p, &mut nw, &mut nh);
                    }
                    if let Some(s) = g.set_size {
                        s(p, nw, nh);
                    }
                    (nw as i32 != w || nh as i32 != h).then_some((nw as i32, nh as i32))
                })));
            }
            if let Some(s) = g.show {
                s(p);
            }
            window.show();
            Ok(Gui { window: Some(window) })
        }
    }

    /// Take the plugin's window down: the plugin's part first, then ours.
    fn close_gui(&self, gui: Gui) {
        let p = self.plugin();
        if let Some(w) = &gui.window {
            w.set_on_user_resize(None);
        }
        if let Some(g) = self.gui_ext() {
            unsafe {
                if let Some(h) = g.hide {
                    h(p);
                }
                if let Some(d) = g.destroy {
                    d(p);
                }
            }
        }
        *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
        drop(gui);
    }
}

impl PluginUi for Instance {
    fn open(&self) -> Result<()> {
        let mut win = self.window.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(g) = &*win {
            match &g.window {
                Some(w) => w.show(),
                None => {
                    if let Some(s) = self.gui_ext().and_then(|g| g.show) {
                        unsafe { s(self.plugin()) };
                    }
                }
            }
            return Ok(());
        }
        *win = Some(self.open_gui()?);
        Ok(())
    }

    fn poll(&self) -> Option<bool> {
        let mut win = self.window.lock().unwrap_or_else(|e| e.into_inner());
        let g = win.as_ref()?;
        self.service();
        let open = match &g.window {
            Some(w) => {
                w.pump();
                w.visible()
            }
            None => !self.gui_closed.swap(false, Ordering::AcqRel),
        };
        if !open {
            if let Some(g) = win.take() {
                self.close_gui(g);
            }
        }
        Some(open)
    }

    fn close(&self) {
        let g = self.window.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(g) = g {
            self.close_gui(g);
        }
    }

    fn take_edits(&self) -> Vec<(u32, f64)> {
        self.edits.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }

    fn save_state(&self) -> Result<Vec<u8>> {
        self.save()
    }
}

#[cfg(target_os = "linux")]
mod run_loop {
    //! Timers and file descriptors for a Linux plugin's window
    //! (`clap.timer-support`, `clap.posix-fd-support`): the plugin registers
    //! its X connection's socket and its timers, and the host calls it back
    //! on the main thread. TaperBench does that each frame while the
    //! plugin's window is open.
    use std::ffi::{c_int, c_short, c_void, CStr};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use clap_sys::ext::posix_fd_support::{
        clap_host_posix_fd_support, clap_plugin_posix_fd_support, clap_posix_fd_flags, CLAP_EXT_POSIX_FD_SUPPORT,
        CLAP_POSIX_FD_ERROR, CLAP_POSIX_FD_READ, CLAP_POSIX_FD_WRITE,
    };
    use clap_sys::ext::timer_support::{clap_host_timer_support, clap_plugin_timer_support, CLAP_EXT_TIMER_SUPPORT};
    use clap_sys::host::clap_host;
    use clap_sys::id::clap_id;
    use clap_sys::plugin::clap_plugin;

    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: c_short,
        revents: c_short,
    }

    extern "C" {
        fn poll(fds: *mut PollFd, n: std::ffi::c_ulong, timeout: c_int) -> c_int;
    }

    const POLLIN: c_short = 1;
    const POLLOUT: c_short = 4;
    const POLLERR: c_short = 8;
    const POLLHUP: c_short = 16;

    #[derive(Default)]
    pub struct RunLoop {
        timers: Mutex<Vec<(clap_id, Duration, Instant)>>,
        fds: Mutex<Vec<(c_int, clap_posix_fd_flags)>>,
        next_id: AtomicU32,
        timer_ext: std::sync::atomic::AtomicPtr<clap_plugin_timer_support>,
        fd_ext: std::sync::atomic::AtomicPtr<clap_plugin_posix_fd_support>,
    }

    impl RunLoop {
        /// Find the plugin's side of the two extensions.
        pub unsafe fn attach(&self, p: *const clap_plugin) {
            let ext = |id: &CStr| (*p).get_extension.map_or(std::ptr::null(), |f| f(p, id.as_ptr()));
            self.timer_ext.store(ext(CLAP_EXT_TIMER_SUPPORT) as *mut _, Ordering::Release);
            self.fd_ext.store(ext(CLAP_EXT_POSIX_FD_SUPPORT) as *mut _, Ordering::Release);
        }

        /// Call the plugin for the sockets that have data and the timers
        /// that are due. It may unregister any of them while it runs, so
        /// each is checked again just before it is called.
        pub fn run(&self, p: *const clap_plugin) {
            if p.is_null() {
                return;
            }
            let fd_ext = unsafe { self.fd_ext.load(Ordering::Acquire).as_ref() };
            let fds = self.fds.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let (Some(on_fd), false) = (fd_ext.and_then(|e| e.on_fd), fds.is_empty()) {
                let mut pf: Vec<PollFd> = fds
                    .iter()
                    .map(|&(fd, fl)| PollFd {
                        fd,
                        events: if fl & CLAP_POSIX_FD_READ != 0 { POLLIN } else { 0 }
                            | if fl & CLAP_POSIX_FD_WRITE != 0 { POLLOUT } else { 0 },
                        revents: 0,
                    })
                    .collect();
                if unsafe { poll(pf.as_mut_ptr(), pf.len() as _, 0) } > 0 {
                    for x in &pf {
                        let mut fl = 0;
                        if x.revents & POLLIN != 0 {
                            fl |= CLAP_POSIX_FD_READ;
                        }
                        if x.revents & POLLOUT != 0 {
                            fl |= CLAP_POSIX_FD_WRITE;
                        }
                        if x.revents & (POLLERR | POLLHUP) != 0 {
                            fl |= CLAP_POSIX_FD_ERROR;
                        }
                        let still = self.fds.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(f, _)| *f == x.fd);
                        if fl != 0 && still {
                            unsafe { on_fd(p, x.fd, fl) };
                        }
                    }
                }
            }
            let timer_ext = unsafe { self.timer_ext.load(Ordering::Acquire).as_ref() };
            let Some(on_timer) = timer_ext.and_then(|e| e.on_timer) else { return };
            let now = Instant::now();
            let due: Vec<clap_id> = self
                .timers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter_mut()
                .filter(|(_, _, next)| *next <= now)
                .map(|(id, every, next)| {
                    *next = now + *every;
                    *id
                })
                .collect();
            for id in due {
                if self.timers.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(t, _, _)| *t == id) {
                    unsafe { on_timer(p, id) };
                }
            }
        }
    }

    unsafe fn rl<'a>(host: *const clap_host) -> Option<&'a RunLoop> {
        super::inst(host).map(|i| &i.run_loop)
    }

    unsafe extern "C" fn register_timer(host: *const clap_host, ms: u32, id: *mut clap_id) -> bool {
        let (Some(r), false) = (rl(host), id.is_null()) else { return false };
        let n = r.next_id.fetch_add(1, Ordering::Relaxed);
        let every = Duration::from_millis(ms.max(1) as u64);
        let mut t = r.timers.lock().unwrap_or_else(|e| e.into_inner());
        if t.len() >= 256 {
            return false;
        }
        t.push((n, every, Instant::now() + every));
        *id = n;
        true
    }

    unsafe extern "C" fn unregister_timer(host: *const clap_host, id: clap_id) -> bool {
        let Some(r) = rl(host) else { return false };
        r.timers.lock().unwrap_or_else(|e| e.into_inner()).retain(|(t, _, _)| *t != id);
        true
    }

    unsafe extern "C" fn register_fd(host: *const clap_host, fd: i32, flags: clap_posix_fd_flags) -> bool {
        let Some(r) = rl(host) else { return false };
        let mut f = r.fds.lock().unwrap_or_else(|e| e.into_inner());
        if f.len() >= 64 || f.iter().any(|(x, _)| *x == fd) {
            return false;
        }
        f.push((fd, flags));
        true
    }

    unsafe extern "C" fn modify_fd(host: *const clap_host, fd: i32, flags: clap_posix_fd_flags) -> bool {
        let Some(r) = rl(host) else { return false };
        let mut f = r.fds.lock().unwrap_or_else(|e| e.into_inner());
        match f.iter_mut().find(|(x, _)| *x == fd) {
            Some(e) => {
                e.1 = flags;
                true
            }
            None => false,
        }
    }

    unsafe extern "C" fn unregister_fd(host: *const clap_host, fd: i32) -> bool {
        let Some(r) = rl(host) else { return false };
        r.fds.lock().unwrap_or_else(|e| e.into_inner()).retain(|(x, _)| *x != fd);
        true
    }

    static TIMERS: clap_host_timer_support =
        clap_host_timer_support { register_timer: Some(register_timer), unregister_timer: Some(unregister_timer) };

    static FDS: clap_host_posix_fd_support = clap_host_posix_fd_support {
        register_fd: Some(register_fd),
        modify_fd: Some(modify_fd),
        unregister_fd: Some(unregister_fd),
    };

    /// The host's side of the two extensions.
    pub fn extension(id: &CStr) -> Option<*const c_void> {
        if id == CLAP_EXT_TIMER_SUPPORT {
            Some(&TIMERS as *const _ as *const c_void)
        } else if id == CLAP_EXT_POSIX_FD_SUPPORT {
            Some(&FDS as *const _ as *const c_void)
        } else {
            None
        }
    }
}
