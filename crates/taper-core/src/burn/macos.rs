//! Burning on macOS through Disc Recording, the system's own CD writer
//! (what the Finder and Music burn with), through its C interface. It
//! writes audio CDs disc-at-once with any pregap, index points, pre-emphasis
//! and CD-Text, and needs no special access.

use std::ffi::{c_void, CStr, CString};
use std::os::raw::c_char;
use std::sync::Mutex;

use super::{Burner, BurnerInfo, DiscLayout, Media, MediaKind, PlanStream, WriteOptions};
use crate::error::{Error, Result};
use crate::rip::{Drive, Progress, SECTOR};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFMutableDictionaryRef = *mut c_void;
type CFArrayRef = *const c_void;
type CFMutableArrayRef = *mut c_void;
type CFNumberRef = *const c_void;
type CFDataRef = *const c_void;
// isize and `*mut` for CFRelease, as plugins/au.rs declares them: Rust requires one
// signature per extern function.
type CFIndex = isize;
type OSStatus = i32;
type DRDeviceRef = *const c_void;
type DRBurnRef = *const c_void;
type DREraseRef = *const c_void;
type DRTrackRef = *const c_void;

const UTF8: u32 = 0x0800_0100;
const NUMBER_SINT64: CFIndex = 4;
const NUMBER_FLOAT64: CFIndex = 13;
/// `kDRTrackMessageProduceData`, `kDRTrackMessageProducePreGap`.
const PRODUCE_DATA: u32 = u32::from_be_bytes(*b"prod");
const PRODUCE_PREGAP: u32 = u32::from_be_bytes(*b"prpr");
const FUNCTION_NOT_SUPPORTED: OSStatus = 0x8002_0065_u32 as i32;
const IO_ERROR: OSStatus = -36;

#[repr(C)]
struct DictionaryCallbacks([*const c_void; 6]);
#[repr(C)]
struct ArrayCallbacks([*const c_void; 5]);

/// `DRTrackProductionInfo`.
#[repr(C)]
struct ProductionInfo {
    buffer: *mut c_void,
    req_count: u32,
    act_count: u32,
    flags: u32,
    block_size: u32,
    requested_address: u64,
}

type TrackCallback = extern "C" fn(DRTrackRef, u32, *mut c_void) -> OSStatus;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeDictionaryKeyCallBacks: DictionaryCallbacks;
    static kCFTypeDictionaryValueCallBacks: DictionaryCallbacks;
    static kCFTypeArrayCallBacks: ArrayCallbacks;
    static kCFBooleanTrue: CFTypeRef;
    static kCFBooleanFalse: CFTypeRef;
    fn CFRelease(cf: *mut c_void);
    fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, encoding: u32) -> CFStringRef;
    fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> u8;
    fn CFStringGetTypeID() -> usize;
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFNumberCreate(alloc: CFTypeRef, kind: CFIndex, value: *const c_void) -> CFNumberRef;
    fn CFNumberGetValue(n: CFNumberRef, kind: CFIndex, value: *mut c_void) -> u8;
    fn CFDictionaryCreateMutable(
        alloc: CFTypeRef,
        capacity: CFIndex,
        keys: *const DictionaryCallbacks,
        values: *const DictionaryCallbacks,
    ) -> CFMutableDictionaryRef;
    fn CFDictionarySetValue(d: CFMutableDictionaryRef, key: CFTypeRef, value: CFTypeRef);
    fn CFDictionaryGetValue(d: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
    fn CFArrayCreateMutable(alloc: CFTypeRef, capacity: CFIndex, cb: *const ArrayCallbacks) -> CFMutableArrayRef;
    fn CFArrayAppendValue(a: CFMutableArrayRef, v: CFTypeRef);
    fn CFArrayGetCount(a: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(a: CFArrayRef, i: CFIndex) -> CFTypeRef;
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, len: CFIndex) -> CFDataRef;
}

