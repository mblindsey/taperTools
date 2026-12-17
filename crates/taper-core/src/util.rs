//! Small helpers shared by the operations.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};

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
/// The name is hidden (`.NAME.PID-N.taper-tmp`), unique to this process and
/// call, and the file is created exclusively: an existing file or link of
/// that name (a leftover, or one planted to point elsewhere) is never
/// opened or followed, so writing the temporary file can't truncate some
/// other file, and two writers never share one.
///
/// The folder is opened once, here, and kept open (see [`TempFile`]).
pub fn reserve_temp(dest: &Path) -> Result<TempFile> {
    reserve_temp_as(dest, false)
}

/// [`reserve_temp`] for a file that will hold secrets (API keys): on macOS
/// and Linux it is created readable by this user only (mode 600), so it is
/// never readable by others, even empty. (On Windows, files in the per-user
/// folders it's used in are private to the user already.)
pub fn reserve_temp_private(dest: &Path) -> Result<TempFile> {
    reserve_temp_as(dest, true)
}

fn reserve_temp_as(dest: &Path, private: bool) -> Result<TempFile> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = dest.file_name().ok_or_else(|| Error::msg(format!("bad output path {}", dest.display())))?;
    let folder = folder_of(dest);
    let dir = FolderHandle::open(folder).at(folder)?;
    for _ in 0..100 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(name);
        tmp_name.push(format!(".{}-{n}.taper-tmp", std::process::id()));
        let tmp = dest.with_file_name(&tmp_name);
        match dir.create_new(&tmp_name, private) {
            Ok(_) => return Ok(TempFile { path: tmp, name: tmp_name, dir, published: false }),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io { path: tmp, source: e }),
        }
    }
    Err(Error::msg(format!("couldn't make a temporary file next to {}", dest.display())))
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
/// become, and the folder it was made in, held open until it's published.
///
/// Writers open the file by its [`path`](TempFile::path). Everything else
/// goes through the folder handle, so a folder on the way that's swapped
/// meanwhile (for a link to somewhere else, say, by another user or by
/// the server of a network share) can't redirect it:
///
/// - macOS and Linux: the file is created in the open folder
///   (`openat` with `O_EXCL | O_NOFOLLOW`); [`publish`] first checks that
///   the file the path leads to is still that file, so writes that went
///   elsewhere are never published, then flushes it, moves it
///   (`renameat`, `renameat2`, `renameatx_np`, `linkat`) and flushes the
///   folder, all relative to the same handle. Writers still open the file
///   by path, so a swap while they write can make them write a new file in
///   the other folder; it is caught by that check, not prevented.
/// - Windows has no `openat` in the standard library, and its native
///   equivalent (`NtCreateFile` relative to a folder handle) is not used:
///   the folder's final path (links resolved) is recorded when the file
///   is made, and [`publish`] refuses if the file's final path is no
///   longer in that folder.
///
/// Dropped without being published (an error, or a panic), the file is
/// removed.
pub struct TempFile {
    path: PathBuf,
    name: std::ffi::OsString,
    dir: FolderHandle,
    published: bool,
}

impl TempFile {
    /// Where writers write the file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.published {
            self.dir.remove(&self.name, &self.path);
        }
    }
}

