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
    channels: usize,
    rate: f64,
    pos: i64,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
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
                channels: 0,
                rate: 48_000.0,
                pos: 0,
                in_bufs: Vec::new(),
                out_bufs: Vec::new(),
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
            if view.isPlatformTypeSupported(native::PLATFORM.as_ptr()) != kResultTrue {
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
            if view.attached(window.content(), native::PLATFORM.as_ptr()) != kResultOk {
                view.setFrame(std::ptr::null_mut());
                return Err(fail("its window wouldn't open"));
            }
            window.set_view(view.as_ptr());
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
        self.window.set_view(std::ptr::null_mut());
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
    //! calls them back on the main thread. TaperTools does that each frame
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

        /// Cocoa delivers the window's events itself.
        pub fn pump(&self) {}

        /// Not needed here.
        pub fn set_view(&self, _view: *mut vst3::Steinberg::IPlugView) {}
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

#[cfg(windows)]
mod native {
    //! A plain Win32 window. Its messages arrive through the message loop
    //! TaperTools' own window already runs on the main thread.
    use std::cell::Cell;
    use std::ffi::{c_void, CStr};

    use vst3::Steinberg::IPlugView;

    pub const PLATFORM: &CStr = c"HWND";
    pub type Handle = *mut c_void;
    pub const NONE: Handle = std::ptr::null_mut();

    type Hwnd = *mut c_void;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

    #[repr(C)]
    struct WndClassExW {
        size: u32,
        style: u32,
        proc_: Option<WndProc>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: *mut c_void,
        icon: *mut c_void,
        cursor: *mut c_void,
        background: *mut c_void,
        menu_name: *const u16,
        class_name: *const u16,
        icon_small: *mut c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(c: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            instance: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(w: Hwnd) -> i32;
        fn DefWindowProcW(w: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn ShowWindow(w: Hwnd, cmd: i32) -> i32;
        fn SetForegroundWindow(w: Hwnd) -> i32;
        fn IsWindowVisible(w: Hwnd) -> i32;
        fn IsIconic(w: Hwnd) -> i32;
        fn GetActiveWindow() -> Hwnd;
        fn GetAncestor(w: Hwnd, flags: u32) -> Hwnd;
        fn GetWindowRect(w: Hwnd, r: *mut Rect) -> i32;
        fn SetWindowPos(w: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        fn AdjustWindowRectExForDpi(r: *mut Rect, style: u32, menu: i32, ex_style: u32, dpi: u32) -> i32;
        fn GetDpiForWindow(w: Hwnd) -> u32;
        fn LoadCursorW(instance: *mut c_void, name: *const u16) -> *mut c_void;
        #[cfg(target_pointer_width = "64")]
        fn SetWindowLongPtrW(w: Hwnd, index: i32, v: isize) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn GetWindowLongPtrW(w: Hwnd, index: i32) -> isize;
        #[cfg(target_pointer_width = "32")]
        #[link_name = "SetWindowLongW"]
        fn SetWindowLongPtrW(w: Hwnd, index: i32, v: isize) -> isize;
        #[cfg(target_pointer_width = "32")]
        #[link_name = "GetWindowLongW"]
        fn GetWindowLongPtrW(w: Hwnd, index: i32) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }

    const WM_SIZE: u32 = 0x0005;
    const WM_CLOSE: u32 = 0x0010;
    const SIZE_MINIMIZED: usize = 1;
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const GWLP_USERDATA: i32 = -21;
    const GA_ROOTOWNER: u32 = 3;
    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_THICKFRAME: u32 = 0x0004_0000;
    const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const CW_USEDEFAULT: i32 = i32::MIN;
    const COLOR_BTNFACE: usize = 15;
    const IDC_ARROW: usize = 32512;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().filter(|&c| c != 0).chain(std::iter::once(0)).collect()
    }

    fn class_name() -> &'static [u16] {
        static NAME: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
        NAME.get_or_init(|| wide("TaperToolsPluginWindow"))
    }

    /// What the window procedure needs: the plugin's view, to pass the
    /// user's resizing on to it.
    #[derive(Default)]
    struct State {
        view: Cell<*mut IPlugView>,
        /// Set while we resize the window ourselves, so that doesn't come
        /// back to the plugin as the user's resizing.
        resizing: Cell<bool>,
    }

    unsafe fn state(w: Hwnd) -> Option<&'static State> {
        (GetWindowLongPtrW(w, GWLP_USERDATA) as *const State).as_ref()
    }

    unsafe extern "system" fn window_proc(w: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            // Closing hides the window; the GUI notices and lets it go.
            WM_CLOSE => {
                ShowWindow(w, SW_HIDE);
                return 0;
            }
            WM_SIZE if wp != SIZE_MINIMIZED => {
                if let Some(st) = state(w) {
                    let (cw, ch) = ((lp & 0xffff) as i32, ((lp >> 16) & 0xffff) as i32);
                    if !st.resizing.get() && !st.view.get().is_null() {
                        if let Some((nw, nh)) = super::user_resized(st.view.get(), cw, ch) {
                            resize(w, nw as f64, nh as f64);
                        }
                    }
                }
            }
            _ => {}
        }
        DefWindowProcW(w, msg, wp, lp)
    }

    /// The window's outer size for a client area of `w` x `h`.
    unsafe fn outer(win: Hwnd, style: u32, ex_style: u32, w: i32, h: i32) -> (i32, i32) {
        let mut r = Rect { left: 0, top: 0, right: w, bottom: h };
        let dpi = if win.is_null() { 96 } else { GetDpiForWindow(win).max(96) };
        AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, dpi);
        (r.right - r.left, r.bottom - r.top)
    }

    pub struct Window {
        hwnd: Hwnd,
        _state: Box<State>,
    }

    impl Window {
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                static REGISTER: std::sync::Once = std::sync::Once::new();
                REGISTER.call_once(|| {
                    let class = WndClassExW {
                        size: std::mem::size_of::<WndClassExW>() as u32,
                        style: 0,
                        proc_: Some(window_proc),
                        cls_extra: 0,
                        wnd_extra: 0,
                        instance,
                        icon: std::ptr::null_mut(),
                        cursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW as *const u16),
                        background: (COLOR_BTNFACE + 1) as *mut c_void,
                        menu_name: std::ptr::null(),
                        class_name: class_name().as_ptr(),
                        icon_small: std::ptr::null_mut(),
                    };
                    RegisterClassExW(&class);
                });
                // Owned by TaperTools' window, so it stays above it and
                // minimizes with it, as plugin windows do in recording
                // programs.
                let active = GetActiveWindow();
                let owner = if active.is_null() { active } else { GetAncestor(active, GA_ROOTOWNER) };
                let style = WS_CAPTION
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_CLIPCHILDREN
                    | if resizable { WS_THICKFRAME | WS_MAXIMIZEBOX } else { 0 };
                let (ow, oh) = outer(owner, style, 0, w.round() as i32, h.round() as i32);
                let title = wide(title);
                let hwnd = CreateWindowExW(
                    0,
                    class_name().as_ptr(),
                    title.as_ptr(),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    ow,
                    oh,
                    owner,
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null_mut(),
                );
                if hwnd.is_null() {
                    return None;
                }
                let state = Box::<State>::default();
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*state as *const State as isize);
                // The DPI is known now the window exists: size it again for
                // it, centred on TaperTools' window.
                let (ow, oh) = outer(hwnd, style, 0, w.round() as i32, h.round() as i32);
                let mut r = Rect::default();
                if !owner.is_null() && GetWindowRect(owner, &mut r) != 0 {
                    let (x, y) = ((r.left + r.right - ow) / 2, (r.top + r.bottom - oh) / 2);
                    SetWindowPos(hwnd, std::ptr::null_mut(), x.max(0), y.max(0), ow, oh, SWP_NOZORDER | SWP_NOACTIVATE);
                } else {
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, ow, oh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                Some(Window { hwnd, _state: state })
            }
        }

        pub fn handle(&self) -> Handle {
            self.hwnd
        }

        pub fn content(&self) -> *mut c_void {
            self.hwnd
        }

        pub fn show(&self) {
            unsafe {
                ShowWindow(self.hwnd, if IsIconic(self.hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(self.hwnd);
            }
        }

        pub fn visible(&self) -> bool {
            unsafe { IsWindowVisible(self.hwnd) != 0 }
        }

        /// The main thread's message loop delivers the window's messages.
        pub fn pump(&self) {}

        pub fn set_view(&self, view: *mut IPlugView) {
            self._state.view.set(view);
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
        }
    }

    pub fn resize(win: Handle, w: f64, h: f64) {
        if win.is_null() {
            return;
        }
        unsafe {
            let style = GetWindowLongPtrW(win, GWL_STYLE) as u32;
            let ex_style = GetWindowLongPtrW(win, GWL_EXSTYLE) as u32;
            let (ow, oh) = outer(win, style, ex_style, w.round() as i32, h.round() as i32);
            let st = state(win);
            if let Some(st) = st {
                st.resizing.set(true);
            }
            SetWindowPos(win, std::ptr::null_mut(), 0, 0, ow, oh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            if let Some(st) = st {
                st.resizing.set(false);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    //! A plain X11 window, through Xlib loaded at run time (so TaperTools
    //! still starts where it's missing). VST3 plugins on Linux embed their
    //! interface in an X11 window, under Wayland too (through XWayland).
    //! Each window has its own connection, whose events [`Window::pump`]
    //! handles on the main thread.
    use std::cell::Cell;
    use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void, CStr, CString};

    use vst3::Steinberg::IPlugView;

    pub const PLATFORM: &CStr = c"X11EmbedWindowID";

    #[derive(Clone, Copy)]
    pub struct Handle {
        dpy: *mut c_void,
        win: c_ulong,
        resizable: bool,
    }

    pub const NONE: Handle = Handle { dpy: std::ptr::null_mut(), win: 0, resizable: false };

    type Display = c_void;
    type Xid = c_ulong;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ClientMessage {
        kind: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut Display,
        window: Xid,
        message_type: Xid,
        format: c_int,
        data: [c_long; 5],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Configure {
        kind: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut Display,
        event: Xid,
        window: Xid,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
    }

    #[repr(C)]
    union Event {
        kind: c_int,
        client: ClientMessage,
        configure: Configure,
        pad: [c_long; 24],
    }

    #[repr(C)]
    #[derive(Default)]
    struct SizeHints {
        flags: c_long,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        min_width: c_int,
        min_height: c_int,
        max_width: c_int,
        max_height: c_int,
        width_inc: c_int,
        height_inc: c_int,
        min_aspect: [c_int; 2],
        max_aspect: [c_int; 2],
        base_width: c_int,
        base_height: c_int,
        win_gravity: c_int,
    }

    const CONFIGURE_NOTIFY: c_int = 22;
    const CLIENT_MESSAGE: c_int = 33;
    const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
    const P_POSITION: c_long = 1 << 2;
    const P_SIZE: c_long = 1 << 3;
    const P_MIN_SIZE: c_long = 1 << 4;
    const P_MAX_SIZE: c_long = 1 << 5;
    const XA_CARDINAL: Xid = 6;
    const XA_STRING: Xid = 31;
    const XA_WINDOW: Xid = 33;

    /// The Xlib functions used here.
    struct Xlib {
        open_display: unsafe extern "C" fn(*const c_char) -> *mut Display,
        close_display: unsafe extern "C" fn(*mut Display) -> c_int,
        default_screen: unsafe extern "C" fn(*mut Display) -> c_int,
        root_window: unsafe extern "C" fn(*mut Display, c_int) -> Xid,
        display_width: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
        display_height: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
        create_simple_window:
            unsafe extern "C" fn(*mut Display, Xid, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Xid,
        destroy_window: unsafe extern "C" fn(*mut Display, Xid) -> c_int,
        map_raised: unsafe extern "C" fn(*mut Display, Xid) -> c_int,
        unmap_window: unsafe extern "C" fn(*mut Display, Xid) -> c_int,
        resize_window: unsafe extern "C" fn(*mut Display, Xid, c_uint, c_uint) -> c_int,
        select_input: unsafe extern "C" fn(*mut Display, Xid, c_long) -> c_int,
        store_name: unsafe extern "C" fn(*mut Display, Xid, *const c_char) -> c_int,
        intern_atom: unsafe extern "C" fn(*mut Display, *const c_char, c_int) -> Xid,
        change_property:
            unsafe extern "C" fn(*mut Display, Xid, Xid, Xid, c_int, c_int, *const c_uchar, c_int) -> c_int,
        get_window_property: unsafe extern "C" fn(
            *mut Display,
            Xid,
            Xid,
            c_long,
            c_long,
            c_int,
            Xid,
            *mut Xid,
            *mut c_int,
            *mut c_ulong,
            *mut c_ulong,
            *mut *mut c_uchar,
        ) -> c_int,
        free: unsafe extern "C" fn(*mut c_void) -> c_int,
        set_wm_protocols: unsafe extern "C" fn(*mut Display, Xid, *mut Xid, c_int) -> c_int,
        set_wm_normal_hints: unsafe extern "C" fn(*mut Display, Xid, *mut SizeHints),
        set_transient_for_hint: unsafe extern "C" fn(*mut Display, Xid, Xid) -> c_int,
        pending: unsafe extern "C" fn(*mut Display) -> c_int,
        next_event: unsafe extern "C" fn(*mut Display, *mut Event) -> c_int,
        flush: unsafe extern "C" fn(*mut Display) -> c_int,
        _lib: libloading::Library,
    }

    fn xlib() -> Option<&'static Xlib> {
        static X: std::sync::OnceLock<Option<Xlib>> = std::sync::OnceLock::new();
        X.get_or_init(|| unsafe {
            let lib =
                libloading::Library::new("libX11.so.6").or_else(|_| libloading::Library::new("libX11.so")).ok()?;
            macro_rules! f {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes()).ok()?
                };
            }
            Some(Xlib {
                open_display: f!("XOpenDisplay"),
                close_display: f!("XCloseDisplay"),
                default_screen: f!("XDefaultScreen"),
                root_window: f!("XRootWindow"),
                display_width: f!("XDisplayWidth"),
                display_height: f!("XDisplayHeight"),
                create_simple_window: f!("XCreateSimpleWindow"),
                destroy_window: f!("XDestroyWindow"),
                map_raised: f!("XMapRaised"),
                unmap_window: f!("XUnmapWindow"),
                resize_window: f!("XResizeWindow"),
                select_input: f!("XSelectInput"),
                store_name: f!("XStoreName"),
                intern_atom: f!("XInternAtom"),
                change_property: f!("XChangeProperty"),
                get_window_property: f!("XGetWindowProperty"),
                free: f!("XFree"),
                set_wm_protocols: f!("XSetWMProtocols"),
                set_wm_normal_hints: f!("XSetWMNormalHints"),
                set_transient_for_hint: f!("XSetTransientForHint"),
                pending: f!("XPending"),
                next_event: f!("XNextEvent"),
                flush: f!("XFlush"),
                _lib: lib,
            })
        })
        .as_ref()
    }

    unsafe fn atom(x: &Xlib, dpy: *mut Display, name: &CStr) -> Xid {
        (x.intern_atom)(dpy, name.as_ptr(), 0)
    }

    /// One 32-bit value of a window property (returned as a C long).
    unsafe fn prop(x: &Xlib, dpy: *mut Display, win: Xid, name: &CStr, kind: Xid) -> Option<c_ulong> {
        let (mut actual, mut format, mut n, mut after) = (0, 0, 0, 0);
        let mut data: *mut c_uchar = std::ptr::null_mut();
        let ok = (x.get_window_property)(
            dpy,
            win,
            atom(x, dpy, name),
            0,
            1,
            0,
            kind,
            &mut actual,
            &mut format,
            &mut n,
            &mut after,
            &mut data,
        ) == 0;
        if data.is_null() {
            return None;
        }
        let v = (ok && format == 32 && n >= 1).then(|| *(data as *const c_ulong));
        (x.free)(data as *mut c_void);
        v
    }

    /// Fixed-size windows tell the window manager so (minimum = maximum).
    unsafe fn set_hints(x: &Xlib, h: Handle, w: c_int, ht: c_int, pos: Option<(c_int, c_int)>) {
        let mut hints = SizeHints { flags: P_SIZE, width: w, height: ht, ..Default::default() };
        if let Some((px, py)) = pos {
            hints.flags |= P_POSITION;
            hints.x = px;
            hints.y = py;
        }
        if !h.resizable {
            hints.flags |= P_MIN_SIZE | P_MAX_SIZE;
            (hints.min_width, hints.min_height, hints.max_width, hints.max_height) = (w, ht, w, ht);
        }
        (x.set_wm_normal_hints)(h.dpy, h.win, &mut hints);
    }

    pub struct Window {
        h: Handle,
        wm_delete: Xid,
        visible: Cell<bool>,
        view: Cell<*mut IPlugView>,
    }

    impl Window {
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            let x = xlib()?;
            unsafe {
                let dpy = (x.open_display)(std::ptr::null());
                if dpy.is_null() {
                    return None;
                }
                let screen = (x.default_screen)(dpy);
                let root = (x.root_window)(dpy, screen);
                let (w, h) = (w.round() as c_int, h.round() as c_int);
                let px = (((x.display_width)(dpy, screen) - w) / 2).max(0);
                let py = (((x.display_height)(dpy, screen) - h) / 2).max(0);
                let win = (x.create_simple_window)(dpy, root, px, py, w as c_uint, h as c_uint, 0, 0, 0);
                if win == 0 {
                    (x.close_display)(dpy);
                    return None;
                }
                let handle = Handle { dpy, win, resizable };
                (x.select_input)(dpy, win, STRUCTURE_NOTIFY_MASK);
                let title_c = CString::new(title.replace('\0', "")).unwrap_or_default();
                (x.store_name)(dpy, win, title_c.as_ptr());
                let bytes = title_c.as_bytes();
                (x.change_property)(
                    dpy,
                    win,
                    atom(x, dpy, c"_NET_WM_NAME"),
                    atom(x, dpy, c"UTF8_STRING"),
                    8,
                    0,
                    bytes.as_ptr(),
                    bytes.len() as c_int,
                );
                let class = b"tapertools\0TaperTools\0";
                (x.change_property)(
                    dpy,
                    win,
                    atom(x, dpy, c"WM_CLASS"),
                    XA_STRING,
                    8,
                    0,
                    class.as_ptr(),
                    class.len() as c_int,
                );
                let mut wm_delete = atom(x, dpy, c"WM_DELETE_WINDOW");
                (x.set_wm_protocols)(dpy, win, &mut wm_delete, 1);
                set_hints(x, handle, w, h, Some((px, py)));
                // Kept above TaperTools' window, as plugin windows are in
                // recording programs, when that window is an X11 one (it's
                // the active window just after the click that opens this).
                if let Some(active) = prop(x, dpy, root, c"_NET_ACTIVE_WINDOW", XA_WINDOW) {
                    if active != 0 && prop(x, dpy, active, c"_NET_WM_PID", XA_CARDINAL) == Some(std::process::id() as _)
                    {
                        (x.set_transient_for_hint)(dpy, win, active);
                    }
                }
                (x.flush)(dpy);
                Some(Window { h: handle, wm_delete, visible: Cell::new(false), view: Cell::new(std::ptr::null_mut()) })
            }
        }

        pub fn handle(&self) -> Handle {
            self.h
        }

        pub fn content(&self) -> *mut c_void {
            self.h.win as *mut c_void
        }

        pub fn show(&self) {
            let Some(x) = xlib() else { return };
            unsafe {
                (x.map_raised)(self.h.dpy, self.h.win);
                (x.flush)(self.h.dpy);
            }
            self.visible.set(true);
        }

        pub fn visible(&self) -> bool {
            self.visible.get()
        }

        /// Handle the window's events: closing it, and the user resizing it.
        pub fn pump(&self) {
            let Some(x) = xlib() else { return };
            unsafe {
                while (x.pending)(self.h.dpy) > 0 {
                    let mut ev: Event = std::mem::zeroed();
                    (x.next_event)(self.h.dpy, &mut ev);
                    match ev.kind {
                        CLIENT_MESSAGE if ev.client.data[0] as Xid == self.wm_delete => {
                            // Closing hides the window; the GUI notices and
                            // lets it go.
                            (x.unmap_window)(self.h.dpy, self.h.win);
                            self.visible.set(false);
                        }
                        CONFIGURE_NOTIFY if ev.configure.window == self.h.win => {
                            let view = self.view.get();
                            if !view.is_null() {
                                let (w, h) = (ev.configure.width, ev.configure.height);
                                if let Some((nw, nh)) = super::user_resized(view, w, h) {
                                    resize(self.h, nw as f64, nh as f64);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                (x.flush)(self.h.dpy);
            }
        }

        pub fn set_view(&self, view: *mut IPlugView) {
            self.view.set(view);
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            let Some(x) = xlib() else { return };
            unsafe {
                (x.destroy_window)(self.h.dpy, self.h.win);
                (x.close_display)(self.h.dpy);
            }
        }
    }

    pub fn resize(win: Handle, w: f64, h: f64) {
        let Some(x) = xlib() else { return };
        if win.dpy.is_null() {
            return;
        }
        let (w, h) = (w.round().max(1.0) as c_int, h.round().max(1.0) as c_int);
        unsafe {
            set_hints(x, win, w, h, None);
            (x.resize_window)(win.dpy, win.win, w as c_uint, h as c_uint);
            (x.flush)(win.dpy);
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod native {
    //! Plugin windows aren't shown on this system.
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
        pub fn pump(&self) {}
        pub fn set_view(&self, _view: *mut vst3::Steinberg::IPlugView) {}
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
