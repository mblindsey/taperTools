//! Burning on Linux through libburn (the libburnia project's CD writing
//! library, as used by cdrskin and xorriso), built into TaperTools by the
//! `libburn-sys` crate. libburn talks to the drive over SCSI generic
//! (`/dev/sr0`), so the user needs the same access as for ripping
//! (the `cdrom` or `optical` group).

use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::raw::{c_char, c_int, c_void};

use super::{Burner, BurnerInfo, DiscLayout, Media, MediaKind, PlanStream, WriteOptions};
use crate::error::{Error, Result};
use crate::rip::{Drive, Progress, KBPS_1X, SECTOR};

/// The writers libburn finds.
pub fn burners() -> Vec<BurnerInfo> {
    let mut buf = vec![0 as c_char; 16384];
    // SAFETY: the buffer is as long as said; the shim writes a C string.
    let n = unsafe { libburn_sys::tt_scan(buf.as_mut_ptr(), buf.len() as c_int) };
    if n <= 0 {
        return Vec::new();
    }
    // SAFETY: NUL-terminated by the shim.
    let text = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(path, name)| BurnerInfo {
            path: path.to_string(),
            name: name.split_whitespace().collect::<Vec<_>>().join(" "),
        })
        .collect()
}

/// A grabbed writer. libburn keeps it to itself until it's dropped.
pub struct LinuxBurner {
    handle: *mut c_void,
    path: String,
    name: String,
}

// The handle is only used from one thread at a time.
unsafe impl Send for LinuxBurner {}

fn err_text(buf: &[c_char]) -> String {
    // SAFETY: the shim leaves a NUL-terminated string (zeroed buffer).
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

impl LinuxBurner {
    pub fn open(path: &str) -> Result<LinuxBurner> {
        let adr = CString::new(path).map_err(|_| Error::msg("bad drive name"))?;
        let mut name = vec![0 as c_char; 64];
        let mut err = vec![0 as c_char; 4096];
        // SAFETY: all buffers are as long as said.
        let handle = unsafe {
            libburn_sys::tt_grab(
                adr.as_ptr(),
                name.as_mut_ptr(),
                name.len() as c_int,
                err.as_mut_ptr(),
                err.len() as c_int,
            )
        };
        if handle.is_null() {
            return Err(Error::msg(err_text(&err)));
        }
        let name = err_text(&name).split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(LinuxBurner { handle, path: path.to_string(), name })
    }
}

impl Drop for LinuxBurner {
    fn drop(&mut self) {
        // SAFETY: the handle came from tt_grab and is released once.
        unsafe { libburn_sys::tt_release(self.handle, 0) };
    }
}

/// What the progress callback reports into, and whether to stop.
struct Ctx<'a> {
    progress: &'a mut dyn FnMut(Progress),
    cancel: &'a dyn Fn() -> bool,
}

extern "C" fn on_progress(ctx: *mut c_void, done: c_int, total: c_int) -> c_int {
    // SAFETY: ctx is the &mut Ctx passed alongside, alive for the call.
    let ctx = unsafe { &mut *(ctx as *mut Ctx) };
    if total > 0 {
        (ctx.progress)(Progress::Sectors(done.max(0) as u64, total as u64));
    }
    (ctx.cancel)() as c_int
}

/// Text for CD-Text: ISO-8859-1, so other characters become '?'.
fn latin1(s: &Option<String>) -> Option<CString> {
    let s = s.as_ref()?;
    let bytes: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 && c != '\0' { c as u32 as u8 } else { b'?' }).collect();
    CString::new(bytes).ok().filter(|c| !c.as_bytes().is_empty())
}

fn pipe() -> Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as c_int; 2];
    // SAFETY: fds has room for two descriptors.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(Error::msg(format!("pipe: {}", std::io::Error::last_os_error())));
    }
    // SAFETY: both were just opened and are owned here.
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

impl Burner for LinuxBurner {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn media(&mut self) -> Result<Media> {
        let (mut kind, mut blank, mut cap) = (0, 0, -1);
        // SAFETY: the handle is grabbed; the out-pointers are valid.
        let ready = unsafe { libburn_sys::tt_media(self.handle, &mut kind, &mut blank, &mut cap) };
        if ready == 0 {
            return Err(Error::msg(format!("{}: the drive didn't get ready in a minute", self.name)));
        }
        Ok(Media {
            kind: match kind {
                1 => MediaKind::CdR,
                2 => MediaKind::CdRw,
                3 => MediaKind::Other,
                _ => MediaKind::None,
            },
            blank: blank != 0,
            capacity: (cap > 0).then_some(cap as u32),
        })
    }