#[link(name = "DiscRecording", kind = "framework")]
extern "C" {
    static kDRDeviceVendorNameKey: CFStringRef;
    static kDRDeviceProductNameKey: CFStringRef;
    static kDRDeviceIORegistryEntryPathKey: CFStringRef;
    static kDRDeviceWriteCapabilitiesKey: CFStringRef;
    static kDRDeviceCanWriteCDRKey: CFStringRef;
    static kDRDeviceMediaStateKey: CFStringRef;
    static kDRDeviceMediaStateNone: CFStringRef;
    static kDRDeviceMediaInfoKey: CFStringRef;
    static kDRDeviceMediaIsBlankKey: CFStringRef;
    static kDRDeviceMediaBlocksFreeKey: CFStringRef;
    static kDRDeviceMediaTypeKey: CFStringRef;
    static kDRDeviceMediaTypeCDR: CFStringRef;
    static kDRDeviceMediaTypeCDRW: CFStringRef;
    static kDRDeviceMediaBSDNameKey: CFStringRef;
    static kDRTrackLengthKey: CFStringRef;
    static kDRBlockSizeKey: CFStringRef;
    static kDRBlockTypeKey: CFStringRef;
    static kDRDataFormKey: CFStringRef;
    static kDRSessionFormatKey: CFStringRef;
    static kDRTrackModeKey: CFStringRef;
    static kDRVerificationTypeKey: CFStringRef;
    static kDRVerificationTypeNone: CFStringRef;
    static kDRPreGapLengthKey: CFStringRef;
    static kDRPreGapIsRequiredKey: CFStringRef;
    static kDRIndexPointsKey: CFStringRef;
    static kDRAudioPreEmphasisKey: CFStringRef;
    static kDRSerialCopyManagementStateKey: CFStringRef;
    static kDRSCMSCopyrightFree: CFStringRef;
    static kDRBurnRequestedSpeedKey: CFStringRef;
    static kDRBurnVerifyDiscKey: CFStringRef;
    static kDRBurnCompletionActionKey: CFStringRef;
    static kDRBurnCompletionActionMount: CFStringRef;
    static kDRBurnUnderrunProtectionKey: CFStringRef;
    static kDRBurnTestingKey: CFStringRef;
    static kDRBurnStrategyKey: CFStringRef;
    static kDRBurnStrategyIsRequiredKey: CFStringRef;
    static kDRBurnStrategyCDSAO: CFStringRef;
    static kDRCDTextKey: CFStringRef;
    static kDRStatusStateKey: CFStringRef;
    static kDRStatusStateDone: CFStringRef;
    static kDRStatusStateFailed: CFStringRef;
    static kDRStatusPercentCompleteKey: CFStringRef;
    static kDRErrorStatusKey: CFStringRef;
    static kDRErrorStatusErrorStringKey: CFStringRef;
    static kDREraseTypeKey: CFStringRef;
    static kDREraseTypeQuick: CFStringRef;
    static kDREraseTypeComplete: CFStringRef;
    fn DRCopyDeviceArray() -> CFArrayRef;
    fn DRDeviceCopyDeviceForIORegistryEntryPath(path: CFStringRef) -> DRDeviceRef;
    fn DRDeviceCopyInfo(device: DRDeviceRef) -> CFDictionaryRef;
    fn DRDeviceCopyStatus(device: DRDeviceRef) -> CFDictionaryRef;
    fn DRTrackCreate(properties: CFDictionaryRef, callback: TrackCallback) -> DRTrackRef;
    fn DRSetRefCon(r: CFTypeRef, refcon: *mut c_void, callbacks: *const c_void);
    fn DRGetRefCon(r: CFTypeRef) -> *mut c_void;
    fn DRBurnCreate(device: DRDeviceRef) -> DRBurnRef;
    fn DRBurnSetProperties(burn: DRBurnRef, properties: CFDictionaryRef);
    fn DRBurnWriteLayout(burn: DRBurnRef, layout: CFTypeRef) -> OSStatus;
    fn DRBurnAbort(burn: DRBurnRef);
    fn DRBurnCopyStatus(burn: DRBurnRef) -> CFDictionaryRef;
    fn DREraseCreate(device: DRDeviceRef) -> DREraseRef;
    fn DREraseSetProperties(erase: DREraseRef, properties: CFDictionaryRef);
    fn DREraseStart(erase: DREraseRef) -> OSStatus;
    fn DREraseCopyStatus(erase: DREraseRef) -> CFDictionaryRef;
    fn DRCDTextBlockCreateArrayFromPackList(packs: CFDataRef) -> CFArrayRef;
}

