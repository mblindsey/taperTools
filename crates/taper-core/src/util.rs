//! Small helpers shared by the operations.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::error::{Error, IoContext, Result};

/// Lowercase hexadecimal, as checksum files write digests.
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Compare strings the way Finder and Explorer sort file names:
/// digit runs compare by value, everything else case-insensitively.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let ta = na.trim_start_matches('0');
                let tb = nb.trim_start_matches('0');
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// The environment variable `TAPERBENCH_<name>`, or, when it isn't set,
/// `TAPERTOOLS_<name>`: the app was called TaperTools up to 0.1.21, and
/// settings made under that name keep working.
pub fn env_var_os(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(format!("TAPERBENCH_{name}")).or_else(|| std::env::var_os(format!("TAPERTOOLS_{name}")))
}

/// The user's Music folder (where CD rips go by default), or the home folder.
pub fn music_dir() -> Option<PathBuf> {
    dirs::audio_dir().or_else(dirs::home_dir)
}

/// The Windows folder (`%SystemRoot%`, usually `C:\Windows`), for running
/// Windows' own programs by their full path. Run by name, Windows looks in
/// TaperBench's own folder first (often Downloads), where a stray program of
/// the same name could be waiting.
pub fn windows_dir() -> PathBuf {
    let root = std::env::var_os("SystemRoot").filter(|r| Path::new(r).is_absolute());
    root.map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
}

/// Sort paths in natural order (`t2` before `t10`), case-insensitively.
pub fn natural_sort_paths(v: &mut [PathBuf]) {
    v.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
}

/// Expand directories into the files inside them whose extension is in `exts`
/// (case-insensitive), sorted naturally. Plain files are kept as given.
pub fn expand_inputs(inputs: &[PathBuf], exts: &[&str], recursive: bool) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for p in inputs {
        if p.is_dir() {
            let mut found = Vec::new();
            collect_dir(p, exts, recursive, &mut found)?;
            natural_sort_paths(&mut found);
            out.extend(found);
        } else {
            out.push(p.clone());
        }
    }
    Ok(out)
}

fn collect_dir(dir: &Path, exts: &[&str], recursive: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    for e in std::fs::read_dir(dir).at(dir)? {
        let p = e.at(dir)?.path();
        if p.is_dir() {
            if recursive {
                collect_dir(&p, exts, recursive, out)?;
            }
        } else if has_ext(&p, exts) {
            out.push(p);
        }
    }
    Ok(())
}

/// Whether `a` and `b` name the same existing file or folder. On the
/// case-insensitive volumes macOS and Windows use by default,
/// `GD77-05-08D1T01.flac` and `gd77-05-08d1t01.flac` are one file, so a
/// rename that only changes case isn't a collision.
pub fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
    }
    // Windows: canonicalize gives the name as stored, whatever case was asked.
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// True when `p`'s extension is one of `exts` (case-insensitive, without dots).
pub fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e))).unwrap_or(false)
}

/// Read a whole file that should be small (a cue sheet, torrent, project,
/// checksum list, picture), refusing one over `max` bytes: these often come
/// from someone else, and a huge one would only use up memory.
pub fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let f = std::fs::File::open(path).at(path)?;
    let mut bytes = Vec::new();
    f.take(max + 1).read_to_end(&mut bytes).at(path)?;
    if bytes.len() as u64 > max {
        return Err(Error::format(path, format!("too large (over {} MiB) for this kind of file", max >> 20)));
    }
    Ok(bytes)
}

/// [`read_capped`] as UTF-8 text.
pub fn read_text_capped(path: &Path, max: u64) -> Result<String> {
    String::from_utf8(read_capped(path, max)?).map_err(|_| Error::format(path, "not UTF-8 text"))
}

/// Reserve a new, empty temporary file next to `dest`.
///
/// The name is hidden and random (`.NAME.<16 hex digits>.taper-tmp`), so
/// nobody can tell it in advance, and the file is created exclusively: an
/// existing file or link of that name (a leftover, or one planted to point
/// elsewhere) is never opened or followed, so writing the temporary file
/// can't truncate some other file, and two writers never share one.
///
/// The folder is opened once, here, and kept open, and so is the new file
/// (see [`TempFile`]).
pub fn reserve_temp(dest: &Path) -> Result<TempFile> {
    reserve_temp_as(dest, false, None)
}

/// [`reserve_temp`] for a file that will hold secrets (API keys): on macOS
/// and Linux it is created readable by this user only (mode 600), so it is
/// never readable by others, even empty. (On Windows, files in the per-user
/// folders it's used in are private to the user already.)
pub fn reserve_temp_private(dest: &Path) -> Result<TempFile> {
    reserve_temp_as(dest, true, None)
}

/// `dir`, when given, is the already open folder `dest` is in.
fn reserve_temp_as(dest: &Path, private: bool, dir: Option<Arc<FolderHandle>>) -> Result<TempFile> {
    let name = dest.file_name().ok_or_else(|| Error::msg(format!("bad output path {}", dest.display())))?;
    let dir = match dir {
        Some(d) => d,
        None => {
            let folder = folder_of(dest);
            Arc::new(FolderHandle::open(folder).at(folder)?)
        }
    };
    for _ in 0..100 {
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(name);
        tmp_name.push(format!(".{:016x}.taper-tmp", random_u64()));
        let tmp = dest.with_file_name(&tmp_name);
        match dir.create_new(&tmp_name, if private { 0o600 } else { 0o666 }) {
            Ok(file) => {
                let writer = reopen_path(&file).unwrap_or_else(|| tmp.clone());
                return Ok(TempFile {
                    path: tmp,
                    writer,
                    name: tmp_name,
                    dir,
                    file: Some(file),
                    path_used: AtomicBool::new(false),
                    published: false,
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io { path: tmp, source: e }),
        }
    }
    Err(Error::msg(format!("couldn't make a temporary file next to {}", dest.display())))
}

/// 64 bits nobody can guess: std's hasher keys come from the system's
/// random source (once per thread, then stepped), and SipHash hides them.
fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::AtomicU64;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    h.finish()
}

/// On Linux, `/proc/self/fd/N` for the open `file`: opening that path opens
/// the file itself, whatever happened to the folder it's in meanwhile. Only
/// when it is checked to lead there (`/proc` can be missing). Elsewhere,
/// `None`.
fn reopen_path(file: &std::fs::File) -> Option<PathBuf> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;
        let p = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        let (a, b) = (file.metadata().ok()?, std::fs::metadata(&p).ok()?);
        ((a.dev(), a.ino()) == (b.dev(), b.ino())).then_some(p)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = file;
        None
    }
}

/// The folder `path` is in, as a path that can be opened ("." for a bare
/// file name).
fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// Creates a new, empty file in `dir` named `<prefix><unique><suffix>`,
/// open for reading and writing. It is always a file this call made: it is
/// created exclusively, so neither an existing file nor a link someone left
/// in a shared temporary folder (`/tmp`) is ever opened, and on macOS and
/// Linux only this user can read it.
pub fn create_exclusive(dir: &Path, prefix: &str, suffix: &str) -> Result<(PathBuf, std::fs::File)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // Not guessable in advance, so another user can't fill the names first.
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    for _ in 0..100 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tag = seed.wrapping_add(n).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
        let path = dir.join(format!("{prefix}{}-{tag:016x}{suffix}", std::process::id()));
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io { path, source: e }),
        }
    }
    Err(Error::msg(format!("couldn't make a temporary file in {}", dir.display())))
}

