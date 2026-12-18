//! Import from disc: copying traded shows off data discs (CD-R/RW, DVD±R/RW,
//! BD-R) before the discs fail, and checking the copies.
//!
//! This is for discs of *files* (folders of `.shn`, `.flac`, `.ape`, ...
//! with their checksum files), as traders burned them for years. Audio CDs
//! are ripped instead ([`crate::rip`]).
//!
//! How an import works ([`import`]):
//!
//! 1. [`scan`] finds the shows on the disc. A disc whose top folder holds
//!    audio is one show; otherwise each top-level folder with audio
//!    somewhere inside it is a show (a disc of several shows). Everything
//!    else at the top (an info file, an `artwork` folder) goes with the
//!    show when there is only one, or into a folder named after the disc.
//!    System clutter (`.DS_Store`, `._*`, `Thumbs.db`, ...) is left behind.
//! 2. Each file is copied ([`copy_file`]) in large blocks. A block that
//!    can't be read is read again ([`ImportOptions::retries`] times), then
//!    sector by sector (2048 bytes, a data disc's sector), so as much as
//!    possible is saved. A sector that never reads is filled with zeros and
//!    its place is reported. A file with unreadable parts is never given
//!    its real name: it is saved as `NAME.damaged`, so nothing mistakes it
//!    for a good copy. Files are written as `NAME.taperbench-part` and only
//!    renamed when complete, so a stopped import leaves no half file behind.
//! 3. Names are made safe for the computer copied to: ISO 9660 version
//!    suffixes (`TRACK01.FLA;1`) and trailing dots are dropped, and
//!    characters the system forbids are replaced.
//! 4. A show folder that already exists is added to, never overwritten:
//!    this is how the discs of a multi-disc set come together. An
//!    identical file is skipped; a different file of the same name is kept
//!    beside it as `NAME (2).ext`.
//! 5. Each show is then checked ([`verify_show`]) against the checksum
//!    files that came with it (`.md5`, `.ffp`, `.st5`, `.sfv`, in any
//!    subfolder): every listed file is OK, MISMATCH, MISSING or DAMAGED.
//!    Names are matched without regard to case; a listed file that still
//!    isn't found is looked for by its checksum among the files no list
//!    names, which finds files whose names the disc shortened or mangled
//!    (ISO 9660 8.3 names, Joliet's 64-character limit). Such a file is
//!    renamed back to its listed name ([`ImportOptions::restore_names`]).
//!    Audio files no checksum file lists are reported, and decoded in full
//!    to check the MD5 stored in them (FLAC, WavPack, APE).
//!
//! The disc is reached through [`Disc`], so the retrying and reporting are
//! tested with simulated unreadable sectors.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::checksum::{self, ChecksumKind, Status};
use crate::error::{Error, Result};
use crate::util::{has_ext, natural_sort_paths, resolve_listed, safe_file_name};

/// A data disc's sector size (CD-ROM mode 1, DVD and Blu-ray).
pub const SECTOR: usize = 2048;
/// Bytes read at a time while the disc reads cleanly.
const BLOCK: usize = 128 * SECTOR;
/// How deep folders are followed on a disc.
const MAX_DEPTH: usize = 12;
/// Suffix of a file being written.
const PART: &str = ".taperbench-part";
/// Suffix of a copy with unreadable parts.
pub const DAMAGED: &str = ".damaged";

/// Opens files on the disc. [`RealDisc`] reads the file system; tests use
/// one with simulated read errors.
pub trait Disc {
    fn open(&self, path: &Path) -> io::Result<Box<dyn ReadAt>>;
}

/// An open file on the disc.
pub trait ReadAt {
    /// Reads at `offset`, like `read`: fewer bytes than asked is fine,
    /// 0 is the end of the file.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

/// The disc as the system mounted it.
pub struct RealDisc;

impl Disc for RealDisc {
    fn open(&self, path: &Path) -> io::Result<Box<dyn ReadAt>> {
        Ok(Box::new(File::open(path)?))
    }
}

impl ReadAt for File {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.seek(SeekFrom::Start(offset))?;
        self.read(buf)
    }
}

// ---------------------------------------------------------------- scanning

/// Files to copy: each one's path on the disc, and its path in the copy.
type Files = Vec<(PathBuf, PathBuf)>;

/// One show found on a disc.
#[derive(Clone, Debug)]
pub struct ShowOnDisc {
    /// The show folder's name (the disc's name when the show fills the disc).
    pub name: String,
    /// Files to copy, with the path each gets inside the show's folder.
    pub files: Vec<(PathBuf, PathBuf)>,
    /// Total size in bytes.
    pub bytes: u64,
    /// How many of the files are audio, and how many are checksum files.
    pub audio: usize,
    pub checksums: usize,
}

/// What [`scan`] found on a disc.
#[derive(Clone, Debug, Default)]
pub struct DiscScan {
    pub root: PathBuf,
    /// The disc's name: its folder's name, or "Disc" for a drive's root.
    pub label: String,
    pub shows: Vec<ShowOnDisc>,
    /// Names changed to suit this computer (as on the disc, as copied).
    pub renamed: Vec<(PathBuf, PathBuf)>,
    /// System clutter left behind, and links that aren't followed.
    pub skipped: Vec<PathBuf>,
    /// Folders that couldn't be listed, with why: their files can't be copied.
    pub unreadable: Vec<(PathBuf, String)>,
}

impl DiscScan {
    pub fn bytes(&self) -> u64 {
        self.shows.iter().map(|s| s.bytes).sum()
    }
}

/// Files and folders systems leave on discs, never part of a show.
fn is_clutter(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    name.starts_with("._")
        || [
            ".ds_store",
            "thumbs.db",
            "desktop.ini",
            ".trashes",
            ".fseventsd",
            ".spotlight-v100",
            ".temporaryitems",
            "system volume information",
            "$recycle.bin",
            "recycler",
        ]
        .contains(&l.as_str())
}

/// A name from the disc as it is written on this computer: ISO 9660's
/// `;1` version and a trailing dot (`README.`) dropped, and characters this
/// system can't have in a name replaced. Empty names become `_`.
pub fn clean_name(name: &str) -> String {
    let mut n = name;
    if let Some((base, ver)) = n.rsplit_once(';') {
        if !ver.is_empty() && ver.chars().all(|c| c.is_ascii_digit()) {
            n = base;
        }
    }
    let n = n.trim_end_matches('.');
    let safe = safe_file_name(n, '_');
    if safe.is_empty() {
        "_".into()
    } else {
        safe
    }
}

/// Every file under `dir` (sorted, naturally), with its path relative to
/// `dir` cleaned by [`clean_name`].
fn walk(dir: &Path, rel: &Path, depth: usize, out: &mut Vec<(PathBuf, PathBuf)>, scan: &mut DiscScan) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            scan.unreadable.push((dir.to_path_buf(), e.to_string()));
            return;
        }
    };
    // An entry that fails to read (a bad sector in the folder's listing)
    // is reported, not skipped: the files after it may be missing from the
    // listing, and the import must not look complete.
    let mut list: Vec<PathBuf> = Vec::new();
    for e in entries {
        match e {
            Ok(e) => list.push(e.path()),
            Err(e) => scan.unreadable.push((dir.to_path_buf(), format!("its list of files can't all be read: {e}"))),
        }
    }
    natural_sort_paths(&mut list);
    for p in list {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if is_clutter(&name) {
            scan.skipped.push(p);
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else {
            scan.unreadable.push((p, "can't be read".into()));
            continue;
        };
        if meta.file_type().is_symlink() {
            scan.skipped.push(p);
            continue;
        }
        let clean = clean_name(&name);
        let to = rel.join(&clean);
        if clean != name {
            scan.renamed.push((p.clone(), to.clone()));
        }
        if meta.is_dir() {
            if depth < MAX_DEPTH {
                walk(&p, &to, depth + 1, out, scan);
            } else {
                scan.unreadable.push((p, "folders nested too deep".into()));
            }
        } else if meta.is_file() {
            out.push((p, to));
        }
    }
}

