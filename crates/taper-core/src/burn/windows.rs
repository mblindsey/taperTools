//! Burning on Windows through IMAPI2, the system's own disc writing service
//! (what Explorer and Media Player burn with). It writes audio CDs
//! disc-at-once through `IRawCDImageCreator` and `IDiscFormat2RawCD`, and
//! needs no administrator rights.
//!
//! What IMAPI2 can't do, and so TaperBench can't on Windows:
//! - mark gaps as index 00: a gap's audio is written at the end of the
//!   track before it (gapless), so every track still starts where the cue
//!   sheet says and the audio is the same, but a player's counter doesn't
//!   count down through gaps;
//! - write CD-Text;
//! - test write (laser off).
//!
//! Hidden audio before track 1 is written (`AddSpecialPregap`), and so are
//! pre-emphasis, the copy flag and index 02 and up.
//!
//! IMAPI2 reads each track from a stream, so the tracks are first written
//! to temporary files (up to the disc's size, about 800 MB) and removed
//! after.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::{implement, Interface, Ref, BSTR, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{VARIANT_BOOL, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::Storage::Imapi::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IConnectionPointContainer, IDispatch, IDispatch_Impl, IStream, ITypeInfo,
    CLSCTX_ALL, COINIT_MULTITHREADED, DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO, SAFEARRAY, STGM_READ,
    STGM_SHARE_DENY_WRITE,
};
use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Variant::{VariantClear, VARIANT, VT_BSTR, VT_DISPATCH};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

use super::{Burner, BurnerInfo, DiscLayout, Media, MediaKind, PlanStream, WriteOptions, LEAD_GAP};
use crate::error::{Error, Result};
use crate::rip::{Drive, Progress, SECTOR};

const CLIENT: &str = "TaperBench";
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

fn com() {
    // SAFETY: plain COM setup for this thread. It fails harmlessly when the
    // thread already has COM (S_FALSE), or has it single-threaded (the
    // GUI's thread), where the calls below still work from this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

fn err(what: &str, e: windows::core::Error) -> Error {
    Error::msg(format!("{what}: {}", e.message().trim()))
}

fn create<T: Interface>(clsid: &GUID) -> Result<T> {
    // SAFETY: an IMAPI2 class, created in-process.
    unsafe { CoCreateInstance(clsid, None, CLSCTX_ALL) }
        .map_err(|e| err("Windows' disc writing service (IMAPI2) isn't available", e))
}

fn vb(b: bool) -> VARIANT_BOOL {
    if b {
        VARIANT_TRUE
    } else {
        VARIANT_FALSE
    }
}

/// The text values of a SAFEARRAY of VARIANTs, which it then frees.
fn strings(sa: *mut SAFEARRAY) -> Vec<String> {
    let mut v = Vec::new();
    if sa.is_null() {
        return v;
    }
    // SAFETY: a one-dimensional array of VARIANTs from IMAPI2; each element
    // is copied out, read and cleared; the array is destroyed once.
    unsafe {
        if let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(sa, 1), SafeArrayGetUBound(sa, 1)) {
            for i in lo..=hi {
                let mut var = VARIANT::default();
                if SafeArrayGetElement(sa, &i, &mut var as *mut VARIANT as *mut _).is_ok() {
                    let inner = &var.Anonymous.Anonymous;
                    if inner.vt == VT_BSTR {
                        v.push(inner.Anonymous.bstrVal.display().to_string());
                    }
                    let _ = VariantClear(&mut var);
                }
            }
        }
        let _ = SafeArrayDestroy(sa);
    }
    v
}

/// An IMAPI2 recorder, with its drive letter ("D:", as the ripper names it).
fn recorder(id: &BSTR) -> Result<(IDiscRecorder2, String, String)> {
    let rec: IDiscRecorder2 = create(&MsftDiscRecorder2)?;
    // SAFETY: COM calls on a live object.
    unsafe {
        rec.InitializeDiscRecorder(id).map_err(|e| err("opening the burner", e))?;
        let letter = rec
            .VolumePathNames()
            .map(strings)
            .unwrap_or_default()
            .into_iter()
            .find_map(|p| p.chars().next().filter(|c| c.is_ascii_alphabetic()))
            .map(|c| format!("{}:", c.to_ascii_uppercase()))
            .unwrap_or_default();
        let vendor = rec.VendorId().map(|b| b.display().to_string()).unwrap_or_default();
        let product = rec.ProductId().map(|b| b.display().to_string()).unwrap_or_default();
        let name = format!("{} {}", vendor.trim(), product.trim()).trim().to_string();
        Ok((rec, letter, name))
    }
}

