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

/// Reserve a new, empty temporary file next to `dest` and return its path.
///
/// The name is hidden (`.NAME.PID-N.taper-tmp`), unique to this process and
/// call, and the file is created exclusively: an existing file or link of
/// that name (a leftover, or one planted to point elsewhere) is never
/// opened or followed, so writing the temporary file can't truncate some
/// other file, and two writers never share one.
pub fn reserve_temp(dest: &Path) -> Result<PathBuf> {
    reserve_temp_as(dest, false)
}

/// [`reserve_temp`] for a file that will hold secrets (API keys): on macOS
/// and Linux it is created readable by this user only (mode 600), so it is
/// never readable by others, even empty. (On Windows, files in the per-user
/// folders it's used in are private to the user already.)
pub fn reserve_temp_private(dest: &Path) -> Result<PathBuf> {
    reserve_temp_as(dest, true)
}

fn reserve_temp_as(dest: &Path, private: bool) -> Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = dest.file_name().ok_or_else(|| Error::msg(format!("bad output path {}", dest.display())))?;
    for _ in 0..100 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(name);
        tmp_name.push(format!(".{}-{n}.taper-tmp", std::process::id()));
        let tmp = dest.with_file_name(tmp_name);
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        match opts.open(&tmp) {
            Ok(_) => return Ok(tmp),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io { path: tmp, source: e }),
        }
    }
    Err(Error::msg(format!("couldn't make a temporary file next to {}", dest.display())))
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

/// Removes a temporary file when dropped (on an error return or a panic)
/// unless [`TempGuard::keep`] was called after it was moved into place.
pub struct TempGuard<'a>(Option<&'a Path>);

impl<'a> TempGuard<'a> {
    pub fn new(tmp: &'a Path) -> TempGuard<'a> {
        TempGuard(Some(tmp))
    }
    /// The file has been published: leave its old name alone.
    pub fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for TempGuard<'_> {
    fn drop(&mut self) {
        if let Some(p) = self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Move the finished temporary file `tmp` onto `dest`. With `replace`
/// false, an existing `dest` is never replaced, even one that appeared
/// while the file was being written: the move fails instead.
///
/// `tmp` should already be on disk ([`sync_file`]): the move is made
/// durable here, so a crash right after can't leave `dest` gone or empty.
pub fn publish(tmp: &Path, dest: &Path, replace: bool) -> Result<()> {
    use std::io::ErrorKind;
    let r = if replace {
        std::fs::rename(tmp, dest)
    } else {
        // A move that refuses to replace, where the system has one (Linux,
        // macOS, Windows; FAT/exFAT drives included). Otherwise a hard link,
        // which also fails when `dest` exists, atomically; then the
        // temporary name goes (if it can't, `dest` is still in place, so
        // that isn't an error). Last, for file systems with neither (some
        // network shares): claim `dest` by creating it exclusively and move
        // the finished file over that empty claim of ours.
        match rename_noreplace(tmp, dest) {
            Err(e) if e.kind() == ErrorKind::Unsupported => match std::fs::hard_link(tmp, dest) {
                Ok(()) => {
                    let _ = std::fs::remove_file(tmp);
                    Ok(())
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
                Err(_) => claim_then_rename(tmp, dest),
            },
            r => r,
        }
    };
    match r {
        Ok(()) => {
            sync_dir(dest);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(tmp);
            if e.kind() == ErrorKind::AlreadyExists {
                Err(Error::msg(format!("{} already exists", dest.display())))
            } else {
                Err(Error::Io { path: dest.to_path_buf(), source: e })
            }
        }
    }
}

/// Put a finished file's contents on disk before it is moved into place.
pub fn sync_file(path: &Path) -> Result<()> {
    // Windows can flush only a file opened for writing.
    std::fs::OpenOptions::new().write(true).open(path).and_then(|f| f.sync_all()).at(path)
}

/// Make a move in `path`'s folder durable (Unix; Windows has no equivalent
/// and doesn't need one). Best effort.
fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Move `tmp` to `dest` unless `dest` exists, in one step. Fails with
/// `Unsupported` where the system or the file system can't.
fn rename_noreplace(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    use std::io::{Error as IoError, ErrorKind};
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = |p: &Path| {
            std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| IoError::from(ErrorKind::InvalidInput))
        };
        let (from, to) = (c(tmp)?, c(dest)?);
        #[cfg(target_os = "linux")]
        // SAFETY: renameat2 reads the two NUL-terminated paths only.
        let r = unsafe {
            libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), 1u32) as i32
        };
        #[cfg(target_os = "macos")]
        let r = {
            extern "C" {
                fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32;
            }
            const RENAME_EXCL: u32 = 0x4;
            // SAFETY: renamex_np reads the two NUL-terminated paths only.
            unsafe { renamex_np(from.as_ptr(), to.as_ptr(), RENAME_EXCL) }
        };
        if r == 0 {
            return Ok(());
        }
        let e = IoError::last_os_error();
        return match e.raw_os_error() {
            Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP) => Err(ErrorKind::Unsupported.into()),
            #[allow(unreachable_patterns)]
            Some(libc::EOPNOTSUPP) => Err(ErrorKind::Unsupported.into()),
            _ => Err(e),
        };
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        let w = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let (from, to) = (w(tmp), w(dest));
        // Without MOVEFILE_REPLACE_EXISTING the move fails if `dest` exists.
        // SAFETY: both are NUL-terminated wide strings that outlive the call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } != 0 {
            return Ok(());
        }
        return Err(IoError::last_os_error());
    }
    #[allow(unreachable_code)]
    {
        let _ = (tmp, dest);
        Err(ErrorKind::Unsupported.into())
    }
}

