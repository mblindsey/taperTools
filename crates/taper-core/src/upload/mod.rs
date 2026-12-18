//! Sharing a finished show folder: upload it to archive.org's Live Music
//! Archive or its Taper's Section ([`lma`]), copy it to another folder (a NAS, a USB drive, or the folder a
//! cloud service such as Dropbox, Google Drive, Box, OneDrive, iCloud Drive or
//! Proton Drive keeps in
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
    /// The button's label: the service, e.g. "Dropbox" or "Google Drive",
    /// followed by the account in brackets when the same service has more
    /// than one folder ("OneDrive (Personal)", "OneDrive (Contoso)").
    pub service: String,
    /// The folder.
    pub path: PathBuf,
}

/// The cloud sync folders on this computer (Dropbox, Google Drive, Box,
/// OneDrive, iCloud Drive, Proton Drive), found where their apps put them
/// by default.
pub fn cloud_folders() -> Vec<CloudFolder> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let registered = if cfg!(windows) { windows_sync_roots() } else { Vec::new() };
    cloud_folders_in(&home, &registered, cfg!(windows))
}

/// The sync folders apps have registered with Windows (OneDrive, Dropbox,
/// Google Drive, Box, iCloud, Proton Drive and any other app using
/// Windows' Cloud Files API do), read from the registry with `reg query`
/// (Windows' own reg.exe by its full path, never one found by name).
fn windows_sync_roots() -> Vec<(String, Option<String>, PathBuf)> {
    let mut cmd = std::process::Command::new(crate::util::reg_exe());
    cmd.args(["query", SYNC_ROOT_MANAGER, "/s"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window flashing up.
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output() {
        Ok(out) if out.status.success() => parse_sync_roots(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

const SYNC_ROOT_MANAGER: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";

/// Sync folders from `reg query <SyncRootManager> /s`. Each app registers
/// a key named `<app>!<user's SID>!<account>`; its `UserSyncRoots` subkey
/// holds the folder, under the user's SID. Every user's folders are
/// listed there: the caller keeps only folders it can open.
fn parse_sync_roots(text: &str) -> Vec<(String, Option<String>, PathBuf)> {
    let mut found = Vec::new();
    let mut root_id: Option<String> = None;
    for line in text.lines() {
        if line.starts_with("HKEY_") {
            // A key: remember it only if it is a UserSyncRoots subkey.
            root_id =
                line.trim_end().strip_suffix(r"\UserSyncRoots").and_then(|k| k.rsplit('\\').next()).map(str::to_string);
            continue;
        }
        let Some(id) = &root_id else { continue };
        // A value: "    <name>    REG_SZ    <data>".
        let mut parts = line.trim().splitn(3, "    ");
        let (Some(_name), Some(kind), Some(data)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if kind != "REG_SZ" && kind != "REG_EXPAND_SZ" {
            continue;
        }
        let mut fields = id.split('!');
        let app = fields.next().unwrap_or_default();
        let account = fields.nth(1).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string);
        found.push((app_label(app), account, PathBuf::from(data.trim())));
    }
    found
}

/// [`cloud_folders`] for the home folder `home`.
///
/// The same folder is often reachable two ways: on macOS, `~/OneDrive` or
/// `~/Dropbox` is usually a link to the app's folder under
/// `~/Library/CloudStorage`. Folders are compared with their links
/// resolved, so each shows once. Empty folders are left out: they are what
/// an app leaves behind when it was installed (OneDrive comes with
/// Microsoft 365) but never signed in, or was signed out, and copying
/// into one uploads nothing.
/// `registered` are the folders the system itself lists (Windows' sync
/// roots), taken first.
fn cloud_folders_in(home: &Path, registered: &[(String, Option<String>, PathBuf)], windows: bool) -> Vec<CloudFolder> {
    // (service, account, folder), and each folder with links resolved.
    let mut found: Vec<(String, Option<String>, PathBuf)> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut add = |service: String, account: Option<String>, path: PathBuf| {
        let Ok(real) = std::fs::canonicalize(&path) else { return };
        if real.is_dir() && !is_empty_dir(&real) && !seen.contains(&real) {
            seen.push(real);
            found.push((service, account, path));
        }
    };
    for (service, account, path) in registered {
        add(service.clone(), account.clone(), path.clone());
    }
    // macOS keeps every current sync app's folder under
    // ~/Library/CloudStorage (apps using Apple's File Provider must), named
    // after the app and the account ("GoogleDrive-me@x.com",
    // "OneDrive-Personal", "ProtonDrive-me@proton.me-folder"), so every
    // folder there is listed, whatever the service.
    for p in sorted_entries(&home.join("Library/CloudStorage")) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let (service, account) = cloud_service_of(&name);
        // Google Drive's files are inside "My Drive", Proton Drive's
        // inside "My files" on some versions.
        let inner = ["My Drive", "My files"].iter().map(|d| p.join(d)).find(|d| d.is_dir());
        add(service, account, inner.unwrap_or(p));
    }
    add("Dropbox".into(), None, home.join("Dropbox"));
    add("Google Drive".into(), None, home.join("Google Drive").join("My Drive"));
    add("Google Drive".into(), None, home.join("Google Drive"));
    add("Google Drive".into(), None, home.join("My Drive"));
    add("Box".into(), None, home.join("Box"));
    add("Box".into(), None, home.join("Box Sync"));
    // OneDrive: "OneDrive" for a personal account, "OneDrive - <company>"
    // for a work or school one.
    for p in sorted_entries(home) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        if name == "OneDrive" {
            add("OneDrive".into(), None, p);
        } else if let Some(company) = name.strip_prefix("OneDrive - ") {
            add("OneDrive".into(), Some(company.trim().to_string()), p);
        }
    }
    add("iCloud Drive".into(), None, home.join("Library/Mobile Documents/com~apple~CloudDocs"));
    // Proton Drive for Windows: ~/Proton Drive/<account>/My files.
    for account in sorted_entries(&home.join("Proton Drive")) {
        let name = account.file_name().unwrap_or_default().to_string_lossy().to_string();
        add("Proton Drive".into(), Some(name), account.join("My files"));
    }
    if windows {
        // Google Drive for desktop shows up as a drive letter, G: by default.
        add("Google Drive".into(), None, PathBuf::from(r"G:\My Drive"));
    }
    label_cloud_folders(found)
}

/// Button labels: just the service, unless it has more than one folder,
/// where each also names its account (or its folder, when the account
/// isn't known) so the buttons can be told apart.
fn label_cloud_folders(found: Vec<(String, Option<String>, PathBuf)>) -> Vec<CloudFolder> {
    let count = |s: &str| found.iter().filter(|f| f.0 == s).count();
    found
        .iter()
        .map(|(service, account, path)| {
            let service = if count(service) > 1 {
                let which = account
                    .clone()
                    .unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().to_string());
                format!("{service} ({which})")
            } else {
                service.to_string()
            };
            CloudFolder { service, path: path.clone() }
        })
        .collect()
}

/// The entries of `dir`, sorted; none when it can't be read.
fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        std::fs::read_dir(dir).map(|e| e.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// True for a folder holding nothing but hidden files such as `.DS_Store`.
fn is_empty_dir(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|mut e| !e.any(|e| e.is_ok_and(|e| !e.file_name().to_string_lossy().starts_with('.'))))
        .unwrap_or(true)
}

/// The service a `~/Library/CloudStorage` folder belongs to, and the
/// account its name carries. macOS names these folders `<app>-<account>`
/// ("OneDrive-Personal", "GoogleDrive-me@x.com"); any app's folder is
/// taken, so new services need no change here. Only a few names are
/// respelled for the button ("GoogleDrive" becomes "Google Drive").
fn cloud_service_of(name: &str) -> (String, Option<String>) {
    let (app, rest) = name.split_once('-').unwrap_or((name, ""));
    // Proton Drive adds "-folder" after the account.
    let rest = rest.strip_suffix("-folder").unwrap_or(rest).trim();
    // Box names its folder "Box-Box": that's no account.
    let account = (!rest.is_empty() && rest != app).then(|| rest.to_string());
    (app_label(app), account)
}

/// The button label for an app's name as the system gives it: the name
/// itself, but for a few respelled as their makers write them.
fn app_label(app: &str) -> String {
    match app {
        "GoogleDrive" | "GoogleDriveFS" | "DriveFS" => "Google Drive",
        "ProtonDrive" => "Proton Drive",
        "pCloudDrive" => "pCloud Drive",
        "iCloudDrive" => "iCloud Drive",
        app => app,
    }
    .to_string()
}

/// Copy the show folder `folder` into `dest`, as `dest/<folder's name>`, and
/// return that new folder. Its project file (`.ttproj`) isn't copied: it
/// isn't part of the show, and holds paths on this computer. Each file is checked after copying (its size, and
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
    // The project file isn't part of the show, and names folders on this
    // computer: it stays behind, as it does from archive.org and torrents.
    let files: Vec<PathBuf> =
        folder_files(folder)?.into_iter().filter(|f| !crate::util::has_ext(f, &[crate::project::EXT])).collect();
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
        // it was and no temporary file. The folder is opened once, just
        // after that check, and the file is made and moved through that
        // handle; the copy is written and read back through the file's own
        // handle, never by path (see `util::TempFile`).
        let reserved = crate::util::reserve_temp(&dst)?;
        let tmp = reserved.location();
        let copied = (|| -> Result<()> {
            let mut input = File::open(&src).at(&src)?;
            let mut output = reserved.file();
            loop {
                if !keep_going() {
                    return Err(Error::msg("stopped"));
                }
                let n = input.read(&mut buf).at(&src)?;
                if n == 0 {
                    break;
                }
                output.write_all(&buf[..n]).at(tmp)?;
                done += n as u64;
                progress(done, total);
            }
            output.sync_all().at(tmp)?;
            if !same_contents(&src, reserved.file(), tmp)? {
                return Err(Error::msg(format!("{} doesn't match the original after copying", dst.display())));
            }
            Ok(())
        })();
        copied?;
        crate::util::publish(reserved, &dst, overwrite)?;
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
                    "{} in the destination is a link; TaperBench doesn't copy through links. Pick another destination.",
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

/// Whether the file `a` and the open file `b` (read from its start; `b_path`
/// names it in errors) hold the same bytes.
fn same_contents(a: &Path, b: &File, b_path: &Path) -> Result<bool> {
    use std::io::Seek;
    let b_len = b.metadata().at(b_path)?.len();
    if std::fs::metadata(a).at(a)?.len() != b_len {
        return Ok(false);
    }
    let mut fb = b;
    fb.seek(std::io::SeekFrom::Start(0)).at(b_path)?;
    let mut fa = File::open(a).at(a)?;
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let n = read_full(&mut fa, &mut ba).at(a)?;
        let m = read_full(&mut fb, &mut bb).at(b_path)?;
        if n != m || ba[..n] != bb[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn read_full(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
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
        // The project (with this computer's paths in it) stays behind.
        std::fs::write(show.join("1977-05-08 Grateful Dead.ttproj"), b"{}").unwrap();
        let mut last = (0, 0);
        let out = copy_folder(&show, &dest, false, |d, t| last = (d, t), || true).unwrap();
        assert_eq!(out, dest.canonicalize().unwrap().join("gd1977-05-08.sbd.flac16"));
        assert_eq!(last.0, last.1);
        assert_eq!(std::fs::read(out.join("artwork/cover.jpg")).unwrap(), b"jpg");
        assert!(!out.join(".DS_Store").exists());
        assert!(!out.join("1977-05-08 Grateful Dead.ttproj").exists());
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
        let of = |n: &str| {
            let (s, a) = cloud_service_of(n);
            (s, a.unwrap_or_default())
        };
        let pair = |s: &str, a: &str| (s.to_string(), a.to_string());
        assert_eq!(of("GoogleDrive-me@example.com"), pair("Google Drive", "me@example.com"));
        assert_eq!(of("Dropbox"), pair("Dropbox", ""));
        assert_eq!(of("Box-Box"), pair("Box", ""));
        assert_eq!(of("OneDrive-Personal"), pair("OneDrive", "Personal"));
        assert_eq!(of("ProtonDrive-me@proton.me-folder"), pair("Proton Drive", "me@proton.me"));
        // A service TaperBench has never heard of still shows, by its app's name.
        assert_eq!(of("MEGA-me@example.com"), pair("MEGA", "me@example.com"));
    }

    #[test]
    fn reads_windows_sync_roots() {
        let text = "\r
HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SyncRootManager\\OneDrive!S-1-5-21-1-2-3-1001!Personal\r
    DisplayNameResource    REG_SZ    OneDrive - Personal\r
    Flags    REG_DWORD    0x22\r
\r
HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SyncRootManager\\OneDrive!S-1-5-21-1-2-3-1001!Personal\\UserSyncRoots\r
    S-1-5-21-1-2-3-1001    REG_SZ    C:\\Users\\me\\OneDrive\r
\r
HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SyncRootManager\\ProtonDrive!S-1-5-21-1-2-3-1001!me@proton.me\\UserSyncRoots\r
    S-1-5-21-1-2-3-1001    REG_SZ    C:\\Users\\me\\Proton Drive\\me\\My files\r
";
        let roots = parse_sync_roots(text);
        assert_eq!(
            roots,
            [
                ("OneDrive".into(), Some("Personal".into()), PathBuf::from(r"C:\Users\me\OneDrive")),
                (
                    "Proton Drive".into(),
                    Some("me@proton.me".into()),
                    PathBuf::from(r"C:\Users\me\Proton Drive\me\My files")
                ),
            ]
        );
    }

    #[test]
    fn registered_folders_come_first_and_once() {
        let tmp = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(tmp.path()).unwrap();
        mkfile(&home.join("OneDrive/x"));
        mkfile(&home.join("Proton Drive/me@proton.me/My files/x"));
        let registered = [("OneDrive".to_string(), Some("Personal".to_string()), home.join("OneDrive"))];
        let found = cloud_folders_in(&home, &registered, true);
        let labels: Vec<&str> = found.iter().map(|f| f.service.as_str()).collect();
        assert_eq!(labels, ["OneDrive", "Proton Drive"]);
    }

    fn mkfile(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn finds_each_cloud_folder_once_and_skips_empty_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(tmp.path()).unwrap();
        let cs = home.join("Library/CloudStorage");
        mkfile(&cs.join("OneDrive-Personal/notes.txt"));
        // ~/OneDrive is a link to the CloudStorage folder, as the app makes it.
        std::os::unix::fs::symlink(cs.join("OneDrive-Personal"), home.join("OneDrive")).unwrap();
        mkfile(&cs.join("ProtonDrive-me@proton.me-folder/show.flac"));
        mkfile(&home.join("Library/Mobile Documents/com~apple~CloudDocs/a.txt"));
        // Left behind by an app never signed in: only hidden files.
        mkfile(&home.join("Dropbox/.DS_Store"));
        std::fs::create_dir_all(home.join("Box")).unwrap();
        let found = cloud_folders_in(&home, &[], false);
        let labels: Vec<&str> = found.iter().map(|f| f.service.as_str()).collect();
        assert_eq!(labels, ["OneDrive", "Proton Drive", "iCloud Drive"]);
        assert_eq!(found[0].path, cs.join("OneDrive-Personal"));
    }

    #[test]
    fn names_the_account_when_a_service_has_two_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(tmp.path()).unwrap();
        mkfile(&home.join("Library/CloudStorage/GoogleDrive-a@example.com/My Drive/x"));
        mkfile(&home.join("Library/CloudStorage/GoogleDrive-b@example.com/My Drive/x"));
        mkfile(&home.join("OneDrive/x"));
        mkfile(&home.join("OneDrive - Contoso/x"));
        mkfile(&home.join("Proton Drive/me@proton.me/My files/x"));
        let labels: Vec<String> = cloud_folders_in(&home, &[], false).into_iter().map(|f| f.service).collect();
        assert_eq!(
            labels,
            [
                "Google Drive (a@example.com)",
                "Google Drive (b@example.com)",
                "OneDrive (OneDrive)",
                "OneDrive (Contoso)",
                "Proton Drive",
            ]
        );
    }
}