/// An owned Core Foundation object, released when dropped.
struct Cf(CFTypeRef);

impl Drop for Cf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: we own one reference.
            unsafe { CFRelease(self.0 as *mut c_void) };
        }
    }
}

fn cfstr(s: &str) -> Cf {
    let c = CString::new(s.replace('\0', "")).unwrap_or_default();
    // SAFETY: a valid C string.
    Cf(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
}

fn string(s: CFTypeRef) -> Option<String> {
    // SAFETY: checked to be a CFString before reading it.
    unsafe {
        if s.is_null() || CFGetTypeID(s) != CFStringGetTypeID() {
            return None;
        }
        let mut buf = vec![0 as c_char; 1024];
        (CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as CFIndex, UTF8) != 0)
            .then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
    }
}

fn int(v: i64) -> Cf {
    // SAFETY: the value outlives the call.
    Cf(unsafe { CFNumberCreate(std::ptr::null(), NUMBER_SINT64, &v as *const i64 as *const c_void) })
}

fn float(v: f64) -> Cf {
    // SAFETY: as above.
    Cf(unsafe { CFNumberCreate(std::ptr::null(), NUMBER_FLOAT64, &v as *const f64 as *const c_void) })
}

fn get_i64(n: CFTypeRef) -> Option<i64> {
    let mut v = 0i64;
    // SAFETY: the out-pointer is valid; a non-number fails.
    (!n.is_null() && unsafe { CFNumberGetValue(n, NUMBER_SINT64, &mut v as *mut i64 as *mut c_void) } != 0).then_some(v)
}

fn get_f64(n: CFTypeRef) -> Option<f64> {
    let mut v = 0f64;
    // SAFETY: as above.
    (!n.is_null() && unsafe { CFNumberGetValue(n, NUMBER_FLOAT64, &mut v as *mut f64 as *mut c_void) } != 0)
        .then_some(v)
}

fn boolean(b: bool) -> CFTypeRef {
    // SAFETY: the constants are always there.
    unsafe {
        if b {
            kCFBooleanTrue
        } else {
            kCFBooleanFalse
        }
    }
}

fn dict() -> Cf {
    // SAFETY: the standard callbacks.
    Cf(unsafe {
        CFDictionaryCreateMutable(std::ptr::null(), 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks)
    })
}

fn set(d: &Cf, key: CFStringRef, value: CFTypeRef) {
    // SAFETY: d is a mutable dictionary; the dictionary retains the value.
    unsafe { CFDictionarySetValue(d.0 as CFMutableDictionaryRef, key, value) };
}

fn get(d: CFTypeRef, key: CFStringRef) -> CFTypeRef {
    if d.is_null() {
        return std::ptr::null();
    }
    // SAFETY: d is a dictionary.
    unsafe { CFDictionaryGetValue(d, key) }
}

fn equal(a: CFTypeRef, b: CFTypeRef) -> bool {
    // SAFETY: both are CF objects (or null, checked).
    !a.is_null() && !b.is_null() && unsafe { CFEqual(a, b) } != 0
}