/// Every recorder IMAPI2 knows, by unique id.
fn recorder_ids() -> Vec<BSTR> {
    com();
    let Ok(master) = create::<IDiscMaster2>(&MsftDiscMaster2) else {
        return Vec::new();
    };
    // SAFETY: COM calls on a live object.
    unsafe {
        let n = master.Count().unwrap_or(0);
        (0..n).filter_map(|i| master.get_Item(i).ok()).collect()
    }
}

/// The drives that can burn an audio CD disc-at-once.
pub fn burners() -> Vec<BurnerInfo> {
    let mut v = Vec::new();
    for id in recorder_ids() {
        let Ok((rec, letter, name)) = recorder(&id) else { continue };
        let Ok(raw) = create::<IDiscFormat2RawCD>(&MsftDiscFormat2RawCD) else { continue };
        // SAFETY: COM calls on live objects.
        let ok = unsafe { raw.IsRecorderSupported(&rec) }.map(|b| b.as_bool()).unwrap_or(false);
        if ok && !letter.is_empty() {
            v.push(BurnerInfo { path: letter, name });
        }
    }
    v
}

/// A CD writer, by drive letter.
pub struct WinBurner {
    id: BSTR,
    path: String,
    name: String,
}

// Only the recorder's id is kept; COM objects are made per call.
unsafe impl Send for WinBurner {}

impl WinBurner {
    pub fn open(path: &str) -> Result<WinBurner> {
        let want = path.trim_end_matches(['\\', '/']).to_ascii_uppercase();
        for id in recorder_ids() {
            if let Ok((_, letter, name)) = recorder(&id) {
                if letter == want {
                    return Ok(WinBurner { id, path: letter, name });
                }
            }
        }
        Err(Error::msg(format!("{path}: no CD writer by that letter (name it like D:)")))
    }

    fn recorder(&self) -> Result<IDiscRecorder2> {
        com();
        recorder(&self.id).map(|r| r.0)
    }
}

/// Collects IMAPI2's write progress for the burning thread to report.
#[implement(DDiscFormat2RawCDEvents)]
struct Sink {
    done: Arc<AtomicI64>,
    total: Arc<AtomicI64>,
}

impl Sink_Impl {
    fn update(&self, progress: Option<&IDispatch>) {
        let Some(args) = progress.and_then(|p| p.cast::<IDiscFormat2RawCDEventArgs>().ok()) else { return };
        // SAFETY: COM calls on the event's own arguments.
        unsafe {
            if let (Ok(start), Ok(count), Ok(last)) = (args.StartLba(), args.SectorCount(), args.LastWrittenLba()) {
                if count > 0 {
                    self.total.store(count as i64, Ordering::Relaxed);
                    self.done.store((last as i64 - start as i64).clamp(0, count as i64), Ordering::Relaxed);
                }
            }
        }
    }
}

impl DDiscFormat2RawCDEvents_Impl for Sink_Impl {
    fn Update(&self, _object: Ref<IDispatch>, progress: Ref<IDispatch>) -> windows::core::Result<()> {
        self.update(progress.as_ref());
        Ok(())
    }
}