/// A temporary file made by [`reserve_temp`] beside the file it will
/// become, held open, with the folder it was made in, until it's published.
///
/// Write it through [`file`](TempFile::file) where you can. Writers that
/// need a path (the audio encoders open, reopen and read back their output
/// by path) get [`path`](TempFile::path):
///
/// - Linux: `/proc/self/fd/N`, which opens the very file held open here, so
///   a folder on the way that's swapped while they write (for a link to a
///   folder holding a link at the temporary name, say, by another user or
///   by the server of a network share) can't redirect them.
/// - macOS and Windows (and Linux without `/proc`): the file's own path. A
///   swap can then redirect a writer; the random name means no link can be
///   waiting for it, and [`publish`] refuses a file whose path no longer
///   leads to it, or that was handed out by path and is still empty (its
///   writes went elsewhere: every encoder writes at least a header).
///
/// Everything else goes through the folder handle and the open file:
///
/// - macOS and Linux: the file is created in the open folder (`openat`
///   with `O_EXCL | O_NOFOLLOW`); [`publish`] checks (`fstat`, `fstatat`)
///   that the name in that folder is still the open file, flushes the open
///   file, moves it (`renameat`, `renameat2`, `renameatx_np`, `linkat`) and
///   flushes the folder, all relative to the same handle. A folder this
///   user may write in but not read (a drop folder, mode 300) is opened
///   for lookups only (`O_PATH` on Linux, `O_SEARCH` on macOS), and its
///   flush is skipped; if even that fails, names are looked up by path as
///   before.
/// - Windows has no `openat` in the standard library, and its native
///   equivalent (`NtCreateFile` relative to a folder handle) is not used:
///   the folder's final path (links resolved) is recorded when the file is
///   made, and [`publish`] refuses if the file's final path is no longer in
///   that folder. Where the final path can't be had (some RAM disks,
///   VirtualBox shared folders, some network redirectors), that check is
///   skipped.
///
/// Dropped without being published (an error, or a panic), the file is
/// removed.
pub struct TempFile {
    /// Its own path, beside the file it will become.
    path: PathBuf,
    /// What [`TempFile::path`] gives writers.
    writer: PathBuf,
    name: std::ffi::OsString,
    dir: Arc<FolderHandle>,
    /// Open for reading and writing until it is published or dropped.
    file: Option<std::fs::File>,
    /// [`TempFile::path`] was handed out.
    path_used: AtomicBool,
    published: bool,
}

impl TempFile {
    /// The path writers that can't use [`file`](TempFile::file) write the
    /// file at (see above: on Linux, `/proc/self/fd/N`). Name the file in
    /// messages by [`location`](TempFile::location), or pass errors through
    /// [`relabel`](TempFile::relabel).
    pub fn path(&self) -> &Path {
        self.path_used.store(true, std::sync::atomic::Ordering::Relaxed);
        &self.writer
    }

    /// The file, open for reading and writing. [`publish`] flushes it.
    pub fn file(&self) -> &std::fs::File {
        self.file.as_ref().expect("a temporary file is open until it's published")
    }

    /// Its own path, beside the file it will become.
    pub fn location(&self) -> &Path {
        &self.path
    }

    /// `e`, naming this file by its [`location`](TempFile::location) where
    /// it named the [`path`](TempFile::path) writers were given.
    pub fn relabel(&self, e: Error) -> Error {
        match e {
            Error::Io { path, source } if path == self.writer => Error::Io { path: self.path.clone(), source },
            Error::Format { path, msg } if path == self.writer => Error::Format { path: self.path.clone(), msg },
            Error::Unsupported(path) if path == self.writer => Error::Unsupported(self.path.clone()),
            e => e,
        }
    }

    /// [`reserve_temp`] for `dest`, sharing this file's folder handle when
    /// `dest` is in the same folder, so many files kept waiting at once
    /// (`taper fix`) don't each hold the folder open.
    pub fn sibling(&self, dest: &Path) -> Result<TempFile> {
        let same = folder_of(dest) == folder_of(&self.path);
        reserve_temp_as(dest, false, same.then(|| Arc::clone(&self.dir)))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.published {
            drop(self.file.take());
            self.dir.remove(&self.name, &self.path);
        }
    }
}

/// A folder opened once for making, checking and moving files in it.
#[cfg(unix)]
struct FolderHandle {
    /// The open folder, or `None` if it couldn't be opened even for lookups
    /// (then names are looked up by path, as before).
    fd: Option<std::fs::File>,
    /// The folder, as given.
    folder: PathBuf,
}

/// On Windows, the folder and its final path (links resolved), when it
/// can be had.
#[cfg(not(unix))]
struct FolderHandle {
    folder: PathBuf,
    real: Option<PathBuf>,
}

#[cfg(unix)]
fn c_name(name: &std::ffi::OsStr) -> std::io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(name.as_bytes()).map_err(|_| std::io::ErrorKind::InvalidInput.into())
}

