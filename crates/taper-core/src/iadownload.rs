//! Download a show from archive.org (the Live Music Archive, the Taper's
//! Section or any item) and check every file against the MD5 archive.org
//! keeps for it, the way archive.org's own `ia download --checksum` does.
//!
//! Old shows often live on only as archive.org items, many in SHN or other
//! older formats: this brings one down as a show folder, file for file, so
//! the rest of TaperBench can verify, convert or re-share it. By default
//! only the uploader's files are fetched (the *originals*), not the MP3s,
//! Ogg files, spectrograms and other copies archive.org makes from them.
//!
//! File names come from archive.org's answer, so each must be a plain
//! relative path: one that is absolute, has `..`, or names a drive is
//! refused rather than written outside the destination. Nothing here sends
//! the user's keys: downloads of public items need none.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use md5::{Digest, Md5};

use crate::error::{Error, IoContext, Result};
use crate::online::{archive_get, net_err, percent_encode};

/// A file in an archive.org item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFile {
    /// Its path in the item, `/` between folders.
    pub name: String,
    pub size: u64,
    /// Lowercase hex; empty when archive.org lists none.
    pub md5: String,
    /// Uploaded by the uploader (not made by archive.org).
    pub original: bool,
    /// archive.org's name for the format ("Flac", "Shorten", "Text"...).
    pub format: String,
}

/// The identifier in an archive.org link (`/details/ID`, `/download/ID/...`)
/// or a bare identifier.
pub fn identifier_of(s: &str) -> Option<String> {
    let s = s.trim();
    let id = match s.split_once("/details/").or_else(|| s.split_once("/download/")) {
        Some((_, rest)) => rest.split(['/', '?', '#']).next()?,
        None if !s.contains('/') => s,
        None => return None,
    };
    let ok = (5..=100).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    ok.then(|| id.to_string())
}

/// The files in an item, from archive.org's Metadata API; `None` when there
/// is no such item.
pub fn item_contents(identifier: &str) -> Result<Option<Vec<RemoteFile>>> {
    let id = identifier_of(identifier)
        .ok_or_else(|| Error::msg(format!("{identifier:?} isn't an archive.org identifier or link")))?;
    let json = archive_get(&format!("https://archive.org/metadata/{id}"), |a, url| a.get(url).call())?;
    Ok(parse_contents(&json))
}

fn parse_contents(json: &str) -> Option<Vec<RemoteFile>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    if v.get("metadata").is_none() && v.get("created").is_none() {
        return None;
    }
    let num = |f: &serde_json::Value| f.as_u64().or_else(|| f.as_str()?.parse().ok()).unwrap_or(0);
    Some(
        v["files"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|f| {
                Some(RemoteFile {
                    name: f["name"].as_str()?.to_string(),
                    size: num(&f["size"]),
                    md5: f["md5"].as_str().unwrap_or_default().to_ascii_lowercase(),
                    original: f["source"].as_str() == Some("original"),
                    format: f["format"].as_str().unwrap_or_default().to_string(),
                })
            })
            .collect(),
    )
}

/// The files to fetch: the originals, or every file with `all`. archive.org's
/// own bookkeeping (`_meta.xml`, `_files.xml`, its torrent, thumbnails)
/// stays behind either way.
pub fn wanted(files: &[RemoteFile], all: bool) -> Vec<RemoteFile> {
    let bookkeeping = |f: &RemoteFile| {
        let n = f.name.to_ascii_lowercase();
        ["_meta.xml", "_files.xml", "_reviews.xml", "_meta.sqlite", "_archive.torrent"].iter().any(|e| n.ends_with(e))
            || n.starts_with("__ia_thumb")
            || f.format == "Metadata"
            || f.format == "Item Tile"
            || f.format == "Archive BitTorrent"
    };
    files.iter().filter(|f| (all || f.original) && !bookkeeping(f)).cloned().collect()
}

