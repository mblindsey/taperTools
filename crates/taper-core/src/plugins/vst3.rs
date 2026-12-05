//! VST3 hosting, offline, through the `vst3` crate's bindings.

// The bindings' integer types differ by platform; keep casts explicit.
#![allow(clippy::unnecessary_cast)]

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vst3::Steinberg::Vst::{
    AudioBusBuffers, BusDirections_, BusInfo, BusTypes_, IAttributeList, IAttributeListTrait, IAudioProcessor,
    IAudioProcessorTrait, IComponent, IComponentHandler, IComponentHandlerTrait, IComponentTrait, IConnectionPoint,
    IConnectionPointTrait, IEditController, IEditControllerTrait, IHostApplication, IHostApplicationTrait, IMessage,
    IMessageTrait, IParamValueQueue, IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, MediaTypes_,
    ParameterInfo, ParameterInfo_::ParameterFlags_, ProcessContext, ProcessData, ProcessModes_, ProcessSetup,
    SpeakerArr, String128, SymbolicSampleSizes_,
};
use vst3::Steinberg::{
    kInvalidArgument, kResultFalse, kResultOk, kResultTrue, tresult, FUnknown, IBStream, IBStreamTrait,
    IBStream_::IStreamSeekMode_, IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait, IPluginBaseTrait,
    IPluginFactory, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, ViewRect, TUID,
};
use vst3::{Class, ComPtr, ComWrapper, Interface};

use super::{Format, ParamInfo, Plugin, PluginInfo, PluginUi};
use crate::error::{Error, Result};

const AUDIO_EFFECT_CLASS: &str = "Audio Module Class";

fn cstr(b: &[c_char]) -> String {
    let bytes: Vec<u8> = b.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn wstr(s: &String128) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

fn hex(id: &TUID) -> String {
    id.iter().map(|&b| format!("{:02X}", b as u8)).collect()
}

fn unhex(s: &str) -> Option<TUID> {
    if s.len() != 32 {
        return None;
    }
    let mut t: TUID = [0; 16];
    for (i, b) in t.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()? as c_char;
    }
    Some(t)
}

// ---------------------------------------------------------------- module

/// A loaded .vst3 module (kept alive while any instance is).
struct Module {
    factory: Option<ComPtr<IPluginFactory>>,
    lib: Option<libloading::Library>,
    #[cfg(target_os = "macos")]
    bundle: *mut c_void,
}

unsafe impl Send for Module {}
unsafe impl Sync for Module {}

/// The shared library inside a bundle (or the path itself for a single-file
/// plugin, as some Windows plugins are).
fn binary_path(bundle: &Path) -> Result<PathBuf> {
    if bundle.is_file() {
        return Ok(bundle.to_path_buf());
    }
    let stem = bundle.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let candidates: Vec<PathBuf> = if cfg!(target_os = "macos") {
        vec![bundle.join("Contents/MacOS").join(&stem)]
    } else if cfg!(windows) {
        let win = if cfg!(target_arch = "aarch64") { "arm64-win" } else { "x86_64-win" };
        vec![
            bundle.join("Contents").join(win).join(format!("{stem}.vst3")),
            bundle.join("Contents/arm64x-win").join(format!("{stem}.vst3")),
        ]
    } else {
        vec![bundle.join("Contents").join(format!("{arch}-linux")).join(format!("{stem}.so"))]
    };
    if let Some(p) = candidates.iter().find(|p| p.is_file()) {
        return Ok(p.clone());
    }
    // The binary is normally named after the bundle, but a bundle folder
    // renamed by the user (or an installer) no longer matches: then take
    // the one binary in the folder for this computer, if there is exactly one.
    for dir in candidates.iter().filter_map(|c| c.parent()) {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let want = if cfg!(target_os = "macos") {
            None
        } else if cfg!(windows) {
            Some("vst3")
        } else {
            Some("so")
        };
        let files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && match want {
                        None => true,
                        Some(x) => p.extension().is_some_and(|e| e.eq_ignore_ascii_case(x)),
                    }
            })
            .collect();
        if let [only] = files.as_slice() {
            return Ok(only.clone());
        }
    }
    Err(Error::msg(format!("{} has no binary for this computer ({arch})", bundle.display())))
}

#[cfg(target_os = "macos")]
mod cf {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub fn CFURLCreateFromFileSystemRepresentation(
            alloc: *const c_void,
            buf: *const u8,
            len: isize,
            is_dir: u8,
        ) -> *mut c_void;
        pub fn CFBundleCreate(alloc: *const c_void, url: *mut c_void) -> *mut c_void;
        pub fn CFRelease(cf: *mut c_void);
    }
}

static LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True once any plugin binary has been loaded into this process.
pub(crate) fn any_loaded() -> bool {
    LOADED.load(std::sync::atomic::Ordering::Relaxed)
}

impl Module {
    fn factory(&self) -> &ComPtr<IPluginFactory> {
        self.factory.as_ref().expect("factory lives as long as the module")
    }

    /// Open a module once per program run; later calls share it.
    fn open(bundle: &Path) -> Result<Arc<Module>> {
        static CACHE: std::sync::Mutex<Vec<(PathBuf, Arc<Module>)>> = std::sync::Mutex::new(Vec::new());
        if let Some((_, m)) = CACHE.lock().unwrap().iter().find(|(p, _)| p == bundle) {
            return Ok(m.clone());
        }
        let m = Module::open_uncached(bundle)?;
        CACHE.lock().unwrap().push((bundle.to_path_buf(), m.clone()));
        Ok(m)
    }