    fn blank(&mut self, fast: bool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        let never = || false;
        let mut ctx = Ctx { progress, cancel: &never };
        let mut err = vec![0 as c_char; 4096];
        // SAFETY: as in write.
        let ok = unsafe {
            libburn_sys::tt_blank(
                self.handle,
                fast as c_int,
                on_progress,
                &mut ctx as *mut Ctx as *mut c_void,
                err.as_mut_ptr(),
                err.len() as c_int,
            )
        };
        if ok == 1 {
            Ok(())
        } else {
            Err(Error::msg(format!("blanking failed: {}", err_text(&err))))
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
        // Each track's audio, from its gap to the next track's gap, goes
        // to libburn through a pipe; a thread feeds the pipes in order, as
        // libburn reads the tracks in order.
        let sizes: Vec<i64> = layout.tracks.iter().map(|t| (t.pregap + t.length) as i64 * SECTOR as i64).collect();
        let mut readers = Vec::new();
        let mut writers = Vec::new();
        for _ in &layout.tracks {
            let (r, w) = pipe()?;
            readers.push(r);
            writers.push(w);
        }
        let fds: Vec<c_int> = readers.iter().map(|r| r.as_raw_fd()).collect();
        let pregaps: Vec<c_int> = layout.tracks.iter().map(|t| t.pregap as c_int).collect();
        let nidx: Vec<c_int> = layout.tracks.iter().map(|t| t.indices.len() as c_int).collect();
        let indices: Vec<c_int> = layout.tracks.iter().flat_map(|t| t.indices.iter().map(|&i| i as c_int)).collect();
        let flags: Vec<c_int> =
            layout.tracks.iter().map(|t| t.pre_emphasis as c_int | (t.copy_permitted as c_int) << 1).collect();
        let titles: Vec<Option<CString>> = layout.tracks.iter().map(|t| latin1(&t.title)).collect();
        let performers: Vec<Option<CString>> = layout.tracks.iter().map(|t| latin1(&t.performer)).collect();
        let ptr = |v: &Option<CString>| v.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
        let title_ptrs: Vec<*const c_char> = titles.iter().map(ptr).collect();
        let performer_ptrs: Vec<*const c_char> = performers.iter().map(ptr).collect();
        let (album, band) = (latin1(&layout.title), latin1(&layout.performer));
        let speed = opts.speed.map_or(0, |x| x as c_int * KBPS_1X as c_int);
        let mut err = vec![0 as c_char; 4096];
        let sizes_ll: Vec<i64> = sizes.clone();
        let ok = std::thread::scope(|scope| {
            let feeder = scope.spawn(move || -> Result<()> {
                for (w, size) in writers.into_iter().zip(sizes) {
                    let mut f = std::fs::File::from(w);
                    let mut left = size as u64;
                    let mut buf = vec![0u8; 64 * SECTOR];
                    while left > 0 {
                        let n = left.min(buf.len() as u64) as usize;
                        audio.read(&mut buf[..n])?;
                        std::io::Write::write_all(&mut f, &buf[..n])
                            .map_err(|e| Error::msg(format!("sending audio to the burner: {e}")))?;
                        left -= n as u64;
                    }
                }
                Ok(())
            });
            let mut ctx = Ctx { progress, cancel };
            // SAFETY: every array has one entry per track (indices: the sum
            // of nidx); the strings outlive the call; ctx lives through it.
            let ok = unsafe {
                libburn_sys::tt_write(
                    self.handle,
                    layout.tracks.len() as c_int,
                    fds.as_ptr(),
                    sizes_ll.as_ptr(),
                    pregaps.as_ptr(),
                    nidx.as_ptr(),
                    indices.as_ptr(),
                    flags.as_ptr(),
                    title_ptrs.as_ptr(),
                    performer_ptrs.as_ptr(),
                    ptr(&album),
                    ptr(&band),
                    opts.cd_text as c_int,
                    speed,
                    opts.simulate as c_int,
                    on_progress,
                    &mut ctx as *mut Ctx as *mut c_void,
                    err.as_mut_ptr(),
                    err.len() as c_int,
                )
            };
            // libburn may not have read everything (a failed burn): closing
            // the pipes' read ends lets the feeder stop.
            drop(readers);
            let fed = feeder.join().unwrap_or_else(|_| Err(Error::msg("the audio feeder failed")));
            (ok, fed)
        });
        match ok {
            (1, Ok(())) => Ok(()),
            (1, Err(e)) => Err(e),
            (_, fed) => {
                let mut why = err_text(&err);
                if let Err(e) = fed {
                    if why.is_empty() {
                        why = e.to_string();
                    }
                }
                Err(Error::msg(if cancel() { "stopped".to_string() } else { format!("the burn failed: {why}") }))
            }
        }
    }

    fn reader(&mut self) -> Result<Box<dyn Drive>> {
        // libburn names drives by their device file (/dev/sr0), which the
        // ripper opens too, once libburn has let go of it: the burner is
        // given up before verifying.
        // SAFETY: released once; the handle isn't used again.
        unsafe { libburn_sys::tt_release(self.handle, 0) };
        self.handle = std::ptr::null_mut();
        crate::rip::open(&self.path)
    }
}