/// The writers Disc Recording knows, by their I/O Registry path.
pub fn burners() -> Vec<BurnerInfo> {
    let mut v = Vec::new();
    // SAFETY: CF calls on the array Disc Recording returns.
    unsafe {
        let devices = Cf(DRCopyDeviceArray());
        if devices.0.is_null() {
            return v;
        }
        for i in 0..CFArrayGetCount(devices.0) {
            let d = CFArrayGetValueAtIndex(devices.0, i);
            let info = Cf(DRDeviceCopyInfo(d));
            let caps = get(info.0, kDRDeviceWriteCapabilitiesKey);
            if !equal(get(caps, kDRDeviceCanWriteCDRKey), kCFBooleanTrue) {
                continue;
            }
            let (Some(path), vendor, product) = (
                string(get(info.0, kDRDeviceIORegistryEntryPathKey)),
                string(get(info.0, kDRDeviceVendorNameKey)).unwrap_or_default(),
                string(get(info.0, kDRDeviceProductNameKey)).unwrap_or_default(),
            ) else {
                continue;
            };
            v.push(BurnerInfo { path, name: format!("{} {}", vendor.trim(), product.trim()).trim().to_string() });
        }
    }
    v
}

pub struct MacBurner {
    device: Cf,
    name: String,
}

// Disc Recording objects may be used from any thread.
unsafe impl Send for MacBurner {}

impl MacBurner {
    pub fn open(path: &str) -> Result<MacBurner> {
        let p = cfstr(path);
        // SAFETY: a valid CFString.
        let device = Cf(unsafe { DRDeviceCopyDeviceForIORegistryEntryPath(p.0) });
        if device.0.is_null() {
            return Err(Error::msg(format!("{path}: no such CD writer")));
        }
        // SAFETY: a valid device.
        let info = Cf(unsafe { DRDeviceCopyInfo(device.0) });
        // SAFETY: the keys are Disc Recording's constants.
        let name = unsafe {
            format!(
                "{} {}",
                string(get(info.0, kDRDeviceVendorNameKey)).unwrap_or_default().trim(),
                string(get(info.0, kDRDeviceProductNameKey)).unwrap_or_default().trim()
            )
        };
        Ok(MacBurner { device, name: name.trim().to_string() })
    }

    /// The disc's BSD name ("disk4"), for reading it back.
    fn bsd_name(&self) -> Option<String> {
        // SAFETY: a valid device; constant keys.
        unsafe {
            let status = Cf(DRDeviceCopyStatus(self.device.0));
            string(get(get(status.0, kDRDeviceMediaInfoKey), kDRDeviceMediaBSDNameKey))
        }
    }
}

/// Waits for a burn or erase to finish, reporting progress (in 1/10000).
fn wait(
    copy_status: &dyn Fn() -> CFDictionaryRef,
    abort: &dyn Fn(),
    progress: &mut dyn FnMut(Progress),
    cancel: &dyn Fn() -> bool,
) -> Result<()> {
    loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let status = Cf(copy_status());
        // SAFETY: constant keys of Disc Recording.
        let (state, pct, error) = unsafe {
            (
                get(status.0, kDRStatusStateKey),
                get_f64(get(status.0, kDRStatusPercentCompleteKey)),
                get(status.0, kDRErrorStatusKey),
            )
        };
        if let Some(p) = pct.filter(|p| *p >= 0.0) {
            progress(Progress::Sectors((p * 10000.0) as u64, 10000));
        }
        // SAFETY: as above.
        if equal(state, unsafe { kDRStatusStateDone }) {
            return Ok(());
        }
        // SAFETY: as above.
        if equal(state, unsafe { kDRStatusStateFailed }) {
            // SAFETY: as above.
            let why = string(get(error, unsafe { kDRErrorStatusErrorStringKey }));
            return Err(Error::msg(if cancel() {
                "stopped".to_string()
            } else {
                format!("the burn failed: {}", why.unwrap_or_else(|| "Disc Recording gave no reason".into()))
            }));
        }
        if cancel() {
            abort();
        }
    }
}

/// What the track callbacks produce from: the disc's audio in order, and
/// how much of each track's pregap and data is left.
struct Producer<'a> {
    audio: &'a mut PlanStream,
    /// Bytes of silence still to give before track 1's own pregap (the 2
    /// seconds every disc starts with).
    lead: u64,
    error: Option<Error>,
}