/// `-1` from a libc call as an error.
#[cfg(unix)]
fn cvt(r: libc::c_int) -> std::io::Result<libc::c_int> {
    if r == -1 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

#[cfg(unix)]
impl FolderHandle {
    fn open(folder: &Path) -> std::io::Result<FolderHandle> {
        use std::os::unix::fs::OpenOptionsExt;
        // The folder the user chose may itself be reached through links;
        // it's from here on that nothing is looked up by path again.
        let open = |flags: libc::c_int| {
            std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | flags).open(folder)
        };
        let fd = match open(0) {
            Ok(f) => Some(f),
            // A folder this user may write in but not read (mode 300 or
            // 733, a drop folder): open it for lookups only.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                #[cfg(any(target_os = "linux", target_os = "android"))]
                let search = Some(libc::O_PATH);
                #[cfg(target_os = "macos")]
                let search = Some(libc::O_SEARCH);
                #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
                let search: Option<libc::c_int> = None;
                search.and_then(|s| open(s).ok())
            }
            Err(e) => return Err(e),
        };
        Ok(FolderHandle { fd, folder: folder.to_path_buf() })
    }

    /// `name` in this folder, for an `*at` call: the folder handle and the
    /// name, or, without a handle, the current folder and the full path.
    fn at(&self, name: &std::ffi::OsStr) -> std::io::Result<(libc::c_int, std::ffi::CString)> {
        use std::os::fd::AsRawFd;
        match &self.fd {
            Some(f) => Ok((f.as_raw_fd(), c_name(name)?)),
            None => Ok((libc::AT_FDCWD, c_name(self.folder.join(name).as_os_str())?)),
        }
    }

    /// Open `name` in this folder, never following a link there.
    fn open_at(
        &self,
        name: &std::ffi::OsStr,
        flags: libc::c_int,
        mode: libc::c_uint,
    ) -> std::io::Result<std::fs::File> {
        use std::os::fd::FromRawFd;
        let (d, c) = self.at(name)?;
        let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `c` is NUL-terminated; a new fd is owned by the File only.
        let fd = cvt(unsafe { libc::openat(d, c.as_ptr(), flags, mode) })?;
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }

    /// Create `name` exclusively, open for reading and writing.
    fn create_new(&self, name: &std::ffi::OsStr, mode: u32) -> std::io::Result<std::fs::File> {
        self.open_at(name, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, mode as libc::c_uint)
    }

    fn remove(&self, name: &std::ffi::OsStr, _path: &Path) {
        if let Ok((d, c)) = self.at(name) {
            // SAFETY: `c` is NUL-terminated.
            unsafe { libc::unlinkat(d, c.as_ptr(), 0) };
        }
    }

    fn rename(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> std::io::Result<()> {
        let ((df, f), (dt, t)) = (self.at(from)?, self.at(to)?);
        // SAFETY: both names are NUL-terminated.
        cvt(unsafe { libc::renameat(df, f.as_ptr(), dt, t.as_ptr()) }).map(drop)
    }

    fn link(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> std::io::Result<()> {
        let ((df, f), (dt, t)) = (self.at(from)?, self.at(to)?);
        // SAFETY: both names are NUL-terminated.
        cvt(unsafe { libc::linkat(df, f.as_ptr(), dt, t.as_ptr(), 0) }).map(drop)
    }

    /// The device and inode `name` in this folder has (a link's own, not
    /// what it leads to).
    fn id_at(&self, name: &std::ffi::OsStr) -> std::io::Result<(u64, u64)> {
        let (d, c) = self.at(name)?;
        // SAFETY: fstatat fills the zeroed struct, or fails.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        cvt(unsafe { libc::fstatat(d, c.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) })?;
        Ok((st.st_dev as u64, st.st_ino as u64))
    }

    /// Whether `name` in this folder is still the open `file` (not a link
    /// or another file put there), and `path` still leads to it (the
    /// folder wasn't moved or swapped for a link).
    fn holds(&self, name: &std::ffi::OsStr, path: &Path, file: &std::fs::File) -> std::io::Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let ours = file.metadata()?;
        let id = (ours.dev(), ours.ino());
        let there = std::fs::symlink_metadata(path).ok().map(|m| (m.dev(), m.ino()));
        Ok(ours.is_file() && self.id_at(name).ok() == Some(id) && there == Some(id))
    }

    /// Make the moves in this folder durable. Best effort: a folder opened
    /// for lookups only can't be flushed.
    fn sync(&self) {
        match &self.fd {
            Some(f) => {
                let _ = f.sync_all();
            }
            None => {
                let _ = std::fs::File::open(&self.folder).and_then(|f| f.sync_all());
            }
        }
    }

    /// How this folder's file system can move a file in without replacing
    /// one, as far as its type tells.
    fn no_replace(&self) -> NoReplace {
        use std::os::fd::AsRawFd;
        // SAFETY: (f)statfs fills the zeroed struct, or fails.
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        let r = match &self.fd {
            Some(f) => unsafe { libc::fstatfs(f.as_raw_fd(), &mut st) },
            None => match c_name(self.folder.as_os_str()) {
                Ok(c) => unsafe { libc::statfs(c.as_ptr(), &mut st) },
                Err(_) => -1,
            },
        };
        if r != 0 {
            // Unknown: assume the worst.
            return NoReplace { atomic_move: true, hard_link: true, shared: true };
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            // Truncated: f_type is signed on some targets.
            NoReplace::for_linux(st.f_type as u32)
        }
        #[cfg(target_os = "macos")]
        {
            NoReplace::for_macos((st.f_flags & libc::MNT_LOCAL as u32) != 0)
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        {
            NoReplace { atomic_move: true, hard_link: true, shared: true }
        }
    }

    /// Move `from` (the open `file`) to `to`, in this folder, unless `to`
    /// exists (then `AlreadyExists`), never replacing a file: see
    /// [`publish`].
    fn move_new(
        &self,
        from: &std::ffi::OsStr,
        to: &std::ffi::OsStr,
        file: &std::fs::File,
        how: NoReplace,
    ) -> std::io::Result<()> {
        use std::io::ErrorKind;
        use std::os::unix::fs::MetadataExt;
        if how.atomic_move {
            match self.rename_noreplace(from, to) {
                Err(e) if e.kind() == ErrorKind::Unsupported => {}
                r => return r,
            }
        }
        if how.hard_link {
            match self.link(from, to) {
                Ok(()) => {
                    // If the temporary name can't go, `to` is still in place.
                    self.remove(from, Path::new(""));
                    return Ok(());
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    // On NFS a link the server made can be reported as
                    // "exists" when the request was sent twice: then the
                    // file has two names, and `to` is one (as open(2)
                    // says to check).
                    let ours = file.metadata()?;
                    if ours.nlink() == 2 && self.id_at(to).ok() == Some((ours.dev(), ours.ino())) {
                        self.remove(from, Path::new(""));
                        return Ok(());
                    }
                    return Err(e);
                }
                Err(_) => {}
            }
        }
        // Claim `to` by creating it exclusively (atomic on local disks, SMB
        // and NFS 3 or later), with the temporary file's permissions. On a
        // local disk, move the finished file over that claim: only programs
        // on this computer that can write here could swap `to` in between.
        // On a share, other computers could, so copy into the claim instead
        // and never move over anything. A crash or power cut during that
        // copy leaves a part-copied file under the final name (the price of
        // never replacing on a share that can't do better); the copy is
        // flushed before the temporary file goes.
        let mode = file.metadata()?.mode() & 0o777;
        let mut out = self.create_new(to, mode)?;
        let done = if how.shared {
            copy_from_start(file, &mut out).and_then(|_| out.sync_all()).map(|_| self.remove(from, Path::new("")))
        } else {
            self.rename(from, to)
        };
        done.inspect_err(|_| {
            // This call created `to` just now, exclusively, and no writer
            // that doesn't replace would replace it: take the claim back,
            // so no empty or part-copied file is left at the final name.
            self.remove(to, Path::new(""));
        })
    }

    /// `renameat2(RENAME_NOREPLACE)` (Linux) or `renameatx_np(RENAME_EXCL)`
    /// (macOS) in this folder. `Unsupported` where the system or the file
    /// system can't (NFS on Linux, smbfs, nfs and msdos on macOS).
    fn rename_noreplace(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> std::io::Result<()> {
        use std::io::{Error as IoError, ErrorKind};
        let ((df, f), (dt, t)) = (self.at(from)?, self.at(to)?);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        // SAFETY: renameat2 reads the two NUL-terminated names only. Called
        // through syscall, which older C libraries without it also have.
        let r = unsafe {
            libc::syscall(libc::SYS_renameat2, df, f.as_ptr(), dt, t.as_ptr(), libc::RENAME_NOREPLACE) as libc::c_int
        };
        #[cfg(target_os = "macos")]
        // SAFETY: renameatx_np reads the two NUL-terminated names only.
        let r = unsafe { libc::renameatx_np(df, f.as_ptr(), dt, t.as_ptr(), libc::RENAME_EXCL) };
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        let r = {
            let _ = (df, f, dt, t);
            return Err(ErrorKind::Unsupported.into());
        };
        if r == 0 {
            return Ok(());
        }
        let e = IoError::last_os_error();
        match e.raw_os_error() {
            Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP) => Err(ErrorKind::Unsupported.into()),
            #[allow(unreachable_patterns)]
            Some(libc::EOPNOTSUPP) => Err(ErrorKind::Unsupported.into()),
            _ => Err(e),
        }
    }
}

/// Copy all of `file`, from its start, to `out`.
#[cfg(unix)]
fn copy_from_start(file: &std::fs::File, out: &mut std::fs::File) -> std::io::Result<u64> {
    use std::io::Seek;
    let mut r = file;
    r.seek(std::io::SeekFrom::Start(0))?;
    std::io::copy(&mut r, out)
}

#[cfg(not(unix))]
impl FolderHandle {
    fn open(folder: &Path) -> std::io::Result<FolderHandle> {
        // canonicalize fails on some volumes (RAM disks, VirtualBox shared
        // folders, some network redirectors): then there is no check.
        let real = std::fs::canonicalize(folder).ok();
        Ok(FolderHandle { folder: folder.to_path_buf(), real })
    }

    fn create_new(&self, name: &std::ffi::OsStr, _mode: u32) -> std::io::Result<std::fs::File> {
        std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(self.folder.join(name))
    }

    fn remove(&self, _name: &std::ffi::OsStr, path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    /// Whether the file at `path` is still in the folder it was made in.
    fn holds(&self, _name: &std::ffi::OsStr, path: &Path, _file: &std::fs::File) -> std::io::Result<bool> {
        match &self.real {
            Some(real) => Ok(std::fs::canonicalize(path).ok().as_deref().and_then(Path::parent) == Some(real)),
            None => Ok(true),
        }
    }

    /// Windows has no folder flush, and doesn't need one.
    fn sync(&self) {}
}

/// What a file system offers to move a file in without replacing one.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg(unix)]
struct NoReplace {
    /// Try the one-step no-replace move.
    atomic_move: bool,
    /// Try a hard link (which fails, atomically, when the name is taken).
    hard_link: bool,
    /// Other computers may write here (a network share), so the last
    /// resort mustn't be a move over a claimed name.
    shared: bool,
}

#[cfg(unix)]
impl NoReplace {
    /// For a Linux file system of type `f_type` (`statfs`).
    #[cfg(any(target_os = "linux", target_os = "android", test))]
    #[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
    fn for_linux(f_type: u32) -> NoReplace {
        // linux/magic.h.
        const CIFS: u32 = 0xFF53_4D42;
        const SMB2: u32 = 0xFE53_4D42;
        const SHARED: [u32; 9] = [
            0x6969,      // NFS
            0x517B,      // SMB (old smbfs)
            CIFS,        // SMB 1 (cifs)
            SMB2,        // SMB 2 and 3 (cifs)
            0x0102_1997, // 9p
            0x5346_414F, // AFS
            0x00C3_6400, // Ceph
            0x7375_7245, // Coda
            0x6573_5546, // FUSE: sshfs, rclone, gvfs… (or a local disk)
        ];
        // The Linux SMB client checks RENAME_NOREPLACE against what it has
        // cached and then asks the server for a rename that replaces
        // (ReplaceIfExists = 1, fs/smb/client/smb2inode.c), so it isn't
        // atomic against other computers: link instead, which it asks for
        // with ReplaceIfExists = 0.
        NoReplace { atomic_move: f_type != CIFS && f_type != SMB2, hard_link: true, shared: SHARED.contains(&f_type) }
    }

    /// For a macOS file system, `local` when mounted `MNT_LOCAL`: smbfs,
    /// nfs, afpfs, webdav… are not. renamex_np's RENAME_EXCL is refused
    /// (ENOTSUP) by any that can't do it.
    #[cfg(any(target_os = "macos", test))]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn for_macos(local: bool) -> NoReplace {
        NoReplace { atomic_move: true, hard_link: true, shared: !local }
    }
}

/// Move the finished temporary file onto `dest`, which must be the file
/// it was reserved for. With `replace` false, an existing `dest` is never
/// replaced, even one that appeared while the file was being written,
/// even by another computer writing to the same network share: the move
/// fails instead with "… already exists".
///
/// It is refused (and the file removed) if the temporary file's name no
/// longer leads to the file made for it, or the file was handed to a
/// writer by path, not through `/proc/self/fd` (see [`TempFile`]), and is
/// still empty: either way, the writes went somewhere else.
///
/// The file's contents (through the handle it was made with) and the move
/// are flushed to disk here, so a crash right after can't leave `dest`
/// gone or empty.
///
/// Not replacing takes, in order, what the file system offers:
/// 1. a one-step no-replace move (`renameat2` `RENAME_NOREPLACE` on
///    Linux, `renameatx_np` `RENAME_EXCL` on macOS, `MoveFileExW` without
///    `MOVEFILE_REPLACE_EXISTING` on Windows, which on an SMB share asks
///    the server not to replace). Not used on SMB shares on Linux, whose
///    client only checks its cache (see `NoReplace::for_linux`).
/// 2. a hard link, which fails atomically when `dest` exists, also on SMB
///    and NFS servers (the open(2) manual recommends `link` for exactly
///    this on NFS, and checking the link count when it says "exists").
///    Then the temporary name goes.
/// 3. neither (FAT and exFAT drives on macOS, some FUSE file systems; SMB
///    shares on macOS, whose smbfs has neither): `dest` is claimed by
///    creating it exclusively. On a local drive the file is then moved
///    over that claim; on a network share, where another computer could
///    swap the claim for its own file in between, the file is copied into
///    the claim instead (slower: it crosses the network twice), so even
///    then nothing is ever replaced. This is how a share without atomic
///    moves fails closed without refusing to write. The catch: a crash or
///    power cut during that copy leaves a part-copied `dest`. On an error
///    the claim is removed.
pub fn publish(mut tmp: TempFile, dest: &Path, replace: bool) -> Result<()> {
    let to = dest.file_name().ok_or_else(|| Error::msg(format!("bad output path {}", dest.display())))?;
    if folder_of(dest) != folder_of(&tmp.path) {
        return Err(Error::msg(format!("{} isn't beside {}", tmp.path.display(), dest.display())));
    }
    let folder = folder_of(dest);
    let moved = || {
        Error::msg(format!(
            "{} was moved or replaced while a file was being written in it, so the file wasn't saved",
            folder.display()
        ))
    };
    {
        let file = tmp.file();
        if !tmp.dir.holds(&tmp.name, &tmp.path, file).at(&tmp.path)? {
            return Err(moved());
        }
        let by_path = tmp.writer == tmp.path && tmp.path_used.load(std::sync::atomic::Ordering::Relaxed);
        if by_path && file.metadata().at(&tmp.path)?.len() == 0 {
            return Err(moved());
        }
        file.sync_all().at(&tmp.path)?;
    }
    #[cfg(unix)]
    let r = if replace {
        tmp.dir.rename(&tmp.name, to)
    } else {
        let how = tmp.dir.no_replace();
        tmp.dir.move_new(&tmp.name, to, tmp.file(), how)
    };
    #[cfg(not(unix))]
    let r = {
        let _ = to;
        // Closed first: not every Windows file system moves an open file.
        drop(tmp.file.take());
        if replace {
            std::fs::rename(&tmp.path, dest)
        } else {
            move_new_windows(&tmp.path, dest)
        }
    };
    match r {
        Ok(()) => {
            tmp.published = true;
            tmp.dir.sync();
            Ok(())
        }
        // The temporary file goes when `tmp` is dropped.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(Error::msg(format!("{} already exists", dest.display())))
        }
        Err(e) => Err(Error::Io { path: dest.to_path_buf(), source: e }),
    }
}

