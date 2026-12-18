//! Checksum files used for trading live recordings.
//!
//! * `.md5` - MD5 of each whole file (`md5sum` format)
//! * `.ffp` - FLAC fingerprint: the MD5 of the audio stored in each FLAC header
//! * `.st5` - MD5 of the decoded audio data (`shntool hash` format)
//! * `.sfv` - CRC32 of each whole file
//!
//! Why so many kinds: a plain `.md5` changes whenever a tag is edited, while
//! `.ffp` and `.st5` cover only the audio, so they still match after
//! retagging, and an `.st5` matches across formats (the same audio as WAV,
//! FLAC or SHN gives the same value). Traders use them to prove a copy is
//! bit-for-bit the same recording as the original circulation.
//!
//! Checksum files come from anywhere, so the names they list are resolved
//! with [`crate::util::find_listed`], which refuses names that lead
//! outside the checksum file's own folder, and finds a file whose name
//! differs only in case (common with lists made on Windows).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::error::{Error, IoContext, Result};
use crate::util::{find_listed, hex, rel_slash};
use crate::{flac, ops};

/// The checksum file formats TaperBench reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChecksumKind {
    /// `.md5`: MD5 of each whole file.
    Md5,
    /// `.ffp`: the audio MD5 from each FLAC file's header.
    Ffp,
    /// `.st5`: MD5 of each file's decoded audio (any lossless format).
    St5,
    /// `.sfv`: CRC32 of each whole file.
    Sfv,
}

impl ChecksumKind {
    /// The file extension for this kind.
    pub fn extension(&self) -> &'static str {
        match self {
            ChecksumKind::Md5 => "md5",
            ChecksumKind::Ffp => "ffp",
            ChecksumKind::St5 => "st5",
            ChecksumKind::Sfv => "sfv",
        }
    }
    /// The kind a checksum file's extension names, if any.
    pub fn from_extension(p: &Path) -> Option<Self> {
        let e = p.extension()?.to_str()?.to_ascii_lowercase();
        Some(match e.as_str() {
            "md5" => ChecksumKind::Md5,
            "ffp" => ChecksumKind::Ffp,
            "st5" => ChecksumKind::St5,
            "sfv" => ChecksumKind::Sfv,
            _ => return None,
        })
    }
}

impl std::str::FromStr for ChecksumKind {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        Self::from_extension(Path::new(&format!("x.{s}")))
            .ok_or_else(|| format!("unknown checksum type '{s}' (use md5, ffp, st5 or sfv)"))
    }
}

/// Compute the value a checksum file of `kind` stores for `path`.
pub fn compute(kind: ChecksumKind, path: &Path) -> Result<String> {
    match kind {
        ChecksumKind::Md5 => {
            let mut f = File::open(path).at(path)?;
            let mut h = Md5::new();
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let n = f.read(&mut buf).at(path)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(hex(&h.finalize()))
        }
        ChecksumKind::Ffp => {
            let si = flac::read_streaminfo(path)?;
            if !si.md5_is_set() {
                return Err(Error::format(path, "FLAC file has no MD5 in its header (encoded with MD5 disabled)"));
            }
            Ok(si.md5_hex())
        }
        ChecksumKind::St5 => Ok(hex(&ops::pcm_md5(path)?)),
        ChecksumKind::Sfv => {
            let mut f = File::open(path).at(path)?;
            let mut h = crc32fast::Hasher::new();
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let n = f.read(&mut buf).at(path)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(format!("{:08X}", h.finalize()))
        }
    }
}

/// One line of a checksum file, in the layout the usual tools write.
pub fn format_line(kind: ChecksumKind, name: &str, value: &str) -> String {
    match kind {
        ChecksumKind::Md5 => format!("{value} *{name}"),
        ChecksumKind::Ffp => format!("{name}:{value}"),
        ChecksumKind::St5 => format!("{value}  [shntool]  {name}"),
        ChecksumKind::Sfv => format!("{name} {value}"),
    }
}

/// Which files a checksum type covers.
pub fn applies_to(kind: ChecksumKind, path: &Path) -> bool {
    match kind {
        ChecksumKind::Ffp => crate::util::has_ext(path, &["flac"]),
        ChecksumKind::St5 => crate::util::has_ext(path, crate::audio::AUDIO_EXTENSIONS),
        ChecksumKind::Md5 | ChecksumKind::Sfv => {
            // Never list the checksum files themselves.
            ChecksumKind::from_extension(path).is_none()
        }
    }
}