fn is_audio(p: &Path) -> bool {
    has_ext(p, crate::audio::AUDIO_EXTENSIONS)
}

fn show_of(name: String, files: Vec<(PathBuf, PathBuf)>) -> ShowOnDisc {
    let bytes = files.iter().map(|(p, _)| fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
    let audio = files.iter().filter(|(p, _)| is_audio(p)).count();
    let checksums = files.iter().filter(|(p, _)| ChecksumKind::from_extension(p).is_some()).count();
    ShowOnDisc { name, files, bytes, audio, checksums }
}

/// Finds the shows on the disc (or any folder) at `root`.
pub fn scan(root: &Path) -> Result<DiscScan> {
    if !root.is_dir() {
        return Err(Error::msg(format!("{}: not a folder or disc", root.display())));
    }
    let label = root
        .file_name()
        .map(|n| clean_name(&n.to_string_lossy()))
        .filter(|n| n != "_")
        .unwrap_or_else(|| "Disc".to_string());
    let mut scan = DiscScan { root: root.to_path_buf(), label: label.clone(), ..Default::default() };
    let mut top = Vec::new();
    walk(root, Path::new(""), 0, &mut top, &mut scan);
    // Group the files by their top-level folder (None: files at the top).
    let mut groups: Vec<(Option<String>, Files)> = Vec::new();
    for (src, rel) in top {
        let mut comps = rel.components();
        let first = comps.next().map(|c| c.as_os_str().to_string_lossy().into_owned());
        let key = if comps.next().is_some() { first } else { None };
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push((src, rel)),
            None => groups.push((key, vec![(src, rel)])),
        }
    }
    let top_has_audio = groups.iter().any(|(k, v)| k.is_none() && v.iter().any(|(p, _)| is_audio(p)));
    if top_has_audio {
        // The whole disc is one show.
        let files = groups.into_iter().flat_map(|(_, v)| v).collect();
        scan.shows.push(show_of(label, files));
        return Ok(scan);
    }
    let mut extras = Vec::new();
    for (key, files) in groups {
        match key {
            Some(folder) if files.iter().any(|(p, _)| is_audio(p)) => {
                // Paths inside the show's folder: drop the folder itself.
                let files = files
                    .into_iter()
                    .map(|(src, rel)| {
                        let inner = rel.components().skip(1).collect::<PathBuf>();
                        (src, inner)
                    })
                    .collect();
                scan.shows.push(show_of(folder, files));
            }
            _ => extras.extend(files),
        }
    }
    if !extras.is_empty() {
        if scan.shows.len() == 1 {
            // An info file or artwork beside the one show folder: keep it with the show.
            let s = &mut scan.shows[0];
            let mut files = std::mem::take(&mut s.files);
            files.extend(extras);
            *s = show_of(s.name.clone(), files);
        } else {
            scan.shows.push(show_of(label, extras));
        }
    }
    Ok(scan)
}

// ---------------------------------------------------------------- finding discs

/// Data discs mounted now (CD, DVD and Blu-ray file systems), for choosing
/// one without browsing. Best effort: a disc not listed can still be chosen
/// as a folder.
pub fn data_discs() -> Vec<PathBuf> {
    discs_impl()
}

#[cfg(target_os = "linux")]
fn discs_impl() -> Vec<PathBuf> {
    fs::read_to_string("/proc/self/mounts").map(|t| parse_linux_mounts(&t)).unwrap_or_default()
}

/// Mount points of ISO 9660 and UDF file systems in `/proc/self/mounts`.
pub fn parse_linux_mounts(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 3 && matches!(f[2], "iso9660" | "udf")).then(|| PathBuf::from(unescape_mount(f[1])))
        })
        .collect()
}

/// `/proc/mounts` writes spaces and some other characters as `\040` (octal).
fn unescape_mount(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            let v = (b[i + 1] - b'0') as u32 * 64 + (b[i + 2] - b'0') as u32 * 8 + (b[i + 3] - b'0') as u32;
            out.push(v as u8);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(target_os = "macos")]
fn discs_impl() -> Vec<PathBuf> {
    std::process::Command::new("/sbin/mount")
        .output()
        .map(|o| parse_mac_mounts(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

/// Mount points of `cd9660` and `udf` volumes in the output of macOS's
/// `mount`: `/dev/disk4 on /Volumes/NAME (cd9660, local, ...)`.
pub fn parse_mac_mounts(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|l| {
            let (_, rest) = l.split_once(" on ")?;
            let (point, kind) = rest.rsplit_once(" (")?;
            let fs = kind.split([',', ')']).next()?.trim();
            matches!(fs, "cd9660" | "udf").then(|| PathBuf::from(point))
        })
        .collect()
}

#[cfg(windows)]
fn discs_impl() -> Vec<PathBuf> {
    // kernel32, which every Windows program links; declared here rather
    // than adding a dependency for two calls.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    // GetDriveTypeW's answer for CD, DVD and Blu-ray drives.
    const DRIVE_CDROM: u32 = 5;
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u32)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let root = format!("{}:\\", (b'A' + i as u8) as char);
            let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
            // SAFETY: a NUL-terminated string.
            let t = unsafe { GetDriveTypeW(wide.as_ptr()) };
            // An empty drive can't be listed.
            (t == DRIVE_CDROM && fs::read_dir(&root).is_ok()).then(|| PathBuf::from(root))
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn discs_impl() -> Vec<PathBuf> {
    Vec::new()
}

/// Free space at `path`, where the system says.
#[cfg(unix)]
fn free_space(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs only writes the struct it is given.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    // The fields' types differ between systems (u32 on macOS).
    #[allow(clippy::useless_conversion)]
    let (avail, size) = (u64::from(s.f_bavail), u64::from(s.f_frsize));
    Some(avail.saturating_mul(size))
}

#[cfg(windows)]
fn free_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut avail = 0u64;
    // SAFETY: the path is NUL-terminated; the call writes only `avail`.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(avail)
}

#[cfg(not(any(unix, windows)))]
fn free_space(_: &Path) -> Option<u64> {
    None
}

// ---------------------------------------------------------------- copying

/// How to import.
#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// The folder the show folders are made in.
    pub dest: PathBuf,
    /// Times an unreadable block, then sector, is read again.
    pub retries: u32,
    /// Unreadable sectors in one file before the rest of it is given up on
    /// (each can take the drive many seconds).
    pub max_bad_sectors: u32,
    /// Check the copies against their checksum files afterwards.
    pub verify: bool,
    /// Rename a copy found by its checksum back to the name its checksum
    /// file lists.
    pub restore_names: bool,
    /// Only these shows (by name); empty: all.
    pub only: Vec<String>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            dest: PathBuf::from("."),
            retries: 4,
            max_bad_sectors: 256,
            verify: true,
            restore_names: true,
            only: Vec::new(),
        }
    }
}

/// What copying one file gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    /// Copied in full. `recovered`: sectors that read only on a retry.
    Copied { recovered: u32 },
    /// An identical file was already in the show folder.
    AlreadyThere,
    /// A different file of the same name was already there; this one was
    /// saved beside it under `as_name`.
    KeptBoth { as_name: PathBuf, recovered: u32 },
    /// Parts couldn't be read. What could be read is in `saved_as`
    /// (`NAME.damaged`), with zeros in place of the byte ranges in `bad`.
    Damaged { saved_as: PathBuf, bad: Vec<(u64, u64)> },
    /// Nothing was saved.
    Failed(String),
    /// Stopped before this file was finished.
    Stopped,
}