/// Move `tmp` to `dest` unless `dest` exists: in one step, else by a hard
/// link, else by claiming `dest` and moving over the claim (for a file
/// system that can do neither; none known: NTFS, FAT, exFAT and SMB all
/// can). The claim is removed if the move fails.
#[cfg(not(unix))]
fn move_new_windows(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind;
    match rename_noreplace_windows(tmp, dest) {
        Err(e) if e.kind() == ErrorKind::Unsupported => match std::fs::hard_link(tmp, dest) {
            Ok(()) => {
                let _ = std::fs::remove_file(tmp);
                Ok(())
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
            Err(_) => {
                drop(std::fs::OpenOptions::new().write(true).create_new(true).open(dest)?);
                std::fs::rename(tmp, dest).inspect_err(|_| {
                    let _ = std::fs::remove_file(dest);
                })
            }
        },
        r => r,
    }
}

/// `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`: fails if `dest`
/// exists, in one step; on an SMB share the server checks
/// (FileRenameInformation with ReplaceIfExists false).
#[cfg(not(unix))]
fn rename_noreplace_windows(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        let w = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let (from, to) = (w(tmp), w(dest));
        // SAFETY: both are NUL-terminated wide strings that outlive the call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } != 0 {
            return Ok(());
        }
        Err(std::io::Error::last_os_error())
    }
    #[cfg(not(windows))]
    {
        let _ = (tmp, dest);
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Write to a new temporary file next to `dest` (see [`reserve_temp`]),
/// then move it into place, so an output can safely replace its own input
/// and a failure leaves no half file and the old `dest` untouched. `f`
/// gets [`TempFile::path`]; errors naming it name the temporary file.
pub fn write_replacing<T>(dest: &Path, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    write_new_or_replacing(dest, true, f)
}

/// [`write_replacing`], but with `replace` false an existing `dest` is
/// left alone and the write fails (see [`publish`]).
pub fn write_new_or_replacing<T>(dest: &Path, replace: bool, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    write_through_temp(dest, replace, false, f)
}

/// [`write_replacing`] for a file that holds secrets: the temporary file
/// `f` writes is private from the moment it is made
/// ([`reserve_temp_private`]), and so is `dest` once it's moved into place.
pub fn write_private_replacing<T>(dest: &Path, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    write_through_temp(dest, true, true, f)
}

fn write_through_temp<T>(dest: &Path, replace: bool, private: bool, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let tmp = reserve_temp_as(dest, private, None)?;
    // The temporary file goes on any error, or if `f` panics (when `tmp`
    // is dropped).
    let v = f(tmp.path()).map_err(|e| tmp.relabel(e))?;
    // On Windows this fails when another program has `dest` open (a
    // player, say).
    publish(tmp, dest, replace)?;
    Ok(v)
}

/// Write `bytes` to `dest` through a temporary file, so the previous `dest`
/// (a project, settings) survives a failed or interrupted write.
pub fn write_file_replacing(dest: &Path, bytes: &[u8]) -> Result<()> {
    write_file_new_or_replacing(dest, true, bytes)
}

/// [`write_file_replacing`], but with `replace` false an existing `dest`
/// (even one that appears meanwhile) is left alone and the write fails
/// with "… already exists".
pub fn write_file_new_or_replacing(dest: &Path, replace: bool, bytes: &[u8]) -> Result<()> {
    write_file_through_temp(dest, replace, false, bytes)
}

/// [`write_file_replacing`] for a file that holds secrets (see
/// [`write_private_replacing`]).
pub fn write_file_private_replacing(dest: &Path, bytes: &[u8]) -> Result<()> {
    write_file_through_temp(dest, true, true, bytes)
}

/// Written through the temporary file's own handle, never by path.
fn write_file_through_temp(dest: &Path, replace: bool, private: bool, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let tmp = reserve_temp_as(dest, private, None)?;
    tmp.file().write_all(bytes).at(tmp.location())?;
    publish(tmp, dest, replace)
}

/// Check a whole batch's outputs before anything is written: no two
/// outputs may be the same file, and no output may be another job's input
/// (converting `a/song.wav` and `b/song.wav` into one folder, or writing
/// over a file that is still to be read). An output that is its own input
/// is left to the operation, which may allow it (fixing in place).
///
/// Paths are compared as the file system sees them: through links, and
/// ignoring letter case where the volume does (see `ignores_case`).
pub fn check_batch_outputs(pairs: &[(&[PathBuf], PathBuf)]) -> Result<()> {
    use std::collections::HashMap;
    // Files of a batch share folders, so each folder is looked up once: what
    // a path resolves to (through links), and whether its volume ignores
    // case. A 500-file batch then costs a few hundred lookups, not one per
    // part of every path, again for every pair of jobs.
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut resolved_as: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
    let mut case_free: HashMap<PathBuf, bool> = HashMap::new();
    let mut key = |p: &Path| -> PathBuf {
        // Resolve as much of the path as exists (through links), so outputs
        // in folders not made yet still compare by where they will land.
        // Past the first missing part nothing can be a link, so `..` there
        // simply goes up.
        let mut real = cwd.clone();
        let mut resolved = true;
        for c in p.components() {
            use std::path::Component;
            match c {
                Component::CurDir => {}
                Component::ParentDir if !resolved => {
                    real.pop();
                }
                Component::Prefix(_) | Component::RootDir => real.push(c),
                _ => {
                    real.push(c);
                    if resolved {
                        let r = resolved_as.entry(real.clone()).or_insert_with(|| std::fs::canonicalize(&real).ok());
                        match r {
                            Some(r) => real = r.clone(),
                            None => resolved = false,
                        }
                    }
                }
            }
        }
        // Folders that ignore case (the default on Windows and macOS, but
        // either can be set up the other way) compare names without it.
        let folded =
            real.parent().is_some_and(|d| *case_free.entry(d.to_path_buf()).or_insert_with(|| ignores_case(d)));
        if folded {
            PathBuf::from(real.to_string_lossy().to_lowercase())
        } else {
            real
        }
    };
    // Each path's key is worked out once, and looked up by key after.
    let outs: Vec<PathBuf> = pairs.iter().map(|(_, d)| key(d)).collect();
    let mut first_out: HashMap<&Path, usize> = HashMap::new();
    for (i, o) in outs.iter().enumerate() {
        first_out.entry(o.as_path()).or_insert(i);
    }
    let mut readers: HashMap<PathBuf, Vec<(usize, &PathBuf)>> = HashMap::new();
    for (j, (inputs, _)) in pairs.iter().enumerate() {
        for input in inputs.iter() {
            readers.entry(key(input)).or_default().push((j, input));
        }
    }
    for (i, out) in outs.iter().enumerate() {
        if let Some(&j) = first_out.get(out.as_path()).filter(|&&j| j < i) {
            return Err(Error::msg(format!(
                "{} and {} would both be written to {}: rename one, or use another output folder",
                pairs[j].0.first().map(|p| p.display().to_string()).unwrap_or_default(),
                pairs[i].0.first().map(|p| p.display().to_string()).unwrap_or_default(),
                pairs[i].1.display()
            )));
        }
        // An output that is its own job's input is left to the operation.
        if let Some((_, input)) = readers.get(out).and_then(|r| r.iter().find(|(j, _)| *j != i)) {
            return Err(Error::msg(format!(
                "{} would be written over {}, which is also being read: use another output folder or format",
                pairs[i].1.display(),
                input.display()
            )));
        }
    }
    Ok(())
}

/// Whether the file system holding the folder `dir` treats names that
/// differ only in case as the same: tried by looking up the nearest
/// existing folder (with a letter in its name, on the same volume) under
/// its name in other case. When that can't tell, it is taken to ignore
/// case, the careful answer: a false match only stops a batch, a missed
/// one could let two outputs land on one file.
fn ignores_case(dir: &Path) -> bool {
    #[cfg(unix)]
    let mut volume = None;
    let mut d = dir;
    loop {
        if let Ok(m) = std::fs::metadata(d) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let v = *volume.get_or_insert(m.dev());
                if v != m.dev() {
                    break;
                }
            }
            #[cfg(not(unix))]
            let _ = &m;
            if let Some(name) = d.file_name().and_then(|n| n.to_str()) {
                let flipped: String = name
                    .chars()
                    .map(|c| if c.is_lowercase() { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() })
                    .collect();
                if flipped != name {
                    let other = d.with_file_name(flipped);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt;
                        return std::fs::metadata(&other).is_ok_and(|o| o.dev() == m.dev() && o.ino() == m.ino());
                    }
                    #[cfg(not(unix))]
                    return other.exists();
                }
            }
        }
        match d.parent() {
            Some(p) if !p.as_os_str().is_empty() => d = p,
            _ => break,
        }
    }
    true
}