impl IDispatch_Impl for Sink_Impl {
    fn GetTypeInfoCount(&self) -> windows::core::Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> windows::core::Result<ITypeInfo> {
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetIDsOfNames(
        &self,
        _: *const GUID,
        _: *const PCWSTR,
        _: u32,
        _: u32,
        _: *mut i32,
    ) -> windows::core::Result<()> {
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn Invoke(
        &self,
        id: i32,
        _: *const GUID,
        _: u32,
        _: DISPATCH_FLAGS,
        params: *const DISPPARAMS,
        _: *mut VARIANT,
        _: *mut EXCEPINFO,
        _: *mut u32,
    ) -> windows::core::Result<()> {
        // Update(object, progress): arguments come last first.
        if id as u32 != DISPID_DDISCFORMAT2RAWCDEVENTS_UPDATE || params.is_null() {
            return Ok(());
        }
        // SAFETY: IMAPI2 passes its two arguments for the call's duration.
        unsafe {
            let p = &*params;
            if p.cArgs >= 1 && !p.rgvarg.is_null() {
                let arg = &(*p.rgvarg).Anonymous.Anonymous;
                if arg.vt == VT_DISPATCH {
                    self.update(arg.Anonymous.pdispVal.as_ref());
                }
            }
        }
        Ok(())
    }
}

/// Temporary track files, removed when dropped (after every stream on
/// them is released: see `WinBurner::write`).
struct TempFiles(Vec<PathBuf>);

impl Drop for TempFiles {
    fn drop(&mut self) {
        for p in &self.0 {
            // A drop can't fail; at least say which file (up to the size
            // of a track) was left behind, rather than say nothing.
            if let Err(e) = std::fs::remove_file(p) {
                eprintln!("TaperBench: couldn't remove the temporary file {}: {e}", p.display());
            }
        }
    }
}

impl TempFiles {
    /// Writes `zeros` silent sectors, then `sectors` of `audio`, to a new
    /// file and opens it as a stream.
    fn add(&mut self, audio: &mut PlanStream, zeros: u64, sectors: u64) -> Result<IStream> {
        let (path, mut f) = crate::util::create_exclusive(&std::env::temp_dir(), "taperbench-burn-", ".raw")?;
        self.0.push(path.clone());
        let io = |e: std::io::Error| Error::msg(format!("{}: {e}", path.display()));
        let mut buf = vec![0u8; 64 * SECTOR];
        let mut z = zeros * SECTOR as u64;
        while z > 0 {
            let n = z.min(buf.len() as u64) as usize;
            f.write_all(&buf[..n]).map_err(io)?;
            z -= n as u64;
        }
        let mut left = sectors * SECTOR as u64;
        while left > 0 {
            let n = left.min(buf.len() as u64) as usize;
            audio.read(&mut buf[..n])?;
            f.write_all(&buf[..n]).map_err(io)?;
            left -= n as u64;
        }
        f.sync_all().map_err(io)?;
        drop(f);
        // SAFETY: opens the file just written, read-only.
        unsafe {
            SHCreateStreamOnFileEx(
                &HSTRING::from(path.as_os_str()),
                (STGM_READ | STGM_SHARE_DENY_WRITE).0,
                FILE_ATTRIBUTE_NORMAL,
                false,
                None,
            )
        }
        .map_err(|e| err(&path.display().to_string(), e))
    }
}

/// A COM object used from the canceling thread too: IMAPI2's objects are
/// free-threaded.
struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

impl Burner for WinBurner {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn media(&mut self) -> Result<Media> {
        let rec = self.recorder()?;
        let data: IDiscFormat2Data = create(&MsftDiscFormat2Data)?;
        // SAFETY: COM calls on live objects.
        unsafe {
            if data.SetRecorder(&rec).is_err() {
                return Ok(Media { kind: MediaKind::None, blank: false, capacity: None });
            }
            let kind = match data.CurrentPhysicalMediaType() {
                Ok(IMAPI_MEDIA_TYPE_CDR) => MediaKind::CdR,
                Ok(IMAPI_MEDIA_TYPE_CDRW) => MediaKind::CdRw,
                Ok(IMAPI_MEDIA_TYPE_UNKNOWN) | Err(_) => MediaKind::None,
                Ok(_) => MediaKind::Other,
            };
            let blank = data.MediaPhysicallyBlank().map(|b| b.as_bool()).unwrap_or(false);
            // Where a disc-at-once lead-out could start at the latest is
            // its audio capacity; failing that, what IMAPI2 counts for data.
            let raw: Option<IDiscFormat2RawCD> = create(&MsftDiscFormat2RawCD).ok();
            let cap = raw
                .filter(|r| r.SetRecorder(&rec).is_ok())
                .and_then(|r| r.LastPossibleStartOfLeadout().ok())
                .filter(|&c| c > 0)
                .or_else(|| data.TotalSectorsOnMedia().ok().filter(|&c| c > 0));
            Ok(Media { kind, blank, capacity: cap.map(|c| c as u32) })
        }
    }

    fn blank(&mut self, fast: bool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        let rec = self.recorder()?;
        let erase: IDiscFormat2Erase = create(&MsftDiscFormat2Erase)?;
        progress(Progress::Note("Windows doesn't report blanking progress; this can take a while".into()));
        // SAFETY: COM calls on live objects; EraseMedia returns when done.
        unsafe {
            erase.SetRecorder(&rec).map_err(|e| err("blanking failed", e))?;
            erase.SetClientName(&BSTR::from(CLIENT)).map_err(|e| err("blanking failed", e))?;
            erase.SetFullErase(vb(!fast)).map_err(|e| err("blanking failed", e))?;
            erase.EraseMedia().map_err(|e| err("blanking failed", e))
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
        if opts.simulate {
            return Err(Error::msg(
                "Windows can't test write (laser off) an audio CD; burn for real, or test on Linux or macOS",
            ));
        }
        // Declared first, so dropped last: the image creator holds a stream
        // on each file (which doesn't let them be deleted) until it goes.
        let mut files = TempFiles(Vec::new());
        let rec = self.recorder()?;
        let raw: IDiscFormat2RawCD = create(&MsftDiscFormat2RawCD)?;
        let image: IRawCDImageCreator = create(&MsftRawCDImageCreator)?;
        let fail = |e| err("the burn failed", e);

        // SAFETY: COM calls on live objects from this thread; the streams
        // and objects outlive the write.
        unsafe {
            raw.SetRecorder(&rec).map_err(fail)?;
            raw.SetClientName(&BSTR::from(CLIENT)).map_err(fail)?;
            // Raw P-W subchannel where the drive has it, else P and Q.
            let mut sector = IMAPI_FORMAT2_RAW_CD_SUBCODE_IS_RAW;
            if raw.SetRequestedSectorType(sector).is_err() {
                sector = IMAPI_FORMAT2_RAW_CD_SUBCODE_PQ_ONLY;
                raw.SetRequestedSectorType(sector).map_err(fail)?;
            }
            image.SetResultingImageType(sector).map_err(fail)?;
            image.SetDisableGaplessAudio(VARIANT_FALSE).map_err(fail)?;

            progress(Progress::Stage("Preparing the tracks".into()));
            // Track 1's pregap: the 2 silent seconds, then any hidden audio.
            let first = &layout.tracks[0];
            if first.pregap > 0 {
                let s = files.add(audio, LEAD_GAP as u64, first.pregap as u64)?;
                image.AddSpecialPregap(&s).map_err(fail)?;
            }
            let total = layout.tracks.len();
            for (i, t) in layout.tracks.iter().enumerate() {
                if cancel() {
                    return Err(Error::msg("stopped"));
                }
                progress(Progress::Sectors(i as u64, total as u64));
                // The track, then the next track's gap (written gapless).
                let next_gap = layout.tracks.get(i + 1).map_or(0, |n| n.pregap);
                let s = files.add(audio, 0, t.length as u64 + next_gap as u64)?;
                let n = image.AddTrack(IMAPI_CD_SECTOR_AUDIO, &s).map_err(fail)?;
                let info = image.get_TrackInfo(n).map_err(fail)?;
                info.SetAudioHasPreemphasis(vb(t.pre_emphasis)).map_err(fail)?;
                info.SetDigitalAudioCopySetting(if t.copy_permitted {
                    IMAPI_CD_TRACK_DIGITAL_COPY_PERMITTED
                } else {
                    IMAPI_CD_TRACK_DIGITAL_COPY_PROHIBITED
                })
                .map_err(fail)?;
                for &idx in &t.indices {
                    info.AddTrackIndex(idx as i32).map_err(fail)?;
                }
            }
            let result = image.CreateResultImage().map_err(fail)?;

            progress(Progress::Stage("Writing".into()));
            raw.PrepareMedia().map_err(fail)?;
            let _ = raw.SetBufferUnderrunFreeDisabled(VARIANT_FALSE);
            // Sectors a second: 75 at 1x; -1 lets the drive choose.
            let _ = raw.SetWriteSpeed(opts.speed.map_or(-1, |x| x as i32 * 75), VARIANT_FALSE);

            let done = Arc::new(AtomicI64::new(0));
            let all = Arc::new(AtomicI64::new(0));
            let sink: DDiscFormat2RawCDEvents = Sink { done: done.clone(), total: all.clone() }.into();
            let point = raw
                .cast::<IConnectionPointContainer>()
                .and_then(|c| c.FindConnectionPoint(&DDiscFormat2RawCDEvents::IID))
                .ok();
            let cookie = point.as_ref().and_then(|p| p.Advise(&sink).ok());

            let finished = AtomicBool::new(false);
            let shared = Shared(raw.clone());
            let result = Shared(result);
            let (shared, result) = (&shared, &result);
            let written = std::thread::scope(|scope| {
                let writer = scope.spawn(|| {
                    com();
                    let r = shared.0.WriteMedia(&result.0);
                    finished.store(true, Ordering::Release);
                    r
                });
                let mut stopped = false;
                while !finished.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(250));
                    let t = all.load(Ordering::Relaxed);
                    if t > 0 {
                        progress(Progress::Sectors(done.load(Ordering::Relaxed) as u64, t as u64));
                    }
                    if !stopped && cancel() {
                        stopped = true;
                        let _ = shared.0.CancelWrite();
                    }
                }
                writer.join().unwrap_or_else(|_| Err(windows::Win32::Foundation::E_FAIL.into()))
            });
            if let (Some(p), Some(c)) = (point, cookie) {
                let _ = p.Unadvise(c);
            }
            let _ = raw.ReleaseMedia();
            match written {
                Ok(()) => Ok(()),
                Err(_) if cancel() => Err(Error::msg("stopped")),
                Err(e) => Err(fail(e)),
            }
        }
    }

    fn reader(&mut self) -> Result<Box<dyn Drive>> {
        crate::rip::open(&self.path)
    }

    fn writes_cd_text(&self) -> bool {
        false
    }

    fn marks_gaps(&self) -> bool {
        false
    }
}