/// Build the text of a checksum file at `out` covering `files`.
/// Names are written relative to the checksum file's folder.
pub fn create(kind: ChecksumKind, files: &[PathBuf], out: &Path, mut progress: impl FnMut(&Path)) -> Result<String> {
    let base = out.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let base = if base.as_os_str().is_empty() { PathBuf::from(".") } else { base };
    let mut text = String::new();
    if kind == ChecksumKind::Sfv {
        text.push_str("; Generated by TaperBench\n");
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let real_base = canon(&base);
    for f in files {
        // A name is only written as the path from the list's folder, so
        // that checking the list finds this very file: one outside that
        // folder (`-o ../other/x.md5`) would be listed by its bare name
        // and looked for in the wrong place.
        if !canon(f).starts_with(&real_base) {
            return Err(Error::msg(format!(
                "{} isn't in {} or a folder inside it, where the checksum file goes: put the checksum file in \
                 the files' folder (or one above it)",
                f.display(),
                base.display()
            )));
        }
        let name = rel_slash(f, &base);
        if kind == ChecksumKind::Sfv && name.starts_with(';') {
            return Err(Error::msg(format!(
                "{name} starts with ';', which a .sfv reads as a comment, so it can't be listed in one: rename \
                 it, or use another checksum type"
            )));
        }
        progress(f);
        let v = compute(kind, f)?;
        text.push_str(&format_line(kind, &name, &v));
        text.push_str(if cfg!(windows) { "\r\n" } else { "\n" });
    }
    Ok(text)
}

/// One line read from a checksum file.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The file name as listed (relative, with either slash style).
    pub name: String,
    /// The checksum it should have (MD5s lowercase, CRC32s uppercase).
    pub expected: String,
}

/// Parse a checksum file's text. Unknown lines are skipped (see
/// [`parse_lines`] to know which).
pub fn parse(kind: ChecksumKind, text: &str) -> Vec<Entry> {
    parse_lines(kind, text).0
}

/// Parse a checksum file's text: its entries, and the line numbers
/// (counted from one) of the lines that are neither an entry, a comment
/// (`;`, `#`) nor blank, such as a shortened or damaged entry.
///
/// A line is read as an entry first and as a comment only if it isn't
/// one: in an `.ffp` the file name comes first, and a track named
/// `#1 Jam.flac` must be checked, not skipped as a comment. The one
/// exception is a `.sfv` line starting with `;`, always a comment in that
/// format (where a comment such as `; made 20241231` would otherwise read
/// as an entry); [`create`] refuses to list such a name in a `.sfv`.
pub fn parse_lines(kind: ChecksumKind, text: &str) -> (Vec<Entry>, Vec<usize>) {
    let mut out = Vec::new();
    let mut bad = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_start_matches('\u{feff}').trim_end();
        if line.trim().is_empty() || (kind == ChecksumKind::Sfv && line.starts_with(';')) {
            continue;
        }
        let parsed = match kind {
            ChecksumKind::Md5 | ChecksumKind::St5 => parse_hash_first(line, kind == ChecksumKind::St5),
            // Names are kept as written, spaces at either end included
            // (` lead.flac` is a file name too); `find_entry` falls back to
            // the trimmed name for lists other tools padded.
            ChecksumKind::Ffp => line.rsplit_once(':').and_then(|(n, h)| {
                let h = h.trim();
                (is_hex(h, 32) && !n.trim().is_empty())
                    .then(|| Entry { name: n.to_string(), expected: h.to_ascii_lowercase() })
            }),
            ChecksumKind::Sfv => line.rsplit_once(char::is_whitespace).and_then(|(n, h)| {
                (is_hex(h, 8) && !n.trim().is_empty())
                    .then(|| Entry { name: n.to_string(), expected: h.to_ascii_uppercase() })
            }),
        };
        match parsed {
            Some(e) => out.push(e),
            None if line.starts_with(';') || line.starts_with('#') => {} // a comment
            None => bad.push(n + 1),
        }
    }
    (out, bad)
}

