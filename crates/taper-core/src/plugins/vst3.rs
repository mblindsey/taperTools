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

use super::window as native;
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

impl Module {
    fn factory(&self) -> &ComPtr<IPluginFactory> {
        self.factory.as_ref().expect("factory lives as long as the module")
    }

    /// Open a module once per program run; later calls share it.
    fn open(bundle: &Path) -> Result<Arc<Module>> {
        static CACHE: std::sync::Mutex<Vec<(PathBuf, Arc<Module>)>> = std::sync::Mutex::new(Vec::new());
        if let Some((_, m)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _)| p == bundle) {
            return Ok(m.clone());
        }
        let m = Module::open_uncached(bundle)?;
        CACHE.lock().unwrap_or_else(|e| e.into_inner()).push((bundle.to_path_buf(), m.clone()));
        Ok(m)
    }

    fn open_uncached(bundle: &Path) -> Result<Arc<Module>> {
        let bin = binary_path(bundle)?;
        let fail = |what: &str| Error::msg(format!("{}: {what}", bundle.display()));
        unsafe {
            let lib = libloading::Library::new(&bin).map_err(|e| fail(&format!("can't load ({e})")))?;
            super::LOADED.store(true, std::sync::atomic::Ordering::Relaxed);
            // ModuleEntry takes the library's dlopen handle, which VSTGUI
            // plugins use to find their bundle's resources.
            #[cfg(target_os = "linux")]
            let lib = {
                let handle = libloading::os::unix::Library::from(lib).into_raw();
                let lib = libloading::Library::from(libloading::os::unix::Library::from_raw(handle));
                type Entry = unsafe extern "system" fn(*mut c_void) -> bool;
                if let Ok(entry) = lib.get::<Entry>(b"ModuleEntry\0") {
                    if !entry(handle) {
                        return Err(fail("ModuleEntry failed"));
                    }
                }
                lib
            };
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
            // From here the module has been entered: a failure drops it as a
            // `Module`, which exits it and keeps the code mapped.
            let mut module = Module {
                factory: None,
                lib: Some(lib),
                #[cfg(target_os = "macos")]
                bundle: bundle_ref,
            };
            type GetFactory = unsafe extern "system" fn() -> *mut IPluginFactory;
            let lib = module.lib.as_ref().expect("set above");
            let get = lib.get::<GetFactory>(b"GetPluginFactory\0").map_err(|_| fail("not a VST3 plugin"))?;
            let factory = ComPtr::from_raw(get()).ok_or_else(|| fail("no plugin factory"))?;
            module.factory = Some(factory);
            Ok(Arc::new(module))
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
        let n: Vec<u16> = "TaperBench".encode_utf16().collect();
        let dst = &mut *name;
        dst.fill(0);
        // Leave room for the terminating zero, however long the name gets.
        let len = n.len().min(dst.len() - 1);
        dst[..len].copy_from_slice(&n[..len]);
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

/// Receives what a plugin tells the host (`IComponentHandler`): edits made
/// in its own window, and restart requests (a latency change is acted on in
/// [`Vst3Plugin::settle`]). Many plugins assume a handler is set and crash
/// without one.
#[derive(Default)]
struct EditHandler {
    /// Changes made in the plugin's own window, for the host to pick up.
    edits: Arc<std::sync::Mutex<Vec<(u32, f64)>>>,
    /// `restartComponent` flags the plugin has raised and the host hasn't
    /// acted on yet (see [`Vst3Plugin::activate`]).
    restart: std::sync::atomic::AtomicI32,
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

    unsafe fn restartComponent(&self, flags: i32) -> tresult {
        self.restart.fetch_or(flags, std::sync::atomic::Ordering::AcqRel);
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

/// Where the plugin reports its output parameters for a block, meters
/// above all (`outputParameterChanges`). Kept from block to block, so
/// processing doesn't allocate once every parameter has been seen.
#[derive(Default)]
struct OutChanges {
    queues: RefCell<Vec<ComWrapper<OutQueue>>>,
    used: Cell<usize>,
}

#[derive(Default)]
struct OutQueue {
    id: Cell<u32>,
    points: RefCell<Vec<(i32, f64)>>,
}

impl Class for OutQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for OutQueue {
    unsafe fn getParameterId(&self) -> u32 {
        self.id.get()
    }
    unsafe fn getPointCount(&self) -> i32 {
        self.points.borrow().len() as i32
    }
    unsafe fn getPoint(&self, index: i32, offset: *mut i32, value: *mut f64) -> tresult {
        let points = self.points.borrow();
        let (Some(&(o, v)), false, false) = (points.get(index as usize), offset.is_null(), value.is_null()) else {
            return kResultFalse;
        };
        *offset = o;
        *value = v;
        kResultTrue
    }
    unsafe fn addPoint(&self, offset: i32, value: f64, index: *mut i32) -> tresult {
        let mut points = self.points.borrow_mut();
        if !index.is_null() {
            *index = points.len() as i32;
        }
        points.push((offset, value));
        kResultTrue
    }
}

impl Class for OutChanges {
    type Interfaces = (IParameterChanges,);
}

impl OutChanges {
    /// Empty, for the next block.
    fn clear(&self) {
        for q in self.queues.borrow().iter().take(self.used.get()) {
            q.points.borrow_mut().clear();
        }
        self.used.set(0);
    }

    /// Each parameter's last value in the block.
    fn last_values(&self, out: &mut Vec<(u32, f64)>) {
        for q in self.queues.borrow().iter().take(self.used.get()) {
            if let Some(&(_, v)) = q.points.borrow().last() {
                out.push((q.id.get(), v));
            }
        }
    }
}

impl IParameterChangesTrait for OutChanges {
    unsafe fn getParameterCount(&self) -> i32 {
        self.used.get() as i32
    }
    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        if index < 0 || index as usize >= self.used.get() {
            return std::ptr::null_mut();
        }
        self.queues.borrow()[index as usize]
            .as_com_ref::<IParamValueQueue>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
    unsafe fn addParameterData(&self, id: *const u32, index: *mut i32) -> *mut IParamValueQueue {
        if id.is_null() {
            return std::ptr::null_mut();
        }
        let id = *id;
        let mut queues = self.queues.borrow_mut();
        let used = self.used.get();
        let i = match queues.iter().take(used).position(|q| q.id.get() == id) {
            Some(i) => i,
            None => {
                if used == queues.len() {
                    queues.push(ComWrapper::new(OutQueue::default()));
                }
                queues[used].id.set(id);
                queues[used].points.borrow_mut().clear();
                self.used.set(used + 1);
                used
            }
        };
        if !index.is_null() {
            *index = i as i32;
        }
        // The queue is boxed by its wrapper: the pointer outlives the borrow.
        queues[i].as_com_ref::<IParamValueQueue>().map_or(std::ptr::null_mut(), |r| r.as_ptr())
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
    /// What the plugin reports each block (meters), passed on to its window.
    out_changes: ComWrapper<OutChanges>,
    out_values: Vec<(u32, f64)>,
    /// Process in real-time mode (live playback) instead of offline.
    realtime: bool,
    active: bool,
    in_ch: usize,
    out_ch: usize,
    /// How many audio input buses the plugin has.
    in_buses: usize,
    channels: usize,
    rate: f64,
    pos: i64,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
    /// Buffers for the audio buses after the first (side-chain inputs,
    /// extra outputs), one list of channels per bus. They carry silence and
    /// their output is ignored, but VST3 wants buffers for every bus,
    /// active or not, in each process call.
    in_extra: Vec<Vec<Vec<f32>>>,
    out_extra: Vec<Vec<Vec<f32>>>,
    /// Each parameter's unit, read once: `param_text` runs for every slider
    /// on every frame the settings are shown.
    units: std::cell::OnceCell<std::collections::HashMap<u32, String>>,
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
                    outputs: std::sync::Mutex::new(Vec::new()),
                }),
                _handler: handler,
                pending: Vec::new(),
                out_changes: ComWrapper::new(OutChanges::default()),
                out_values: Vec::new(),
                realtime: false,
                active: false,
                in_ch: 0,
                out_ch: 0,
                in_buses: 0,
                channels: 0,
                rate: 48_000.0,
                pos: 0,
                in_bufs: Vec::new(),
                out_bufs: Vec::new(),
                in_extra: Vec::new(),
                out_extra: Vec::new(),
                units: std::cell::OnceCell::new(),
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
                let units = self.units.get_or_init(|| self.params().into_iter().map(|p| (p.id, p.unit)).collect());
                let unit = units.get(&id).map(String::as_str).unwrap_or_default();
                if unit.is_empty() || t.ends_with(unit) {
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
            let extra = |dir: i32, n: i32| -> Vec<Vec<Vec<f32>>> {
                (1..n)
                    .map(|i| {
                        let mut bi = std::mem::zeroed::<BusInfo>();
                        let ch = if self.component.getBusInfo(MediaTypes_::kAudio as i32, dir, i, &mut bi) == kResultOk
                        {
                            bi.channelCount.max(0) as usize
                        } else {
                            0
                        };
                        vec![vec![0.0; max_block]; ch]
                    })
                    .collect()
            };
            let (in_extra, out_extra) = (extra(dirs_in, n_in), extra(dirs_out, n_out));
            self.in_extra = in_extra;
            self.out_extra = out_extra;
            // Bus 0 counts even with no input channels when there are more.
            self.in_buses = n_in.max(0) as usize;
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
        self.settle()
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
        // Every bus gets buffers, as VST3 asks (the extra ones silence).
        let extra_ptrs = |buses: &mut Vec<Vec<Vec<f32>>>| -> Vec<Vec<*mut f32>> {
            buses
                .iter_mut()
                .map(|bus| {
                    bus.iter_mut()
                        .map(|b| {
                            b[..frames].fill(0.0);
                            b.as_mut_ptr()
                        })
                        .collect()
                })
                .collect()
        };
        let mut in_extra_ptrs = extra_ptrs(&mut self.in_extra);
        let mut out_extra_ptrs = extra_ptrs(&mut self.out_extra);
        let bus = |ptrs: &mut Vec<*mut f32>| {
            let mut b = AudioBusBuffers {
                numChannels: ptrs.len() as i32,
                silenceFlags: 0,
                __field0: unsafe { std::mem::zeroed() },
            };
            b.__field0.channelBuffers32 = ptrs.as_mut_ptr();
            b
        };
        let mut ins: Vec<AudioBusBuffers> = Vec::new();
        if self.in_buses > 0 {
            ins.push(in_bus);
            ins.extend(in_extra_ptrs.iter_mut().map(bus));
        }
        let mut outs: Vec<AudioBusBuffers> = vec![out_bus];
        outs.extend(out_extra_ptrs.iter_mut().map(bus));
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
            numInputs: ins.len() as i32,
            numOutputs: outs.len() as i32,
            inputs: if ins.is_empty() { std::ptr::null_mut() } else { ins.as_mut_ptr() },
            outputs: outs.as_mut_ptr(),
            inputParameterChanges: changes
                .as_ref()
                .and_then(|c| c.as_com_ref::<IParameterChanges>())
                .map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            outputParameterChanges: self
                .out_changes
                .as_com_ref::<IParameterChanges>()
                .map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: &mut ctx,
        };
        self.out_changes.clear();
        let r = unsafe { self.processor.process(&mut data) };
        self.out_values.clear();
        self.out_changes.last_values(&mut self.out_values);
        if !self.out_values.is_empty() {
            self.ui.report_outputs(&self.out_values);
        }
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

    /// Parameters reach a VST3 processor only with audio: they are sent in
    /// `process`. A plugin whose latency depends on one (a lookahead
    /// setting, say) changes it then, after TaperBench has read it to line
    /// the output up. VST3 allows a process call with no samples to deliver
    /// parameters, so send them now; then, if the plugin says its latency
    /// changed (or reports a different one), restart it as the VST3 rules
    /// ask (deactivate, activate), so `latency()` gives the value the audio
    /// will have. A plugin that refuses the empty call keeps its parameters
    /// queued for the first real block, as before.
    fn settle(&mut self) -> Result<()> {
        use std::sync::atomic::Ordering;
        if !self.active {
            return Ok(());
        }
        let before = self.latency();
        if !self.pending.is_empty() {
            let channels = self.channels.max(1);
            let queued = self.pending.clone();
            let input = vec![Vec::new(); channels];
            let mut output = vec![Vec::new(); channels];
            if self.process(&input, &mut output, 0).is_err() {
                self.pending = queued;
            }
        }
        let latency_changed = vst3::Steinberg::Vst::RestartFlags_::kLatencyChanged as i32;
        let asked = self._handler.restart.swap(0, Ordering::AcqRel) & latency_changed != 0;
        if asked || self.latency() != before {
            unsafe {
                self.processor.setProcessing(0);
                self.component.setActive(0);
                if self.component.setActive(1) != kResultOk {
                    self.active = false;
                    return Err(Error::msg(format!(
                        "{}: couldn't be activated again after its latency changed",
                        self.info.name
                    )));
                }
                self.processor.setProcessing(1);
            }
            // A plugin may raise the flag again while restarting; the
            // latency read next is already the new one.
            self._handler.restart.fetch_and(!latency_changed, Ordering::AcqRel);
        }
        Ok(())
    }

    fn needs_settle(&self) -> bool {
        let latency_changed = vst3::Steinberg::Vst::RestartFlags_::kLatencyChanged as i32;
        self.active && self._handler.restart.load(std::sync::atomic::Ordering::Acquire) & latency_changed != 0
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
        (cfg!(any(target_os = "macos", windows, target_os = "linux")) && self.controller.is_some())
            .then(|| self.ui.clone() as Arc<dyn PluginUi>)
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

/// The kind of native view a VST3 plugin is asked to embed itself in.
#[cfg(target_os = "macos")]
const PLATFORM: &std::ffi::CStr = c"NSView";
#[cfg(windows)]
const PLATFORM: &std::ffi::CStr = c"HWND";
#[cfg(target_os = "linux")]
const PLATFORM: &std::ffi::CStr = c"X11EmbedWindowID";
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
const PLATFORM: &std::ffi::CStr = c"";

/// The plugin's own interface (`IPlugView`), in a window of its own.
struct Editor {
    view: ComPtr<IPlugView>,
    frame: ComWrapper<Frame>,
    window: native::Window,
}

/// Lets the plugin resize its window (`IPlugFrame`) and, on Linux, gives
/// it the main thread's run loop (`IRunLoop`) for its timers and events.
struct Frame {
    window: Cell<native::Handle>,
    #[cfg(target_os = "linux")]
    run_loop: run_loop::RunLoop,
}

#[cfg(not(target_os = "linux"))]
impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

#[cfg(target_os = "linux")]
impl Class for Frame {
    type Interfaces = (IPlugFrame, vst3::Steinberg::Linux::IRunLoop);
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

/// The user resized a plugin's window to `w` x `h` (Windows and Linux,
/// where the host passes this on): let the plugin adjust the size to what
/// it allows, then tell it. Returns the size the plugin took when that
/// differs, so the window can be set to it.
#[cfg(any(windows, target_os = "linux"))]
fn user_resized(view: *mut IPlugView, w: i32, h: i32) -> Option<(i32, i32)> {
    unsafe {
        let view = vst3::ComRef::from_raw(view)?;
        let mut cur = ViewRect { left: 0, top: 0, right: 0, bottom: 0 };
        if view.getSize(&mut cur) == kResultOk && cur.right - cur.left == w && cur.bottom - cur.top == h {
            return None;
        }
        if view.canResize() != kResultTrue {
            return None;
        }
        let mut r = ViewRect { left: 0, top: 0, right: w, bottom: h };
        view.checkSizeConstraint(&mut r);
        view.onSize(&mut r);
        let (nw, nh) = (r.right - r.left, r.bottom - r.top);
        (nw != w || nh != h).then_some((nw, nh))
    }
}

impl Editor {
    fn open(controller: &ComPtr<IEditController>, title: &str) -> Result<Editor> {
        let fail = |w: &str| Error::msg(format!("{title}: {w}"));
        unsafe {
            let view = ComPtr::from_raw(controller.createView(c"editor".as_ptr()))
                .ok_or_else(|| fail("this plugin has no window of its own"))?;
            if view.isPlatformTypeSupported(PLATFORM.as_ptr()) != kResultTrue {
                return Err(fail("its window can't be shown on this system yet"));
            }
            let mut r = ViewRect { left: 0, top: 0, right: 600, bottom: 400 };
            view.getSize(&mut r);
            let (w, h) = ((r.right - r.left).max(100) as f64, (r.bottom - r.top).max(60) as f64);
            let window = native::Window::new(title, w, h, view.canResize() == kResultTrue)
                .ok_or_else(|| fail("couldn't make a window for it"))?;
            let frame = ComWrapper::new(Frame {
                window: Cell::new(window.handle()),
                #[cfg(target_os = "linux")]
                run_loop: Default::default(),
            });
            if let Some(f) = frame.as_com_ref::<IPlugFrame>() {
                view.setFrame(f.as_ptr());
            }
            if view.attached(window.content(), PLATFORM.as_ptr()) != kResultOk {
                view.setFrame(std::ptr::null_mut());
                return Err(fail("its window wouldn't open"));
            }
            #[cfg(any(windows, target_os = "linux"))]
            {
                let v = view.as_ptr() as usize;
                window.set_on_user_resize(Some(Box::new(move |w, h| user_resized(v as *mut IPlugView, w, h))));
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

    /// Handle the window's events and run the plugin's timers (Linux, where
    /// nothing else does); nothing to do elsewhere.
    fn pump(&self) {
        self.window.pump();
        #[cfg(target_os = "linux")]
        self.frame.run_loop.run();
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.window.set_on_user_resize(None);
        unsafe {
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
        }
        self.frame.window.set(native::NONE);
        // The window closes when `self.window` drops, after the view.
    }
}

#[cfg(target_os = "linux")]
mod run_loop {
    //! The run loop a Linux plugin's window needs (`IRunLoop`): plugins
    //! register their X connection's socket and their timers, and the host
    //! calls them back on the main thread. TaperBench does that each frame
    //! while a plugin window is open.
    use std::cell::RefCell;
    use std::ffi::{c_int, c_short};
    use std::time::{Duration, Instant};

    use vst3::Steinberg::Linux::{
        FileDescriptor, IEventHandler, IEventHandlerTrait, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait,
        TimerInterval,
    };
    use vst3::Steinberg::{kInvalidArgument, kResultTrue, tresult};
    use vst3::{ComPtr, ComRef};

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
    const POLLERR: c_short = 8;
    const POLLHUP: c_short = 16;

    #[derive(Default)]
    pub struct RunLoop {
        fds: RefCell<Vec<(ComPtr<IEventHandler>, FileDescriptor)>>,
        timers: RefCell<Vec<(ComPtr<ITimerHandler>, Duration, Instant)>>,
    }

    impl RunLoop {
        /// Call the handlers whose socket has data and the timers that are
        /// due. A handler may unregister itself or others while it runs, so
        /// each is checked again just before it is called.
        pub fn run(&self) {
            let fds = self.fds.borrow().clone();
            if !fds.is_empty() {
                let mut p: Vec<PollFd> = fds.iter().map(|&(_, fd)| PollFd { fd, events: POLLIN, revents: 0 }).collect();
                if unsafe { poll(p.as_mut_ptr(), p.len() as _, 0) } > 0 {
                    for ((h, fd), p) in fds.iter().zip(&p) {
                        if p.revents & (POLLIN | POLLERR | POLLHUP) != 0
                            && self.fds.borrow().iter().any(|(x, _)| x.as_ptr() == h.as_ptr())
                        {
                            unsafe { h.onFDIsSet(*fd) };
                        }
                    }
                }
            }
            let now = Instant::now();
            let due: Vec<ComPtr<ITimerHandler>> = self
                .timers
                .borrow_mut()
                .iter_mut()
                .filter(|(_, _, next)| *next <= now)
                .map(|(h, every, next)| {
                    *next = now + *every;
                    h.clone()
                })
                .collect();
            for h in due {
                if self.timers.borrow().iter().any(|(x, _, _)| x.as_ptr() == h.as_ptr()) {
                    unsafe { h.onTimer() };
                }
            }
        }
    }

    impl IRunLoopTrait for super::Frame {
        unsafe fn registerEventHandler(&self, handler: *mut IEventHandler, fd: FileDescriptor) -> tresult {
            let Some(h) = ComRef::from_raw(handler) else { return kInvalidArgument };
            self.run_loop.fds.borrow_mut().push((h.to_com_ptr(), fd));
            kResultTrue
        }

        unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
            self.run_loop.fds.borrow_mut().retain(|(h, _)| h.as_ptr() != handler);
            kResultTrue
        }

        unsafe fn registerTimer(&self, handler: *mut ITimerHandler, ms: TimerInterval) -> tresult {
            let Some(h) = ComRef::from_raw(handler) else { return kInvalidArgument };
            let every = Duration::from_millis(ms.max(1) as u64);
            self.run_loop.timers.borrow_mut().push((h.to_com_ptr(), every, Instant::now() + every));
            kResultTrue
        }

        unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
            self.run_loop.timers.borrow_mut().retain(|(h, _, _)| h.as_ptr() != handler);
            kResultTrue
        }
    }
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
    /// Output parameters (meters) the plugin reported while processing,
    /// latest value of each, for its window's controller.
    outputs: std::sync::Mutex<Vec<(u32, f64)>>,
}

impl UiShared {
    /// From the processing thread: never waits, so a block whose values
    /// can't be handed over just skips them (the next block has newer ones).
    fn report_outputs(&self, values: &[(u32, f64)]) {
        let Ok(mut out) = self.outputs.try_lock() else { return };
        for &(id, v) in values {
            match out.iter_mut().find(|(i, _)| *i == id) {
                Some(slot) => slot.1 = v,
                None => out.push((id, v)),
            }
        }
    }

    /// On the main thread, while the window shows: tell the controller, which
    /// draws the meters, what the processor reported.
    fn apply_outputs(&self) {
        let Some(c) = &self.controller else { return };
        let values = match self.outputs.lock() {
            Ok(mut out) => std::mem::take(&mut *out),
            Err(_) => return,
        };
        for (id, v) in values {
            unsafe { c.setParamNormalized(id, v) };
        }
    }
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
        let e = ed.as_ref()?;
        self.apply_outputs();
        e.pump();
        let open = e.visible();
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
