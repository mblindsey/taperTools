//! Sharing a finished show folder: upload it to archive.org's Live Music
//! Archive or its Taper's Section ([`lma`]), copy it to another folder (a NAS, a USB drive, or the folder a
//! cloud service such as Dropbox, Google Drive, Box or OneDrive keeps in
//! sync, see [`cloud_folders`]), or make a `.torrent` of it
//! ([`crate::torrent`]).
//!
//! Nothing here keeps passwords or keys: the caller passes them in for one
//! upload and decides where they are stored (the desktop app uses the
//! operating system's keychain). They are never written to the log or to
//! error messages.

pub mod lma;
pub mod photos;
pub mod policy;

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};

/// Extensions of lossy audio. The Live Music Archive and the Taper's Section
/// refuse them (archive.org makes its own MP3s), so [`lma::files`] reports
/// them. An `.m4a` can also be Apple Lossless, which `lma::files` tells
/// apart and reports on its own.
pub const LOSSY_EXTENSIONS: &[&str] = &["mp3", "ogg", "oga", "opus", "m4a", "aac", "wma"];

/// Every file in `folder` and its subfolders, as paths relative to it, in
/// natural order. Hidden files (names starting with ".") and the folders
/// they are in are skipped: they are system clutter such as `.DS_Store`.
/// Links are skipped too, so nothing outside the folder is ever read.
pub fn folder_files(folder: &Path) -> Result<Vec<PathBuf>> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        for entry in std::fs::read_dir(dir).at(dir)? {
            let entry = entry.at(dir)?;
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            let kind = entry.file_type().at(&path)?;
            if kind.is_dir() {
                walk(base, &path, out)?;
            } else if kind.is_file() {
                out.push(path.strip_prefix(base).unwrap_or(&path).to_path_buf());
            }
        }
        Ok(())
    }
    if !folder.is_dir() {
        return Err(Error::msg(format!("{} is not a folder", folder.display())));
    }
    let mut out = Vec::new();
    walk(folder, folder, &mut out)?;
    out.sort_by(|a, b| crate::util::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    Ok(out)
}

/// The total size of `files` (relative to `folder`), in bytes.
pub fn total_size(folder: &Path, files: &[PathBuf]) -> u64 {
    files.iter().filter_map(|f| std::fs::metadata(folder.join(f)).ok()).map(|m| m.len()).sum()
}

/// A folder a cloud storage app keeps in sync with its service: files
/// copied into it are uploaded by that app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudFolder {
    /// The service, e.g. "Dropbox" or "Google Drive".
    pub service: String,
    /// The folder.
    pub path: PathBuf,
}

/// The cloud sync folders on this computer (Dropbox, Google Drive, Box,
/// OneDrive, iCloud Drive), found where their apps put them by default.
pub fn cloud_folders() -> Vec<CloudFolder> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let mut found = Vec::new();
    let mut add = |service: &str, path: PathBuf| {
        if path.is_dir() && !found.iter().any(|f: &CloudFolder| f.path == path) {
            found.push(CloudFolder { service: service.into(), path });
        }
    };
    // macOS keeps the newer apps' folders under ~/Library/CloudStorage,
    // named after the service and the account ("GoogleDrive-me@x.com").
    if let Ok(entries) = std::fs::read_dir(home.join("Library/CloudStorage")) {
        let mut names: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        names.sort();
        for p in names {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            let service = cloud_service_of(&name);
            if let Some(service) = service {
                // Google Drive's files are inside "My Drive".
                let inner = p.join("My Drive");
                add(service, if inner.is_dir() { inner } else { p });
            }
        }
    }
    add("Dropbox", home.join("Dropbox"));
    add("Google Drive", home.join("Google Drive").join("My Drive"));
    add("Google Drive", home.join("Google Drive"));
    add("Google Drive", home.join("My Drive"));
    add("Box", home.join("Box"));
    add("Box", home.join("Box Sync"));
    add("OneDrive", home.join("OneDrive"));
    add("iCloud Drive", home.join("Library/Mobile Documents/com~apple~CloudDocs"));
    if cfg!(windows) {
        // Google Drive for desktop shows up as a drive letter, G: by default.
        add("Google Drive", PathBuf::from(r"G:\My Drive"));
    }
    found
}