/// `path` relative to `base`, using forward slashes (the convention in
/// checksum files and torrents). Falls back to the file name.
pub fn rel_slash(path: &Path, base: &Path) -> String {
    let abs = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (p, b) = (abs(path), abs(base));
    let rel = p
        .strip_prefix(&b)
        .map(|r| r.to_path_buf())
        .unwrap_or_else(|_| p.file_name().map(PathBuf::from).unwrap_or_default());
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Turn a path from a checksum file or cue sheet (either slash style) into a
/// path under `base`.
///
/// These files come from anywhere (a download, a trade), so a listed name is
/// never allowed to lead outside `base`: `None` for a name with a `..`
/// component or a Windows drive (`C:`), so a hostile checksum file can't make
/// TaperBench read, say, a key file elsewhere on the computer. A leading
/// slash is ignored (the name is taken as relative), as old tools did.
pub fn resolve_listed(base: &Path, listed: &str) -> Option<PathBuf> {
    let mut p = base.to_path_buf();
    for part in listed.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains('\0') || (cfg!(windows) && part.contains(':')) {
            return None;
        }
        p.push(part);
    }
    Some(p)
}

/// [`resolve_listed`], then, when no file has exactly that name, the one file
/// whose name differs only in upper and lower case.
///
/// Checksum files made on Windows, and discs burned there, often disagree
/// on case (`GD77-05-08D1T01.FLAC` listed, `gd77-05-08d1t01.flac` on disk).
/// Windows and macOS don't mind, but Linux and case-sensitive volumes do.
/// Each part of the name is matched on its own, inside the folder found so
/// far, so the result still can't lead outside `base`. When two files match
/// a part (`a.flac` and `A.flac`), neither is chosen. `None` only for the
/// unsafe names [`resolve_listed`] refuses; otherwise a path, which may not
/// exist: when nothing matches, and also when a part matches more than one
/// name, the result is the listed name as written (the
/// [`resolve_listed`] path), so a caller must check that it exists before
/// reading it, and report a file it can't find as missing.
pub fn find_listed(base: &Path, listed: &str) -> Option<PathBuf> {
    let exact = resolve_listed(base, listed)?;
    if exact.exists() {
        return Some(exact);
    }
    let mut cur = base.to_path_buf();
    for part in listed.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        let next = cur.join(part);
        if next.exists() {
            cur = next;
            continue;
        }
        let want = part.to_lowercase();
        let mut found = None;
        for e in std::fs::read_dir(&cur).ok()?.flatten() {
            if e.file_name().to_string_lossy().to_lowercase() == want {
                if found.is_some() {
                    return Some(exact);
                }
                found = Some(e.path());
            }
        }
        match found {
            Some(f) => cur = f,
            None => return Some(exact),
        }
    }
    Some(cur)
}