/// The text of a checksum file at `out` for `new_text` (made by [`create`]
/// for some of a folder's files), keeping the entries an existing `out`
/// has for other files that are still there: writing a second batch into
/// a folder adds to its list instead of dropping the first batch. An
/// entry for a file `new_text` lists is replaced; one for a file no
/// longer there is dropped. Without an existing list, `new_text` as it is.
pub fn merge_existing(kind: ChecksumKind, out: &Path, new_text: &str) -> String {
    let Ok(old) = crate::util::read_text_capped(out, 16 << 20) else { return new_text.to_string() };
    let base = out.parent().map(Path::to_path_buf).unwrap_or_default();
    let base = if base.as_os_str().is_empty() { PathBuf::from(".") } else { base };
    let new = parse(kind, new_text);
    let key = |n: &str| n.replace('\\', "/").to_lowercase();
    let mut all: Vec<Entry> = parse(kind, &old)
        .into_iter()
        .filter(|e| !new.iter().any(|n| key(&n.name) == key(&e.name)))
        .filter(|e| find_entry(&base, &e.name).is_some_and(|p| p.is_file()))
        .collect();
    if all.is_empty() {
        return new_text.to_string();
    }
    all.extend(new);
    all.sort_by(|a, b| crate::util::natural_cmp(&a.name, &b.name));
    let mut text = String::new();
    if kind == ChecksumKind::Sfv {
        text.push_str("; Generated by TaperBench\n");
    }
    for e in all {
        text.push_str(&format_line(kind, &e.name, &e.expected));
        text.push_str(if cfg!(windows) { "\r\n" } else { "\n" });
    }
    text
}

/// The file a checksum line names: [`find_listed`] for the name as
/// written, then, when nothing has that name and it starts or ends with
/// spaces, for the name without them (some tools pad the name column).
fn find_entry(base: &Path, name: &str) -> Option<PathBuf> {
    let exact = find_listed(base, name)?;
    let trimmed = name.trim();
    if exact.exists() || trimmed == name {
        return Some(exact);
    }
    match find_listed(base, trimmed) {
        Some(p) if p.exists() => Some(p),
        _ => Some(exact),
    }
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// `hash  name`, `hash *name`, `hash  [shntool]  name`, and the BSD `MD5 (name) = hash`.
fn parse_hash_first(line: &str, st5: bool) -> Option<Entry> {
    if let Some(rest) = line.strip_prefix("MD5 (") {
        let (name, hash) = rest.rsplit_once(") = ")?;
        return is_hex(hash.trim(), 32)
            .then(|| Entry { name: name.to_string(), expected: hash.trim().to_ascii_lowercase() });
    }
    let (hash, rest) = line.split_at(line.find(char::is_whitespace)?);
    if !is_hex(hash, 32) {
        return None;
    }
    // The layouts the tools write are read exactly, so a name that starts
    // with a space or a `*` keeps it; anything else more loosely.
    let name = match rest.trim_start().strip_prefix("[shntool]") {
        // shntool: two spaces either side of the tag.
        Some(r) if st5 => r.strip_prefix("  ").unwrap_or_else(|| r.trim_start()),
        // md5sum: one space, then `*` (binary) or a space (text).
        _ => match rest.strip_prefix(" *").or_else(|| rest.strip_prefix("  ")) {
            Some(r) => r,
            None => {
                let r = rest.trim_start();
                r.strip_prefix('*').unwrap_or(r)
            }
        },
    };
    if name.trim().is_empty() {
        return None;
    }
    Some(Entry { name: name.to_string(), expected: hash.to_ascii_lowercase() })
}

/// What verifying one entry found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// The file is there and matches.
    Ok,
    /// The file is there but its checksum differs: it is damaged or a different
    /// version.
    Mismatch {
        /// The checksum the file has now.
        actual: String,
    },
    /// The listed file doesn't exist.
    Missing,
    /// The file couldn't be checked (unreadable, not audio for `.st5`, an unsafe name).
    Error(String),
}

/// The result for one entry of a checksum file.
#[derive(Clone, Debug)]
pub struct VerifyLine {
    /// The file name as listed in the checksum file.
    pub name: String,
    /// Where the file was looked for.
    pub path: PathBuf,
    /// What was found.
    pub status: Status,
}