/// The service a `~/Library/CloudStorage` folder belongs to.
fn cloud_service_of(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    [("dropbox", "Dropbox"), ("googledrive", "Google Drive"), ("box", "Box"), ("onedrive", "OneDrive")]
        .into_iter()
        .find(|(prefix, _)| lower.starts_with(prefix))
        .map(|(_, service)| service)
}

/// Copy the show folder `folder` into `dest`, as `dest/<folder's name>`, and
/// return that new folder. Each file is checked after copying (its size, and
/// its bytes read back). Files already there are refused unless `overwrite`.
/// `progress(done, total)` is in bytes; returning `false` from `keep_going`
/// stops between blocks.
pub fn copy_folder(
    folder: &Path,
    dest: &Path,
    overwrite: bool,
    mut progress: impl FnMut(u64, u64),
    keep_going: impl Fn() -> bool,
) -> Result<PathBuf> {
    let name = folder.file_name().ok_or_else(|| Error::msg(format!("{} has no folder name", folder.display())))?;
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let target = canon(dest).join(name);
    let source = canon(folder);
    if target.starts_with(&source) || source.starts_with(&target) {
        return Err(Error::msg(
            "The destination is inside the show folder (or the other way round): pick another one.",
        ));
    }
    let files = folder_files(folder)?;
    if !overwrite {
        if let Some(f) = files.iter().find(|f| target.join(f).exists()) {
            return Err(Error::msg(format!(
                "{} is already there: tick \"Replace files already there\" or pick another destination.",
                target.join(f).display()
            )));
        }
    }
    // Nothing is written through a link already in the destination: it
    // could lead outside the folder picked, or back into the show folder.
    for f in &files {
        refuse_links(&canon(dest), &Path::new(name).join(f))?;
    }
    let total = total_size(folder, &files);
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    for f in &files {
        let (src, dst) = (folder.join(f), target.join(f));
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).at(parent)?;
        }
        // Checked again now the folders are made, in case a link appeared
        // in the destination while earlier files were copying.
        refuse_links(&canon(dest), &Path::new(name).join(f))?;
        // Copied to a temporary file beside it, checked, then moved into
        // place: stopping, a failure or a panic leaves an earlier copy as
        // it was and no temporary file.
        let tmp = crate::util::reserve_temp(&dst)?;
        let guard = crate::util::TempGuard::new(&tmp);
        let copied = (|| -> Result<()> {
            let mut input = File::open(&src).at(&src)?;
            let mut output = std::fs::OpenOptions::new().write(true).truncate(true).open(&tmp).at(&tmp)?;
            loop {
                if !keep_going() {
                    return Err(Error::msg("stopped"));
                }
                let n = input.read(&mut buf).at(&src)?;
                if n == 0 {
                    break;
                }
                output.write_all(&buf[..n]).at(&tmp)?;
                done += n as u64;
                progress(done, total);
            }
            output.sync_all().at(&tmp)?;
            drop(output);
            if !same_contents(&src, &tmp)? {
                return Err(Error::msg(format!("{} doesn't match the original after copying", dst.display())));
            }
            Ok(())
        })();
        copied?;
        crate::util::publish(&tmp, &dst, overwrite)?;
        guard.keep();
    }
    Ok(target)
}

/// Fail if any part of `root/rel` that already exists is a link.
fn refuse_links(root: &Path, rel: &Path) -> Result<()> {
    let mut p = root.to_path_buf();
    for c in rel.components() {
        p.push(c);
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(Error::msg(format!(
                    "{} in the destination is a link; TaperTools doesn't copy through links. Pick another destination.",
                    p.display()
                )))
            }
            Ok(_) => {}
            // Nothing there yet: nothing below it either.
            Err(_) => return Ok(()),
        }
    }
    Ok(())
}

