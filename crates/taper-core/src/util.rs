//! Small helpers shared by the operations.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, IoContext, Result};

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

pub fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e))).unwrap_or(false)
}

/// Write to a temporary file next to `dest`, then move it into place, so an
/// output can safely replace its own input and a failure leaves no half file.
pub fn write_replacing<T>(dest: &Path, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let name = dest.file_name().ok_or_else(|| Error::msg(format!("bad output path {}", dest.display())))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(".taper-tmp");
    let tmp = dest.with_file_name(tmp_name);
    match f(&tmp) {
        Ok(v) => {
            std::fs::rename(&tmp, dest).at(dest)?;
            Ok(v)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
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
pub fn resolve_listed(base: &Path, listed: &str) -> PathBuf {
    let mut p = base.to_path_buf();
    for part in listed.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        p.push(part);
    }
    p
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
    fn natural_order() {
        let mut v = vec!["d1t10.flac", "d1t2.flac", "D1t01.flac", "d2t1.flac"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["D1t01.flac", "d1t2.flac", "d1t10.flac", "d2t1.flac"]);
    }

    #[test]
    fn listed_paths() {
        let p = resolve_listed(Path::new("/x"), "disc1\\t01.flac");
        assert_eq!(p, Path::new("/x").join("disc1").join("t01.flac"));
    }
}