extern "C" fn produce(track: DRTrackRef, message: u32, param: *mut c_void) -> OSStatus {
    if message != PRODUCE_DATA && message != PRODUCE_PREGAP {
        return FUNCTION_NOT_SUPPORTED;
    }
    // SAFETY: the refcon is the Mutex<Producer> set when the track was
    // made, alive until the burn is over; param is a DRTrackProductionInfo.
    unsafe {
        let producer = &*(DRGetRefCon(track) as *const Mutex<Producer>);
        let info = &mut *(param as *mut ProductionInfo);
        let buf = std::slice::from_raw_parts_mut(info.buffer as *mut u8, info.req_count as usize);
        let Ok(mut p) = producer.lock() else { return IO_ERROR };
        let mut at = 0;
        if message == PRODUCE_PREGAP && p.lead > 0 {
            let n = (p.lead as usize).min(buf.len());
            buf[..n].fill(0);
            p.lead -= n as u64;
            at = n;
        }
        if let Err(e) = p.audio.read(&mut buf[at..]) {
            p.error = Some(e);
            return IO_ERROR;
        }
        info.act_count = info.req_count;
    }
    0
}

impl Burner for MacBurner {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn media(&mut self) -> Result<Media> {
        // SAFETY: a valid device; constant keys.
        unsafe {
            let status = Cf(DRDeviceCopyStatus(self.device.0));
            if equal(get(status.0, kDRDeviceMediaStateKey), kDRDeviceMediaStateNone) {
                return Ok(Media { kind: MediaKind::None, blank: false, capacity: None });
            }
            let info = get(status.0, kDRDeviceMediaInfoKey);
            let t = get(info, kDRDeviceMediaTypeKey);
            let kind = if equal(t, kDRDeviceMediaTypeCDR) {
                MediaKind::CdR
            } else if equal(t, kDRDeviceMediaTypeCDRW) {
                MediaKind::CdRw
            } else if info.is_null() {
                MediaKind::None
            } else {
                MediaKind::Other
            };
            let blank = equal(get(info, kDRDeviceMediaIsBlankKey), kCFBooleanTrue);
            // Whether Disc Recording's free blocks count the 2-second gap
            // before track 1 hasn't been checked on a real burner: leave
            // room for it, as the check always did here.
            let free = get_i64(get(info, kDRDeviceMediaBlocksFreeKey))
                .filter(|&f| f > 0)
                .map(|f| (f as u32).saturating_sub(super::LEAD_GAP));
            Ok(Media { kind, blank, capacity: if blank { free } else { None } })
        }
    }

    fn blank(&mut self, fast: bool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        // SAFETY: a valid device; the properties dictionary is retained by
        // the erase object.
        unsafe {
            let erase = Cf(DREraseCreate(self.device.0));
            let props = dict();
            set(&props, kDREraseTypeKey, if fast { kDREraseTypeQuick } else { kDREraseTypeComplete });
            DREraseSetProperties(erase.0, props.0);
            let st = DREraseStart(erase.0);
            if st != 0 {
                return Err(Error::msg(format!("blanking couldn't start (error {st})")));
            }
            let e = erase.0;
            wait(&|| DREraseCopyStatus(e), &|| {}, progress, &|| false)
        }
    }

