//! Sharing a finished show folder: upload it to the Live Music Archive
//! ([`lma`]), copy it to another folder (a NAS, a USB drive, or the folder a
//! cloud service such as Dropbox, Google Drive, Box or OneDrive keeps in
//! sync, see [`cloud_folders`]), or make a `.torrent` of it
//! ([`crate::torrent`]).
//!
//! Nothing here keeps passwords or keys: the caller passes them in for one
//! upload and decides where they are stored (the desktop app uses the
//! operating system's keychain). They are never written to the log or to
//! error messages.

pub mod lma;

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};

/// Extensions of lossy audio. The Live Music Archive refuses them next to
/// lossless files (it makes its own MP3s), so [`lma::files`] reports them.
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
    let total = total_size(folder, &files);
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    for f in &files {
        let (src, dst) = (folder.join(f), target.join(f));
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).at(parent)?;
        }
        let mut input = File::open(&src).at(&src)?;
        let mut output = File::create(&dst).at(&dst)?;
        loop {
            if !keep_going() {
                drop(output);
                let _ = std::fs::remove_file(&dst);
                return Err(Error::msg("stopped"));
            }
            let n = input.read(&mut buf).at(&src)?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n]).at(&dst)?;
            done += n as u64;
            progress(done, total);
        }
        output.sync_all().at(&dst)?;
        drop(output);
        if !same_contents(&src, &dst)? {
            return Err(Error::msg(format!("{} doesn't match the original after copying", dst.display())));
        }
    }
    Ok(target)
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
