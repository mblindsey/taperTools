//! Audio Unit hosting (macOS), through Apple's AudioToolbox C API.
//!
//! Audio Units aren't opened by file: macOS keeps a list of every installed
//! component (from `/Library/Audio/Plug-Ins/Components`,
//! `~/Library/Audio/Plug-Ins/Components`, the system's own, and the AUv3
//! extensions apps carry), and a host finds them there by type, subtype and
//! manufacturer, four letters each. TaperTools lists the effects
//! (`aufx`), saves that triple as the plugin's ID, and creates the plugin
//! through the same list later, so a project file can only name a plugin
//! macOS already has installed, never a file to run (see
//! [`super::is_trusted_path`] for the rule the other formats follow).
//!
//! Processing uses the version 2 API (`AudioUnitRender` with an input
//! callback), which also reaches AUv3 plugins through Apple's bridge.
//! Settings are the plugin's `ClassInfo` property list, stored as a binary
//! property list. The plugin's own window is its Cocoa view when it has one,
//! otherwise Apple's generic parameter view.

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::{c_char, c_void, CStr};
use std::sync::{Arc, Mutex};

use super::window as native;
use super::{Format, ParamInfo, Plugin, PluginInfo, PluginUi};
use crate::error::{Error, Result};

type OSStatus = i32;
type AudioComponent = *mut c_void;
type AudioUnit = *mut c_void;
type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioComponentDescription {
    componentType: u32,
    componentSubType: u32,
    componentManufacturer: u32,
    componentFlags: u32,
    componentFlagsMask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioStreamBasicDescription {
    mSampleRate: f64,
    mFormatID: u32,
    mFormatFlags: u32,
    mBytesPerPacket: u32,
    mFramesPerPacket: u32,
    mBytesPerFrame: u32,
    mChannelsPerFrame: u32,
    mBitsPerChannel: u32,
    mReserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SMPTETime {
    mSubframes: i16,
    mSubframeDivisor: i16,
    mCounter: u32,
    mType: u32,
    mFlags: u32,
    mHours: i16,
    mMinutes: i16,
    mSeconds: i16,
    mFrames: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioTimeStamp {
    mSampleTime: f64,
    mHostTime: u64,
    mRateScalar: f64,
    mWordClockTime: u64,
    mSMPTETime: SMPTETime,
    mFlags: u32,
    mReserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioBuffer {
    mNumberChannels: u32,
    mDataByteSize: u32,
    mData: *mut c_void,
}

/// Most channels a buffer list here carries.
const MAX_CH: usize = 16;

/// `AudioBufferList` with room for [`MAX_CH`] buffers (the C type is
/// variable-length; its header is the same).
#[repr(C)]
struct BufferList {
    mNumberBuffers: u32,
    mBuffers: [AudioBuffer; MAX_CH],
}

type RenderProc = unsafe extern "C" fn(
    refcon: *mut c_void,
    flags: *mut u32,
    ts: *const AudioTimeStamp,
    bus: u32,
    frames: u32,
    data: *mut BufferList,
) -> OSStatus;

#[repr(C)]
struct AURenderCallbackStruct {
    inputProc: Option<RenderProc>,
    inputProcRefCon: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioUnitParameterInfo {
    name: [c_char; 52],
    unitName: CFStringRef,
    clumpID: u32,
    cfNameString: CFStringRef,
    unit: u32,
    minValue: f32,
    maxValue: f32,
    defaultValue: f32,
    flags: u32,
}

#[repr(C)]
struct AudioUnitParameterStringFromValue {
    inParamID: u32,
    inValue: *const f32,
    outString: CFStringRef,
}

#[repr(C)]
struct AudioUnitParameter {
    mAudioUnit: AudioUnit,
    mParameterID: u32,
    mScope: u32,
    mElement: u32,
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioComponentFindNext(after: AudioComponent, desc: *const AudioComponentDescription) -> AudioComponent;
    fn AudioComponentGetDescription(c: AudioComponent, desc: *mut AudioComponentDescription) -> OSStatus;
    fn AudioComponentCopyName(c: AudioComponent, name: *mut CFStringRef) -> OSStatus;
    fn AudioComponentInstanceNew(c: AudioComponent, out: *mut AudioUnit) -> OSStatus;
    fn AudioComponentInstanceDispose(u: AudioUnit) -> OSStatus;
    fn AudioUnitInitialize(u: AudioUnit) -> OSStatus;
    fn AudioUnitUninitialize(u: AudioUnit) -> OSStatus;
    fn AudioUnitGetPropertyInfo(u: AudioUnit, id: u32, scope: u32, el: u32, size: *mut u32, w: *mut u8) -> OSStatus;
    fn AudioUnitGetProperty(u: AudioUnit, id: u32, scope: u32, el: u32, data: *mut c_void, size: *mut u32) -> OSStatus;
    fn AudioUnitSetProperty(u: AudioUnit, id: u32, scope: u32, el: u32, data: *const c_void, size: u32) -> OSStatus;
    fn AudioUnitGetParameter(u: AudioUnit, id: u32, scope: u32, el: u32, v: *mut f32) -> OSStatus;
    fn AudioUnitSetParameter(u: AudioUnit, id: u32, scope: u32, el: u32, v: f32, offset: u32) -> OSStatus;
    fn AudioUnitRender(
        u: AudioUnit,
        flags: *mut u32,
        ts: *const AudioTimeStamp,
        bus: u32,
        frames: u32,
        data: *mut BufferList,
    ) -> OSStatus;
    fn AUParameterListenerNotify(listener: *mut c_void, obj: *mut c_void, p: *const AudioUnitParameter) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *mut c_void);
    fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFPropertyListCreateData(
        alloc: CFTypeRef,
        plist: CFTypeRef,
        format: isize,
        options: usize,
        err: *mut CFTypeRef,
    ) -> CFTypeRef;
    fn CFPropertyListCreateWithData(
        alloc: CFTypeRef,
        data: CFTypeRef,
        options: usize,
        format: *mut isize,
        err: *mut CFTypeRef,
    ) -> CFTypeRef;
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, len: isize) -> CFTypeRef;
    fn CFDataGetLength(d: CFTypeRef) -> isize;
    fn CFDataGetBytePtr(d: CFTypeRef) -> *const u8;
}

/// `CFRelease` (declared as the VST3 host declares it).
unsafe fn release(cf: CFTypeRef) {
    CFRelease(cf as *mut c_void)
}

const kCFStringEncodingUTF8: u32 = 0x0800_0100;
const kCFPropertyListBinaryFormat_v1_0: isize = 200;

const kAudioUnitType_Effect: u32 = u32::from_be_bytes(*b"aufx");
const kAudioFormatLinearPCM: u32 = u32::from_be_bytes(*b"lpcm");
/// Float | packed | non-interleaved.
const FLOAT_PLANAR: u32 = 1 | 8 | (1 << 5);

const GLOBAL: u32 = 0;
const INPUT: u32 = 1;
const OUTPUT: u32 = 2;

const kAudioUnitProperty_ClassInfo: u32 = 0;
const kAudioUnitProperty_ParameterList: u32 = 3;
const kAudioUnitProperty_ParameterInfo: u32 = 4;
const kAudioUnitProperty_StreamFormat: u32 = 8;
const kAudioUnitProperty_Latency: u32 = 12;
const kAudioUnitProperty_MaximumFramesPerSlice: u32 = 14;
const kAudioUnitProperty_SetRenderCallback: u32 = 23;
const kAudioUnitProperty_CocoaUI: u32 = 31;
const kAudioUnitProperty_ParameterStringFromValue: u32 = 33;
const kAudioUnitProperty_OfflineRender: u32 = 37;

const kAudioUnitParameterFlag_CFNameRelease: u32 = 1 << 4;
const kAudioUnitParameterFlag_HasCFNameString: u32 = 1 << 27;
const kAudioUnitParameterFlag_IsWritable: u32 = 1 << 31;
const kAudioTimeStampSampleTimeValid: u32 = 1;

/// A CFString as a Rust string.
unsafe fn cf_string(s: CFStringRef) -> String {
    if s.is_null() {
        return String::new();
    }
    let mut buf = [0 as c_char; 512];
    if CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, kCFStringEncodingUTF8) == 0 {
        return String::new();
    }
    CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
}

/// A four-letter code as text: the letters when they're printable, hex
/// otherwise.
fn fourcc(v: u32) -> String {
    let b = v.to_be_bytes();
    if b.iter().all(|c| (0x20..0x7f).contains(c) && *c != b':') {
        String::from_utf8_lossy(&b).into_owned()
    } else {
        format!("0x{v:08x}")
    }
}

fn parse_fourcc(s: &str) -> Option<u32> {
    if let Some(h) = s.strip_prefix("0x") {
        return u32::from_str_radix(h, 16).ok();
    }
    let b: [u8; 4] = s.as_bytes().try_into().ok()?;
    Some(u32::from_be_bytes(b))
}

/// The plugin's ID, "type:subtype:manufacturer".
fn id_of(d: &AudioComponentDescription) -> String {
    format!("{}:{}:{}", fourcc(d.componentType), fourcc(d.componentSubType), fourcc(d.componentManufacturer))
}

fn parse_id(id: &str) -> Option<AudioComponentDescription> {
    let mut it = id.split(':');
    let d = AudioComponentDescription {
        componentType: parse_fourcc(it.next()?)?,
        componentSubType: parse_fourcc(it.next()?)?,
        componentManufacturer: parse_fourcc(it.next()?)?,
        ..Default::default()
    };
    it.next().is_none().then_some(d)
}

/// Every installed Audio Unit effect. This reads macOS's list of
/// components; no plugin's code is loaded.
pub fn list() -> Result<Vec<PluginInfo>> {
    let want = AudioComponentDescription { componentType: kAudioUnitType_Effect, ..Default::default() };
    let mut out = Vec::new();
    unsafe {
        let mut c: AudioComponent = std::ptr::null_mut();
        loop {
            c = AudioComponentFindNext(c, &want);
            if c.is_null() || out.len() > 10_000 {
                break;
            }
            let mut d = AudioComponentDescription::default();
            if AudioComponentGetDescription(c, &mut d) != 0 {
                continue;
            }
            let mut name: CFStringRef = std::ptr::null();
            let full = if AudioComponentCopyName(c, &mut name) == 0 && !name.is_null() {
                let s = cf_string(name);
                release(name);
                s
            } else {
                String::new()
            };
            // Named "Maker: Plugin".
            let (vendor, name) = match full.split_once(": ") {
                Some((v, n)) => (v.to_string(), n.to_string()),
                None => (String::new(), full),
            };
            out.push(PluginInfo {
                format: Format::AudioUnit,
                path: Default::default(),
                id: id_of(&d),
                name,
                vendor,
                category: "Fx".into(),
            });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- instance

/// The unit itself, shared by the instance and its window.
struct Unit {
    au: AudioUnit,
    name: String,
    /// Parameter ranges (id, min, max), read when loaded and when settings
    /// are restored.
    ranges: Mutex<Vec<(u32, f32, f32, bool)>>,
    /// Last value of each writable parameter TaperTools knows of, so changes
    /// made in the plugin's window can be told apart (and passed on).
    known: Mutex<Vec<(u32, f32)>>,
    /// Changes found in the window, waiting for `take_edits` (0..1).
    edits: Mutex<Vec<(u32, f64)>>,
    window: Mutex<Option<Gui>>,
}

// AudioToolbox units may be used from the main thread (window, settings)
// and a processing thread (render, parameters) at once.
unsafe impl Send for Unit {}
unsafe impl Sync for Unit {}

/// What the input callback reads: our planar input for this block.
struct Feed {
    bufs: Vec<Vec<f32>>,
    frames: usize,
}

unsafe extern "C" fn feed(
    refcon: *mut c_void,
    _flags: *mut u32,
    _ts: *const AudioTimeStamp,
    _bus: u32,
    frames: u32,
    data: *mut BufferList,
) -> OSStatus {
    let (Some(f), Some(list)) = ((refcon as *mut Feed).as_mut(), data.as_mut()) else { return -50 };
    let n = (frames as usize).min(f.frames);
    let count = (list.mNumberBuffers as usize).min(MAX_CH);
    for (i, b) in list.mBuffers[..count].iter_mut().enumerate() {
        let Some(src) = f.bufs.get(i % f.bufs.len().max(1)) else { break };
        if b.mData.is_null() {
            // The unit wants our memory: lend it (it lives until render ends).
            b.mData = src.as_ptr() as *mut c_void;
        } else {
            std::ptr::copy_nonoverlapping(src.as_ptr(), b.mData as *mut f32, n);
        }
        b.mDataByteSize = (n * 4) as u32;
    }
    0
}

/// A loaded Audio Unit effect.
pub struct AuPlugin {
    info: PluginInfo,
    unit: Arc<Unit>,
    realtime: bool,
    active: bool,
    feed: Box<Feed>,
    out: Vec<Vec<f32>>,
    in_ch: usize,
    latency: u32,
    pos: f64,
}

unsafe impl Send for AuPlugin {}

unsafe fn get<T: Copy>(au: AudioUnit, id: u32, scope: u32, el: u32) -> Option<T> {
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    let mut size = std::mem::size_of::<T>() as u32;
    (AudioUnitGetProperty(au, id, scope, el, v.as_mut_ptr() as *mut c_void, &mut size) == 0).then(|| v.assume_init())
}

unsafe fn set<T>(au: AudioUnit, id: u32, scope: u32, el: u32, v: &T) -> OSStatus {
    AudioUnitSetProperty(au, id, scope, el, v as *const T as *const c_void, std::mem::size_of::<T>() as u32)
}

impl Unit {
    fn param_ids(&self) -> Vec<u32> {
        unsafe {
            let mut size = 0u32;
            if AudioUnitGetPropertyInfo(
                self.au,
                kAudioUnitProperty_ParameterList,
                GLOBAL,
                0,
                &mut size,
                std::ptr::null_mut(),
            ) != 0
                || size == 0
            {
                return Vec::new();
            }
            let mut ids = vec![0u32; (size as usize / 4).min(100_000)];
            let mut size = (ids.len() * 4) as u32;
            if AudioUnitGetProperty(
                self.au,
                kAudioUnitProperty_ParameterList,
                GLOBAL,
                0,
                ids.as_mut_ptr() as *mut c_void,
                &mut size,
            ) != 0
            {
                return Vec::new();
            }
            ids.truncate(size as usize / 4);
            ids
        }
    }

    fn param_info(&self, id: u32) -> Option<(AudioUnitParameterInfo, String, String)> {
        unsafe {
            let p: AudioUnitParameterInfo = get(self.au, kAudioUnitProperty_ParameterInfo, GLOBAL, id)?;
            let name = if p.flags & kAudioUnitParameterFlag_HasCFNameString != 0 && !p.cfNameString.is_null() {
                let s = cf_string(p.cfNameString);
                if p.flags & kAudioUnitParameterFlag_CFNameRelease != 0 {
                    release(p.cfNameString);
                }
                s
            } else {
                let b: Vec<u8> = p.name.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
                String::from_utf8_lossy(&b).into_owned()
            };
            let unit = match p.unit {
                3 => "%",
                4 => "s",
                5 => "samples",
                6 | 15 => "°",
                8 => "Hz",
                9 | 20 => "cents",
                10 => "semitones",
                13 => "dB",
                21 => "octaves",
                22 => "BPM",
                23 => "beats",
                24 => "ms",
                26 => "custom",
                _ => "",
            };
            let unit = if unit == "custom" { cf_string(p.unitName) } else { unit.to_string() };
            Some((p, name, unit))
        }
    }

    fn read_ranges(&self) {
        let mut ranges = Vec::new();
        let mut known = Vec::new();
        for id in self.param_ids() {
            if let Some((p, _, _)) = self.param_info(id) {
                let writable = p.flags & kAudioUnitParameterFlag_IsWritable != 0;
                ranges.push((id, p.minValue, p.maxValue, writable));
                if writable {
                    known.push((id, self.value(id)));
                }
            }
        }
        *self.ranges.lock().unwrap_or_else(|e| e.into_inner()) = ranges;
        *self.known.lock().unwrap_or_else(|e| e.into_inner()) = known;
    }

    fn value(&self, id: u32) -> f32 {
        let mut v = 0f32;
        unsafe { AudioUnitGetParameter(self.au, id, GLOBAL, 0, &mut v) };
        v
    }

    fn range(&self, id: u32) -> (f32, f32) {
        let r = self.ranges.lock().unwrap_or_else(|e| e.into_inner());
        r.iter().find(|x| x.0 == id).map_or((0.0, 1.0), |x| (x.1, x.2))
    }

    fn to_norm(&self, id: u32, v: f32) -> f64 {
        let (a, b) = self.range(id);
        if b > a {
            (((v - a) / (b - a)) as f64).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn to_plain(&self, id: u32, n: f64) -> f32 {
        let (a, b) = self.range(id);
        a + n.clamp(0.0, 1.0) as f32 * (b - a)
    }

    fn save(&self) -> Result<Vec<u8>> {
        let fail = || Error::msg(format!("{}: couldn't save its settings", self.name));
        unsafe {
            let plist: CFTypeRef = get(self.au, kAudioUnitProperty_ClassInfo, GLOBAL, 0).ok_or_else(fail)?;
            if plist.is_null() {
                return Err(fail());
            }
            let data = CFPropertyListCreateData(
                std::ptr::null(),
                plist,
                kCFPropertyListBinaryFormat_v1_0,
                0,
                std::ptr::null_mut(),
            );
            release(plist);
            if data.is_null() {
                return Err(fail());
            }
            let n = CFDataGetLength(data).max(0) as usize;
            let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), n).to_vec();
            release(data);
            Ok(bytes)
        }
    }

    /// Tell listeners (the plugin's window) that every parameter may have
    /// changed.
    fn notify_all(&self) {
        let p = AudioUnitParameter { mAudioUnit: self.au, mParameterID: u32::MAX, mScope: GLOBAL, mElement: 0 };
        unsafe { AUParameterListenerNotify(std::ptr::null_mut(), std::ptr::null_mut(), &p) };
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        if let Some(g) = self.window.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            drop(g);
        }
        unsafe { AudioComponentInstanceDispose(self.au) };
    }
}

impl AuPlugin {
    /// Create the Audio Unit `info` describes, found through macOS's list
    /// of installed components. Must run on the main thread (see
    /// [`crate::plugins::load`], which ensures it).
    pub fn load(info: &PluginInfo) -> Result<AuPlugin> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", info.name));
        let want = parse_id(&info.id).ok_or_else(|| fail("bad Audio Unit ID"))?;
        unsafe {
            let c = AudioComponentFindNext(std::ptr::null_mut(), &want);
            if c.is_null() {
                return Err(fail("isn't installed on this Mac"));
            }
            let mut au: AudioUnit = std::ptr::null_mut();
            if AudioComponentInstanceNew(c, &mut au) != 0 || au.is_null() {
                return Err(fail("couldn't create the plugin"));
            }
            super::LOADED.store(true, std::sync::atomic::Ordering::Relaxed);
            let unit = Arc::new(Unit {
                au,
                name: info.name.clone(),
                ranges: Mutex::new(Vec::new()),
                known: Mutex::new(Vec::new()),
                edits: Mutex::new(Vec::new()),
                window: Mutex::new(None),
            });
            unit.read_ranges();
            Ok(AuPlugin {
                info: info.clone(),
                unit,
                realtime: false,
                active: false,
                feed: Box::new(Feed { bufs: Vec::new(), frames: 0 }),
                out: Vec::new(),
                in_ch: 0,
                latency: 0,
                pos: 0.0,
            })
        }
    }

    /// Ask for `ch` channels of 32-bit float on one side; true if taken.
    unsafe fn format(&self, scope: u32, ch: usize, rate: f64) -> bool {
        let f = AudioStreamBasicDescription {
            mSampleRate: rate,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: FLOAT_PLANAR,
            mBytesPerPacket: 4,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4,
            mChannelsPerFrame: ch as u32,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        set(self.unit.au, kAudioUnitProperty_StreamFormat, scope, 0, &f) == 0
    }
}

impl Plugin for AuPlugin {
    fn info(&self) -> &PluginInfo {
        &self.info
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.unit
            .param_ids()
            .into_iter()
            .filter_map(|id| {
                let (p, name, unit) = self.unit.param_info(id)?;
                let span = p.maxValue - p.minValue;
                // Indexed and on/off parameters.
                let stepped = matches!(p.unit, 1 | 2);
                Some(ParamInfo {
                    id,
                    name,
                    unit,
                    default: if span > 0.0 {
                        (((p.defaultValue - p.minValue) / span) as f64).clamp(0.0, 1.0)
                    } else {
                        0.0
                    },
                    steps: if stepped { span.round().max(0.0) as i32 } else { 0 },
                    read_only: p.flags & kAudioUnitParameterFlag_IsWritable == 0,
                    hidden: false,
                    bypass: false,
                })
            })
            .collect()
    }

    fn param(&self, id: u32) -> f64 {
        self.unit.to_norm(id, self.unit.value(id))
    }

    fn set_param(&mut self, id: u32, normalized: f64) {
        let v = self.unit.to_plain(id, normalized);
        unsafe { AudioUnitSetParameter(self.unit.au, id, GLOBAL, 0, v, 0) };
        let mut k = self.unit.known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(x) = k.iter_mut().find(|x| x.0 == id) {
            x.1 = self.unit.value(id);
        }
    }

    fn param_text(&self, id: u32, normalized: f64) -> String {
        let v = self.unit.to_plain(id, normalized);
        unsafe {
            let mut q = AudioUnitParameterStringFromValue { inParamID: id, inValue: &v, outString: std::ptr::null() };
            let mut size = std::mem::size_of::<AudioUnitParameterStringFromValue>() as u32;
            if AudioUnitGetProperty(
                self.unit.au,
                kAudioUnitProperty_ParameterStringFromValue,
                GLOBAL,
                0,
                &mut q as *mut _ as *mut c_void,
                &mut size,
            ) == 0
                && !q.outString.is_null()
            {
                let s = cf_string(q.outString);
                release(q.outString);
                if !s.is_empty() {
                    return s;
                }
            }
        }
        let unit = self.unit.param_info(id).map(|x| x.2).unwrap_or_default();
        if unit.is_empty() {
            format!("{v:.2}")
        } else {
            format!("{v:.2} {unit}")
        }
    }

    fn set_realtime(&mut self, on: bool) {
        self.realtime = on;
    }

    fn activate(&mut self, rate: f64, channels: usize, max_block: usize) -> Result<()> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", self.info.name));
        let au = self.unit.au;
        unsafe {
            // Our channel count, or stereo when the plugin won't take it.
            let ch = channels.min(MAX_CH);
            let in_ch = if self.format(INPUT, ch, rate) {
                ch
            } else if self.format(INPUT, 2, rate) {
                2
            } else {
                return Err(fail("doesn't take this audio format"));
            };
            let out_ch = if self.format(OUTPUT, ch, rate) {
                ch
            } else if self.format(OUTPUT, 2, rate) {
                2
            } else {
                return Err(fail("doesn't give this audio format"));
            };
            set(au, kAudioUnitProperty_MaximumFramesPerSlice, GLOBAL, 0, &(max_block as u32));
            set(au, kAudioUnitProperty_OfflineRender, GLOBAL, 0, &(!self.realtime as u32));
            self.feed.bufs = vec![vec![0.0; max_block]; in_ch];
            let cb = AURenderCallbackStruct {
                inputProc: Some(feed),
                inputProcRefCon: &mut *self.feed as *mut Feed as *mut c_void,
            };
            if set(au, kAudioUnitProperty_SetRenderCallback, INPUT, 0, &cb) != 0 {
                return Err(fail("won't take audio input"));
            }
            if AudioUnitInitialize(au) != 0 {
                return Err(fail("couldn't be activated (it may not support this sample rate)"));
            }
            let secs: f64 = get(au, kAudioUnitProperty_Latency, GLOBAL, 0).unwrap_or(0.0);
            self.latency = (secs.max(0.0) * rate).round() as u32;
            self.in_ch = in_ch;
            self.out = vec![vec![0.0; max_block]; out_ch];
        }
        self.active = true;
        self.pos = 0.0;
        Ok(())
    }

    fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>], frames: usize) -> Result<()> {
        if !self.active {
            return Err(Error::msg("plugin not active"));
        }
        if input.is_empty() || frames > self.feed.bufs.first().map_or(0, Vec::len) {
            return Err(Error::msg(format!("{}: bad block ({frames} frames)", self.info.name)));
        }
        for (c, b) in self.feed.bufs.iter_mut().enumerate() {
            b[..frames].copy_from_slice(&input[c % input.len()][..frames]);
        }
        self.feed.frames = frames;
        let mut list = BufferList {
            mNumberBuffers: self.out.len() as u32,
            mBuffers: [AudioBuffer { mNumberChannels: 1, mDataByteSize: 0, mData: std::ptr::null_mut() }; MAX_CH],
        };
        for (b, o) in list.mBuffers.iter_mut().zip(&mut self.out) {
            b.mDataByteSize = (frames * 4) as u32;
            b.mData = o.as_mut_ptr() as *mut c_void;
        }
        let ts = AudioTimeStamp { mSampleTime: self.pos, mFlags: kAudioTimeStampSampleTimeValid, ..Default::default() };
        let mut flags = 0u32;
        let r = unsafe { AudioUnitRender(self.unit.au, &mut flags, &ts, 0, frames as u32, &mut list) };
        if r != 0 {
            return Err(Error::msg(format!("{}: processing failed ({r})", self.info.name)));
        }
        self.pos += frames as f64;
        // The unit may have answered in its own buffers.
        let n = self.out.len();
        let src = |c: usize| -> &[f32] {
            let b = &list.mBuffers[c];
            if b.mData.is_null() {
                &self.out[c][..frames]
            } else {
                unsafe { std::slice::from_raw_parts(b.mData as *const f32, frames) }
            }
        };
        if output.len() == 1 && n > 1 {
            let scale = 1.0 / n as f32;
            let mut mix = vec![0f32; frames];
            for c in 0..n {
                for (m, &v) in mix.iter_mut().zip(src(c)) {
                    *m += v * scale;
                }
            }
            output[0][..frames].copy_from_slice(&mix);
        } else {
            let srcs: Vec<Vec<f32>> = (0..n).map(|c| src(c).to_vec()).collect();
            for (c, out) in output.iter_mut().enumerate() {
                out[..frames].copy_from_slice(&srcs[c.min(n - 1)]);
            }
        }
        Ok(())
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn deactivate(&mut self) {
        if self.active {
            unsafe { AudioUnitUninitialize(self.unit.au) };
            self.active = false;
        }
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        self.unit.save()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<()> {
        let fail = || Error::msg(format!("{}: couldn't load its settings", self.info.name));
        unsafe {
            let data = CFDataCreate(std::ptr::null(), state.as_ptr(), state.len() as isize);
            if data.is_null() {
                return Err(fail());
            }
            let plist =
                CFPropertyListCreateWithData(std::ptr::null(), data, 0, std::ptr::null_mut(), std::ptr::null_mut());
            release(data);
            if plist.is_null() {
                return Err(Error::msg(format!("{}: saved settings are damaged", self.info.name)));
            }
            let r = set(self.unit.au, kAudioUnitProperty_ClassInfo, GLOBAL, 0, &plist);
            release(plist);
            if r != 0 {
                return Err(fail());
            }
        }
        self.unit.notify_all();
        self.unit.read_ranges();
        Ok(())
    }

    fn ui(&self) -> Option<Arc<dyn PluginUi>> {
        Some(self.unit.clone() as Arc<dyn PluginUi>)
    }
}

impl Drop for AuPlugin {
    fn drop(&mut self) {
        let unit = self.unit.clone();
        let _ = super::try_on_main_thread(move || unit.close());
        self.deactivate();
        // Disposed with the last reference to the unit.
    }
}

// ---------------------------------------------------------------- window

mod objc {
    //! Just enough of the Objective-C runtime for an Audio Unit's view.
    use std::ffi::{c_char, c_void, CStr};

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        #[cfg(target_arch = "x86_64")]
        fn objc_msgSend_stret();
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    // Apple's generic parameter view (AUGenericView).
    #[link(name = "CoreAudioKit", kind = "framework")]
    extern "C" {}

    pub type Id = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default, PartialEq)]
    pub struct Rect {
        pub x: f64,
        pub y: f64,
        pub w: f64,
        pub h: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Size {
        pub w: f64,
        pub h: f64,
    }

    pub fn class(name: &CStr) -> Id {
        unsafe { objc_getClass(name.as_ptr()) }
    }

    pub fn sel(name: &CStr) -> Id {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    /// `objc_msgSend` with the signature `F` (each call site states the
    /// real one, as arm64 requires).
    pub unsafe fn msg<F: Copy>() -> F {
        let f = objc_msgSend as unsafe extern "C" fn();
        std::mem::transmute_copy(&f)
    }

    pub unsafe fn send0(obj: Id, name: &CStr) -> Id {
        msg::<unsafe extern "C" fn(Id, Id) -> Id>()(obj, sel(name))
    }

    pub unsafe fn send1(obj: Id, name: &CStr, a: Id) -> Id {
        msg::<unsafe extern "C" fn(Id, Id, Id) -> Id>()(obj, sel(name), a)
    }

    /// `[view frame]`: a struct return, which x86_64 sends differently.
    pub unsafe fn frame(view: Id) -> Rect {
        #[cfg(target_arch = "x86_64")]
        {
            let mut r = Rect::default();
            let f = objc_msgSend_stret as unsafe extern "C" fn();
            let f: unsafe extern "C" fn(*mut Rect, Id, Id) = std::mem::transmute_copy(&f);
            f(&mut r, view, sel(c"frame"));
            r
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            msg::<unsafe extern "C" fn(Id, Id) -> Rect>()(view, sel(c"frame"))
        }
    }
}

/// An Audio Unit's view in one of our windows.
struct Gui {
    view: objc::Id,
    window: native::Window,
    size: std::cell::Cell<(f64, f64)>,
}

impl Drop for Gui {
    fn drop(&mut self) {
        unsafe {
            objc::send0(self.view, c"removeFromSuperview");
            objc::send0(self.view, c"release");
        }
        // The window closes when `self.window` drops.
    }
}

#[repr(C)]
struct CocoaViewInfo {
    bundle: CFTypeRef,
    class: [CFStringRef; 1],
}

impl Unit {
    /// The plugin's own Cocoa view, if it has one (retained).
    unsafe fn cocoa_view(&self) -> Option<objc::Id> {
        let mut size = 0u32;
        if AudioUnitGetPropertyInfo(self.au, kAudioUnitProperty_CocoaUI, GLOBAL, 0, &mut size, std::ptr::null_mut())
            != 0
            || (size as usize) < std::mem::size_of::<CocoaViewInfo>()
        {
            return None;
        }
        let n = (size as usize - 8) / 8;
        let mut raw = vec![std::ptr::null::<c_void>(); 1 + n];
        let mut size = (raw.len() * 8) as u32;
        if AudioUnitGetProperty(
            self.au,
            kAudioUnitProperty_CocoaUI,
            GLOBAL,
            0,
            raw.as_mut_ptr() as *mut c_void,
            &mut size,
        ) != 0
        {
            return None;
        }
        let (url, class_name) = (raw[0], raw.get(1).copied().unwrap_or(std::ptr::null()));
        let mut view = None;
        if !url.is_null() && !class_name.is_null() {
            // CFURL and CFString are NSURL and NSString.
            let bundle = objc::send1(objc::class(c"NSBundle"), c"bundleWithURL:", url as objc::Id);
            let cls = if bundle.is_null() {
                std::ptr::null_mut()
            } else {
                objc::send1(bundle, c"classNamed:", class_name as objc::Id)
            };
            if !cls.is_null() {
                let factory = objc::send0(objc::send0(cls, c"alloc"), c"init");
                if !factory.is_null() {
                    let make =
                        objc::msg::<unsafe extern "C" fn(objc::Id, objc::Id, AudioUnit, objc::Size) -> objc::Id>();
                    let v = make(
                        factory,
                        objc::sel(c"uiViewForAudioUnit:withSize:"),
                        self.au,
                        objc::Size { w: 600.0, h: 400.0 },
                    );
                    if !v.is_null() {
                        objc::send0(v, c"retain");
                        view = Some(v);
                    }
                    objc::send0(factory, c"release");
                }
            }
        }
        for p in raw.iter().take(1 + n) {
            if !p.is_null() {
                release(*p);
            }
        }
        view
    }

    /// Apple's generic view of the plugin's parameters (retained).
    unsafe fn generic_view(&self) -> Option<objc::Id> {
        let cls = objc::class(c"AUGenericView");
        if cls.is_null() {
            return None;
        }
        let init = objc::msg::<unsafe extern "C" fn(objc::Id, objc::Id, AudioUnit) -> objc::Id>();
        let v = init(objc::send0(cls, c"alloc"), objc::sel(c"initWithAudioUnit:"), self.au);
        (!v.is_null()).then_some(v)
    }

    fn open_gui(&self) -> Result<Gui> {
        let fail = |w: &str| Error::msg(format!("{}: {w}", self.name));
        unsafe {
            let view = self
                .cocoa_view()
                .or_else(|| self.generic_view())
                .ok_or_else(|| fail("this plugin has no window of its own"))?;
            let r = objc::frame(view);
            let (w, h) = (r.w.max(100.0), r.h.max(60.0));
            let Some(window) = native::Window::new(&self.name, w, h, false) else {
                objc::send0(view, c"release");
                return Err(fail("couldn't make a window for it"));
            };
            objc::send1(window.content(), c"addSubview:", view);
            let set_origin = objc::msg::<unsafe extern "C" fn(objc::Id, objc::Id, objc::Size)>();
            set_origin(view, objc::sel(c"setFrameOrigin:"), objc::Size { w: 0.0, h: 0.0 });
            window.show();
            Ok(Gui { view, window, size: std::cell::Cell::new((w, h)) })
        }
    }

    /// Parameter changes made in the window since the last look.
    fn collect_edits(&self, out: &mut Vec<(u32, f64)>) {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        for (id, last) in known.iter_mut() {
            let v = self.value(*id);
            if v != *last {
                *last = v;
                out.push((*id, self.to_norm(*id, v)));
            }
        }
    }
}

impl PluginUi for Unit {
    fn open(&self) -> Result<()> {
        let mut win = self.window.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(g) = &*win {
            g.window.show();
            return Ok(());
        }
        *win = Some(self.open_gui()?);
        Ok(())
    }

    fn poll(&self) -> Option<bool> {
        let mut win = self.window.lock().unwrap_or_else(|e| e.into_inner());
        let g = win.as_ref()?;
        // Views resize themselves (an EQ showing more bands, say): the
        // window follows.
        let r = unsafe { objc::frame(g.view) };
        if r.w > 0.0 && r.h > 0.0 && (r.w, r.h) != g.size.get() {
            g.size.set((r.w, r.h));
            native::resize(g.window.handle(), r.w, r.h);
        }
        let mut edits = Vec::new();
        self.collect_edits(&mut edits);
        if !edits.is_empty() {
            let mut e = self.edits.lock().unwrap_or_else(|e| e.into_inner());
            for (id, v) in edits {
                e.retain(|x| x.0 != id);
                e.push((id, v));
            }
        }
        let open = g.window.visible();
        if !open {
            *win = None;
        }
        Some(open)
    }

    fn close(&self) {
        let g = self.window.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(g);
    }

    fn take_edits(&self) -> Vec<(u32, f64)> {
        self.edits.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }

    fn save_state(&self) -> Result<Vec<u8>> {
        self.save()
    }
}