/// Make `s` safe to use as one file name on Windows, macOS and Linux.
///
/// Names built from tags, cue sheets, setlists or a polywav file's track
/// names come from outside, and can hold anything. This:
///
/// - replaces characters Windows forbids (`/ \ : * ? " < > |`, which also
///   covers the path separators on every system) with `bad`, and control
///   characters with `_`;
/// - trims spaces at both ends, trailing dots (Windows drops them, so `a.`
///   and `a` would collide) and leading dots (which hide a file on macOS and
///   Linux, and make `.` and `..` impossible);
/// - adds `_` in front of names Windows reserves for devices (`CON`, `NUL`,
///   `COM1`, `LPT1`, ... with or without an extension), which can't be
///   created as files there;
/// - shortens the name to 200 bytes, leaving room for an extension within
///   the 255-byte limit of most file systems.
///
/// The result can be empty; callers decide what to do about that.
pub fn safe_file_name(s: &str, bad: char) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => bad,
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let mut out = cleaned.trim().trim_end_matches(['.', ' ']).trim_start_matches(['.', ' ']).to_string();
    // Device names are reserved whatever follows the first dot.
    let stem = out.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
        // Windows also treats superscript digits as port numbers (COM¹).
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.get(3..), Some("¹" | "²" | "³")));
    if reserved {
        out.insert(0, '_');
    }
    if out.len() > 200 {
        let mut end = 200;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out = out.trim_end_matches(['.', ' ']).to_string();
    }
    out
}