/// Verify every entry in the checksum file at `path`.
pub fn verify(path: &Path, mut progress: impl FnMut(&VerifyLine)) -> Result<Vec<VerifyLine>> {
    let kind = ChecksumKind::from_extension(path)
        .ok_or_else(|| Error::format(path, "unknown checksum file type (expected .md5, .ffp, .st5 or .sfv)"))?;
    // A real checksum file is a few KB (a line per file); one far larger
    // is refused rather than read into memory.
    const MAX: u64 = 16 << 20;
    if std::fs::metadata(path).at(path)?.len() > MAX {
        return Err(Error::format(path, "too large for a checksum file"));
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(path).at(path)?, MAX), &mut bytes)
        .at(path)?;
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    };
    let (entries, bad) = parse_lines(kind, &text);
    if entries.is_empty() {
        return Err(Error::format(path, "no checksum lines found"));
    }
    let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut out = Vec::new();
    // A line that should be an entry but can't be read (cut short, or
    // damaged) is a problem too: its file goes unchecked.
    for n in bad {
        let line = VerifyLine {
            name: format!("line {n}"),
            path: path.to_path_buf(),
            status: Status::Error(format!(
                "line {n} isn't a {} checksum line; its file wasn't checked",
                kind.extension()
            )),
        };
        progress(&line);
        out.push(line);
    }
    for e in entries {
        let Some(file) = find_entry(&base, &e.name) else {
            // A name like `../../x`: refuse it rather than read outside the folder.
            let line = VerifyLine {
                name: e.name,
                path: base.clone(),
                status: Status::Error("the name points outside this folder; not checked".into()),
            };
            progress(&line);
            out.push(line);
            continue;
        };
        let status = if !file.exists() {
            Status::Missing
        } else {
            match compute(kind, &file) {
                Ok(v) if v.eq_ignore_ascii_case(&e.expected) => Status::Ok,
                Ok(v) => Status::Mismatch { actual: v },
                Err(err) => Status::Error(err.to_string()),
            }
        };
        let line = VerifyLine { name: e.name, path: file, status };
        progress(&line);
        out.push(line);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_formats() {
        let md5 = "d41d8cd98f00b204e9800998ecf8427e *gd77-05-08d1t01.flac\nd41d8cd98f00b204e9800998ecf8427e  sub/d1t02.flac\n";
        let e = parse(ChecksumKind::Md5, md5);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].name, "gd77-05-08d1t01.flac");
        assert_eq!(e[1].name, "sub/d1t02.flac");

        let st5 = "4c19b7f7e55a4bb4b6d0d8f8e04ec0dd  [shntool]  gd77-05-08d1t01.shn\n";
        let e = parse(ChecksumKind::St5, st5);
        assert_eq!(e[0].name, "gd77-05-08d1t01.shn");

        let ffp = "; comment\ngd77 d1t01.flac:4C19B7F7E55A4BB4B6D0D8F8E04EC0DD\n";
        let e = parse(ChecksumKind::Ffp, ffp);
        assert_eq!(e[0].name, "gd77 d1t01.flac");
        assert_eq!(e[0].expected, "4c19b7f7e55a4bb4b6d0d8f8e04ec0dd");

        let sfv = "; header\nmy file.flac 1a2b3c4d\n";
        let e = parse(ChecksumKind::Sfv, sfv);
        assert_eq!(e[0].name, "my file.flac");
        assert_eq!(e[0].expected, "1A2B3C4D");

        // Names that start like a comment are entries; comments aren't.
        let h = "4c19b7f7e55a4bb4b6d0d8f8e04ec0dd";
        let (e, bad) =
            parse_lines(ChecksumKind::Ffp, &format!("#1 Jam.flac:{h}\n;x.flac:{h}\n; a comment\n# a comment\n"));
        assert_eq!(e.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["#1 Jam.flac", ";x.flac"]);
        assert!(bad.is_empty(), "{bad:?}");
        let (e, bad) =
            parse_lines(ChecksumKind::Sfv, "; Generated by TaperBench\n; made 20241231\n#1 Jam.flac DEADBEEF\n");
        assert_eq!(e.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["#1 Jam.flac"]);
        assert!(bad.is_empty(), "{bad:?}");
        let (e, bad) = parse_lines(ChecksumKind::Md5, &format!("# made by md5sum\n{h} *#1 Jam.flac\n"));
        assert_eq!(e[0].name, "#1 Jam.flac");
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn line_roundtrip() {
        for k in [ChecksumKind::Md5, ChecksumKind::Ffp, ChecksumKind::St5] {
            let l = format_line(k, "a b.flac", "0123456789abcdef0123456789abcdef");
            let e = parse(k, &l);
            assert_eq!(e[0].name, "a b.flac", "{k:?}");
        }
    }
}