    fn write(
        &mut self,
        layout: &DiscLayout,
        audio: &mut PlanStream,
        opts: &WriteOptions,
        progress: &mut dyn FnMut(Progress),
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        let producer = Mutex::new(Producer { audio, lead: super::LEAD_GAP as u64 * SECTOR as u64, error: None });
        // SAFETY: CF objects made and released here; the producer outlives
        // the burn, which is over (done, failed or aborted) when wait returns.
        unsafe {
            let tracks = Cf(CFArrayCreateMutable(std::ptr::null(), 0, &kCFTypeArrayCallBacks) as CFTypeRef);
            for (i, t) in layout.tracks.iter().enumerate() {
                let p = dict();
                let n = |v: i64| int(v);
                let (len, bs, zero) = (n(t.length as i64), n(SECTOR as i64), n(0));
                set(&p, kDRTrackLengthKey, len.0);
                set(&p, kDRBlockSizeKey, bs.0);
                set(&p, kDRBlockTypeKey, zero.0);
                set(&p, kDRDataFormKey, zero.0);
                set(&p, kDRSessionFormatKey, zero.0);
                set(&p, kDRTrackModeKey, zero.0);
                set(&p, kDRVerificationTypeKey, kDRVerificationTypeNone);
                // Track 1's pregap is the 2 silent seconds plus any hidden audio.
                let gap = n(t.pregap as i64 + if i == 0 { super::LEAD_GAP as i64 } else { 0 });
                set(&p, kDRPreGapLengthKey, gap.0);
                set(&p, kDRPreGapIsRequiredKey, boolean(true));
                set(&p, kDRAudioPreEmphasisKey, boolean(t.pre_emphasis));
                if t.copy_permitted {
                    set(&p, kDRSerialCopyManagementStateKey, kDRSCMSCopyrightFree);
                }
                let idx = Cf(CFArrayCreateMutable(std::ptr::null(), 0, &kCFTypeArrayCallBacks) as CFTypeRef);
                let numbers: Vec<Cf> = t.indices.iter().map(|&x| int(x as i64)).collect();
                for x in &numbers {
                    CFArrayAppendValue(idx.0 as CFMutableArrayRef, x.0);
                }
                if !numbers.is_empty() {
                    set(&p, kDRIndexPointsKey, idx.0);
                }
                let track = Cf(DRTrackCreate(p.0, produce));
                DRSetRefCon(track.0, &producer as *const Mutex<Producer> as *mut c_void, std::ptr::null());
                CFArrayAppendValue(tracks.0 as CFMutableArrayRef, track.0);
            }
            let burn = Cf(DRBurnCreate(self.device.0));
            let props = dict();
            set(&props, kDRBurnStrategyKey, kDRBurnStrategyCDSAO);
            set(&props, kDRBurnStrategyIsRequiredKey, boolean(true));
            set(&props, kDRBurnUnderrunProtectionKey, boolean(true));
            set(&props, kDRBurnTestingKey, boolean(opts.simulate));
            set(&props, kDRBurnVerifyDiscKey, boolean(false));
            set(&props, kDRBurnCompletionActionKey, kDRBurnCompletionActionMount);
            let speed = opts.speed.map(|x| float(x as f64 * 176.4));
            if let Some(s) = &speed {
                set(&props, kDRBurnRequestedSpeedKey, s.0);
            }
            let packs = layout.cd_text_packs();
            let data = Cf(CFDataCreate(std::ptr::null(), packs.as_ptr(), packs.len() as CFIndex));
            let text = Cf(if opts.cd_text && layout.has_cd_text() {
                DRCDTextBlockCreateArrayFromPackList(data.0)
            } else {
                std::ptr::null()
            });
            if !text.0.is_null() {
                set(&props, kDRCDTextKey, text.0);
            }
            DRBurnSetProperties(burn.0, props.0);
            let st = DRBurnWriteLayout(burn.0, tracks.0);
            if st != 0 {
                return Err(Error::msg(format!("the burn couldn't start (Disc Recording error {st})")));
            }
            let b = burn.0;
            let r = wait(&|| DRBurnCopyStatus(b), &|| DRBurnAbort(b), progress, cancel);
            if let Some(e) = producer.lock().ok().and_then(|mut p| p.error.take()) {
                return Err(e);
            }
            r
        }
    }

    fn reader(&mut self) -> Result<Box<dyn Drive>> {
        // The burned disc mounts as an audio CD: read it as the ripper does.
        let mut tries = 0;
        loop {
            if let Some(bsd) = self.bsd_name() {
                return crate::rip::open(&format!("/dev/r{bsd}"));
            }
            tries += 1;
            if tries > 40 {
                return Err(Error::msg("the burned disc didn't show up to be read back"));
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
}