/// One file's copy.
#[derive(Clone, Debug)]
pub struct FileCopy {
    pub source: PathBuf,
    /// Where it was meant to go.
    pub dest: PathBuf,
    pub outcome: CopyOutcome,
}

/// Progress, for a log and a progress bar.
#[derive(Clone, Debug)]
pub enum Progress {
    /// Starting a show.
    Show(String),
    /// Bytes done of all the shows' bytes.
    Bytes(u64, u64),
    /// Something worth a line in the log as it happens.
    Note(String),
}

/// Joins ranges that touch, for a shorter report.
fn add_range(v: &mut Vec<(u64, u64)>, start: u64, end: u64) {
    if let Some(last) = v.last_mut() {
        if last.1 == start {
            last.1 = end;
            return;
        }
    }
    v.push((start, end));
}

/// Reads exactly `buf.len()` bytes at `offset`, or fails.
fn read_full(f: &mut dyn ReadAt, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        match f.read_at(offset + done as u64, &mut buf[done..]) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the disc ended early")),
            Ok(n) => done += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Reads with retries: `Ok(true)` when it took a retry.
fn read_retrying(f: &mut dyn ReadAt, offset: u64, buf: &mut [u8], retries: u32) -> io::Result<bool> {
    let mut last = None;
    for attempt in 0..=retries {
        match read_full(f, offset, buf) {
            Ok(()) => return Ok(attempt > 0),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("unreadable")))
}

/// Most numbered names [`free_name`] tries before giving up.
const MAX_COPIES: u32 = 9999;

/// A free name beside `p`: `NAME (2).ext`, `NAME (3).ext`, ... up to
/// [`MAX_COPIES`]. `None` when every one is taken (a folder holding
/// thousands of copies of one file), so the copy fails with a message
/// instead of stopping the import.
fn free_name(p: &Path) -> Option<PathBuf> {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..=MAX_COPIES)
        .map(|i| p.with_file_name(format!("{stem} ({i}){ext}")))
        .find(|c| !c.exists() && !with_suffix(c, DAMAGED).exists())
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(suffix);
    PathBuf::from(s)
}

fn file_md5(p: &Path) -> io::Result<[u8; 16]> {
    let mut f = File::open(p)?;
    let mut h = Md5::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().into());
        }
        h.update(&buf[..n]);
    }
}

/// Copies one file from the disc to `dest`, retrying what doesn't read.
/// `done` gets the bytes copied so far, for progress.
pub fn copy_file(
    disc: &dyn Disc,
    src: &Path,
    dest: &Path,
    opts: &ImportOptions,
    done: &mut dyn FnMut(u64),
    cancel: &dyn Fn() -> bool,
) -> CopyOutcome {
    let len = match fs::metadata(src) {
        Ok(m) => m.len(),
        Err(e) => return CopyOutcome::Failed(format!("can't be read: {e}")),
    };
    let mut f = match disc.open(src) {
        Ok(f) => f,
        Err(e) => return CopyOutcome::Failed(format!("can't be opened: {e}")),
    };
    if let Some(parent) = dest.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            return CopyOutcome::Failed(format!("can't make the folder {}: {e}", parent.display()));
        }
    }
    let part = with_suffix(dest, PART);
    let mut out = match File::create(&part) {
        Ok(o) => io::BufWriter::with_capacity(BLOCK, o),
        Err(e) => return CopyOutcome::Failed(format!("can't write {}: {e}", part.display())),
    };
    let fail = |part: &Path, why: String| {
        let _ = fs::remove_file(part);
        CopyOutcome::Failed(why)
    };
    let mut h = Md5::new();
    let mut buf = vec![0u8; BLOCK];
    let (mut bad, mut bad_sectors, mut recovered) = (Vec::new(), 0u32, 0u32);
    let mut offset = 0u64;
    while offset < len {
        if cancel() {
            drop(out);
            let _ = fs::remove_file(&part);
            return CopyOutcome::Stopped;
        }
        let n = (len - offset).min(BLOCK as u64) as usize;
        let block = &mut buf[..n];
        if bad_sectors > opts.max_bad_sectors {
            // Given up on: the rest is zeros.
            block.fill(0);
            add_range(&mut bad, offset, offset + n as u64);
        } else if read_full(f.as_mut(), offset, block).is_err() {
            // Sector by sector, to save all that reads.
            for (i, sector) in block.chunks_mut(SECTOR).enumerate() {
                let at = offset + (i * SECTOR) as u64;
                if bad_sectors > opts.max_bad_sectors {
                    sector.fill(0);
                    add_range(&mut bad, at, at + sector.len() as u64);
                    continue;
                }
                match read_retrying(f.as_mut(), at, sector, opts.retries) {
                    Ok(true) => recovered += 1,
                    Ok(false) => {}
                    Err(_) => {
                        sector.fill(0);
                        bad_sectors += 1;
                        add_range(&mut bad, at, at + sector.len() as u64);
                    }
                }
            }
        }
        h.update(&buf[..n]);
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            return fail(&part, format!("can't write {}: {e}", part.display()));
        }
        offset += n as u64;
        done(offset);
    }
    let file = match out.into_inner() {
        Ok(f) => f,
        Err(e) => return fail(&part, format!("can't write {}: {}", part.display(), e.error())),
    };
    if let Err(e) = file.sync_all() {
        drop(file);
        return fail(&part, format!("can't write {}: {e}", part.display()));
    }
    // Keep the disc's date, as a copy in a file manager does.
    if let Ok(t) = fs::metadata(src).and_then(|m| m.modified()) {
        let _ = file.set_modified(t);
    }
    drop(file);
    if !bad.is_empty() {
        let mut saved = with_suffix(dest, DAMAGED);
        if saved.exists() {
            match free_name(dest) {
                Some(other) => saved = with_suffix(&other, DAMAGED),
                None => return fail(&part, format!("no free name beside {}", dest.display())),
            }
        }
        return match fs::rename(&part, &saved) {
            Ok(()) => CopyOutcome::Damaged { saved_as: saved, bad },
            Err(e) => fail(&part, format!("can't rename {}: {e}", part.display())),
        };
    }
    let digest: [u8; 16] = h.finalize().into();
    if dest.exists() {
        let same =
            fs::metadata(dest).map(|m| m.len() == len).unwrap_or(false) && file_md5(dest).is_ok_and(|d| d == digest);
        if same {
            let _ = fs::remove_file(&part);
            return CopyOutcome::AlreadyThere;
        }
        let Some(other) = free_name(dest) else {
            return fail(&part, format!("no free name beside {}", dest.display()));
        };
        return match fs::rename(&part, &other) {
            Ok(()) => CopyOutcome::KeptBoth { as_name: other, recovered },
            Err(e) => fail(&part, format!("can't rename {}: {e}", part.display())),
        };
    }
    match fs::rename(&part, dest) {
        Ok(()) => CopyOutcome::Copied { recovered },
        Err(e) => fail(&part, format!("can't rename {}: {e}", part.display())),
    }
}

// ---------------------------------------------------------------- checking

/// What checking one listed file found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Ok,
    /// OK, found by its checksum under another name (the disc shortened or
    /// changed it); `renamed` when it was renamed back to the listed name.
    OkAs {
        found: PathBuf,
        renamed: bool,
    },
    Mismatch,
    Missing,
    /// Only a copy with unreadable parts was saved.
    Damaged,
    Error(String),
}

/// One checksum file's results.
#[derive(Clone, Debug)]
pub struct ListCheck {
    pub list: PathBuf,
    /// Each listed name and what was found; Err when the list couldn't be read.
    pub lines: std::result::Result<Vec<(String, Check)>, String>,
}

/// Checking one show folder.
#[derive(Clone, Debug, Default)]
pub struct ShowCheck {
    pub lists: Vec<ListCheck>,
    /// Audio files no checksum file lists, with what decoding them found
    /// (Ok: a note; Err: the problem).
    pub unlisted: Vec<(PathBuf, std::result::Result<String, String>)>,
}