/// An open folder, on macOS and Linux; on Windows, its final path.
#[cfg(unix)]
struct FolderHandle(std::fs::File);
#[cfg(not(unix))]
struct FolderHandle(PathBuf);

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
        std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY).open(folder).map(FolderHandle)
    }

    fn fd(&self) -> libc::c_int {
        use std::os::fd::AsRawFd;
        self.0.as_raw_fd()
    }

    /// Open `name` in this folder, never following a link there.
    fn open_at(
        &self,
        name: &std::ffi::OsStr,
        flags: libc::c_int,
        mode: libc::c_uint,
    ) -> std::io::Result<std::fs::File> {
        use std::os::fd::FromRawFd;
        let c = c_name(name)?;
        let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `c` is NUL-terminated; a new fd is owned by the File only.
        let fd = cvt(unsafe { libc::openat(self.fd(), c.as_ptr(), flags, mode) })?;
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }

    fn create_new(&self, name: &std::ffi::OsStr, private: bool) -> std::io::Result<std::fs::File> {
        self.open_at(name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL, if private { 0o600 } else { 0o666 })
    }

    fn remove(&self, name: &std::ffi::OsStr, _path: &Path) {
        if let Ok(c) = c_name(name) {
            // SAFETY: `c` is NUL-terminated.
            unsafe { libc::unlinkat(self.fd(), c.as_ptr(), 0) };
        }
    }

    fn rename(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> std::io::Result<()> {
        let (f, t) = (c_name(from)?, c_name(to)?);
        // SAFETY: both names are NUL-terminated.
        cvt(unsafe { libc::renameat(self.fd(), f.as_ptr(), self.fd(), t.as_ptr()) }).map(drop)
    }

    /// The file `path` leads to now is our `name` in this folder, and it
    /// holds what was written (flushed here).
    fn check_and_sync(&self, name: &std::ffi::OsStr, path: &Path) -> std::io::Result<bool> {
        use std::os::unix::fs::MetadataExt;
        // Non-blocking, so a FIFO swapped in can't stall the open.
        let ours = self.open_at(name, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
        let (a, b) = (ours.metadata()?, std::fs::symlink_metadata(path)?);
        if !a.is_file() || (a.dev(), a.ino()) != (b.dev(), b.ino()) {
            return Ok(false);
        }
        ours.sync_all()?;
        Ok(true)
    }

    /// Make the moves in this folder durable. Best effort.
    fn sync(&self) {
        let _ = self.0.sync_all();
    }

    /// How this folder's file system can move a file in without replacing
    /// one, as far as its type tells.
    fn no_replace(&self) -> NoReplace {
        // SAFETY: fstatfs fills the zeroed struct, or fails.
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatfs(self.fd(), &mut st) } != 0 {
            // Unknown: assume the worst.
            return NoReplace { atomic_move: true, hard_link: true, shared: true };
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            // linux/magic.h. Truncated: f_type is signed on some targets.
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
            let t = st.f_type as u32;
            // The Linux SMB client checks RENAME_NOREPLACE against what it
            // has cached and then asks the server for a rename that replaces
            // (ReplaceIfExists = 1, fs/smb/client/smb2inode.c), so it isn't
            // atomic against other computers: link instead, which it asks for
            // with ReplaceIfExists = 0.
            NoReplace { atomic_move: t != CIFS && t != SMB2, hard_link: true, shared: SHARED.contains(&t) }
        }
        #[cfg(target_os = "macos")]
        {
            // smbfs, nfs, afpfs, webdav… are not MNT_LOCAL. renamex_np's
            // RENAME_EXCL is refused (ENOTSUP) by any that can't do it.
            NoReplace { atomic_move: true, hard_link: true, shared: (st.f_flags & libc::MNT_LOCAL as u32) == 0 }
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        {
            NoReplace { atomic_move: true, hard_link: true, shared: true }
        }
    }

    /// Move `from` to `to`, in this folder, unless `to` exists (then
    /// `AlreadyExists`), never replacing a file: see [`publish`].
    fn move_new(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr, how: NoReplace) -> std::io::Result<()> {
        use std::io::ErrorKind;
        let (f, t) = (c_name(from)?, c_name(to)?);
        if how.atomic_move {
            match self.rename_noreplace(&f, &t) {
                Err(e) if e.kind() == ErrorKind::Unsupported => {}
                r => return r,
            }
        }
        if how.hard_link {
            // SAFETY: both names are NUL-terminated.
            match cvt(unsafe { libc::linkat(self.fd(), f.as_ptr(), self.fd(), t.as_ptr(), 0) }) {
                Ok(_) => {
                    // If the temporary name can't go, `to` is still in place.
                    // SAFETY: as above.
                    unsafe { libc::unlinkat(self.fd(), f.as_ptr(), 0) };
                    return Ok(());
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(e),
                Err(_) => {}
            }
        }
        // Claim `to` by creating it exclusively (atomic on local disks, SMB
        // and NFS 3 or later). On a local disk, move the finished file over
        // that claim: only programs on this computer that can write here
        // could swap `to` in between. On a share, other computers could, so
        // copy into the claim instead and never move over anything.
        let mut out = self.create_new(to, false)?;
        let done = if how.shared {
            self.open_at(from, libc::O_RDONLY, 0)
                .and_then(|mut inp| std::io::copy(&mut inp, &mut out))
                .and_then(|_| out.sync_all())
                .map(|_| self.remove(from, Path::new("")))
        } else {
            self.rename(from, to)
        };
        done.inspect_err(|_| {
            // Remove the claim, if it's still ours.
            use std::os::unix::fs::MetadataExt;
            let ours = out.metadata().map(|m| (m.dev(), m.ino())).ok();
            let now = self.open_at(to, libc::O_RDONLY | libc::O_NONBLOCK, 0).and_then(|f| f.metadata());
            if now.is_ok_and(|m| Some((m.dev(), m.ino())) == ours) {
                self.remove(to, Path::new(""));
            }
        })
    }

    /// `renameat2(RENAME_NOREPLACE)` (Linux) or `renameatx_np(RENAME_EXCL)`
    /// (macOS) in this folder. `Unsupported` where the system or the file
    /// system can't (NFS on Linux, smbfs, nfs and msdos on macOS).
    fn rename_noreplace(&self, from: &std::ffi::CStr, to: &std::ffi::CStr) -> std::io::Result<()> {
        use std::io::{Error as IoError, ErrorKind};
        #[cfg(any(target_os = "linux", target_os = "android"))]
        // SAFETY: renameat2 reads the two NUL-terminated names only. Called
        // through syscall, which older C libraries without it also have.
        let r = unsafe {
            libc::syscall(libc::SYS_renameat2, self.fd(), from.as_ptr(), self.fd(), to.as_ptr(), libc::RENAME_NOREPLACE)
                as libc::c_int
        };
        #[cfg(target_os = "macos")]
        // SAFETY: renameatx_np reads the two NUL-terminated names only.
        let r = unsafe { libc::renameatx_np(self.fd(), from.as_ptr(), self.fd(), to.as_ptr(), libc::RENAME_EXCL) };
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        let r = {
            let _ = (from, to);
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

#[cfg(not(unix))]
impl FolderHandle {
    fn open(folder: &Path) -> std::io::Result<FolderHandle> {
        std::fs::canonicalize(folder).map(FolderHandle)
    }

    fn create_new(&self, name: &std::ffi::OsStr, _private: bool) -> std::io::Result<std::fs::File> {
        std::fs::OpenOptions::new().write(true).create_new(true).open(self.0.join(name))
    }

    fn remove(&self, _name: &std::ffi::OsStr, path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    /// The file at `path` is still in the folder it was made in, and holds
    /// what was written (flushed here).
    fn check_and_sync(&self, _name: &std::ffi::OsStr, path: &Path) -> std::io::Result<bool> {
        if std::fs::canonicalize(path)?.parent() != Some(self.0.as_path()) {
            return Ok(false);
        }
        // Windows can flush only a file opened for writing.
        std::fs::OpenOptions::new().write(true).open(path)?.sync_all()?;
        Ok(true)
    }

    /// Windows has no folder flush, and doesn't need one.
    fn sync(&self) {}
}

/// What a file system offers to move a file in without replacing one.
#[derive(Clone, Copy, Debug)]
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

/// Move the finished temporary file onto `dest`, which must be the file
/// it was reserved for. With `replace` false, an existing `dest` is never
/// replaced, even one that appeared while the file was being written,
/// even by another computer writing to the same network share: the move
/// fails instead with "… already exists".
///
/// The file's contents and the move are flushed to disk here, so a crash
/// right after can't leave `dest` gone or empty.
///
/// Not replacing takes, in order, what the file system offers:
/// 1. a one-step no-replace move (`renameat2` `RENAME_NOREPLACE` on
///    Linux, `renameatx_np` `RENAME_EXCL` on macOS, `MoveFileExW` without
///    `MOVEFILE_REPLACE_EXISTING` on Windows, which on an SMB share asks
///    the server not to replace). Not used on SMB shares on Linux, whose
///    client only checks its cache (see `FolderHandle::no_replace`).
/// 2. a hard link, which fails atomically when `dest` exists, also on SMB
///    and NFS servers (the open(2) manual recommends `link` for exactly
///    this on NFS). Then the temporary name goes.
/// 3. neither (FAT and exFAT drives on macOS, some FUSE file systems; SMB
///    shares on macOS, whose smbfs has neither): `dest` is claimed by
///    creating it exclusively. On a local drive the file is then moved
///    over that claim; on a network share, where another computer could
///    swap the claim for its own file in between, the file is copied into
///    the claim instead (slower: it crosses the network twice), so even
///    then nothing is ever replaced. This is how a share without atomic
///    moves fails closed without refusing to write.
pub fn publish(mut tmp: TempFile, dest: &Path, replace: bool) -> Result<()> {
    let to = dest.file_name().ok_or_else(|| Error::msg(format!("bad output path {}", dest.display())))?;
    if folder_of(dest) != folder_of(&tmp.path) {
        return Err(Error::msg(format!("{} isn't beside {}", tmp.path.display(), dest.display())));
    }
    let folder = folder_of(dest);
    if !tmp.dir.check_and_sync(&tmp.name, &tmp.path).at(&tmp.path)? {
        return Err(Error::msg(format!(
            "{} was moved or replaced while a file was being written in it, so the file wasn't saved",
            folder.display()
        )));
    }
    #[cfg(unix)]
    let r = if replace {
        tmp.dir.rename(&tmp.name, to)
    } else {
        let how = tmp.dir.no_replace();
        tmp.dir.move_new(&tmp.name, to, how)
    };
    #[cfg(not(unix))]
    let _ = to;
    #[cfg(not(unix))]
    let r = if replace {
        std::fs::rename(&tmp.path, dest)
    } else {
        // Hard link, then claim and move, as on Unix (see above), for a
        // file system that can't (none known: FAT, exFAT and SMB all can).
        match rename_noreplace_windows(&tmp.path, dest) {
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => match std::fs::hard_link(&tmp.path, dest) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&tmp.path);
                    Ok(())
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
                Err(_) => std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(dest)
                    .and_then(|_| std::fs::rename(&tmp.path, dest)),
            },
            r => r,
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
/// and a failure leaves no half file and the old `dest` untouched.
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
    let tmp = reserve_temp_as(dest, private)?;
    // The temporary file goes on any error, or if `f` panics (when `tmp`
    // is dropped).
    let v = f(tmp.path())?;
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
    write_new_or_replacing(dest, replace, |tmp| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).truncate(true).open(tmp).at(tmp)?;
        f.write_all(bytes).at(tmp)?;
        f.sync_all().at(tmp)?;
        Ok(())
    })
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
        let tmp = t.path().to_path_buf();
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
        for (atomic_move, hard_link, shared) in [
            (true, false, false),
            (false, true, false),
            (false, false, false), // FAT on macOS: claim, then move
            (false, false, true),  // smbfs on macOS: claim, then copy in
        ] {
            let how = NoReplace { atomic_move, hard_link, shared };
            let dir = tempfile::tempdir().unwrap();
            let dest = dir.path().join("out.flac");
            let t = reserve_temp(&dest).unwrap();
            std::fs::write(t.path(), b"new").unwrap();
            std::fs::write(&dest, b"theirs").unwrap();
            let e = t.dir.move_new(&t.name, dest.file_name().unwrap(), how).unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{how:?}");
            assert_eq!(std::fs::read(&dest).unwrap(), b"theirs", "{how:?}");
            std::fs::remove_file(&dest).unwrap();
            t.dir.move_new(&t.name, dest.file_name().unwrap(), how).unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), b"new", "{how:?}");
            assert!(!t.path().exists(), "{how:?}");
        }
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
        std::fs::remove_file(t.path()).unwrap();
        std::os::unix::fs::symlink(&victim, t.path()).unwrap();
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
        assert_ne!(a.path(), b.path());
        assert_eq!(std::fs::read(a.path()).unwrap(), b"");
        let (pa, pb) = (a.path().to_path_buf(), b.path().to_path_buf());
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