    fn open_uncached(bundle: &Path) -> Result<Arc<Module>> {
        let bin = binary_path(bundle)?;
        let fail = |what: &str| Error::msg(format!("{}: {what}", bundle.display()));
        unsafe {
            let lib = libloading::Library::new(&bin).map_err(|e| fail(&format!("can't load ({e})")))?;
            LOADED.store(true, std::sync::atomic::Ordering::Relaxed);
            #[cfg(target_os = "linux")]
            {
                type Entry = unsafe extern "system" fn(*mut c_void) -> bool;
                if let Ok(entry) = lib.get::<Entry>(b"ModuleEntry\0") {
                    if !entry(std::ptr::null_mut()) {
                        return Err(fail("ModuleEntry failed"));
                    }
                }
            }
            #[cfg(windows)]
            {
                type Entry = unsafe extern "system" fn() -> bool;
                if let Ok(entry) = lib.get::<Entry>(b"InitDll\0") {
                    if !entry() {
                        return Err(fail("InitDll failed"));
                    }
                }
            }
            #[cfg(target_os = "macos")]
            let bundle_ref = {
                use std::os::unix::ffi::OsStrExt;
                let p = bundle.as_os_str().as_bytes();
                let url =
                    cf::CFURLCreateFromFileSystemRepresentation(std::ptr::null(), p.as_ptr(), p.len() as isize, 1);
                let b = if url.is_null() { std::ptr::null_mut() } else { cf::CFBundleCreate(std::ptr::null(), url) };
                if !url.is_null() {
                    cf::CFRelease(url);
                }
                type Entry = unsafe extern "system" fn(*mut c_void) -> bool;
                let entry = lib.get::<Entry>(b"bundleEntry\0").or_else(|_| lib.get::<Entry>(b"BundleEntry\0"));
                if let Ok(entry) = entry {
                    if !entry(b) {
                        return Err(fail("bundleEntry failed"));
                    }
                }
                b
            };
            type GetFactory = unsafe extern "system" fn() -> *mut IPluginFactory;
            let get = lib.get::<GetFactory>(b"GetPluginFactory\0").map_err(|_| fail("not a VST3 plugin"))?;
            let factory = ComPtr::from_raw(get()).ok_or_else(|| fail("no plugin factory"))?;
            Ok(Arc::new(Module {
                factory: Some(factory),
                lib: Some(lib),
                #[cfg(target_os = "macos")]
                bundle: bundle_ref,
            }))
        }
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            // Release the factory before the module exits.
            self.factory.take();
            if let Some(lib) = &self.lib {
                #[cfg(target_os = "linux")]
                if let Ok(exit) = lib.get::<unsafe extern "system" fn() -> bool>(b"ModuleExit\0") {
                    exit();
                }
                #[cfg(windows)]
                if let Ok(exit) = lib.get::<unsafe extern "system" fn() -> bool>(b"ExitDll\0") {
                    exit();
                }
                #[cfg(target_os = "macos")]
                {
                    let exit = lib
                        .get::<unsafe extern "system" fn() -> bool>(b"bundleExit\0")
                        .or_else(|_| lib.get::<unsafe extern "system" fn() -> bool>(b"BundleExit\0"));
                    if let Ok(exit) = exit {
                        exit();
                    }
                    if !self.bundle.is_null() {
                        cf::CFRelease(self.bundle);
                    }
                }
            }
            // Many plugins misbehave if unloaded while the process runs; keep
            // the code mapped.
            if let Some(lib) = self.lib.take() {
                std::mem::forget(lib);
            }
        }
    }
}