/// A file's name in the item as a path under the show folder, or `None`
/// when it would land anywhere else.
pub fn safe_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('\\') || name.contains(':') || name.contains('\0') {
        return None;
    }
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(part) => out.push(part),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Why a file of the item can't be saved under its own name on every
/// computer, though it stays inside the show folder: a Windows device name
/// (`CON`, `aux.flac`), a part ending in a dot or a space, or a character
/// Windows doesn't allow. Refused everywhere, not just on Windows, so a
/// show downloaded on a Mac or Linux can still be copied to a Windows
/// computer or an exFAT card whole.
pub fn name_problem(rel: &Path) -> Option<String> {
    for part in rel.iter() {
        let part = part.to_string_lossy();
        if crate::util::is_windows_device_name(&part) {
            return Some(format!("{part} is a name Windows keeps for a device"));
        }
        if part.ends_with(['.', ' ']) {
            return Some(format!("\"{part}\" ends in a dot or a space, which Windows drops"));
        }
        if part.contains(['*', '?', '"', '<', '>', '|']) || part.chars().any(char::is_control) {
            return Some(format!("{part} has a character Windows doesn't allow in names"));
        }
    }
    None
}

/// What happened to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Downloaded, and its MD5 matches archive.org's.
    Downloaded,
    /// Already in the folder with archive.org's MD5 (or, for a file it
    /// lists no MD5 for, its size): left as it was.
    AlreadyHere,
    /// Not downloaded, with why.
    Failed(String),
}

/// Download `files` of item `identifier` into `dest/<identifier>`. A file
/// already there with the right MD5 (or size, when no MD5 is listed) is kept; the rest are written to a
/// new hidden temporary file of their own, checked against archive.org's
/// MD5 (and size), and only then given their name. A file that arrives damaged, or whose connection
/// stalls for [`STALL`], is tried again twice; one archive.org doesn't
/// have or won't give out isn't. `progress(done, total)` is in bytes.
/// Returns the show folder and each file's outcome.
pub fn download(
    identifier: &str,
    files: &[RemoteFile],
    dest: &Path,
    mut note: impl FnMut(&RemoteFile, &Outcome),
    mut progress: impl FnMut(u64, u64),
    cancel: impl Fn() -> bool,
) -> Result<(PathBuf, Vec<(String, Outcome)>)> {
    download_from("https://archive.org", identifier, files, dest, STALL, &mut note, &mut progress, &cancel)
}

/// How long a download may go without a byte before it's given up and
/// tried again. Only a stall: a large file on a slow connection takes as
/// long as it takes.
pub const STALL: Duration = Duration::from_secs(120);

/// Why one try at a file failed, and whether another try could help.
struct Failed {
    error: Error,
    again: bool,
}

impl From<Error> for Failed {
    fn from(error: Error) -> Failed {
        Failed { error, again: true }
    }
}