/// Output path: `dir` (or the input's own folder) + `stem` + `.ext`.
pub fn output_path(input: &Path, dir: Option<&Path>, suffix: &str, ext: &str) -> PathBuf {
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let parent =
        dir.map(Path::to_path_buf).unwrap_or_else(|| input.parent().map(Path::to_path_buf).unwrap_or_default());
    parent.join(format!("{stem}{suffix}.{ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::io::Write;

    #[test]
    fn exclusive_files_are_new_and_private() {
        let dir = tempfile::tempdir().unwrap();
        let (a, _) = create_exclusive(dir.path(), ".x-", ".raw").unwrap();
        let (b, _) = create_exclusive(dir.path(), ".x-", ".raw").unwrap();
        assert_ne!(a, b);
        assert_eq!(a.parent(), Some(dir.path()));
        let name = a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with(".x-") && name.ends_with(".raw"), "{name}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&a).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn batch_outputs_never_collide() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for n in ["a", "b", "out"] {
            std::fs::create_dir(d.join(n)).unwrap();
        }
        std::fs::write(d.join("a/song.wav"), b"1").unwrap();
        std::fs::write(d.join("b/song.wav"), b"2").unwrap();
        std::fs::write(d.join("out/song.flac"), b"3").unwrap();
        let (a, b, f) = ([d.join("a/song.wav")], [d.join("b/song.wav")], [d.join("out/song.flac")]);
        // Same stem from two folders into one.
        let e = check_batch_outputs(&[(&a, d.join("out/song.flac")), (&b, d.join("out/./song.flac"))]).unwrap_err();
        assert!(e.to_string().contains("both be written"), "{e}");
        // One job's output is another's input.
        let e = check_batch_outputs(&[(&a, d.join("out/song.flac")), (&f, d.join("out/song-2.flac"))]).unwrap_err();
        assert!(e.to_string().contains("also being read"), "{e}");
        // The message names the input that would be lost, not just the first.
        let multi = [d.join("a/song.wav"), d.join("out/song.flac")];
        let e = check_batch_outputs(&[(&a, d.join("out/song.flac")), (&multi, d.join("out/x.flac"))]).unwrap_err();
        assert!(e.to_string().contains("over ") && e.to_string().ends_with("format"), "{e}");
        assert!(e.to_string().contains(&*d.join("out/song.flac").display().to_string()), "{e}");
        assert!(!e.to_string().contains("song.wav"), "{e}");
        // Names that differ only in case collide only where the folder
        // ignores case.
        let (x, y) = (d.join("out/Track.flac"), d.join("out/track.flac"));
        let r = check_batch_outputs(&[(&a, x), (&b, y)]);
        assert_eq!(r.is_err(), ignores_case(&d.join("out")), "{r:?}");
        // Folders not made yet still compare by where they will land.
        let e = check_batch_outputs(&[(&a, d.join("out/new/x.flac")), (&b, d.join("out/new/../new/x.flac"))]);
        assert!(e.is_err(), "{e:?}");
        // Distinct outputs, and in place, are fine.
        check_batch_outputs(&[(&a, d.join("out/a.flac")), (&b, d.join("out/b.flac")), (&f, d.join("out/song.flac"))])
            .unwrap();
    }

    /// A big batch (a box set's worth of files in deep folders) is checked
    /// by looking each folder up once, and still finds a clash at its end.
    #[test]
    fn big_batches_are_checked_in_one_pass() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("tapes/1977/05/08/show");
        let out = dir.path().join("out/1977/05/08/show");
        std::fs::create_dir_all(&src).unwrap();
        let inputs: Vec<[PathBuf; 1]> = (0..2000).map(|i| [src.join(format!("t{i:04}.wav"))]).collect();
        let mut pairs: Vec<(&[PathBuf], PathBuf)> =
            inputs.iter().enumerate().map(|(i, p)| (&p[..], out.join(format!("t{i:04}.flac")))).collect();
        let t = std::time::Instant::now();
        check_batch_outputs(&pairs).unwrap();
        // The last job writes over the first job's input.
        pairs[1999].1 = src.join("t0000.wav");
        let e = check_batch_outputs(&pairs).unwrap_err();
        assert!(e.to_string().contains("also being read"), "{e}");
        // Checking each output against every input, re-resolving every
        // path each time, took over a minute here in a debug build.
        assert!(t.elapsed() < std::time::Duration::from_secs(20), "{:?}", t.elapsed());
    }

    #[test]
    fn publishing_never_replaces_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("d");
        let fill = |what: &[u8]| {
            let t = reserve_temp(&dest).unwrap();
            std::fs::write(t.path(), what).unwrap();
            t
        };
        std::fs::write(&dest, b"theirs").unwrap();
        let t = fill(b"new");
        let tmp = t.location().to_path_buf();
        let e = publish(t, &dest, false).unwrap_err();
        assert!(e.to_string().ends_with("already exists"), "{e}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"theirs");
        assert!(!tmp.exists(), "the temporary file goes");
        std::fs::remove_file(&dest).unwrap();
        publish(fill(b"new"), &dest, false).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        publish(fill(b"newer"), &dest, true).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"newer");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary files left");
    }

    /// Every way of not replacing, as if the file system offered only that
    /// one (a share without no-replace moves or hard links, say).
    #[cfg(unix)]
    #[test]
    fn every_fallback_still_never_replaces() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        for (atomic_move, hard_link, shared) in [
            (true, false, false),
            (false, true, false),
            (false, false, false), // FAT on macOS: claim, then move
            (false, false, true),  // smbfs on macOS: claim, then copy in
        ] {
            let how = NoReplace { atomic_move, hard_link, shared };
            let dir = tempfile::tempdir().unwrap();
            let dest = dir.path().join("out.flac");
            let to = dest.file_name().unwrap();
            let t = reserve_temp_private(&dest).unwrap();
            t.file().write_all(b"new").unwrap();
            std::fs::write(&dest, b"theirs").unwrap();
            let e = t.dir.move_new(&t.name, to, t.file(), how).unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{how:?}");
            assert_eq!(std::fs::read(&dest).unwrap(), b"theirs", "{how:?}");
            std::fs::remove_file(&dest).unwrap();
            t.dir.move_new(&t.name, to, t.file(), how).unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), b"new", "{how:?}");
            assert!(!t.location().exists(), "{how:?}");
            // On a share the file is copied into the claim, never moved
            // over it; elsewhere it is the temporary file itself, moved.
            let ino = t.file().metadata().unwrap().ino();
            assert_eq!(std::fs::metadata(&dest).unwrap().ino() != ino, shared, "{how:?}");
            // The claim keeps the temporary file's (private) permissions.
            assert_eq!(std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777, 0o600, "{how:?}");
        }
    }

    /// A move into a claim that fails takes the claim back: no empty or
    /// part-copied file is left under the final name.
    #[cfg(unix)]
    #[test]
    fn a_failed_claim_is_taken_back() {
        for shared in [false, true] {
            let how = NoReplace { atomic_move: false, hard_link: false, shared };
            let dir = tempfile::tempdir().unwrap();
            let dest = dir.path().join("out.flac");
            let mut t = reserve_temp(&dest).unwrap();
            t.file().write_all(b"new").unwrap();
            if shared {
                // The copy can't read the file.
                t.file = Some(std::fs::OpenOptions::new().write(true).open(t.location()).unwrap());
            } else {
                // The move finds no file to move.
                std::fs::remove_file(t.location()).unwrap();
            }
            assert!(t.dir.move_new(&t.name, dest.file_name().unwrap(), t.file(), how).is_err());
            assert!(!dest.exists(), "shared: {shared}");
        }
    }

    /// NFS can answer a link it made with "exists" (a resent request):
    /// with the file's two names both ours, that's success.
    #[cfg(unix)]
    #[test]
    fn a_link_reported_as_existing_but_made_counts() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.flac");
        let t = reserve_temp(&dest).unwrap();
        t.file().write_all(b"new").unwrap();
        std::fs::hard_link(t.location(), &dest).unwrap();
        let how = NoReplace { atomic_move: false, hard_link: true, shared: true };
        t.dir.move_new(&t.name, dest.file_name().unwrap(), t.file(), how).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert!(!t.location().exists());
    }

    #[cfg(unix)]
    #[test]
    fn file_systems_are_classified() {
        // ext4, btrfs, tmpfs: local.
        for t in [0xEF53, 0x9123_683E, 0x0102_1994] {
            assert_eq!(NoReplace::for_linux(t), NoReplace { atomic_move: true, hard_link: true, shared: false });
        }
        // SMB on Linux: never its cache-checked no-replace move.
        for t in [0xFF53_4D42, 0xFE53_4D42] {
            assert_eq!(NoReplace::for_linux(t), NoReplace { atomic_move: false, hard_link: true, shared: true });
        }
        // NFS, FUSE: shares.
        for t in [0x6969, 0x6573_5546] {
            assert_eq!(NoReplace::for_linux(t), NoReplace { atomic_move: true, hard_link: true, shared: true });
        }
        assert!(NoReplace::for_macos(false).shared && !NoReplace::for_macos(true).shared);
        // A temporary folder is on a local disk.
        let dir = tempfile::tempdir().unwrap();
        let t = reserve_temp(&dir.path().join("x")).unwrap();
        assert!(!t.dir.no_replace().shared, "{:?}", t.dir.no_replace());
    }

    /// The folder is swapped for a link to one holding a link at the
    /// temporary name while the file is written, then swapped back before
    /// it's published. The link's target must never be written, and what's
    /// published is what was written (Linux), or nothing (elsewhere).
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_and_swapped_back_redirects_nothing() {
        let base = tempfile::tempdir().unwrap();
        let p = |n: &str| base.path().join(n);
        let (show, moved, evil) = (p("show"), p("moved"), p("evil"));
        for d in [&show, &evil] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(p("victim"), b"keep me").unwrap();
        let dest = show.join("out.flac");
        std::fs::write(&dest, b"old").unwrap();
        let t = reserve_temp(&dest).unwrap();
        let linux = cfg!(any(target_os = "linux", target_os = "android"));
        if linux {
            // Elsewhere writers follow the path, and only the random name
            // keeps a link from waiting for them there.
            std::os::unix::fs::symlink(p("victim"), evil.join(t.location().file_name().unwrap())).unwrap();
        }
        std::fs::rename(&show, &moved).unwrap();
        std::os::unix::fs::symlink(&evil, &show).unwrap();
        let w = std::fs::write(t.path(), b"new");
        std::fs::remove_file(&show).unwrap();
        std::fs::rename(&moved, &show).unwrap();
        let r = publish(t, &dest, true);
        assert_eq!(std::fs::read(p("victim")).unwrap(), b"keep me");
        w.unwrap();
        if linux {
            r.unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        } else {
            // The writes went into the other folder: nothing is published.
            assert!(r.is_err());
            assert_eq!(std::fs::read(&dest).unwrap(), b"old");
        }
        assert_eq!(std::fs::read_dir(&show).unwrap().count(), 1, "no temporary file left");
    }

    /// A folder this user may write in but not list (a drop folder).
    #[cfg(unix)]
    #[test]
    fn write_only_folders_can_be_written() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let drop_box = base.path().join("drop");
        std::fs::create_dir(&drop_box).unwrap();
        std::fs::set_permissions(&drop_box, std::fs::Permissions::from_mode(0o300)).unwrap();
        let dest = drop_box.join("show.flac");
        let r = write_new_or_replacing(&dest, false, |t| std::fs::write(t, b"new").at(t));
        std::fs::set_permissions(&drop_box, std::fs::Permissions::from_mode(0o700)).unwrap();
        r.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
    }

    #[test]
    fn errors_name_the_temporary_file_and_unwritten_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.wav");
        let e = write_replacing(&dest, |t| -> Result<()> { Err(Error::format(t, "broken")) }).unwrap_err();
        assert!(e.to_string().contains(".out.wav.") && !e.to_string().contains("/proc/"), "{e}");
        // Handed out by path and never written: refused where writes by
        // path could have gone elsewhere; fine where they can't.
        let t = reserve_temp(&dest).unwrap();
        let _ = t.path();
        let r = publish(t, &dest, true);
        assert_eq!(r.is_ok(), cfg!(any(target_os = "linux", target_os = "android")), "{r:?}");
        // Written through the handle, an empty file is fine everywhere.
        write_file_replacing(&dest, b"").unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_for_a_link_while_writing_is_caught() {
        let base = tempfile::tempdir().unwrap();
        let (show, moved, elsewhere) = (base.path().join("show"), base.path().join("moved"), base.path().join("home"));
        std::fs::create_dir(&show).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("out.flac"), b"keep me").unwrap();
        let dest = show.join("out.flac");
        for replace in [false, true] {
            let r = write_new_or_replacing(&dest, replace, |tmp| {
                // Someone swaps the folder for a link to another one.
                std::fs::rename(&show, &moved).unwrap();
                std::os::unix::fs::symlink(&elsewhere, &show).unwrap();
                std::fs::write(tmp, b"new").at(tmp)
            });
            let e = r.unwrap_err();
            assert!(e.to_string().contains("was moved or replaced"), "{e}");
            assert_eq!(std::fs::read(elsewhere.join("out.flac")).unwrap(), b"keep me");
            assert!(!moved.join("out.flac").exists());
            assert_eq!(std::fs::read_dir(&moved).unwrap().count(), 0, "the temporary file goes");
            // Put things back for the next round, without the stray file the
            // writer made through the link.
            std::fs::remove_file(&show).unwrap();
            std::fs::rename(&moved, &show).unwrap();
            for e in std::fs::read_dir(&elsewhere).unwrap().flatten() {
                if e.file_name() != "out.flac" {
                    std::fs::remove_file(e.path()).unwrap();
                }
            }
        }
        // Untouched, a write goes through.
        write_new_or_replacing(&dest, false, |tmp| std::fs::write(tmp, b"new").at(tmp)).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_planted_at_the_temporary_name_is_never_published() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        std::fs::write(&victim, b"keep me").unwrap();
        let dest = dir.path().join("out.flac");
        let t = reserve_temp(&dest).unwrap();
        std::fs::remove_file(t.location()).unwrap();
        std::os::unix::fs::symlink(&victim, t.location()).unwrap();
        assert!(publish(t, &dest, false).is_err());
        assert!(!dest.exists());
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
    }

    #[test]
    fn a_panicking_write_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.wav");
        let r = std::panic::catch_unwind(|| {
            let _ = write_new_or_replacing(&dest, false, |tmp| -> Result<()> {
                std::fs::write(tmp, b"half").unwrap();
                panic!("writer broke");
            });
        });
        assert!(r.is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing left behind");
    }

    #[test]
    fn temporary_files_are_new_and_private_to_each_write() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out.wav");
        // A leftover or planted file under the old fixed temporary name is
        // never opened, let alone followed.
        let victim = dir.path().join("victim.txt");
        std::fs::write(&victim, b"keep me").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&victim, dir.path().join(".out.wav.taper-tmp")).unwrap();
        let (a, b) = (reserve_temp(&dest).unwrap(), reserve_temp(&dest).unwrap());
        assert_ne!(a.location(), b.location());
        assert_eq!(std::fs::read(a.path()).unwrap(), b"");
        let (pa, pb) = (a.location().to_path_buf(), b.location().to_path_buf());
        drop((a, b));
        assert!(!pa.exists() && !pb.exists(), "unpublished temporary files go when dropped");
        write_replacing(&dest, |t| std::fs::write(t, b"new audio").at(t)).unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
        assert_eq!(std::fs::read(&dest).unwrap(), b"new audio");

        // A failed write leaves the old file and no temporary file behind.
        let r: Result<()> = write_replacing(&dest, |t| {
            std::fs::write(t, b"half").at(t)?;
            Err(Error::msg("encoder failed"))
        });
        assert!(r.is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"new audio");
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.ends_with(".taper-tmp") && n != ".out.wav.taper-tmp"), "{names:?}");

        // Not replacing: a file that appeared meanwhile is kept.
        let r = write_new_or_replacing(&dest, false, |t| std::fs::write(t, b"other").at(t));
        assert!(r.unwrap_err().to_string().contains("already exists"));
        assert_eq!(std::fs::read(&dest).unwrap(), b"new audio");
        let fresh = dir.path().join("fresh.wav");
        write_new_or_replacing(&fresh, false, |t| std::fs::write(t, b"x").at(t)).unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"x");
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["d1t10.flac", "d1t2.flac", "D1t01.flac", "d2t1.flac"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["D1t01.flac", "d1t2.flac", "d1t10.flac", "d2t1.flac"]);
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_file_name("AC/DC: Live?", '-'), "AC-DC- Live-");
        assert_eq!(safe_file_name("..", '-'), "");
        assert_eq!(safe_file_name("../../etc/passwd", '-'), "-..-etc-passwd");
        assert_eq!(safe_file_name(" .hidden. ", '-'), "hidden");
        assert_eq!(safe_file_name("Con", '-'), "_Con");
        assert_eq!(safe_file_name("nul.flac", '-'), "_nul.flac");
        assert_eq!(safe_file_name("com7", '-'), "_com7");
        assert_eq!(safe_file_name("Console", '-'), "Console");
        assert_eq!(safe_file_name("a\tb\u{0}c", '-'), "a_b_c");
        let long = "é".repeat(150);
        let s = safe_file_name(&long, '-');
        assert!(s.len() <= 200 && s.chars().all(|c| c == 'é'));
    }

    #[test]
    fn listed_paths() {
        let p = resolve_listed(Path::new("/x"), "disc1\\t01.flac").unwrap();
        assert_eq!(p, Path::new("/x").join("disc1").join("t01.flac"));
        assert_eq!(resolve_listed(Path::new("/x"), "/t01.flac").unwrap(), Path::new("/x").join("t01.flac"));
        assert!(resolve_listed(Path::new("/x"), "../secret").is_none());
        assert!(resolve_listed(Path::new("/x"), "a\\..\\..\\secret").is_none());
    }
}