/// The effect classes in a .vst3 bundle.
pub fn list(bundle: &Path) -> Result<Vec<PluginInfo>> {
    let m = Module::open(bundle)?;
    let mut out = Vec::new();
    unsafe {
        let f = m.factory();
        let mut finfo = std::mem::zeroed::<vst3::Steinberg::PFactoryInfo>();
        let vendor = if f.getFactoryInfo(&mut finfo) == kResultOk { cstr(&finfo.vendor) } else { String::new() };
        let f2 = f.cast::<vst3::Steinberg::IPluginFactory2>();
        for i in 0..f.countClasses() {
            let mut ci = std::mem::zeroed::<PClassInfo>();
            if f.getClassInfo(i, &mut ci) != kResultOk || cstr(&ci.category) != AUDIO_EFFECT_CLASS {
                continue;
            }
            let mut category = String::new();
            let mut v = vendor.clone();
            if let Some(f2) = &f2 {
                let mut c2 = std::mem::zeroed::<vst3::Steinberg::PClassInfo2>();
                if f2.getClassInfo2(i, &mut c2) == kResultOk {
                    category = cstr(&c2.subCategories);
                    let cv = cstr(&c2.vendor);
                    if !cv.is_empty() {
                        v = cv;
                    }
                }
            }
            // Instruments need MIDI; this is an effects host.
            if category.contains("Instrument") && !category.contains("Fx") {
                continue;
            }
            out.push(PluginInfo {
                format: Format::Vst3,
                path: bundle.to_path_buf(),
                id: hex(&ci.cid),
                name: cstr(&ci.name),
                vendor: v,
                category,
            });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- host objects

struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        let n: Vec<u16> = "TaperTools".encode_utf16().collect();
        let dst = &mut *name;
        dst.fill(0);
        dst[..n.len()].copy_from_slice(&n);
        kResultOk
    }

    /// Plugins whose processor and editor are separate objects send each
    /// other messages, which they ask the host to create. Many (iZotope's,
    /// for one) use the result without checking it, so a host that offers
    /// none crashes them as soon as they are connected.
    unsafe fn createInstance(&self, cid: *mut TUID, _iid: *mut TUID, obj: *mut *mut c_void) -> tresult {
        if obj.is_null() {
            return kInvalidArgument;
        }
        *obj = std::ptr::null_mut();
        if cid.is_null() {
            return kInvalidArgument;
        }
        let cid = &*(cid as *const [u8; 16]);
        if *cid == IMessage::IID {
            if let Some(m) = ComWrapper::new(HostMessage::default()).to_com_ptr::<IMessage>() {
                *obj = m.into_raw() as *mut c_void;
                return kResultOk;
            }
        } else if *cid == IAttributeList::IID {
            if let Some(a) = ComWrapper::new(AttrList::default()).to_com_ptr::<IAttributeList>() {
                *obj = a.into_raw() as *mut c_void;
                return kResultOk;
            }
        }
        kResultFalse
    }
}

/// A message between a plugin's processor and its editor (`IMessage`).
#[derive(Default)]
struct HostMessage {
    id: RefCell<Option<std::ffi::CString>>,
    attrs: std::cell::OnceCell<ComWrapper<AttrList>>,
}

impl Class for HostMessage {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for HostMessage {
    unsafe fn getMessageID(&self) -> vst3::Steinberg::FIDString {
        match &*self.id.borrow() {
            Some(id) => id.as_ptr() as vst3::Steinberg::FIDString,
            None => std::ptr::null(),
        }
    }

    unsafe fn setMessageID(&self, id: vst3::Steinberg::FIDString) {
        *self.id.borrow_mut() = (!id.is_null()).then(|| std::ffi::CStr::from_ptr(id as *const c_char).to_owned());
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        // Not add-ref'd: the list lives as long as the message (as in the SDK's host).
        let attrs = self.attrs.get_or_init(|| ComWrapper::new(AttrList::default()));
        attrs.as_com_ref::<IAttributeList>().map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
}

/// One value in an [`AttrList`].
enum Attr {
    Int(i64),
    Float(f64),
    /// UTF-16, without the terminating zero.
    Text(Vec<u16>),
    Data(Vec<u8>),
}

/// Named values carried by a [`HostMessage`] (`IAttributeList`).
///
/// Called from C++: nothing here may panic.
#[derive(Default)]
struct AttrList {
    items: RefCell<std::collections::HashMap<Vec<u8>, Attr>>,
}

impl Class for AttrList {
    type Interfaces = (IAttributeList,);
}

/// An attribute name as bytes, or `None` for a null pointer.
unsafe fn attr_key(id: *const c_char) -> Option<Vec<u8>> {
    (!id.is_null()).then(|| std::ffi::CStr::from_ptr(id).to_bytes().to_vec())
}

impl AttrList {
    unsafe fn set(&self, id: *const c_char, v: Attr) -> tresult {
        let Some(k) = attr_key(id) else { return kInvalidArgument };
        let Ok(mut items) = self.items.try_borrow_mut() else { return kResultFalse };
        items.insert(k, v);
        kResultOk
    }

    unsafe fn with<R>(&self, id: *const c_char, f: impl FnOnce(&Attr) -> Option<R>) -> Option<R> {
        let k = attr_key(id)?;
        let items = self.items.try_borrow().ok()?;
        f(items.get(&k)?)
    }
}

impl IAttributeListTrait for AttrList {
    unsafe fn setInt(&self, id: *const c_char, value: i64) -> tresult {
        self.set(id, Attr::Int(value))
    }

    unsafe fn getInt(&self, id: *const c_char, value: *mut i64) -> tresult {
        match self.with(id, |a| if let Attr::Int(v) = a { Some(*v) } else { None }) {
            Some(v) if !value.is_null() => {
                *value = v;
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setFloat(&self, id: *const c_char, value: f64) -> tresult {
        self.set(id, Attr::Float(value))
    }

    unsafe fn getFloat(&self, id: *const c_char, value: *mut f64) -> tresult {
        match self.with(id, |a| if let Attr::Float(v) = a { Some(*v) } else { None }) {
            Some(v) if !value.is_null() => {
                *value = v;
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setString(&self, id: *const c_char, string: *const vst3::Steinberg::Vst::TChar) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let mut text = Vec::new();
        let mut p = string as *const u16;
        while *p != 0 {
            text.push(*p);
            p = p.add(1);
        }
        self.set(id, Attr::Text(text))
    }

    unsafe fn getString(&self, id: *const c_char, string: *mut vst3::Steinberg::Vst::TChar, size: u32) -> tresult {
        let room = size as usize / 2;
        if string.is_null() || room == 0 {
            return kInvalidArgument;
        }
        let dst = std::slice::from_raw_parts_mut(string as *mut u16, room);
        let found = self.with(id, |a| {
            let Attr::Text(t) = a else { return None };
            let n = t.len().min(room - 1);
            dst[..n].copy_from_slice(&t[..n]);
            dst[n] = 0;
            Some(())
        });
        if found.is_some() {
            kResultOk
        } else {
            kResultFalse
        }
    }

    unsafe fn setBinary(&self, id: *const c_char, data: *const c_void, size: u32) -> tresult {
        let bytes = if data.is_null() || size == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(data as *const u8, size as usize).to_vec()
        };
        self.set(id, Attr::Data(bytes))
    }

    unsafe fn getBinary(&self, id: *const c_char, data: *mut *const c_void, size: *mut u32) -> tresult {
        if data.is_null() || size.is_null() {
            return kInvalidArgument;
        }
        // The pointer stays good until this value is replaced or the list is
        // released: the bytes live on the heap, owned by the list.
        match self.with(id, |a| if let Attr::Data(d) = a { Some((d.as_ptr(), d.len())) } else { None }) {
            Some((p, n)) => {
                *data = p as *const c_void;
                *size = n as u32;
                kResultOk
            }
            None => kResultFalse,
        }
    }
}

/// Receives edits a plugin makes on its own (`IComponentHandler`). There is
/// no plugin window to make them in, so they are accepted and ignored; many
/// plugins assume a handler is set and crash without one.
#[derive(Default)]
struct EditHandler {
    /// Changes made in the plugin's own window, for the host to pick up.
    edits: Arc<std::sync::Mutex<Vec<(u32, f64)>>>,
}

impl Class for EditHandler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for EditHandler {
    unsafe fn beginEdit(&self, _id: u32) -> tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, id: u32, value: f64) -> tresult {
        if let Ok(mut e) = self.edits.lock() {
            e.retain(|(i, _)| *i != id);
            e.push((id, value));
        }
        kResultOk
    }

    unsafe fn endEdit(&self, _id: u32) -> tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, _flags: i32) -> tresult {
        kResultOk
    }
}

/// An in-memory IBStream for plugin state.
///
/// The plugin calls these methods from C++, so they must never panic (a
/// panic can't unwind into C++ and would abort the program): arithmetic is
/// saturating and every position is checked against the buffer.
struct MemStream {
    data: RefCell<Vec<u8>>,
    pos: Cell<usize>,
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(&self, buffer: *mut c_void, n: i32, read: *mut i32) -> tresult {
        let d = self.data.borrow();
        let pos = self.pos.get();
        let n = (n.max(0) as usize).min(d.len().saturating_sub(pos));
        // n is 0 when pos is at or past the end (after a seek beyond it), and
        // then the pointer must not even be formed.
        if n > 0 {
            if buffer.is_null() {
                return kInvalidArgument;
            }
            std::ptr::copy_nonoverlapping(d.as_ptr().add(pos), buffer as *mut u8, n);
        }
        self.pos.set(pos + n);
        if !read.is_null() {
            *read = n as i32;
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, n: i32, written: *mut i32) -> tresult {
        let mut d = self.data.borrow_mut();
        let pos = self.pos.get();
        let n = n.max(0) as usize;
        if n == 0 {
            if !written.is_null() {
                *written = 0;
            }
            return kResultOk;
        }
        // Plugin state is kilobytes to a few megabytes; a write that would
        // grow it past 1 GiB (say after a seek to a huge offset) is refused
        // rather than allowed to exhaust memory.
        let end = match pos.checked_add(n) {
            Some(e) if e <= 1 << 30 && !buffer.is_null() => e,
            _ => return kResultFalse,
        };
        if d.len() < end {
            d.resize(end, 0);
        }
        std::ptr::copy_nonoverlapping(buffer as *const u8, d.as_mut_ptr().add(pos), n);
        self.pos.set(pos + n);
        if !written.is_null() {
            *written = n as i32;
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: i64, mode: i32, result: *mut i64) -> tresult {
        let len = self.data.borrow().len() as i64;
        let base = match mode {
            m if m == IStreamSeekMode_::kIBSeekSet as i32 => 0,
            m if m == IStreamSeekMode_::kIBSeekCur as i32 => self.pos.get() as i64,
            m if m == IStreamSeekMode_::kIBSeekEnd as i32 => len,
            _ => return kInvalidArgument,
        };
        let p = base.saturating_add(pos).max(0);
        self.pos.set(p as usize);
        if !result.is_null() {
            *result = p;
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut i64) -> tresult {
        if !pos.is_null() {
            *pos = self.pos.get() as i64;
        }
        kResultOk
    }
}

fn mem_stream(data: Vec<u8>) -> ComWrapper<MemStream> {
    ComWrapper::new(MemStream { data: RefCell::new(data), pos: Cell::new(0) })
}

/// One parameter's change for a block: a single point at offset 0.
struct ValueQueue {
    id: u32,
    value: f64,
}

impl Class for ValueQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ValueQueue {
    unsafe fn getParameterId(&self) -> u32 {
        self.id
    }
    unsafe fn getPointCount(&self) -> i32 {
        1
    }
    unsafe fn getPoint(&self, index: i32, offset: *mut i32, value: *mut f64) -> tresult {
        if index != 0 || offset.is_null() || value.is_null() {
            return kResultFalse;
        }
        *offset = 0;
        *value = self.value;
        kResultTrue
    }
    unsafe fn addPoint(&self, _offset: i32, _value: f64, _index: *mut i32) -> tresult {
        kResultFalse
    }
}

struct Changes {
    queues: Vec<ComWrapper<ValueQueue>>,
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> i32 {
        self.queues.len() as i32
    }
    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        self.queues
            .get(index as usize)
            .and_then(|q| q.as_com_ref::<IParamValueQueue>())
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
    unsafe fn addParameterData(&self, _id: *const u32, _index: *mut i32) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

// ---------------------------------------------------------------- instance

/// A loaded instance of a VST3 effect.
///
/// A VST3 plugin is two COM-style objects: the component (`IComponent` +
/// `IAudioProcessor`, which processes audio) and the edit controller
/// (`IEditController`, which owns parameters and their display). Simple
/// plugins implement both in one object; most keep them separate and talk
/// through `IConnectionPoint`. Parameter changes are sent to both: to the
/// controller right away (so it reports the new value) and to the processor
/// with the next audio block, as the VST3 rules require.
pub struct Vst3Plugin {
    info: PluginInfo,
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    controller: Option<ComPtr<IEditController>>,
    separate_controller: bool,
    _host: ComWrapper<HostApp>,
    _handler: ComWrapper<EditHandler>,
    ui: Arc<UiShared>,
    pending: Vec<(u32, f64)>,
    /// Process in real-time mode (live playback) instead of offline.
    realtime: bool,
    active: bool,
    in_ch: usize,
    out_ch: usize,
    channels: usize,
    rate: f64,
    pos: i64,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
    // Declared last: dropped after the COM objects above.
    _module: Arc<Module>,
}

// The plugin is used from one thread at a time (offline processing).
unsafe impl Send for Vst3Plugin {}

impl Vst3Plugin {
    /// Create and initialize the plugin class `info` describes. Must run on the
    /// main thread (see [`crate::plugins::load`], which ensures it).
    pub fn load(info: &PluginInfo) -> Result<Vst3Plugin> {
        let module = Module::open(&info.path)?;
        let cid = unhex(&info.id).ok_or_else(|| Error::msg("bad VST3 class ID"))?;
        let fail = |w: &str| Error::msg(format!("{}: {w}", info.name));
        unsafe {
            let mut obj: *mut c_void = std::ptr::null_mut();
            let r = module.factory().createInstance(cid.as_ptr(), IComponent::IID.as_ptr() as *const c_char, &mut obj);
            let component = (r == kResultOk).then(|| ComPtr::from_raw(obj as *mut IComponent)).flatten();
            let component = component.ok_or_else(|| fail("couldn't create the plugin"))?;
            let host = ComWrapper::new(HostApp);
            let host_unknown = host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as *mut FUnknown;
            if component.initialize(host_unknown) != kResultOk {
                return Err(fail("initialize failed"));
            }
            let processor = component.cast::<IAudioProcessor>().ok_or_else(|| fail("not an audio processor"))?;
            // The controller is either the same object or a separate class.
            let mut separate = false;
            let mut controller = component.cast::<IEditController>();
            if controller.is_none() {
                let mut ccid: TUID = [0; 16];
                if component.getControllerClassId(&mut ccid) == kResultOk {
                    let mut cobj: *mut c_void = std::ptr::null_mut();
                    if module.factory().createInstance(
                        ccid.as_ptr(),
                        IEditController::IID.as_ptr() as *const c_char,
                        &mut cobj,
                    ) == kResultOk
                    {
                        if let Some(c) = ComPtr::from_raw(cobj as *mut IEditController) {
                            if c.initialize(host_unknown) == kResultOk {
                                separate = true;
                                controller = Some(c);
                            }
                        }
                    }
                }
            }
            let handler = ComWrapper::new(EditHandler::default());
            if let (Some(c), Some(h)) = (&controller, handler.as_com_ref::<IComponentHandler>()) {
                c.setComponentHandler(h.as_ptr());
            }
            if let (true, Some(c)) = (separate, &controller) {
                if let (Some(a), Some(b)) = (component.cast::<IConnectionPoint>(), c.cast::<IConnectionPoint>()) {
                    a.connect(b.as_ptr());
                    b.connect(a.as_ptr());
                }
                // Give the controller the processor's initial state.
                let s = mem_stream(Vec::new());
                let sp = s.as_com_ref::<IBStream>().unwrap().as_ptr();
                if component.getState(sp) == kResultOk {
                    s.pos.set(0);
                    c.setComponentState(sp);
                }
            }
            Ok(Vst3Plugin {
                info: info.clone(),
                component: component.clone(),
                processor,
                controller: controller.clone(),
                separate_controller: separate,
                _host: host,
                ui: Arc::new(UiShared {
                    name: info.name.clone(),
                    component: component.clone(),
                    controller: controller.clone(),
                    separate,
                    edits: handler.edits.clone(),
                    editor: std::sync::Mutex::new(None),
                }),
                _handler: handler,
                pending: Vec::new(),
                realtime: false,
                active: false,
                in_ch: 0,
                out_ch: 0,
                channels: 0,
                rate: 48_000.0,
                pos: 0,
                in_bufs: Vec::new(),
                out_bufs: Vec::new(),
                _module: module,
            })
        }
    }

    unsafe fn bus_channels(&self, dir: i32) -> usize {
        let mut bi = std::mem::zeroed::<BusInfo>();
        if self.component.getBusCount(MediaTypes_::kAudio as i32, dir) > 0
            && self.component.getBusInfo(MediaTypes_::kAudio as i32, dir, 0, &mut bi) == kResultOk
        {
            bi.channelCount.max(0) as usize
        } else {
            0
        }
    }
}

fn arrangement(ch: usize) -> u64 {
    match ch {
        1 => SpeakerArr::kMono,
        2 => SpeakerArr::kStereo,
        n => (1u64 << n.min(63)) - 1,
    }
}

impl Vst3Plugin {
    fn mode(&self) -> i32 {
        if self.realtime {
            ProcessModes_::kRealtime as i32
        } else {
            ProcessModes_::kOffline as i32
        }
    }
}

impl Plugin for Vst3Plugin {
    fn set_realtime(&mut self, on: bool) {
        self.realtime = on;
    }

    fn info(&self) -> &PluginInfo {
        &self.info
    }

    fn params(&self) -> Vec<ParamInfo> {
        let Some(c) = &self.controller else { return Vec::new() };
        let mut out = Vec::new();
        unsafe {
            for i in 0..c.getParameterCount() {
                let mut pi = std::mem::zeroed::<ParameterInfo>();
                if c.getParameterInfo(i, &mut pi) != kResultOk {
                    continue;
                }
                let f = pi.flags;
                out.push(ParamInfo {
                    id: pi.id,
                    name: wstr(&pi.title),
                    unit: wstr(&pi.units),
                    default: pi.defaultNormalizedValue,
                    steps: pi.stepCount,
                    read_only: f & ParameterFlags_::kIsReadOnly as i32 != 0,
                    hidden: f & ParameterFlags_::kIsHidden as i32 != 0,
                    bypass: f & ParameterFlags_::kIsBypass as i32 != 0,
                });
            }
        }
        out
    }

    fn param(&self, id: u32) -> f64 {
        if let Some(&(_, v)) = self.pending.iter().rev().find(|(i, _)| *i == id) {
            return v;
        }
        self.controller.as_ref().map_or(0.0, |c| unsafe { c.getParamNormalized(id) })
    }

    fn set_param(&mut self, id: u32, v: f64) {
        let v = v.clamp(0.0, 1.0);
        if let Some(c) = &self.controller {
            unsafe {
                c.setParamNormalized(id, v);
            }
        }
        self.pending.retain(|(i, _)| *i != id);
        self.pending.push((id, v));
    }

    fn param_text(&self, id: u32, v: f64) -> String {
        let Some(c) = &self.controller else { return format!("{v:.3}") };
        unsafe {
            let mut s: String128 = [0; 128];
            if c.getParamStringByValue(id, v, &mut s) == kResultOk {
                let t = wstr(&s);
                let unit = self.params().into_iter().find(|p| p.id == id).map(|p| p.unit).unwrap_or_default();
                if unit.is_empty() || t.ends_with(&unit) {
                    t
                } else {
                    format!("{t} {unit}")
                }
            } else {
                format!("{v:.3}")
            }
        }
    }

    fn activate(&mut self, rate: f64, channels: usize, max_block: usize) -> Result<()> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", self.info.name));
        unsafe {
            let dirs_in = BusDirections_::kInput as i32;
            let dirs_out = BusDirections_::kOutput as i32;
            let n_in = self.component.getBusCount(MediaTypes_::kAudio as i32, dirs_in);
            let n_out = self.component.getBusCount(MediaTypes_::kAudio as i32, dirs_out);
            if n_out < 1 {
                return Err(fail("has no audio output"));
            }
            // Ask for our channel count on the main buses; keep the plugin's
            // own layout if it refuses.
            let mut ins: Vec<u64> = (0..n_in).map(|i| if i == 0 { arrangement(channels) } else { 0 }).collect();
            let mut outs: Vec<u64> = (0..n_out).map(|i| if i == 0 { arrangement(channels) } else { 0 }).collect();
            if self.processor.setBusArrangements(ins.as_mut_ptr(), n_in, outs.as_mut_ptr(), n_out) != kResultOk {
                // Fall back to what the plugin has.
            }
            for i in 0..n_in {
                let mut bi = std::mem::zeroed::<BusInfo>();
                self.component.getBusInfo(MediaTypes_::kAudio as i32, dirs_in, i, &mut bi);
                let main = i == 0 || bi.busType == BusTypes_::kMain as i32;
                self.component.activateBus(MediaTypes_::kAudio as i32, dirs_in, i, (i == 0 && main) as u8);
            }
            for i in 0..n_out {
                self.component.activateBus(MediaTypes_::kAudio as i32, dirs_out, i, (i == 0) as u8);
            }
            self.in_ch = self.bus_channels(dirs_in);
            self.out_ch = self.bus_channels(dirs_out);
            if self.out_ch == 0 {
                return Err(fail("has no audio output channels"));
            }
            if self.processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as i32) != kResultOk {
                return Err(fail("can't process 32-bit float audio"));
            }
            let mut setup = ProcessSetup {
                processMode: self.mode(),
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
                maxSamplesPerBlock: max_block as i32,
                sampleRate: rate,
            };
            if self.processor.setupProcessing(&mut setup) != kResultOk {
                return Err(fail("doesn't support this sample rate or block size"));
            }
            if self.component.setActive(1) != kResultOk {
                return Err(fail("couldn't be activated"));
            }
            self.processor.setProcessing(1);
        }
        self.active = true;
        self.channels = channels;
        self.rate = rate;
        self.pos = 0;
        self.in_bufs = vec![vec![0.0; max_block]; self.in_ch.max(1)];
        self.out_bufs = vec![vec![0.0; max_block]; self.out_ch];
        Ok(())
    }

    fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>], frames: usize) -> Result<()> {
        if !self.active {
            return Err(Error::msg("plugin not active"));
        }
        // The buffers were sized for max_block in activate().
        if input.is_empty() || frames > self.in_bufs[0].len() {
            return Err(Error::msg(format!(
                "{}: bad block ({frames} frames, {} channels)",
                self.info.name,
                input.len()
            )));
        }
        // Map our channels onto the plugin's input: when the plugin has more
        // channels than we do, ours repeat (mono feeds both sides of a
        // stereo-only plugin).
        for (c, buf) in self.in_bufs.iter_mut().enumerate().take(self.in_ch) {
            let src = &input[c % input.len()];
            buf[..frames].copy_from_slice(&src[..frames]);
        }
        for b in &mut self.out_bufs {
            b[..frames].fill(0.0);
        }
        let mut in_ptrs: Vec<*mut f32> = self.in_bufs.iter_mut().take(self.in_ch).map(|b| b.as_mut_ptr()).collect();
        let mut out_ptrs: Vec<*mut f32> = self.out_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        let mut in_bus = AudioBusBuffers {
            numChannels: self.in_ch as i32,
            silenceFlags: 0,
            __field0: unsafe { std::mem::zeroed() },
        };
        in_bus.__field0.channelBuffers32 = in_ptrs.as_mut_ptr();
        let mut out_bus = AudioBusBuffers {
            numChannels: self.out_ch as i32,
            silenceFlags: 0,
            __field0: unsafe { std::mem::zeroed() },
        };
        out_bus.__field0.channelBuffers32 = out_ptrs.as_mut_ptr();
        let changes = (!self.pending.is_empty()).then(|| {
            ComWrapper::new(Changes {
                queues: self.pending.drain(..).map(|(id, value)| ComWrapper::new(ValueQueue { id, value })).collect(),
            })
        });
        let mut ctx: ProcessContext = unsafe { std::mem::zeroed() };
        ctx.sampleRate = self.rate;
        ctx.projectTimeSamples = self.pos;
        ctx.continousTimeSamples = self.pos;
        ctx.tempo = 120.0;
        ctx.timeSigNumerator = 4;
        ctx.timeSigDenominator = 4;
        // kPlaying | kTempoValid | kTimeSigValid | kContTimeValid
        ctx.state = 2 | (1 << 10) | (1 << 13) | (1 << 17);
        let mut data = ProcessData {
            processMode: self.mode(),
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: frames as i32,
            numInputs: if self.in_ch > 0 { 1 } else { 0 },
            numOutputs: 1,
            inputs: &mut in_bus,
            outputs: &mut out_bus,
            inputParameterChanges: changes
                .as_ref()
                .and_then(|c| c.as_com_ref::<IParameterChanges>())
                .map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: &mut ctx,
        };
        let r = unsafe { self.processor.process(&mut data) };
        if r != kResultOk {
            return Err(Error::msg(format!("{}: processing failed ({r})", self.info.name)));
        }
        self.pos += frames as i64;
        if output.len() == 1 && self.out_ch > 1 {
            // Mono through a stereo-only plugin: mix its outputs back to one
            // channel, so nothing it put on the right side is lost.
            let scale = 1.0 / self.out_ch as f32;
            let out = &mut output[0][..frames];
            out.fill(0.0);
            for b in &self.out_bufs {
                for (o, &v) in out.iter_mut().zip(&b[..frames]) {
                    *o += v * scale;
                }
            }
        } else {
            // Otherwise channel for channel; if the plugin has fewer outputs
            // than we need, its last output fills the rest.
            for (c, out) in output.iter_mut().enumerate() {
                let src = &self.out_bufs[c.min(self.out_ch - 1)];
                out[..frames].copy_from_slice(&src[..frames]);
            }
        }
        Ok(())
    }

    fn latency(&self) -> u32 {
        unsafe { self.processor.getLatencySamples() }
    }

    fn deactivate(&mut self) {
        if self.active {
            unsafe {
                self.processor.setProcessing(0);
                self.component.setActive(0);
            }
            self.active = false;
        }
    }

    fn ui(&self) -> Option<Arc<dyn PluginUi>> {
        (cfg!(target_os = "macos") && self.controller.is_some()).then(|| self.ui.clone() as Arc<dyn PluginUi>)
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        self.ui.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<()> {
        let bad = || Error::msg(format!("{}: saved settings are damaged", self.info.name));
        if state.len() < 8 || &state[..4] != b"TTV3" {
            return Err(bad());
        }
        let n = u32::from_le_bytes(state[4..8].try_into().unwrap()) as usize;
        let comp = state.get(8..8 + n).ok_or_else(bad)?.to_vec();
        let ctrl = state[8 + n..].to_vec();
        unsafe {
            let s = mem_stream(comp.clone());
            if self.component.setState(s.as_com_ref::<IBStream>().unwrap().as_ptr()) != kResultOk {
                return Err(Error::msg(format!("{}: couldn't load its settings", self.info.name)));
            }
            if let Some(c) = &self.controller {
                let s = mem_stream(comp);
                c.setComponentState(s.as_com_ref::<IBStream>().unwrap().as_ptr());
                if self.separate_controller && !ctrl.is_empty() {
                    let s = mem_stream(ctrl);
                    c.setState(s.as_com_ref::<IBStream>().unwrap().as_ptr());
                }
            }
        }
        Ok(())
    }
}

impl Drop for Vst3Plugin {
    fn drop(&mut self) {
        // The window goes first, on the main thread where windows live.
        let ui = self.ui.clone();
        let _ = super::try_on_main_thread(move || ui.close());
        self.deactivate();
        unsafe {
            if let Some(c) = &self.controller {
                c.setComponentHandler(std::ptr::null_mut());
                if self.separate_controller {
                    if let (Some(a), Some(b)) =
                        (self.component.cast::<IConnectionPoint>(), c.cast::<IConnectionPoint>())
                    {
                        a.disconnect(b.as_ptr());
                        b.disconnect(a.as_ptr());
                    }
                    c.terminate();
                }
            }
            self.component.terminate();
        }
    }
}

// ---------------------------------------------------------------- plugin window

/// The plugin's own interface (`IPlugView`), in a window of its own.
struct Editor {
    view: ComPtr<IPlugView>,
    frame: ComWrapper<Frame>,
    window: native::Window,
}

/// Lets the plugin resize its window (`IPlugFrame`).
struct Frame {
    window: Cell<native::Handle>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        let (Some(view), false) = (vst3::ComRef::from_raw(view), size.is_null()) else { return kInvalidArgument };
        let r = *size;
        native::resize(self.window.get(), (r.right - r.left) as f64, (r.bottom - r.top) as f64);
        view.onSize(size);
        kResultTrue
    }
}

impl Editor {
    fn open(controller: &ComPtr<IEditController>, title: &str) -> Result<Editor> {
        let fail = |w: &str| Error::msg(format!("{title}: {w}"));
        unsafe {
            let view = ComPtr::from_raw(controller.createView(c"editor".as_ptr()))
                .ok_or_else(|| fail("this plugin has no window of its own"))?;
            if view.isPlatformTypeSupported(native::PLATFORM.as_ptr()) != kResultTrue {
                return Err(fail("its window can't be shown on this system yet"));
            }
            let mut r = ViewRect { left: 0, top: 0, right: 600, bottom: 400 };
            view.getSize(&mut r);
            let (w, h) = ((r.right - r.left).max(100) as f64, (r.bottom - r.top).max(60) as f64);
            let window = native::Window::new(title, w, h, view.canResize() == kResultTrue)
                .ok_or_else(|| fail("couldn't make a window for it"))?;
            let frame = ComWrapper::new(Frame { window: Cell::new(window.handle()) });
            if let Some(f) = frame.as_com_ref::<IPlugFrame>() {
                view.setFrame(f.as_ptr());
            }
            if view.attached(window.content(), native::PLATFORM.as_ptr()) != kResultOk {
                view.setFrame(std::ptr::null_mut());
                return Err(fail("its window wouldn't open"));
            }
            window.show();
            Ok(Editor { view, frame, window })
        }
    }

    fn show(&self) {
        self.window.show();
    }

    fn visible(&self) -> bool {
        self.window.visible()
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
        }
        self.frame.window.set(native::NONE);
        // The window closes when `self.window` drops, after the view.
    }
}

#[cfg(target_os = "macos")]
mod native {
    //! A plain Cocoa window, through the Objective-C runtime.
    use std::ffi::{c_char, c_void, CStr, CString};

    pub const PLATFORM: &CStr = c"NSView";
    pub type Handle = *mut c_void;
    pub const NONE: Handle = std::ptr::null_mut();

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        w: f64,
        h: f64,
    }

    fn sel(name: &CStr) -> *mut c_void {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    /// `objc_msgSend` with the signature `F` (each call site states the
    /// real one, as arm64 requires).
    unsafe fn msg<F: Copy>() -> F {
        let f = objc_msgSend as unsafe extern "C" fn();
        std::mem::transmute_copy(&f)
    }

    unsafe fn send0(obj: *mut c_void, name: &CStr) -> *mut c_void {
        msg::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void>()(obj, sel(name))
    }

    pub struct Window(Handle);

    impl Window {
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            unsafe {
                let class = objc_getClass(c"NSWindow".as_ptr());
                if class.is_null() {
                    return None;
                }
                let alloc = send0(class, c"alloc");
                // Titled, closable, miniaturizable (+ resizable); buffered.
                let style: u64 = 1 | 2 | 4 | if resizable { 8 } else { 0 };
                let init = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, Rect, u64, u64, bool) -> *mut c_void>();
                let win = init(
                    alloc,
                    sel(c"initWithContentRect:styleMask:backing:defer:"),
                    Rect { x: 0.0, y: 0.0, w, h },
                    style,
                    2,
                    false,
                );
                if win.is_null() {
                    return None;
                }
                let set_bool = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, bool)>();
                set_bool(win, sel(c"setReleasedWhenClosed:"), false);
                let title = CString::new(title.replace('\0', "")).unwrap_or_default();
                let ns_string = objc_getClass(c"NSString".as_ptr());
                let from_utf8 = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void>();
                let t = from_utf8(ns_string, sel(c"stringWithUTF8String:"), title.as_ptr());
                let set_obj = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void)>();
                if !t.is_null() {
                    set_obj(win, sel(c"setTitle:"), t);
                }
                // Floats above TaperTools' window, as plugin windows do in
                // recording programs.
                let set_level = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, i64)>();
                set_level(win, sel(c"setLevel:"), 3);
                send0(win, c"center");
                Some(Window(win))
            }
        }

        pub fn handle(&self) -> Handle {
            self.0
        }

        pub fn content(&self) -> *mut c_void {
            unsafe { send0(self.0, c"contentView") }
        }

        pub fn show(&self) {
            unsafe {
                let set_obj = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void)>();
                set_obj(self.0, sel(c"makeKeyAndOrderFront:"), std::ptr::null_mut());
            }
        }

        pub fn visible(&self) -> bool {
            unsafe { msg::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool>()(self.0, sel(c"isVisible")) }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                send0(self.0, c"close");
                send0(self.0, c"release");
            }
        }
    }

    pub fn resize(win: Handle, w: f64, h: f64) {
        if win.is_null() {
            return;
        }
        unsafe {
            let f = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, Size)>();
            f(win, sel(c"setContentSize:"), Size { w, h });
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod native {
    //! Plugin windows aren't shown on this system yet.
    use std::ffi::{c_void, CStr};

    pub const PLATFORM: &CStr = c"";
    pub type Handle = *mut c_void;
    pub const NONE: Handle = std::ptr::null_mut();

    pub struct Window;

    impl Window {
        pub fn new(_title: &str, _w: f64, _h: f64, _resizable: bool) -> Option<Window> {
            None
        }
        pub fn handle(&self) -> Handle {
            NONE
        }
        pub fn content(&self) -> *mut c_void {
            NONE
        }
        pub fn show(&self) {}
        pub fn visible(&self) -> bool {
            false
        }
    }

    pub fn resize(_win: Handle, _w: f64, _h: f64) {}
}

/// What the plugin's window needs, shared between the instance (which may
/// be processing on another thread) and the GUI.
struct UiShared {
    name: String,
    component: ComPtr<IComponent>,
    controller: Option<ComPtr<IEditController>>,
    separate: bool,
    edits: Arc<std::sync::Mutex<Vec<(u32, f64)>>>,
    editor: std::sync::Mutex<Option<Editor>>,
}

// The COM objects are only used as VST3 allows across threads: the window
// and controller from the main thread, audio from the processing thread.
unsafe impl Send for UiShared {}
unsafe impl Sync for UiShared {}

impl PluginUi for UiShared {
    fn open(&self) -> Result<()> {
        let mut ed = self.editor.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = &*ed {
            e.show();
            return Ok(());
        }
        let c = self.controller.as_ref().ok_or_else(|| Error::msg("this plugin has no window of its own"))?;
        *ed = Some(Editor::open(c, &self.name)?);
        Ok(())
    }

    fn poll(&self) -> Option<bool> {
        let mut ed = self.editor.lock().unwrap_or_else(|e| e.into_inner());
        let open = ed.as_ref()?.visible();
        if !open {
            *ed = None;
        }
        Some(open)
    }

    fn close(&self) {
        let e = self.editor.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(e);
    }

    fn take_edits(&self) -> Vec<(u32, f64)> {
        self.edits.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }

    fn save_state(&self) -> Result<Vec<u8>> {
        // Our own wrapper: component state, then controller state.
        unsafe {
            let s = mem_stream(Vec::new());
            let sp = s.as_com_ref::<IBStream>().unwrap().as_ptr();
            if self.component.getState(sp) != kResultOk {
                return Err(Error::msg(format!("{}: couldn't save its settings", self.name)));
            }
            let comp = s.data.borrow().clone();
            let mut ctrl = Vec::new();
            if let (true, Some(c)) = (self.separate, &self.controller) {
                let s2 = mem_stream(Vec::new());
                if c.getState(s2.as_com_ref::<IBStream>().unwrap().as_ptr()) == kResultOk {
                    ctrl = s2.data.borrow().clone();
                }
            }
            let mut out = b"TTV3".to_vec();
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&comp);
            out.extend_from_slice(&ctrl);
            Ok(out)
        }
    }
}
