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

/// True when `p`'s extension is one of `exts` (case-insensitive, without dots).
pub fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e))).unwrap_or(false)
}

/// Reserve a new, empty temporary file next to `dest` and return its path.
///
/// The name is hidden (`.NAME.PID-N.taper-tmp`), unique to this process and
/// call, and the file is created exclusively: an existing file or link of
/// that name (a leftover, or one planted to point elsewhere) is never
/// opened or followed, so writing the temporary file can't truncate some
/// other file, and two writers never share one.
pub fn reserve_temp(dest: &Path) -> Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = dest.file_name().ok_or_else(|| Error::msg(format!("bad output path {}", dest.display())))?;
    for _ in 0..100 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(name);
        tmp_name.push(format!(".{}-{n}.taper-tmp", std::process::id()));
        let tmp = dest.with_file_name(tmp_name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(_) => return Ok(tmp),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io { path: tmp, source: e }),
        }
    }
    Err(Error::msg(format!("couldn't make a temporary file next to {}", dest.display())))
}

/// Move the finished temporary file `tmp` onto `dest`. With `replace`
/// false, an existing `dest` is never replaced, even one that appeared
/// while the file was being written: the move fails instead.
pub fn publish(tmp: &Path, dest: &Path, replace: bool) -> Result<()> {
    let r = if replace {
        std::fs::rename(tmp, dest)
    } else {
        // A hard link fails when `dest` exists, atomically; then the
        // temporary name goes (if it can't, `dest` is still in place, so
        // that isn't an error). File systems without hard links (FAT/exFAT
        // drives, some network shares) claim `dest` by creating it
        // exclusively, which is just as atomic, and then move the finished
        // file over that empty claim of ours.
        match std::fs::hard_link(tmp, dest) {
            Ok(()) => {
                let _ = std::fs::remove_file(tmp);
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
            Err(_) => claim_then_rename(tmp, dest),
        }
    };
    r.map_err(|e| {
        let _ = std::fs::remove_file(tmp);
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            Error::msg(format!("{} already exists", dest.display()))
        } else {
            Error::Io { path: dest.to_path_buf(), source: e }
        }
    })
}

/// The no-replace publish where hard links aren't available.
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
    let tmp = reserve_temp(dest)?;
    match f(&tmp) {
        Ok(v) => {
            // On Windows this fails when another program has `dest` open (a
            // player, say); the hidden temporary file goes either way.
            publish(&tmp, dest, replace)?;
            Ok(v)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Write `bytes` to `dest` through a temporary file, so the previous `dest`
/// (a project, settings) survives a failed or interrupted write.
pub fn write_file_replacing(dest: &Path, bytes: &[u8]) -> Result<()> {
    write_replacing(dest, |tmp| {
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
/// ignoring letter case on Windows and macOS.
pub fn check_batch_outputs(pairs: &[(&[PathBuf], PathBuf)]) -> Result<()> {
    let key = |p: &Path| -> PathBuf {
        let real = std::fs::canonicalize(p).unwrap_or_else(|_| match (p.parent(), p.file_name()) {
            (Some(d), Some(n)) => std::fs::canonicalize(if d.as_os_str().is_empty() { Path::new(".") } else { d })
                .unwrap_or_else(|_| d.to_path_buf())
                .join(n),
            _ => p.to_path_buf(),
        });
        // Folders that ignore case (the default on Windows and macOS, but
        // either can be set up the other way) compare names without it.
        if real.parent().is_some_and(ignores_case) {
            PathBuf::from(real.to_string_lossy().to_lowercase())
        } else {
            real
        }
    };
    let outs: Vec<PathBuf> = pairs.iter().map(|(_, d)| key(d)).collect();
    for (i, out) in outs.iter().enumerate() {
        if let Some(j) = outs[..i].iter().position(|o| o == out) {
            return Err(Error::msg(format!(
                "{} and {} would both be written to {}: rename one, or use another output folder",
                pairs[j].0.first().map(|p| p.display().to_string()).unwrap_or_default(),
                pairs[i].0.first().map(|p| p.display().to_string()).unwrap_or_default(),
                pairs[i].1.display()
            )));
        }
        for (j, (inputs, _)) in pairs.iter().enumerate() {
            if j == i {
                continue;
            }
            if let Some(input) = inputs.iter().find(|p| key(p) == *out) {
                return Err(Error::msg(format!(
                    "{} would be written over {}, which is also being read: use another output folder or format",
                    pairs[i].1.display(),
                    input.display()
                )));
            }
        }
    }
    Ok(())
}

/// Whether the file system holding the folder `dir` treats names that
/// differ only in case as the same: tried by looking up the folder (or the
/// nearest one above with a letter in its name) under its name in other
/// case. When it can't be told, the platform's usual answer.
fn ignores_case(dir: &Path) -> bool {
    let mut d = dir;
    while let Some(name) = d.file_name().and_then(|n| n.to_str()) {
        let flipped: String = name
            .chars()
            .map(|c| if c.is_lowercase() { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() })
            .collect();
        if flipped != name {
            let other = d.with_file_name(flipped);
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let same = |a: &std::fs::Metadata, b: &std::fs::Metadata| a.dev() == b.dev() && a.ino() == b.ino();
                if let Ok(m) = std::fs::metadata(d) {
                    return std::fs::metadata(&other).is_ok_and(|o| same(&m, &o));
                }
            }
            #[cfg(not(unix))]
            if d.exists() {
                return other.exists();
            }
            break;
        }
        match d.parent() {
            Some(p) => d = p,
            None => break,
        }
    }
    cfg!(any(windows, target_os = "macos"))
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
/// TaperTools read, say, a key file elsewhere on the computer. A leading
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
        // Distinct outputs, and in place, are fine.
        check_batch_outputs(&[(&a, d.join("out/a.flac")), (&b, d.join("out/b.flac")), (&f, d.join("out/song.flac"))])
            .unwrap();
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