/// Wait `secs` seconds, a quarter second at a time; `false` when Stop was
/// pressed meanwhile.
fn pause(secs: u64, cancel: &dyn Fn() -> bool) -> bool {
    for _ in 0..secs * 4 {
        if cancel() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    !cancel()
}

#[allow(clippy::too_many_arguments)]
fn download_from(
    base: &str,
    identifier: &str,
    files: &[RemoteFile],
    dest: &Path,
    stall: Duration,
    note: &mut dyn FnMut(&RemoteFile, &Outcome),
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
) -> Result<(PathBuf, Vec<(String, Outcome)>)> {
    let id = identifier_of(identifier)
        .ok_or_else(|| Error::msg(format!("{identifier:?} isn't an archive.org identifier or link")))?;
    let folder = dest.join(&id);
    fs::create_dir_all(&folder).at(&folder)?;
    let total: u64 = files.iter().map(|f| f.size).sum();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(120)))
        // A limit on each read, not on the whole body (`timeout_recv_body`
        // would cut off every file that takes longer than it to arrive).
        .timeout_per_read(Some(stall))
        .user_agent(concat!("TaperBench/", env!("CARGO_PKG_VERSION"), " (+https://github.com/mblindsey/taperbench)"))
        .http_status_as_error(false)
        .build()
        .into();
    // Bytes of the files that arrived or were already here; a file that
    // fails is taken out of the total instead, so the bar only counts what
    // is really in the folder.
    let (mut done, mut total) = (0u64, total);
    let mut out = Vec::new();
    // Names already taken, in lower case: two files whose names differ only
    // in case would be one file on Windows and macOS, so the second isn't
    // written over the first.
    let mut taken = std::collections::HashSet::new();
    for f in files {
        if cancel() {
            return Err(Error::msg("stopped"));
        }
        let outcome = match safe_path(&f.name) {
            None => Outcome::Failed("its name would put it outside the show folder".into()),
            Some(rel) if name_problem(&rel).is_some() => {
                Outcome::Failed(format!("not saved: {}", name_problem(&rel).unwrap_or_default()))
            }
            Some(rel) if !taken.insert(rel.to_string_lossy().to_lowercase()) => Outcome::Failed(
                "not saved: another file of this item has the same name in other letter case, \
                 and Windows and macOS would keep only one"
                    .into(),
            ),
            Some(rel) => {
                let path = folder.join(&rel);
                if already_here(&path, f) {
                    Outcome::AlreadyHere
                } else {
                    let url = format!(
                        "{base}/download/{id}/{}",
                        f.name.split('/').map(percent_encode).collect::<Vec<_>>().join("/")
                    );
                    let mut last = String::new();
                    let mut got = None;
                    for attempt in 0..3 {
                        if cancel() {
                            return Err(Error::msg("stopped"));
                        }
                        match fetch(&agent, &url, &path, f, done, total, progress, cancel) {
                            Ok(()) => {
                                got = Some(Outcome::Downloaded);
                                break;
                            }
                            Err(Failed { error, again }) => {
                                last = error.to_string();
                                if last == "stopped" {
                                    return Err(error);
                                }
                                // A missing or restricted file stays so.
                                if !again {
                                    break;
                                }
                                // A pause before trying again (none against a test server).
                                if base.starts_with("https://") && !pause(5 * (attempt + 1), cancel) {
                                    return Err(Error::msg("stopped"));
                                }
                            }
                        }
                    }
                    got.unwrap_or(Outcome::Failed(last))
                }
            }
        };
        match outcome {
            Outcome::Failed(_) => total -= f.size,
            _ => done += f.size,
        }
        progress(done, total);
        note(f, &outcome);
        out.push((f.name.clone(), outcome));
    }
    Ok((folder, out))
}

/// One try at one file.
#[allow(clippy::too_many_arguments)]
fn fetch(
    agent: &ureq::Agent,
    url: &str,
    path: &Path,
    f: &RemoteFile,
    done: u64,
    total: u64,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
) -> std::result::Result<(), Failed> {
    let mut resp = agent.get(url).call().map_err(|e| net_err("archive.org", e))?;
    let last = |msg: &str| Failed { error: Error::msg(msg), again: false };
    match resp.status().as_u16() {
        200 => {}
        429 | 503 => {
            let wait = crate::online::retry_after(&resp).min(120);
            if !pause(wait, cancel) {
                return Err(Error::msg("stopped").into());
            }
            return Err(Error::msg("archive.org asked us to slow down").into());
        }
        403 => return Err(last("archive.org doesn't let this file be downloaded (it may be restricted)")),
        404 | 410 => return Err(last("archive.org doesn't have this file any more")),
        s => return Err(Error::msg(format!("archive.org answered {s}")).into()),
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).at(parent)?;
    }
    // Fetched into a new, hidden temporary file of its own beside `path`
    // (see `util::reserve_temp`): never a name another file of the item,
    // or a file already in the folder, could have (`notes.txt.part`), and
    // removed again if the download fails.
    let tmp = crate::util::reserve_temp(path)?;
    let part = tmp.location().to_path_buf();
    let result = (|| {
        let mut w = std::io::BufWriter::new(tmp.file());
        let mut r = resp.body_mut().with_config().limit(u64::MAX).reader();
        let mut h = Md5::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut got = 0u64;
        loop {
            if cancel() {
                return Err(Error::msg("stopped"));
            }
            let n = r.read(&mut buf).map_err(|e| net_err("archive.org", e))?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            w.write_all(&buf[..n]).at(&part)?;
            got += n as u64;
            // Longer than archive.org says the file is: not the file listed.
            if f.size > 0 && got > f.size {
                return Err(Error::msg(format!("got more than the {} bytes archive.org lists", f.size)));
            }
            progress(done + got.min(f.size), total);
        }
        w.flush().at(&part)?;
        let md5 = crate::util::hex(&h.finalize());
        if f.size > 0 && got != f.size {
            return Err(Error::msg(format!("got {got} bytes of {}", f.size)));
        }
        if !f.md5.is_empty() && md5 != f.md5 {
            return Err(Error::msg("its MD5 doesn't match archive.org's"));
        }
        Ok(())
    })();
    // On an error the temporary file goes when `tmp` is dropped.
    result?;
    Ok(crate::util::publish(tmp, path, true)?)
}