impl ShowCheck {
    pub fn ok(&self) -> bool {
        self.lists
            .iter()
            .all(|l| l.lines.as_ref().is_ok_and(|v| v.iter().all(|(_, c)| matches!(c, Check::Ok | Check::OkAs { .. }))))
            && self.unlisted.iter().all(|(_, r)| r.is_ok())
    }
    pub fn missing(&self) -> usize {
        self.lists.iter().filter_map(|l| l.lines.as_ref().ok()).flatten().filter(|(_, c)| *c == Check::Missing).count()
    }
}

/// An `.ffp` entry that matches says only that the fingerprint in the
/// FLAC's header is the listed one: a FLAC cut short on the disc keeps
/// its header and still matches. So a FLAC checked only by its `.ffp` is
/// decoded too, which checks every frame and the audio's MD5 against that
/// fingerprint. `None` when that finds nothing wrong (or doesn't apply).
fn audio_check(kind: ChecksumKind, path: &Path) -> Option<Check> {
    if kind != ChecksumKind::Ffp {
        return None;
    }
    match crate::flac::test_file(path) {
        Ok(crate::flac::VerifyOutcome::Ok | crate::flac::VerifyOutcome::NoMd5) => None,
        Ok(_) => Some(Check::Error("its header matches the .ffp, but its audio doesn't".into())),
        Err(e) => Some(Check::Error(format!("its header matches the .ffp, but its audio is damaged: {e}"))),
    }
}

/// A path as a key for "is this file listed": on Windows and macOS, whose
/// file systems normally ignore case, `A.FLAC` and `a.flac` are one file.
fn key(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(any(windows, target_os = "macos")) {
        s.to_lowercase()
    } else {
        s.into_owned()
    }
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() && depth < MAX_DEPTH => files_under(&p, out, depth + 1),
            Ok(t) if t.is_file() => out.push(p),
            _ => {}
        }
    }
}

/// Checks a show folder against the checksum files in it (any subfolder).
/// See the module notes for how names are matched.
pub fn verify_show(folder: &Path, restore_names: bool, cancel: &dyn Fn() -> bool) -> ShowCheck {
    let mut all = Vec::new();
    files_under(folder, &mut all, 0);
    natural_sort_paths(&mut all);
    let lists: Vec<PathBuf> = all.iter().filter(|p| ChecksumKind::from_extension(p).is_some()).cloned().collect();
    let mut out = ShowCheck::default();
    // First pass: what each list names, and which files those are.
    let mut results = Vec::new();
    let mut listed: HashSet<String> = HashSet::new();
    for l in &lists {
        if cancel() {
            return out;
        }
        let r = checksum::verify(l, |_| {});
        if let Ok(lines) = &r {
            for v in lines {
                if v.status != Status::Missing {
                    listed.insert(key(&v.path));
                }
            }
        }
        results.push((l.clone(), r));
    }
    let unlisted_files = |listed: &HashSet<String>| -> Vec<PathBuf> {
        all.iter()
            .filter(|p| {
                !listed.contains(&key(p))
                    && ChecksumKind::from_extension(p).is_none()
                    && !p.to_string_lossy().ends_with(DAMAGED)
                    && p.exists()
            })
            .cloned()
            .collect()
    };
    // Second pass: look for missing files by their checksum among the
    // files no list names. Which files a list of each kind could name is
    // worked out once per kind, not for every missing line (a show with
    // hundreds of files and many missing would otherwise go over the whole
    // folder again for each); a file found since is skipped by `listed`.
    let mut sums: HashMap<(PathBuf, &'static str), Option<String>> = HashMap::new();
    let mut candidates: HashMap<&'static str, Vec<PathBuf>> = HashMap::new();
    for (l, r) in results {
        let kind = ChecksumKind::from_extension(&l).expect("listed by extension");
        let base = l.parent().map(Path::to_path_buf).unwrap_or_default();
        let lines = match r {
            Err(e) => Err(e.to_string()),
            Ok(lines) => {
                let mut v = Vec::new();
                // What the list gives for each name, read once for all its
                // missing lines.
                let mut sums_listed: Option<HashMap<String, String>> = None;
                for line in lines {
                    // Each missing line can mean checksumming many files.
                    if cancel() {
                        return out;
                    }
                    let check = match &line.status {
                        Status::Ok => audio_check(kind, &line.path).unwrap_or(Check::Ok),
                        Status::Mismatch { .. } => Check::Mismatch,
                        Status::Error(e) => Check::Error(e.clone()),
                        Status::Missing => {
                            let expected =
                                sums_listed.get_or_insert_with(|| expected_sums(&l, kind)).get(&line.name).cloned();
                            // Another list of the show may have found this
                            // file under a shortened name and renamed it back
                            // since this list was first read: check it now.
                            let restored = resolve_listed(&base, &line.name).filter(|p| p.is_file());
                            if let (Some(p), Some(want)) = (&restored, &expected) {
                                let check = match checksum::compute(kind, p) {
                                    Ok(s) if s.eq_ignore_ascii_case(want) => audio_check(kind, p).unwrap_or(Check::Ok),
                                    Ok(_) => Check::Mismatch,
                                    Err(e) => Check::Error(e.to_string()),
                                };
                                v.push((line.name, check));
                                continue;
                            }
                            let mut found = None;
                            if let Some(want) = expected {
                                let hits: Vec<PathBuf> = candidates
                                    .entry(kind.extension())
                                    .or_insert_with(|| {
                                        unlisted_files(&listed)
                                            .into_iter()
                                            .filter(|p| could_be_listed(kind, p))
                                            .collect()
                                    })
                                    .iter()
                                    .filter(|p| !listed.contains(&key(p)))
                                    .filter(|p| {
                                        if cancel() {
                                            return false;
                                        }
                                        sums.entry(((*p).clone(), kind.extension()))
                                            .or_insert_with(|| checksum::compute(kind, p).ok())
                                            .as_deref()
                                            .is_some_and(|s| s.eq_ignore_ascii_case(&want))
                                    })
                                    .cloned()
                                    .collect();
                                if hits.len() == 1 {
                                    found = Some(hits[0].clone());
                                }
                            }
                            match found {
                                Some(f) => {
                                    listed.insert(key(&f));
                                    let mut renamed = false;
                                    if restore_names {
                                        if let Some(to) = resolve_listed(&base, &line.name) {
                                            if !to.exists()
                                                && to.starts_with(folder)
                                                && to.parent().is_none_or(|d| fs::create_dir_all(d).is_ok())
                                                && fs::rename(&f, &to).is_ok()
                                            {
                                                renamed = true;
                                                listed.insert(key(&to));
                                            }
                                        }
                                    }
                                    let at = if renamed { resolve_listed(&base, &line.name) } else { None };
                                    let at = at.unwrap_or_else(|| f.clone());
                                    match audio_check(kind, &at) {
                                        Some(bad) => bad,
                                        None => Check::OkAs { found: f, renamed },
                                    }
                                }
                                None if with_suffix(&line.path, DAMAGED).exists() => Check::Damaged,
                                None => Check::Missing,
                            }
                        }
                    };
                    v.push((line.name, check));
                }
                Ok(v)
            }
        };
        out.lists.push(ListCheck { list: l, lines });
    }
    // Audio no list names: decode it, which checks the MD5 stored in FLAC,
    // WavPack and APE files.
    for p in unlisted_files(&listed).into_iter().filter(|p| is_audio(p)) {
        if cancel() {
            break;
        }
        let r = match crate::audio::test_file(&p) {
            Ok(crate::flac::VerifyOutcome::Ok) => Ok("decoded cleanly, stored MD5 matches".to_string()),
            Ok(crate::flac::VerifyOutcome::NoMd5) => Ok("decoded cleanly (no stored MD5 to check)".to_string()),
            Ok(crate::flac::VerifyOutcome::Md5Mismatch) => Err("the audio doesn't match its stored MD5".to_string()),
            // Not damage, but worth knowing: only the lossy part is here.
            Ok(crate::flac::VerifyOutcome::Lossy) => {
                Ok("decoded cleanly, but lossy: a hybrid WavPack without its .wvc correction file".to_string())
            }
            Err(e) => Err(e.to_string()),
        };
        out.unlisted.push((p, r));
    }
    out
}

/// Whether a file a list doesn't name could be one of the files of a
/// checksum list of `kind`. A FLAC whose name the disc shortened to 8.3
/// (`TRACK~1.FLA`) has lost its `.flac`, so FLAC files are also known by
/// their first bytes.
fn could_be_listed(kind: ChecksumKind, p: &Path) -> bool {
    if checksum::applies_to(kind, p) {
        return true;
    }
    if kind != ChecksumKind::Ffp {
        return false;
    }
    let mut head = [0u8; 4];
    File::open(p).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"fLaC"
}

/// The checksum `list` gives for each name it lists (the first, if a name
/// is listed twice). Read with the same 16 MiB cap as [`checksum::verify`],
/// since the list comes from the disc.
fn expected_sums(list: &Path, kind: ChecksumKind) -> HashMap<String, String> {
    let Ok(bytes) = crate::util::read_capped(list, 16 << 20) else { return HashMap::new() };
    let text: String = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    };
    let mut out = HashMap::new();
    for e in checksum::parse(kind, &text) {
        out.entry(e.name).or_insert(e.expected);
    }
    out
}