/// The no-replace publish where neither a no-replace move nor hard links
/// are available. A crash between the two steps leaves an empty `dest`.
fn claim_then_rename(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(dest)?;
    std::fs::rename(tmp, dest).inspect_err(|_| {
        let _ = std::fs::remove_file(dest);
    })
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
    // The temporary file goes on any error, or if `f` panics.
    let guard = TempGuard::new(&tmp);
    let v = f(&tmp)?;
    sync_file(&tmp)?;
    // On Windows this fails when another program has `dest` open (a
    // player, say).
    publish(&tmp, dest, replace)?;
    guard.keep();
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
        let (tmp, dest) = (dir.path().join("t"), dir.path().join("d"));
        std::fs::write(&tmp, b"new").unwrap();
        std::fs::write(&dest, b"theirs").unwrap();
        // The one-step no-replace move, where the system has it.
        match rename_noreplace(&tmp, &dest) {
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {}
            r => assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::AlreadyExists),
        }
        assert_eq!(std::fs::read(&dest).unwrap(), b"theirs");
        let e = publish(&tmp, &dest, false).unwrap_err();
        assert!(e.to_string().ends_with("already exists"), "{e}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"theirs");
        assert!(!tmp.exists(), "the temporary file goes");
        std::fs::write(&tmp, b"new").unwrap();
        std::fs::remove_file(&dest).unwrap();
        publish(&tmp, &dest, false).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert!(!tmp.exists());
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
    fn without_hard_links_an_existing_file_is_still_kept() {
        // The fallback for FAT/exFAT drives: claiming `dest` fails, atomically,
        // when anything is already there.
        let dir = tempfile::tempdir().unwrap();
        let (tmp, dest) = (dir.path().join("t"), dir.path().join("d"));
        std::fs::write(&tmp, b"new").unwrap();
        std::fs::write(&dest, b"theirs").unwrap();
        let e = claim_then_rename(&tmp, &dest).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&dest).unwrap(), b"theirs");
        std::fs::remove_file(&dest).unwrap();
        claim_then_rename(&tmp, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert!(!tmp.exists());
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
        assert_ne!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), b"");
        std::fs::remove_file(&a).unwrap();
        std::fs::remove_file(&b).unwrap();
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