/// Whether `f` is already in the folder, so it isn't fetched again: the same
/// MD5 as archive.org lists, or, for a file archive.org lists no MD5 for,
/// the same size. A file only ever gets its real name once it has fully
/// arrived (it is fetched under a temporary name), so a file of the listed size is a
/// finished download. With neither an MD5 nor a size listed, there's
/// nothing to compare, and it is fetched again.
fn already_here(path: &Path, f: &RemoteFile) -> bool {
    if !path.is_file() {
        return false;
    }
    if !f.md5.is_empty() {
        return file_md5(path).ok().as_deref() == Some(f.md5.as_str());
    }
    f.size > 0 && fs::metadata(path).is_ok_and(|m| m.len() == f.size)
}

/// How a download's files were checked, for its summary line: by
/// archive.org's MD5, by size only (archive.org lists no MD5 for them),
/// with nothing to check against (neither), and how many failed. Each
/// file's own line says the same.
pub fn checked_by(files: &[RemoteFile], outcomes: &[(String, Outcome)]) -> String {
    let (mut md5, mut size, mut none, mut failed) = (0, 0, 0, 0);
    for (name, o) in outcomes {
        let f = files.iter().find(|f| &f.name == name);
        match (o, f) {
            (Outcome::Failed(_), _) => failed += 1,
            (_, Some(f)) if !f.md5.is_empty() => md5 += 1,
            (_, Some(f)) if f.size > 0 => size += 1,
            _ => none += 1,
        }
    }
    let mut parts = vec![format!("{md5} match archive.org's MD5")];
    if size > 0 {
        parts.push(format!("{size} checked by size only (no MD5 listed)"));
    }
    if none > 0 {
        parts.push(format!("{none} with nothing listed to check against"));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    format!("{} files: {}", outcomes.len(), parts.join(", "))
}

/// Why a file [already here](Outcome::AlreadyHere) was kept, for the log:
/// "same MD5", or "same size" when archive.org lists no MD5 for it.
pub fn kept_by(f: &RemoteFile) -> &'static str {
    if f.md5.is_empty() {
        "same size"
    } else {
        "same MD5"
    }
}