// ---------------------------------------------------------------- import

/// One show's import.
#[derive(Clone, Debug)]
pub struct ShowImport {
    pub name: String,
    pub folder: PathBuf,
    pub files: Vec<FileCopy>,
    /// None when checking was off or the import was stopped.
    pub check: Option<ShowCheck>,
}

/// The whole import.
#[derive(Clone, Debug)]
pub struct ImportReport {
    pub scan: DiscScan,
    pub shows: Vec<ShowImport>,
    pub stopped: bool,
}

impl ImportReport {
    /// Every file copied whole and every check passed.
    pub fn ok(&self) -> bool {
        !self.stopped
            && self.scan.unreadable.is_empty()
            && self.shows.iter().all(|s| {
                s.files.iter().all(|f| {
                    matches!(
                        f.outcome,
                        CopyOutcome::Copied { .. } | CopyOutcome::AlreadyThere | CopyOutcome::KeptBoth { .. }
                    )
                }) && s.check.as_ref().is_none_or(|c| c.ok())
            })
    }

    /// The report as text, a line per finding. Problem lines start with
    /// FAILED, DAMAGED, MISMATCH or MISSING.
    pub fn text(&self) -> String {
        report_text(self)
    }
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn rel_name(p: &Path, base: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).display().to_string()
}

fn ranges_text(bad: &[(u64, u64)]) -> String {
    let shown: Vec<String> = bad.iter().take(4).map(|(a, b)| format!("{a}-{}", b - 1)).collect();
    let more = if bad.len() > 4 { format!(" and {} more", bad.len() - 4) } else { String::new() };
    format!("bytes {}{more}", shown.join(", "))
}

fn report_text(r: &ImportReport) -> String {
    let mut t = String::new();
    let mut line = |s: String| {
        t.push_str(&s);
        t.push('\n');
    };
    for (p, why) in &r.scan.unreadable {
        line(format!("FAILED     {}: folder can't be read ({why}); its files weren't copied", p.display()));
    }
    let mut missing = 0;
    for s in &r.shows {
        line(format!("Show {}  ->  {}", s.name, s.folder.display()));
        let mut copied = 0;
        for f in &s.files {
            let name = rel_name(&f.dest, &s.folder);
            match &f.outcome {
                CopyOutcome::Copied { recovered } => {
                    copied += 1;
                    if *recovered > 0 {
                        line(format!(
                            "RECOVERED  {name}: {} read only on a retry",
                            plural(*recovered as usize, "sector")
                        ));
                    }
                }
                CopyOutcome::AlreadyThere => line(format!("SAME       {name}: already in the folder, identical")),
                CopyOutcome::KeptBoth { as_name, .. } => line(format!(
                    "KEPT BOTH  {name}: a different file of that name was already there; this one is {}",
                    rel_name(as_name, &s.folder)
                )),
                CopyOutcome::Damaged { saved_as, bad } => {
                    let bytes: u64 = bad.iter().map(|(a, b)| b - a).sum();
                    line(format!(
                        "DAMAGED    {name}: {} unreadable ({}), filled with silence/zeros; saved as {}",
                        plural(bytes.div_ceil(SECTOR as u64) as usize, "sector"),
                        ranges_text(bad),
                        rel_name(saved_as, &s.folder)
                    ));
                }
                CopyOutcome::Failed(why) => line(format!("FAILED     {name}: {why}")),
                CopyOutcome::Stopped => line(format!("STOPPED    {name}: not copied")),
            }
        }
        line(format!("Copied {} of {}", copied, plural(s.files.len(), "file")));
        let Some(c) = &s.check else { continue };
        if c.lists.is_empty() {
            line("No checksum files came with this show: its audio is checked by decoding it.".into());
        }
        for l in &c.lists {
            line(format!("Checking {}", rel_name(&l.list, &s.folder)));
            match &l.lines {
                Err(e) => line(format!("FAILED     {e}")),
                Ok(v) => {
                    for (name, check) in v {
                        line(match check {
                            Check::Ok => format!("OK         {name}"),
                            Check::OkAs { found, renamed: true } => {
                                format!("OK         {name} (found as {}; renamed back)", rel_name(found, &s.folder))
                            }
                            Check::OkAs { found, renamed: false } => {
                                format!("OK         {name} (found as {})", rel_name(found, &s.folder))
                            }
                            Check::Mismatch => format!("MISMATCH   {name}: damaged, or a different version"),
                            Check::Missing => {
                                missing += 1;
                                format!("MISSING    {name}")
                            }
                            Check::Damaged => format!("DAMAGED    {name}: only a copy with unreadable parts"),
                            Check::Error(e) => format!("FAILED     {name}: {e}"),
                        });
                    }
                }
            }
        }
        for (p, res) in &c.unlisted {
            let name = rel_name(p, &s.folder);
            line(match res {
                Ok(note) => format!("NOT LISTED {name}: {note}"),
                Err(e) => format!("FAILED     {name} (not listed): {e}"),
            });
        }
    }
    if missing > 0 {
        line(
            "Files are missing. If the show spans several discs, import each disc into the same folder; \
             the checks are made again each time."
                .into(),
        );
    }
    if r.stopped {
        line("Stopped.".into());
    }
    t
}