/// Whether two files hold the same bytes.
fn same_contents(a: &Path, b: &Path) -> Result<bool> {
    if std::fs::metadata(a).at(a)?.len() != std::fs::metadata(b).at(b)?.len() {
        return Ok(false);
    }
    let (mut fa, mut fb) = (File::open(a).at(a)?, File::open(b).at(b)?);
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let n = read_full(&mut fa, &mut ba).at(a)?;
        let m = read_full(&mut fb, &mut bb).at(b)?;
        if n != m || ba[..n] != bb[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn read_full(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_copies_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let show = tmp.path().join("gd1977-05-08.sbd.flac16");
        std::fs::create_dir_all(show.join("artwork")).unwrap();
        std::fs::write(show.join("gd1977-05-08t10.flac"), b"ten").unwrap();
        std::fs::write(show.join("gd1977-05-08t02.flac"), vec![7u8; 3 << 20]).unwrap();
        std::fs::write(show.join("artwork/cover.jpg"), b"jpg").unwrap();
        std::fs::write(show.join(".DS_Store"), b"junk").unwrap();
        let files = folder_files(&show).unwrap();
        let names: Vec<String> = files.iter().map(|f| crate::util::rel_slash(f, Path::new(""))).collect();
        assert_eq!(names, ["artwork/cover.jpg", "gd1977-05-08t02.flac", "gd1977-05-08t10.flac"]);

        let dest = tmp.path().join("nas");
        std::fs::create_dir(&dest).unwrap();
        let mut last = (0, 0);
        let out = copy_folder(&show, &dest, false, |d, t| last = (d, t), || true).unwrap();
        assert_eq!(out, dest.canonicalize().unwrap().join("gd1977-05-08.sbd.flac16"));
        assert_eq!(last.0, last.1);
        assert_eq!(std::fs::read(out.join("artwork/cover.jpg")).unwrap(), b"jpg");
        assert!(!out.join(".DS_Store").exists());
        // A second copy is refused unless replacing is allowed.
        assert!(copy_folder(&show, &dest, false, |_, _| {}, || true).is_err());
        copy_folder(&show, &dest, true, |_, _| {}, || true).unwrap();
        // Copying a folder into itself is refused.
        assert!(copy_folder(&show, &show, true, |_, _| {}, || true).is_err());
        // Stopping leaves no half-written file behind.
        let other = tmp.path().join("usb");
        std::fs::create_dir(&other).unwrap();
        assert!(copy_folder(&show, &other, false, |_, _| {}, || false).is_err());
        assert!(!other.join("gd1977-05-08.sbd.flac16/artwork/cover.jpg").exists());
        // Stopping a replacing copy keeps the earlier copy whole.
        let earlier = std::fs::read(out.join("gd1977-05-08t02.flac")).unwrap();
        std::fs::write(show.join("gd1977-05-08t02.flac"), vec![9u8; 3 << 20]).unwrap();
        let calls = std::cell::Cell::new(0);
        let stop_midway = || {
            calls.set(calls.get() + 1);
            calls.get() < 3
        };
        assert!(copy_folder(&show, &dest, true, |_, _| {}, stop_midway).is_err());
        assert_eq!(std::fs::read(out.join("gd1977-05-08t02.flac")).unwrap(), earlier);
        let leftovers: Vec<_> = std::fs::read_dir(&out)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".taper-tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn never_copies_through_links_in_the_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let show = tmp.path().join("show");
        std::fs::create_dir_all(show.join("artwork")).unwrap();
        std::fs::write(show.join("artwork/cover.jpg"), b"jpg").unwrap();
        let outside = tmp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let dest = tmp.path().join("nas");
        std::fs::create_dir_all(dest.join("show")).unwrap();
        std::os::unix::fs::symlink(&outside, dest.join("show/artwork")).unwrap();
        let e = copy_folder(&show, &dest, true, |_, _| {}, || true).unwrap_err().to_string();
        assert!(e.contains("is a link"), "{e}");
        assert!(!outside.join("cover.jpg").exists());
    }

    #[test]
    fn names_cloud_services() {
        assert_eq!(cloud_service_of("GoogleDrive-me@example.com"), Some("Google Drive"));
        assert_eq!(cloud_service_of("Dropbox"), Some("Dropbox"));
        assert_eq!(cloud_service_of("Box-Box"), Some("Box"));
        assert_eq!(cloud_service_of("OneDrive-Personal"), Some("OneDrive"));
        assert_eq!(cloud_service_of("Other"), None);
    }
}