fn file_md5(p: &Path) -> std::io::Result<String> {
    let mut f = File::open(p)?;
    let mut h = Md5::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(crate::util::hex(&h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_identifiers_and_links() {
        assert_eq!(identifier_of("gd1977-05-08.sbd.miller.flac16").as_deref(), Some("gd1977-05-08.sbd.miller.flac16"));
        assert_eq!(
            identifier_of("https://archive.org/details/ph1997-11-22.shnf?x=1").as_deref(),
            Some("ph1997-11-22.shnf")
        );
        assert_eq!(
            identifier_of("https://archive.org/download/ph1997-11-22.shnf/t01.shn").as_deref(),
            Some("ph1997-11-22.shnf")
        );
        assert_eq!(identifier_of("https://example.com/x"), None);
        assert_eq!(identifier_of("-bad-id"), None);
        assert_eq!(identifier_of("abc"), None);
    }

    #[test]
    fn keeps_downloads_inside_the_show_folder() {
        assert_eq!(safe_path("d1/t01.flac"), Some(PathBuf::from("d1").join("t01.flac")));
        for bad in ["../evil", "/etc/passwd", "a/../../b", "C:\\x", "a\\..\\b", "", "./"] {
            assert_eq!(safe_path(bad), None, "{bad}");
        }
    }

    /// Third review: names Windows can't hold are refused on every
    /// computer, with a reason; ordinary names pass.
    #[test]
    fn refuses_names_windows_cant_hold() {
        for bad in [
            "CON",
            "NUL.txt",
            "aux.flac",
            "d1/com1.flac",
            "lpt9",
            "t01.flac.",
            "t01.flac ",
            "d1 /t01.flac",
            "a?.flac",
            "a|b",
        ] {
            let rel = safe_path(bad).unwrap();
            assert!(name_problem(&rel).is_some(), "{bad}");
        }
        for good in ["d1/t01.flac", "console.flac", "com.flac", "com10.flac", "info.txt", "nul-set.flac"] {
            assert_eq!(name_problem(&safe_path(good).unwrap()), None, "{good}");
        }
    }

    #[test]
    fn picks_the_uploaders_files() {
        let json = r#"{"created":1,"metadata":{},"files":[
            {"name":"ph97t01.shn","source":"original","size":"1000","md5":"ABC","format":"Shorten"},
            {"name":"ph97t01.mp3","source":"derivative","size":"10","md5":"d","format":"VBR MP3"},
            {"name":"ph97_meta.xml","source":"original","format":"Metadata"},
            {"name":"ph97_archive.torrent","source":"metadata","format":"Archive BitTorrent"},
            {"name":"info.txt","source":"original","size":5,"md5":"e","format":"Text"}]}"#;
        let files = parse_contents(json).unwrap();
        assert_eq!(files[0].size, 1000);
        assert_eq!(files[0].md5, "abc");
        let names = |v: Vec<RemoteFile>| v.into_iter().map(|f| f.name).collect::<Vec<_>>();
        assert_eq!(names(wanted(&files, false)), ["ph97t01.shn", "info.txt"]);
        assert_eq!(names(wanted(&files, true)), ["ph97t01.shn", "ph97t01.mp3", "info.txt"]);
        assert_eq!(parse_contents("{}"), None);
    }

    /// A fake archive.org answering each request with the next answer.
    fn fake(answers: Vec<Vec<u8>>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                seen.push(first);
                let mut w = stream;
                w.write_all(&answer).unwrap();
            }
            seen
        });
        (base, handle)
    }

    fn ok(body: &[u8]) -> Vec<u8> {
        let mut v =
            format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_bytes();
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn downloads_and_checks_each_file() {
        let tmp = tempfile::tempdir().unwrap();
        let md5 = |b: &[u8]| crate::util::hex(&Md5::digest(b));
        let file = |name: &str, body: &[u8]| RemoteFile {
            name: name.into(),
            size: body.len() as u64,
            md5: md5(body),
            original: true,
            format: String::new(),
        };
        let id = "ph1997-11-22.shnf";
        // Already here: not fetched again.
        fs::create_dir_all(tmp.path().join(id)).unwrap();
        fs::write(tmp.path().join(id).join("info.txt"), b"setlist").unwrap();
        // A name Windows can't hold, and one that differs from another
        // only in case, are refused without asking the server.
        let files = vec![
            file("d1/t 01.shn", b"audio!"),
            file("info.txt", b"setlist"),
            file("t02.shn", b"good"),
            file("aux.txt", b"x"),
            file("T02.SHN", b"other"),
        ];
        // t02 arrives damaged the first time, then right.
        let (base, server) = fake(vec![ok(b"audio!"), ok(b"gxod"), ok(b"good")]);
        let mut seen = Vec::new();
        let (folder, outcomes) = download_from(
            &base,
            id,
            &files,
            tmp.path(),
            STALL,
            &mut |f, o| seen.push((f.name.clone(), o.clone())),
            &mut |_, _| {},
            &|| false,
        )
        .unwrap();
        assert_eq!(folder, tmp.path().join(id));
        assert_eq!(
            outcomes[..3].iter().map(|(_, o)| o.clone()).collect::<Vec<_>>(),
            [Outcome::Downloaded, Outcome::AlreadyHere, Outcome::Downloaded]
        );
        assert!(matches!(&outcomes[3].1, Outcome::Failed(m) if m.contains("device")), "{outcomes:?}");
        assert!(matches!(&outcomes[4].1, Outcome::Failed(m) if m.contains("letter case")), "{outcomes:?}");
        assert_eq!(fs::read(folder.join("d1").join("t 01.shn")).unwrap(), b"audio!");
        assert_eq!(fs::read(folder.join("t02.shn")).unwrap(), b"good");
        // No temporary file is left behind.
        let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name()).collect();
        assert!(left.iter().all(|n| !n.to_string_lossy().ends_with(".taper-tmp")), "{left:?}");
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with(&format!("GET /download/{id}/d1/t%2001.shn ")), "{requests:?}");
        assert_eq!(requests.len(), 3);
    }

    /// An item with both `notes.txt.part` and `notes.txt` gets both: one
    /// download's temporary file is never another file's name.
    #[test]
    fn a_file_named_like_a_temporary_file_survives() {
        let tmp = tempfile::tempdir().unwrap();
        let file = |name: &str, body: &[u8]| RemoteFile {
            name: name.into(),
            size: body.len() as u64,
            md5: crate::util::hex(&Md5::digest(body)),
            original: true,
            format: String::new(),
        };
        let id = "ph1997-11-22.shnf";
        let files = vec![file("notes.txt.part", b"first"), file("notes.txt", b"second")];
        let (base, server) = fake(vec![ok(b"first"), ok(b"second")]);
        let (folder, outcomes) =
            download_from(&base, id, &files, tmp.path(), STALL, &mut |_, _| {}, &mut |_, _| {}, &|| false).unwrap();
        server.join().unwrap();
        assert!(outcomes.iter().all(|(_, o)| *o == Outcome::Downloaded), "{outcomes:?}");
        assert_eq!(fs::read(folder.join("notes.txt.part")).unwrap(), b"first");
        assert_eq!(fs::read(folder.join("notes.txt")).unwrap(), b"second");
    }

    /// A fake archive.org that sends one answer slowly, a piece at a time.
    fn slow(answer: Vec<u8>, pieces: usize, gap: Duration) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{BufRead, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut r = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let mut w = stream;
            for piece in answer.chunks(answer.len().div_ceil(pieces)) {
                if w.write_all(piece).and_then(|()| w.flush()).is_err() {
                    return;
                }
                std::thread::sleep(gap);
            }
        });
        (base, handle)
    }

    fn remote(name: &str, body: &[u8]) -> RemoteFile {
        RemoteFile {
            name: name.into(),
            size: body.len() as u64,
            md5: crate::util::hex(&Md5::digest(body)),
            original: true,
            format: String::new(),
        }
    }

    #[test]
    fn a_long_download_that_keeps_moving_finishes() {
        // The whole file takes about 2 s; no single wait is longer than
        // 0.2 s. Only a stall (here 1 s without a byte) may end it.
        let tmp = tempfile::tempdir().unwrap();
        let body = vec![7u8; 4000];
        let (base, server) = slow(ok(&body), 10, Duration::from_millis(200));
        let (folder, outcomes) = download_from(
            &base,
            "gd1977-05-08.sbd.x",
            &[remote("t01.flac", &body)],
            tmp.path(),
            Duration::from_secs(1),
            &mut |_, _| {},
            &mut |_, _| {},
            &|| false,
        )
        .unwrap();
        assert_eq!(outcomes[0].1, Outcome::Downloaded);
        assert_eq!(fs::read(folder.join("t01.flac")).unwrap(), body);
        server.join().unwrap();
    }

    #[test]
    fn a_missing_file_is_not_asked_for_again() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec();
        let (base, server) = fake(vec![gone]);
        let (_, outcomes) = download_from(
            &base,
            "gd1977-05-08.sbd.x",
            &[remote("t01.flac", b"audio")],
            tmp.path(),
            STALL,
            &mut |_, _| {},
            &mut |_, _| {},
            &|| false,
        )
        .unwrap();
        // A second try would find the fake server gone and say so instead.
        assert!(
            matches!(&outcomes[0].1, Outcome::Failed(why) if why.contains("doesn't have this file")),
            "{outcomes:?}"
        );
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn progress_counts_only_files_that_arrived() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec();
        let (base, server) = fake(vec![gone, ok(b"good")]);
        let mut seen = Vec::new();
        download_from(
            &base,
            "gd1977-05-08.sbd.x",
            &[remote("t01.flac", b"audio"), remote("t02.flac", b"good")],
            tmp.path(),
            STALL,
            &mut |_, _| {},
            &mut |done, total| seen.push((done, total)),
            &|| false,
        )
        .unwrap();
        server.join().unwrap();
        // The missing file leaves the total; the bar ends full of what came.
        assert_eq!(seen.first(), Some(&(0, 4)), "{seen:?}");
        assert_eq!(seen.last(), Some(&(4, 4)), "{seen:?}");
        assert!(seen.iter().all(|(d, t)| d <= t), "{seen:?}");
    }

    #[test]
    fn a_file_with_no_listed_md5_is_kept_by_its_size() {
        let tmp = tempfile::tempdir().unwrap();
        let id = "gd1977-05-08.sbd.x";
        fs::create_dir_all(tmp.path().join(id)).unwrap();
        fs::write(tmp.path().join(id).join("t01.flac"), b"audio").unwrap();
        fs::write(tmp.path().join(id).join("t02.flac"), b"half").unwrap();
        let no_md5 = |name: &str, size| RemoteFile {
            name: name.into(),
            size,
            md5: String::new(),
            original: true,
            format: String::new(),
        };
        // t02 is the wrong size, so it is fetched again; t01 isn't.
        let (base, server) = fake(vec![ok(b"whole")]);
        let (folder, outcomes) = download_from(
            &base,
            id,
            &[no_md5("t01.flac", 5), no_md5("t02.flac", 5)],
            tmp.path(),
            STALL,
            &mut |_, _| {},
            &mut |_, _| {},
            &|| false,
        )
        .unwrap();
        assert_eq!(
            outcomes.iter().map(|(_, o)| o.clone()).collect::<Vec<_>>(),
            [Outcome::AlreadyHere, Outcome::Downloaded]
        );
        assert_eq!(fs::read(folder.join("t02.flac")).unwrap(), b"whole");
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn stop_ends_a_wait_archive_org_asked_for() {
        let tmp = tempfile::tempdir().unwrap();
        let busy =
            b"HTTP/1.1 429 Too Many Requests\r\nretry-after: 100\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                .to_vec();
        let (base, server) = fake(vec![busy]);
        let start = std::time::Instant::now();
        let stop = move || start.elapsed() > Duration::from_millis(500);
        let res = download_from(
            &base,
            "gd1977-05-08.sbd.x",
            &[remote("t01.flac", b"audio")],
            tmp.path(),
            STALL,
            &mut |_, _| {},
            &mut |_, _| {},
            &stop,
        );
        assert_eq!(res.unwrap_err().to_string(), "stopped");
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        server.join().unwrap();
    }

    #[test]
    fn refuses_names_outside_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let evil = RemoteFile {
            name: "../evil.txt".into(),
            size: 1,
            md5: String::new(),
            original: true,
            format: String::new(),
        };
        let (_, outcomes) = download_from(
            "http://127.0.0.1:9",
            "gd77-05-08.x",
            &[evil],
            tmp.path(),
            STALL,
            &mut |_, _| {},
            &mut |_, _| {},
            &|| false,
        )
        .unwrap();
        assert!(matches!(&outcomes[0].1, Outcome::Failed(why) if why.contains("outside")));
        assert!(!tmp.path().join("evil.txt").exists());
    }
}