/// Imports the shows of the disc at `root` into `opts.dest`, reading
/// through `disc`.
pub fn import(
    disc: &dyn Disc,
    root: &Path,
    opts: &ImportOptions,
    progress: &mut dyn FnMut(Progress),
    cancel: &dyn Fn() -> bool,
) -> Result<ImportReport> {
    let mut scan = scan(root)?;
    if !opts.only.is_empty() {
        scan.shows.retain(|s| opts.only.iter().any(|o| o == &s.name));
        if scan.shows.is_empty() {
            return Err(Error::msg("none of the chosen shows are on this disc"));
        }
    }
    if scan.shows.is_empty() {
        return Err(Error::msg(format!("{}: no files to import", root.display())));
    }
    fs::create_dir_all(&opts.dest).map_err(|e| Error::msg(format!("{}: {e}", opts.dest.display())))?;
    let dest = fs::canonicalize(&opts.dest).unwrap_or_else(|_| opts.dest.clone());
    if let Ok(r) = fs::canonicalize(root) {
        if dest.starts_with(&r) {
            return Err(Error::msg("the destination can't be on the disc being imported"));
        }
    }
    let total = scan.bytes();
    if let Some(free) = free_space(&dest) {
        // Room for the copies, with a little to spare.
        if free < total + total / 100 {
            return Err(Error::msg(format!(
                "not enough space in {}: the shows need {} MB, {} MB is free",
                dest.display(),
                total.div_ceil(1 << 20),
                free >> 20
            )));
        }
    }
    for (from, to) in &scan.renamed {
        progress(Progress::Note(format!("Renamed for this computer: {} -> {}", from.display(), to.display())));
    }
    let mut shows = Vec::new();
    let mut before = 0u64;
    let mut stopped = false;
    for s in &scan.shows {
        progress(Progress::Show(s.name.clone()));
        let folder = dest.join(&s.name);
        let mut files = Vec::new();
        for (src, rel) in &s.files {
            let to = folder.join(rel);
            if stopped || cancel() {
                stopped = true;
                files.push(FileCopy { source: src.clone(), dest: to, outcome: CopyOutcome::Stopped });
                continue;
            }
            let size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
            let outcome =
                copy_file(disc, src, &to, opts, &mut |d| progress(Progress::Bytes(before + d, total)), cancel);
            before += size;
            progress(Progress::Bytes(before, total));
            match &outcome {
                CopyOutcome::Damaged { .. } => {
                    progress(Progress::Note(format!("DAMAGED    {}: parts can't be read", rel.display())))
                }
                CopyOutcome::Failed(why) => progress(Progress::Note(format!("FAILED     {}: {why}", rel.display()))),
                CopyOutcome::Stopped => stopped = true,
                _ => {}
            }
            files.push(FileCopy { source: src.clone(), dest: to, outcome });
        }
        let check = (opts.verify && !stopped).then(|| {
            progress(Progress::Note(format!("Checking {}...", s.name)));
            verify_show(&folder, opts.restore_names, cancel)
        });
        // A check stopped part way has only some of its findings: the
        // import was stopped, not passed.
        let check = if check.is_some() && cancel() {
            stopped = true;
            None
        } else {
            check
        };
        shows.push(ShowImport { name: s.name.clone(), folder, files, check });
    }
    Ok(ImportReport { scan, shows, stopped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// A disc where some sectors of some files fail: always (bad), or the
    /// first `n` times they are read (weak).
    #[derive(Default)]
    struct FlakyDisc {
        bad: HashMap<String, Vec<u64>>,
        weak: HashMap<String, (Vec<u64>, u32)>,
        reads: std::rc::Rc<RefCell<HashMap<(String, u64), u32>>>,
    }

    struct FlakyFile {
        f: File,
        name: String,
        bad: Vec<u64>,
        weak: (Vec<u64>, u32),
        reads: std::rc::Rc<RefCell<HashMap<(String, u64), u32>>>,
    }

    impl ReadAt for FlakyFile {
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let first = offset / SECTOR as u64;
            let last = (offset + buf.len() as u64).saturating_sub(1) / SECTOR as u64;
            for s in first..=last {
                if self.bad.contains(&s) {
                    return Err(io::Error::other("I/O error"));
                }
                if self.weak.0.contains(&s) {
                    let mut r = self.reads.borrow_mut();
                    let n = r.entry((self.name.clone(), s)).or_default();
                    *n += 1;
                    if *n <= self.weak.1 {
                        return Err(io::Error::other("I/O error"));
                    }
                }
            }
            self.f.read_at(offset, buf)
        }
    }

    impl Disc for FlakyDisc {
        fn open(&self, path: &Path) -> io::Result<Box<dyn ReadAt>> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            Ok(Box::new(FlakyFile {
                f: File::open(path)?,
                bad: self.bad.get(&name).cloned().unwrap_or_default(),
                weak: self.weak.get(&name).cloned().unwrap_or_default(),
                reads: self.reads.clone(),
                name,
            }))
        }
    }

    fn put(p: &Path, bytes: &[u8]) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    fn data(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    fn md5_hex(b: &[u8]) -> String {
        crate::util::hex(&Md5::digest(b))
    }

    /// A show folder with `.shn`-named files and an `.md5` (the whole-file
    /// check needs no real audio).
    fn show(dir: &Path, files: &[(&str, Vec<u8>)], list_name: &str, listed_as: &[&str]) {
        let mut md5 = String::new();
        for ((name, bytes), listed) in files.iter().zip(listed_as) {
            put(&dir.join(name), bytes);
            md5.push_str(&format!("{} *{listed}\n", md5_hex(bytes)));
        }
        put(&dir.join(list_name), md5.as_bytes());
    }

    fn opts(dest: &Path) -> ImportOptions {
        ImportOptions { dest: dest.to_path_buf(), retries: 2, ..Default::default() }
    }

    fn run(disc: &dyn Disc, root: &Path, o: &ImportOptions) -> ImportReport {
        import(disc, root, o, &mut |_| {}, &|| false).unwrap()
    }

    /// A FLAC cut short keeps its header, so its `.ffp` line still matches:
    /// the check decodes it too, and finds the damage (review TB-06). A
    /// FLAC whose tags alone changed still passes.
    #[test]
    fn a_flac_cut_short_fails_though_its_ffp_matches() {
        use crate::audio::PcmWrite;
        let t = tempfile::tempdir().unwrap();
        let show = t.path().join("show");
        fs::create_dir_all(&show).unwrap();
        let wav = t.path().join("src.wav");
        let mut w = crate::wav::WavWriter::create(&wav, crate::PcmFormat::CD).unwrap();
        w.write(&data(2352 * 300, 9)).unwrap();
        Box::new(w).finish().unwrap();
        let spec = crate::ops::OutputSpec { format: crate::OutputFormat::Flac, ..Default::default() };
        for name in ["t01.flac", "t02.flac"] {
            crate::ops::convert(&wav, &show.join(name), &spec).unwrap();
        }
        let files = [show.join("t01.flac"), show.join("t02.flac")];
        let ffp = show.join("show.ffp");
        fs::write(&ffp, checksum::create(ChecksumKind::Ffp, &files, &ffp, |_| {}).unwrap()).unwrap();
        // t01 loses its last 512 bytes; t02 gets a new title.
        let len = fs::metadata(&files[0]).unwrap().len();
        fs::OpenOptions::new().write(true).open(&files[0]).unwrap().set_len(len - 512).unwrap();
        let tags = crate::tags::TagSet { title: Some("New title".into()), ..Default::default() };
        crate::tags::write(&files[1], &tags, crate::tags::WriteMode::Merge).unwrap();
        let c = verify_show(&show, false, &|| false);
        assert!(!c.ok());
        let lines = c.lists[0].lines.as_ref().unwrap();
        assert!(matches!(&lines[0], (n, Check::Error(e)) if n == "t01.flac" && e.contains("damaged")), "{lines:?}");
        assert_eq!(lines[1], ("t02.flac".to_string(), Check::Ok));
    }

    #[test]
    fn copies_and_checks_a_disc_of_several_shows() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("DISC");
        let a = [("d1t01.shn", data(10_000, 1)), ("d1t02.shn", data(7_000, 2))];
        show(&disc.join("gd77-05-08.sbd"), &a, "gd77-05-08.md5", &["d1t01.shn", "d1t02.shn"]);
        let b = [("t01.shn", data(5_000, 3))];
        show(&disc.join("ph95-12-31"), &b, "ph95.md5", &["t01.shn"]);
        put(&disc.join("README.TXT"), b"burned by me");
        put(&disc.join(".DS_Store"), b"x");
        put(&disc.join("ph95-12-31/._t01.shn"), b"x");
        let s = scan(&disc).unwrap();
        assert_eq!(
            s.shows.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["gd77-05-08.sbd", "ph95-12-31", "DISC"]
        );
        assert_eq!(s.skipped.len(), 2);
        let dest = t.path().join("out");
        let r = run(&RealDisc, &disc, &opts(&dest));
        assert!(r.ok(), "{}", r.text());
        assert_eq!(fs::read(dest.join("gd77-05-08.sbd/d1t02.shn")).unwrap(), a[1].1);
        assert!(dest.join("DISC/README.TXT").exists());
        assert!(!dest.join("ph95-12-31/._t01.shn").exists());
        assert!(r.text().contains("OK         d1t01.shn"), "{}", r.text());
        // No temporary files are left.
        let mut all = Vec::new();
        files_under(&dest, &mut all, 0);
        assert!(all.iter().all(|p| !p.to_string_lossy().ends_with(PART)));
    }

    #[test]
    fn one_show_folder_keeps_the_extras_and_a_show_at_the_top_is_the_disc() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("GD77_05_08");
        show(&disc.join("gd77-05-08"), &[("t01.shn", data(3000, 1))], "x.md5", &["t01.shn"]);
        put(&disc.join("info.txt"), b"lineage");
        let s = scan(&disc).unwrap();
        assert_eq!(s.shows.len(), 1);
        assert!(s.shows[0].files.iter().any(|(_, r)| r == Path::new("info.txt")));

        let disc2 = t.path().join("SHOW2");
        show(&disc2, &[("t01.shn", data(3000, 1))], "x.md5", &["t01.shn"]);
        put(&disc2.join("art/cover.jpg"), b"jpg");
        let s = scan(&disc2).unwrap();
        assert_eq!(s.shows.len(), 1);
        assert_eq!(s.shows[0].name, "SHOW2");
        assert!(s.shows[0].files.iter().any(|(_, r)| r == Path::new("art/cover.jpg")));
    }

    #[test]
    fn retries_weak_sectors_and_reports_bad_ones_without_a_good_name() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("DISC");
        let good = data(SECTOR * 300 + 100, 7);
        let weak = data(SECTOR * 20, 9);
        show(&disc, &[("bad.shn", good.clone()), ("weak.shn", weak.clone())], "s.md5", &["bad.shn", "weak.shn"]);
        let mut fd = FlakyDisc::default();
        // Sectors 5 and 6 and the last (short) sector never read.
        fd.bad.insert("bad.shn".into(), vec![5, 6, 300]);
        // Sector 3 reads on the second try.
        fd.weak.insert("weak.shn".into(), (vec![3], 2));
        let dest = t.path().join("out");
        let r = run(&fd, &disc, &opts(&dest));
        assert!(!r.ok());
        let f = &r.shows[0].files;
        let bad = f.iter().find(|f| f.dest.ends_with("bad.shn")).unwrap();
        let CopyOutcome::Damaged { saved_as, bad: ranges } = &bad.outcome else { panic!("{:?}", bad.outcome) };
        assert_eq!(ranges, &vec![(5 * 2048, 7 * 2048), (300 * 2048, 300 * 2048 + 100)]);
        assert!(saved_as.ends_with("bad.shn.damaged"));
        assert!(!dest.join("DISC/bad.shn").exists(), "a damaged file never gets the real name");
        let saved = fs::read(saved_as).unwrap();
        assert_eq!(saved.len(), good.len());
        assert_eq!(&saved[..5 * 2048], &good[..5 * 2048]);
        assert!(saved[5 * 2048..7 * 2048].iter().all(|&b| b == 0));
        assert_eq!(&saved[7 * 2048..300 * 2048], &good[7 * 2048..300 * 2048]);
        let w = f.iter().find(|f| f.dest.ends_with("weak.shn")).unwrap();
        assert!(matches!(w.outcome, CopyOutcome::Copied { recovered } if recovered >= 1), "{:?}", w.outcome);
        assert_eq!(fs::read(dest.join("DISC/weak.shn")).unwrap(), weak);
        let text = r.text();
        assert!(text.contains("DAMAGED    bad.shn: 3 sectors unreadable"), "{text}");
        assert!(text.contains("DAMAGED    bad.shn: only a copy"), "{text}");
        assert!(text.contains("OK         weak.shn"), "{text}");
    }

    #[test]
    fn gives_up_on_a_file_after_too_many_bad_sectors() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("D");
        put(&disc.join("a.flac"), &data(SECTOR * 400, 1));
        let mut fd = FlakyDisc::default();
        fd.bad.insert("a.flac".into(), (10..20).collect());
        let o = ImportOptions { max_bad_sectors: 3, ..opts(&t.path().join("out")) };
        let r = run(&fd, &disc, &o);
        let CopyOutcome::Damaged { bad, .. } = &r.shows[0].files[0].outcome else { panic!() };
        // Sectors 10.. are given up on to the end of the file.
        assert_eq!(bad, &vec![(10 * 2048, 400 * 2048)]);
    }

    #[test]
    fn matches_names_case_insensitively_and_finds_shortened_names_by_checksum() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("D");
        let a = data(4000, 1);
        let b = data(5000, 2);
        let c = data(6000, 3);
        // An old Windows burn: the list says upper case, the disc has lower
        // case; and an ISO 9660 disc shortened one name to 8.3 with a version.
        show(
            &disc.join("show"),
            // (Not GD77D1~2: on Windows that is the short name the system
            // itself gives gd77d1t03.shn, so it would be kept beside it.)
            &[("gd77d1t01.shn", a), ("GD1977~1.SHN;1", b), ("gd77d1t03.shn", c)],
            "show.md5",
            &["GD77D1T01.SHN", "gd1977-05-08d1t02.shn", "gd77d1t03.shn"],
        );
        put(&disc.join("show/bonus.shn"), b"not really audio");
        let dest = t.path().join("out");
        let r = run(&RealDisc, &disc, &opts(&dest));
        let text = r.text();
        assert!(text.contains("OK         GD77D1T01.SHN\n"), "{text}");
        assert!(text.contains("OK         gd1977-05-08d1t02.shn (found as GD1977~1.SHN; renamed back)"), "{text}");
        assert!(dest.join("show/gd1977-05-08d1t02.shn").exists());
        assert!(text.contains("bonus.shn (not listed)"), "{text}");
        assert!(text.contains("Renamed") || r.scan.renamed.len() == 1);
    }

    /// A file found under another name for one missing line isn't offered
    /// again for the next one, even when that line lists the same audio.
    #[test]
    fn a_file_found_for_one_missing_line_is_not_found_again() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("D");
        let a = data(4000, 1);
        show(&disc.join("show"), &[("SHOW~1.SHN", a.clone())], "show.md5", &["show-a.shn"]);
        // A second line for the same audio, whose file isn't on the disc.
        let mut list = fs::read_to_string(disc.join("show/show.md5")).unwrap();
        list.push_str(&format!("{} *show-b.shn\n", md5_hex(&a)));
        put(&disc.join("show/show.md5"), list.as_bytes());
        let dest = t.path().join("out");
        let text = run(&RealDisc, &disc, &opts(&dest)).text();
        assert!(text.contains("OK         show-a.shn (found as SHOW~1.SHN; renamed back)"), "{text}");
        assert!(text.contains("MISSING    show-b.shn"), "{text}");
        assert!(dest.join("show/show-a.shn").exists() && !dest.join("show/show-b.shn").exists());
    }

    #[test]
    fn free_name_gives_up_instead_of_panicking() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("x.shn");
        assert_eq!(free_name(&p), Some(t.path().join("x (2).shn")));
        fs::write(&p, b"").unwrap();
        for i in 2..=MAX_COPIES {
            fs::write(t.path().join(format!("x ({i}).shn")), b"").unwrap();
        }
        assert_eq!(free_name(&p), None);
    }

    /// A CD-R of FLACs read back with ISO 9660 8.3 names: `.flac` became
    /// `.FLA`. An `.ffp` alone finds them by their audio's MD5, and with an
    /// `.md5` too, whichever list renames them first, the other still
    /// checks them under their restored names.
    #[test]
    fn finds_flacs_whose_names_lost_their_extension() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        let mut names = Vec::new();
        for i in 1..=2u8 {
            let p = src.join(format!("tb24d1t0{i}.flac"));
            fs::create_dir_all(&src).unwrap();
            let spec = crate::ops::OutputSpec { format: crate::OutputFormat::Flac, ..Default::default() };
            crate::ops::write_audio(&p, &spec, crate::PcmFormat::CD, None, |w| w.write(&data(2352 * 20, i))).unwrap();
            names.push(p);
        }
        for (lists, disc_name) in [(&["ffp"][..], "ffp-only"), (&["ffp", "md5"][..], "both")] {
            let disc = t.path().join(disc_name);
            let show = disc.join("TB24");
            for (i, p) in names.iter().enumerate() {
                put(&show.join(format!("TB24D1~{}.FLA", i + 1)), &fs::read(p).unwrap());
            }
            for ext in lists {
                let kind = ChecksumKind::from_extension(Path::new(&format!("x.{ext}"))).unwrap();
                let text = checksum::create(kind, &names, &src.join(format!("tb24.{ext}")), |_| {}).unwrap();
                put(&show.join(format!("TB24.{}", ext.to_uppercase())), text.as_bytes());
            }
            let dest = t.path().join(format!("out-{disc_name}"));
            let r = run(&RealDisc, &disc, &opts(&dest));
            let text = r.text();
            assert!(r.shows[0].check.as_ref().unwrap().ok(), "{disc_name}: {text}");
            assert!(!text.contains("MISSING"), "{disc_name}: {text}");
            let show = dest.join(disc_name).join("TB24");
            assert!(show.join("tb24d1t01.flac").exists() && show.join("tb24d1t02.flac").exists(), "{text}");
        }
    }

    #[test]
    fn multi_disc_sets_merge_into_one_folder() {
        let t = tempfile::tempdir().unwrap();
        let d1 = t.path().join("disc1");
        let d2 = t.path().join("disc2");
        let t1 = data(3000, 1);
        let t2 = data(3000, 2);
        // Disc 1 has the full list, each disc an info file of the same name
        // but different text.
        let list = format!("{} *d1t01.shn\n{} *d2t01.shn\n", md5_hex(&t1), md5_hex(&t2));
        put(&d1.join("show/d1t01.shn"), &t1);
        put(&d1.join("show/show.md5"), list.as_bytes());
        put(&d1.join("show/info.txt"), b"disc one");
        put(&d2.join("show/d2t01.shn"), &t2);
        put(&d2.join("show/info.txt"), b"disc two");
        let dest = t.path().join("out");
        let r1 = run(&RealDisc, &d1, &opts(&dest));
        assert!(r1.text().contains("MISSING    d2t01.shn"), "{}", r1.text());
        assert!(r1.text().contains("import each disc into the same folder"));
        let r2 = run(&RealDisc, &d2, &opts(&dest));
        assert!(r2.ok(), "{}", r2.text());
        assert!(r2.text().contains("OK         d2t01.shn"));
        assert_eq!(fs::read(dest.join("show/info (2).txt")).unwrap(), b"disc two");
        // Importing a disc again changes nothing.
        let r3 = run(&RealDisc, &d2, &opts(&dest));
        assert!(r3.text().contains("SAME       d2t01.shn"), "{}", r3.text());
        assert!(!dest.join("show/d2t01 (2).shn").exists());
    }

    #[test]
    fn reports_mismatches() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("D");
        put(&disc.join("s/a.shn"), b"audio");
        put(&disc.join("s/a.md5"), format!("{} *a.shn\n", md5_hex(b"other")).as_bytes());
        let r = run(&RealDisc, &disc, &opts(&t.path().join("out")));
        assert!(!r.ok());
        assert!(r.text().contains("MISMATCH   a.shn"), "{}", r.text());
    }

    #[test]
    fn stops_cleanly() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("D");
        put(&disc.join("s/a.shn"), &data(BLOCK * 3, 1));
        let dest = t.path().join("out");
        let r = import(&RealDisc, &disc, &opts(&dest), &mut |_| {}, &|| true).unwrap();
        assert!(r.stopped && !r.ok());
        assert!(!dest.join("s/a.shn").exists());
        assert!(!dest.join("s/a.shn.taperbench-part").exists());
    }

    /// Stopping while the check looks for missing files stops it there,
    /// and the import counts as stopped, not passed.
    #[test]
    fn stopping_during_the_check_stops_it() {
        let t = tempfile::tempdir().unwrap();
        let disc = t.path().join("D");
        let a = data(4000, 1);
        // Three lines whose files aren't there, and a file to try for them.
        show(&disc.join("show"), &[("x.shn", a)], "show.md5", &["a.shn"]);
        let mut list = fs::read_to_string(disc.join("show/show.md5")).unwrap();
        list.push_str(&format!("{} *b.shn\n{} *c.shn\n", md5_hex(b"b"), md5_hex(b"c")));
        put(&disc.join("show/show.md5"), list.as_bytes());
        let dest = t.path().join("out");
        // Not stopped while copying, nor for the check's first pass (one
        // call per list); stopped from its second pass on.
        let checking = std::cell::Cell::new(false);
        let calls = std::cell::Cell::new(0);
        let cancel = || {
            if checking.get() {
                calls.set(calls.get() + 1);
            }
            calls.get() > 1
        };
        let mut progress = |p: Progress| {
            if matches!(&p, Progress::Note(n) if n.starts_with("Checking")) {
                checking.set(true);
            }
        };
        let r = import(&RealDisc, &disc, &opts(&dest), &mut progress, &cancel).unwrap();
        assert!(dest.join("show/x.shn").exists() && dest.join("show/show.md5").exists());
        assert!(r.stopped && !r.ok());
        assert!(r.shows[0].check.is_none());
        // Without stopping, the same show finds a.shn as x.shn.
        let again = t.path().join("again");
        let text = run(&RealDisc, &disc, &opts(&again)).text();
        assert!(text.contains("OK         a.shn (found as x.shn; renamed back)"), "{text}");
        assert!(text.contains("MISSING    b.shn") && text.contains("MISSING    c.shn"), "{text}");
    }

    #[test]
    fn refuses_a_destination_on_the_disc() {
        let t = tempfile::tempdir().unwrap();
        put(&t.path().join("s/a.shn"), b"x");
        assert!(import(&RealDisc, t.path(), &opts(&t.path().join("in")), &mut |_| {}, &|| false).is_err());
    }

    #[test]
    fn cleans_disc_names() {
        assert_eq!(clean_name("TRACK01.FLA;1"), "TRACK01.FLA");
        assert_eq!(clean_name("README."), "README");
        assert_eq!(clean_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(clean_name("x;y"), "x;y");
        assert_eq!(clean_name("..."), "_");
    }

    #[test]
    fn finds_mounted_discs() {
        let linux = "/dev/sda1 / ext4 rw 0 0\n/dev/sr0 /media/me/GD\\04077 iso9660 ro 0 0\n/dev/sr1 /run/media/x/BD udf ro 0 0\n";
        assert_eq!(parse_linux_mounts(linux), [PathBuf::from("/media/me/GD 77"), PathBuf::from("/run/media/x/BD")]);
        let mac = "/dev/disk1s1 on / (apfs, local, journaled)\n/dev/disk4 on /Volumes/GD 77 (cd9660, local, nodev, nosuid, read-only)\n/dev/disk5s1 on /Volumes/DVD (udf, local)\n";
        assert_eq!(parse_mac_mounts(mac), [PathBuf::from("/Volumes/GD 77"), PathBuf::from("/Volumes/DVD")]);
    }
}
