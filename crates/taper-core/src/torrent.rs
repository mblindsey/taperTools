//! BitTorrent (v1) metainfo files: create, inspect and hash-check.
//!
//! A `.torrent` file describes a folder (or single file) as a list of files and
//! the SHA-1 hash of every fixed-size "piece" of their concatenated bytes. It
//! is how live recordings are shared on trackers like etree's: the hashes let
//! [`verify`] check a downloaded copy piece by piece and name the damaged files.
//!
//! The file format is "bencode": integers `i42e`, byte strings `5:hello`,
//! lists `l...e` and dictionaries `d...e` with keys in sorted order. The
//! torrent's identity (the info hash) is the SHA-1 of the bencoded `info`
//! dictionary exactly as stored in the file.
//!
//! Torrents come from anyone; [`parse`] refuses file names that could point
//! outside the download folder and sizes that don't add up.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use crate::error::{Error, IoContext, Result};

// ---------------------------------------------------------------- bencode

/// A bencoded value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `i<number>e`
    Int(i64),
    /// `<length>:<bytes>` (text or binary)
    Bytes(Vec<u8>),
    /// `l<values>e`
    List(Vec<Value>),
    /// `d<key><value>...e`, keys sorted (a BTreeMap keeps them that way).
    Dict(BTreeMap<Vec<u8>, Value>),
}

impl Value {
    /// A byte string holding `s`.
    pub fn str(s: &str) -> Value {
        Value::Bytes(s.as_bytes().to_vec())
    }
    /// Append the bencoding of this value to `out`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Value::Int(i) => out.extend_from_slice(format!("i{i}e").as_bytes()),
            Value::Bytes(b) => {
                out.extend_from_slice(format!("{}:", b.len()).as_bytes());
                out.extend_from_slice(b);
            }
            Value::List(l) => {
                out.push(b'l');
                l.iter().for_each(|v| v.encode(out));
                out.push(b'e');
            }
            Value::Dict(d) => {
                out.push(b'd');
                for (k, v) in d {
                    Value::Bytes(k.clone()).encode(out);
                    v.encode(out);
                }
                out.push(b'e');
            }
        }
    }
    /// The bencoding of this value.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.encode(&mut v);
        v
    }
    /// A dictionary entry, if this is a dictionary that has `key`.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(d) => d.get(key.as_bytes()),
            _ => None,
        }
    }
    /// The bytes, if this is a byte string.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }
    /// The byte string as text (invalid UTF-8 replaced).
    pub fn as_str(&self) -> Option<String> {
        self.as_bytes().map(|b| String::from_utf8_lossy(b).into_owned())
    }
    /// The number, if this is an integer.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    /// The items, if this is a list.
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
}

/// Decode one value; returns it and the bytes consumed.
///
/// Nesting is limited to 64 levels, so a file of a million `l`s can't
/// exhaust the stack.
pub fn decode(data: &[u8]) -> std::result::Result<(Value, usize), String> {
    fn go(d: &[u8], i: usize, depth: u32) -> std::result::Result<(Value, usize), String> {
        if depth > 64 {
            return Err("nesting too deep".into());
        }
        match d.get(i) {
            Some(b'i') => {
                let end = d[i..].iter().position(|&c| c == b'e').ok_or("unterminated integer")? + i;
                let s = std::str::from_utf8(&d[i + 1..end]).map_err(|_| "bad integer")?;
                // Canonical form only (BEP 3): no "+", no leading zeros, no "-0".
                let digits = s.strip_prefix('-').unwrap_or(s);
                if digits.is_empty()
                    || !digits.bytes().all(|c| c.is_ascii_digit())
                    || (digits.len() > 1 && digits.starts_with('0'))
                    || s == "-0"
                {
                    return Err("bad integer".into());
                }
                Ok((Value::Int(s.parse().map_err(|_| "bad integer")?), end + 1))
            }
            Some(b'l') => {
                let mut j = i + 1;
                let mut v = Vec::new();
                while d.get(j) != Some(&b'e') {
                    if j >= d.len() {
                        return Err("unterminated list".into());
                    }
                    let (x, nj) = go(d, j, depth + 1)?;
                    v.push(x);
                    j = nj;
                }
                Ok((Value::List(v), j + 1))
            }
            Some(b'd') => {
                let mut j = i + 1;
                let mut m = BTreeMap::new();
                while d.get(j) != Some(&b'e') {
                    if j >= d.len() {
                        return Err("unterminated dictionary".into());
                    }
                    let (k, nj) = go(d, j, depth + 1)?;
                    let Value::Bytes(k) = k else { return Err("dictionary key is not a string".into()) };
                    let (v, nj2) = go(d, nj, depth + 1)?;
                    // A key given twice would let two readers see two
                    // different torrents (and info hashes): refused.
                    if m.insert(k, v).is_some() {
                        return Err("dictionary has a key twice".into());
                    }
                    j = nj2;
                }
                Ok((Value::Dict(m), j + 1))
            }
            Some(c) if c.is_ascii_digit() => {
                let colon = d[i..].iter().position(|&c| c == b':').ok_or("bad string length")? + i;
                let digits = &d[i..colon];
                // Canonical form only: digits, without leading zeros.
                if !digits.iter().all(u8::is_ascii_digit) || (digits.len() > 1 && digits[0] == b'0') {
                    return Err("bad string length".into());
                }
                let n: usize =
                    std::str::from_utf8(digits).ok().and_then(|s| s.parse().ok()).ok_or("bad string length")?;
                let start = colon + 1;
                let end = start.checked_add(n).filter(|&e| e <= d.len()).ok_or("string runs past end of data")?;
                Ok((Value::Bytes(d[start..end].to_vec()), end))
            }
            _ => Err(format!("unexpected byte at offset {i}")),
        }
    }
    go(data, 0, 0)
}

/// Find the raw bytes of the top-level `info` dictionary (for the info hash).
fn raw_info_slice(data: &[u8]) -> Option<&[u8]> {
    // Walk the top-level dict keeping byte offsets.
    if data.first() != Some(&b'd') {
        return None;
    }
    let mut j = 1;
    while j < data.len() && data[j] != b'e' {
        let (k, nj) = decode(&data[j..]).ok()?;
        let vstart = j + nj;
        let (_, vn) = decode(&data[vstart..]).ok()?;
        if k.as_bytes() == Some(b"info") {
            return Some(&data[vstart..vstart + vn]);
        }
        j = vstart + vn;
    }
    None
}

// ---------------------------------------------------------------- model

/// One file listed in a torrent.
#[derive(Clone, Debug)]
pub struct TorrentFile {
    /// Path components relative to the torrent root.
    pub path: Vec<String>,
    /// Size in bytes.
    pub length: u64,
    /// A padding file (BEP 47 `attr` holding `p`): zeros that line the next
    /// file up with a piece, which clients don't keep on disk.
    pub pad: bool,
}

/// What a `.torrent` file says.
#[derive(Clone, Debug)]
pub struct Torrent {
    /// Name of the top folder (or of the single file).
    pub name: String,
    /// Bytes per piece (the last piece may be shorter).
    pub piece_length: u64,
    /// SHA-1 of each piece.
    pub pieces: Vec<[u8; 20]>,
    /// Empty for a single-file torrent's implicit file (see `files()`).
    pub files: Vec<TorrentFile>,
    /// Set for a single-file torrent.
    pub single_file_length: Option<u64>,
    /// The main tracker URL.
    pub announce: Option<String>,
    /// Tracker tiers (BEP 12), if given.
    pub announce_list: Vec<Vec<String>>,
    /// Free-text comment.
    pub comment: Option<String>,
    /// The program that made the torrent.
    pub created_by: Option<String>,
    /// Creation time, Unix seconds.
    pub creation_date: Option<i64>,
    /// Private torrents (BEP 27) only use the listed trackers, no DHT or peer exchange.
    pub private: bool,
    /// The `source` tag some private trackers require.
    pub source: Option<String>,
    /// SHA-1 of the bencoded `info` dictionary: the torrent's identity.
    pub info_hash: [u8; 20],
}

impl Torrent {
    /// Total bytes of all files.
    pub fn total_length(&self) -> u64 {
        self.single_file_length.unwrap_or_else(|| self.files.iter().map(|f| f.length).sum())
    }
    /// Files with paths relative to the folder that holds the torrent's data.
    pub fn files(&self) -> Vec<TorrentFile> {
        match self.single_file_length {
            Some(l) => vec![TorrentFile { path: vec![self.name.clone()], length: l, pad: false }],
            None => self
                .files
                .iter()
                .map(|f| {
                    let mut p = vec![self.name.clone()];
                    p.extend(f.path.iter().cloned());
                    TorrentFile { path: p, length: f.length, pad: f.pad }
                })
                .collect(),
        }
    }
    /// The info hash as 40 hex digits (as magnet links show it).
    pub fn info_hash_hex(&self) -> String {
        crate::util::hex(&self.info_hash)
    }
}

/// True when `c` is safe to use as one component of a path on any of the
/// systems TaperBench runs on.
///
/// A torrent comes from anyone, and its file names are later joined onto a
/// folder on this computer (see [`verify`]). A name like `..`, one holding a
/// slash or backslash, or a Windows drive (`C:`) could point outside that
/// folder. BitTorrent clients refuse such torrents, and so do we. A colon
/// is legal in Linux and macOS names (`Song: Reprise.flac`), but on Windows
/// it names a drive or a hidden data stream, so it is refused there only.
fn safe_component(c: &str) -> bool {
    !c.is_empty() && c != "." && c != ".." && !c.contains(['/', '\\', '\0']) && !(cfg!(windows) && c.contains(':'))
}

/// Read a `.torrent` file's bytes. Checks everything later code relies on:
/// sizes are positive and add up without overflowing, and every file name
/// is safe to join onto a folder.
pub fn parse(data: &[u8]) -> std::result::Result<Torrent, String> {
    let (root, _) = decode(data)?;
    let info = root.get("info").ok_or("no info dictionary")?;
    let name = info.get("name").and_then(Value::as_str).ok_or("no name")?;
    if !safe_component(&name) {
        return Err(format!("unsafe torrent name {name:?}"));
    }
    let piece_length = info.get("piece length").and_then(Value::as_int).ok_or("no piece length")?;
    // Real torrents use 16 KiB to 64 MiB pieces; anything outside 1 byte to
    // 1 GiB is damage (and a negative value would wrap to a huge size).
    if !(1..=1 << 30).contains(&piece_length) {
        return Err(format!("bad piece length {piece_length}"));
    }
    let piece_length = piece_length as u64;
    let pieces_raw = info.get("pieces").and_then(Value::as_bytes).ok_or("no pieces")?;
    if pieces_raw.len() % 20 != 0 {
        return Err("pieces field is not a multiple of 20 bytes".into());
    }
    let pieces = pieces_raw.chunks_exact(20).map(|c| c.try_into().unwrap()).collect();
    // A file length must not be negative (it would wrap to a huge number).
    let length_of = |v: Option<i64>| -> std::result::Result<u64, String> {
        match v {
            Some(l) if l >= 0 => Ok(l as u64),
            Some(l) => Err(format!("negative file length {l}")),
            None => Err("file without length".into()),
        }
    };
    if info.get("length").is_some() == info.get("files").is_some() {
        return Err("a torrent must have either one file (length) or a file list (files), not both or neither".into());
    }
    let single_file_length = match info.get("length") {
        Some(v) => Some(length_of(v.as_int())?),
        None => None,
    };
    let mut files = Vec::new();
    // Paths seen so far, to find one listed twice without comparing every
    // pair (a crafted torrent with millions of files took hours).
    let mut seen = std::collections::HashSet::new();
    let mut total = single_file_length.unwrap_or(0);
    if let Some(files_value) = info.get("files") {
        let list = files_value.as_list().ok_or("files is not a list")?;
        for f in list {
            let length = length_of(f.get("length").and_then(Value::as_int))?;
            total = total.checked_add(length).ok_or("file lengths add up to more than 16 EiB")?;
            let path: Vec<String> = f
                .get("path")
                .and_then(Value::as_list)
                .ok_or("file without path")?
                .iter()
                .map(|c| c.as_str().ok_or("a file path holds something other than names"))
                .collect::<std::result::Result<_, _>>()?;
            if path.is_empty() {
                return Err("file with an empty path".into());
            }
            if let Some(bad) = path.iter().find(|c| !safe_component(c)) {
                return Err(format!("unsafe file name {bad:?} in {}", path.join("/")));
            }
            if !seen.insert(path.clone()) {
                return Err(format!("{} is listed twice", path.join("/")));
            }
            let pad = f.get("attr").and_then(Value::as_bytes).is_some_and(|a| a.contains(&b'p'));
            files.push(TorrentFile { path, length, pad });
        }
    }
    // One hash for every piece of the data, no more and no fewer: with
    // fewer, part of the data would never be checked.
    let want = total.div_ceil(piece_length);
    if pieces_raw.len() as u64 / 20 != want {
        return Err(format!("the torrent has {} piece hashes but its files need {want}", pieces_raw.len() / 20));
    }
    // Every piece index times the piece length must fit in a u64 (verify
    // computes piece offsets that way).
    if (pieces_raw.len() as u64 / 20).checked_mul(piece_length).is_none() {
        return Err("too many pieces".into());
    }
    let announce_list = root
        .get("announce-list")
        .and_then(Value::as_list)
        .map(|tiers| {
            tiers.iter().filter_map(Value::as_list).map(|t| t.iter().filter_map(Value::as_str).collect()).collect()
        })
        .unwrap_or_default();
    let info_raw = raw_info_slice(data).ok_or("could not locate info dictionary")?;
    Ok(Torrent {
        name,
        piece_length,
        pieces,
        files,
        single_file_length,
        announce: root.get("announce").and_then(Value::as_str),
        announce_list,
        comment: root.get("comment").and_then(Value::as_str),
        created_by: root.get("created by").and_then(Value::as_str),
        creation_date: root.get("creation date").and_then(Value::as_int),
        private: info.get("private").and_then(Value::as_int) == Some(1),
        source: info.get("source").and_then(Value::as_str),
        info_hash: Sha1::digest(info_raw).into(),
    })
}

/// Read and parse the `.torrent` file at `path`.
pub fn read(path: &Path) -> Result<Torrent> {
    let data = crate::util::read_capped(path, 64 << 20)?;
    parse(&data).map_err(|m| Error::format(path, m))
}

// ---------------------------------------------------------------- create

/// Settings for a new torrent.
#[derive(Clone, Debug, Default)]
pub struct CreateOptions {
    /// Tracker announce URLs; each becomes its own tier.
    pub trackers: Vec<String>,
    /// Free-text comment stored in the torrent.
    pub comment: Option<String>,
    /// Mark the torrent private (trackers only; no DHT or peer exchange).
    pub private: bool,
    /// A `source` tag, which some private trackers require.
    pub source: Option<String>,
    /// Piece size in bytes; `None` picks one from the total size.
    pub piece_length: Option<u64>,
    /// Unix time to record; `None` records none.
    pub creation_date: Option<i64>,
}

/// Files that are never included: OS clutter, and TaperBench projects,
/// which hold this computer's folder paths (and so the account's name) and
/// are of no use to anyone downloading the show.
fn ignored(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
        || name.starts_with("._")
        || name.ends_with(".taper-tmp")
        || name.to_ascii_lowercase().ends_with(&format!(".{}", crate::project::EXT))
}

/// Collect the files under `dir`, sorted by name at each level (as other
/// torrent makers do), with their path components relative to the root.
fn walk(root: &Path, dir: &Path, rel: &mut Vec<String>, out: &mut Vec<(Vec<String>, PathBuf)>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).at(dir)?.collect::<std::io::Result<_>>().at(dir)?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if ignored(&name) {
            continue;
        }
        let p = e.path();
        // A link to a folder is skipped: following it could include files
        // from elsewhere, or loop forever on a link to a parent folder.
        // A link to a file is included like the file itself, but only when
        // that file is inside the folder: a link in a downloaded folder must
        // not share, say, a key file from elsewhere on the computer.
        let ft = e.file_type().at(&p)?;
        if ft.is_symlink() && (p.is_dir() || !link_inside(&p, root)) {
            continue;
        }
        rel.push(name);
        if ft.is_dir() {
            walk(root, &p, rel, out)?;
        } else {
            out.push((rel.clone(), p));
        }
        rel.pop();
    }
    Ok(())
}

/// Whether the link `p` leads to a file inside `root`.
fn link_inside(p: &Path, root: &Path) -> bool {
    match (std::fs::canonicalize(p), std::fs::canonicalize(root)) {
        (Ok(target), Ok(root)) => target.starts_with(root),
        _ => false,
    }
}

/// Piece size aiming for roughly 1000-2000 pieces, between 32 KiB and 16 MiB.
pub fn auto_piece_length(total: u64) -> u64 {
    let mut p: u64 = 32 * 1024;
    while p < 16 * 1024 * 1024 && total / p > 2000 {
        p *= 2;
    }
    p
}

/// Make a torrent of the folder (or file) `root` and return its bytes.
/// `progress` gets (bytes hashed, total bytes). OS clutter files
/// (`.DS_Store`, `Thumbs.db`, ...) are left out.
pub fn create(root: &Path, opts: &CreateOptions, mut progress: impl FnMut(u64, u64)) -> Result<Vec<u8>> {
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or_else(|| Error::msg(format!("{}: cannot use as torrent root", root.display())))?;
    let mut files: Vec<(Vec<String>, PathBuf)> = Vec::new();
    let single = root.is_file();
    if single {
        files.push((vec![], root.to_path_buf()));
    } else {
        walk(root, root, &mut Vec::new(), &mut files)?;
        if files.is_empty() {
            return Err(Error::msg(format!("{} contains no files", root.display())));
        }
    }
    let mut lengths = Vec::new();
    for (_, p) in &files {
        lengths.push(std::fs::metadata(p).at(p)?.len());
    }
    let total: u64 = lengths.iter().sum();
    let piece_length = opts.piece_length.unwrap_or_else(|| auto_piece_length(total));
    if piece_length < 16 * 1024 || !piece_length.is_power_of_two() {
        return Err(Error::msg("piece size must be a power of two of at least 16 KiB"));
    }

    // Hash the concatenation of all files in pieces.
    let mut pieces = Vec::new();
    let mut hasher = Sha1::new();
    let mut in_piece = 0u64;
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 16];
    for ((_, p), &len) in files.iter().zip(&lengths) {
        // Exactly the length the torrent will list: a file that grows or
        // shrinks meanwhile would give lengths and pieces that disagree.
        let mut f = File::open(p).at(p)?.take(len);
        let mut got = 0u64;
        loop {
            let want = ((piece_length - in_piece) as usize).min(buf.len());
            let n = f.read(&mut buf[..want]).at(p)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            got += n as u64;
            in_piece += n as u64;
            done += n as u64;
            if in_piece == piece_length {
                pieces.extend_from_slice(&hasher.finalize_reset());
                in_piece = 0;
            }
            // Every 4 MiB, not every read, so a big folder doesn't flood
            // the app with updates.
            if done % (4 << 20) < n as u64 || done == total {
                progress(done, total);
            }
        }
        let mut more = [0u8; 1];
        if got != len || f.into_inner().read(&mut more).at(p)? != 0 {
            return Err(Error::msg(format!("{} changed size while the torrent was made; try again", p.display())));
        }
    }
    if in_piece > 0 {
        pieces.extend_from_slice(&hasher.finalize());
    }

    let mut info = BTreeMap::new();
    info.insert(b"name".to_vec(), Value::str(&name));
    info.insert(b"piece length".to_vec(), Value::Int(piece_length as i64));
    info.insert(b"pieces".to_vec(), Value::Bytes(pieces));
    if single {
        info.insert(b"length".to_vec(), Value::Int(total as i64));
    } else {
        let list = files
            .iter()
            .zip(&lengths)
            .map(|((rel, _), len)| {
                let mut d = BTreeMap::new();
                d.insert(b"length".to_vec(), Value::Int(*len as i64));
                d.insert(b"path".to_vec(), Value::List(rel.iter().map(|s| Value::str(s)).collect()));
                Value::Dict(d)
            })
            .collect();
        info.insert(b"files".to_vec(), Value::List(list));
    }
    if opts.private {
        info.insert(b"private".to_vec(), Value::Int(1));
    }
    if let Some(s) = &opts.source {
        info.insert(b"source".to_vec(), Value::str(s));
    }

    let mut root_d = BTreeMap::new();
    root_d.insert(b"info".to_vec(), Value::Dict(info));
    if let Some(first) = opts.trackers.first() {
        root_d.insert(b"announce".to_vec(), Value::str(first));
        if opts.trackers.len() > 1 {
            let tiers = opts.trackers.iter().map(|t| Value::List(vec![Value::str(t)])).collect();
            root_d.insert(b"announce-list".to_vec(), Value::List(tiers));
        }
    }
    if let Some(c) = &opts.comment {
        root_d.insert(b"comment".to_vec(), Value::str(c));
    }
    root_d.insert(b"created by".to_vec(), Value::str(concat!("TaperBench ", env!("CARGO_PKG_VERSION"))));
    if let Some(t) = opts.creation_date {
        root_d.insert(b"creation date".to_vec(), Value::Int(t));
    }
    Ok(Value::Dict(root_d).to_bytes())
}

// ---------------------------------------------------------------- verify

/// What [`verify`] found.
#[derive(Clone, Debug)]
pub struct VerifyReport {
    /// Pieces in the torrent.
    pub pieces_total: usize,
    /// Pieces whose data matched their hash.
    pub pieces_ok: usize,
    /// Files that are missing or have the wrong size.
    pub file_problems: Vec<(String, String)>,
    /// Files that contain at least one bad piece.
    pub damaged_files: Vec<String>,
}

impl VerifyReport {
    /// True when every piece matched and every file is present at the right size.
    pub fn complete(&self) -> bool {
        self.pieces_ok == self.pieces_total && self.file_problems.is_empty()
    }
}

/// Hash-check the files of `t` that live under `data_dir` (the folder that
/// contains the torrent's top-level name).
pub fn verify(t: &Torrent, data_dir: &Path, mut progress: impl FnMut(u64, u64)) -> Result<VerifyReport> {
    let files = t.files();
    let mut problems = Vec::new();
    let mut spans = Vec::new(); // (start, end, display name)
    let mut offset = 0u64;
    for f in &files {
        let name = f.path.join("/");
        let p = f.path.iter().fold(data_dir.to_path_buf(), |acc, c| acc.join(c));
        if f.pad {
            spans.push((offset, offset + f.length, name, None));
            offset += f.length;
            continue;
        }
        match std::fs::metadata(&p) {
            Err(_) => problems.push((name.clone(), "missing".to_string())),
            Ok(m) if m.len() != f.length => {
                problems.push((name.clone(), format!("size {} bytes, expected {}", m.len(), f.length)))
            }
            Ok(_) => {}
        }
        spans.push((offset, offset + f.length, name, Some(p)));
        offset += f.length;
    }
    let total = offset;
    let mut ok = 0;
    // In the order found, with a set to check against: a badly damaged
    // download of thousands of files mustn't search the list each time.
    let mut damaged: Vec<String> = Vec::new();
    let mut seen_damaged: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    // The file being read, kept open from one piece to the next (a big
    // file spans hundreds of pieces).
    let mut open: Option<(usize, File)> = None;
    for (i, expected) in t.pieces.iter().enumerate() {
        let start = i as u64 * t.piece_length;
        let end = (start + t.piece_length).min(total);
        let mut h = Sha1::new();
        let mut readable = true;
        // The files this piece covers. The spans are in order and end in
        // order, so they start at the first that ends after `start`, found
        // by halving rather than by looking at every file for every piece.
        let first = spans.partition_point(|(_, fe, _, _)| *fe <= start);
        let covered = || {
            spans[first..]
                .iter()
                .enumerate()
                .map(move |(k, s)| (first + k, s))
                .take_while(|(_, (fs, _, _, _))| *fs < end)
                .filter(|(_, (fs, fe, _, _))| *fe > start && *fs < end)
        };
        for (k, (fs, fe, _, p)) in covered() {
            let from = start.max(*fs) - fs;
            let to = end.min(*fe) - fs;
            let res = (|| -> std::io::Result<()> {
                use std::io::{Seek, SeekFrom};
                // A padding file is zeros, whether or not it's on disk.
                let Some(p) = p else {
                    let mut left = to - from;
                    buf.fill(0);
                    while left > 0 {
                        let n = (left as usize).min(buf.len());
                        h.update(&buf[..n]);
                        left -= n as u64;
                    }
                    return Ok(());
                };
                if open.as_ref().map(|(j, _)| *j) != Some(k) {
                    open = None;
                    open = Some((k, File::open(p)?));
                }
                let f = &mut open.as_mut().unwrap().1;
                f.seek(SeekFrom::Start(from))?;
                let mut left = to - from;
                while left > 0 {
                    let n = f.read(&mut buf[..(left as usize).min(1 << 16)])?;
                    if n == 0 {
                        return Err(std::io::ErrorKind::UnexpectedEof.into());
                    }
                    h.update(&buf[..n]);
                    left -= n as u64;
                }
                Ok(())
            })();
            if res.is_err() {
                readable = false;
            }
        }
        let good = readable && h.finalize().as_slice() == expected;
        if good {
            ok += 1;
        } else {
            // An empty file has no bytes to be damaged (a missing one is
            // in `problems`).
            for (_, (_, _, name, _)) in covered().filter(|(_, (fs, fe, _, _))| fe > fs) {
                if seen_damaged.insert(name) {
                    damaged.push(name.clone());
                }
            }
        }
        done = end;
        progress(done, total);
    }
    let _ = done;
    Ok(VerifyReport { pieces_total: t.pieces.len(), pieces_ok: ok, file_problems: problems, damaged_files: damaged })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bencode_roundtrip() {
        let mut d = BTreeMap::new();
        d.insert(b"a".to_vec(), Value::Int(-3));
        d.insert(b"b".to_vec(), Value::List(vec![Value::str("x"), Value::Int(0)]));
        let v = Value::Dict(d);
        let bytes = v.to_bytes();
        assert_eq!(bytes, b"d1:ai-3e1:bl1:xi0eee");
        assert_eq!(decode(&bytes).unwrap().0, v);
    }

    #[test]
    fn many_files_are_checked_for_repeats_quickly() {
        let torrent = |names: &[String]| {
            let files = names
                .iter()
                .map(|n| {
                    let mut f = BTreeMap::new();
                    f.insert(b"length".to_vec(), Value::Int(0));
                    f.insert(b"path".to_vec(), Value::List(vec![Value::str(n)]));
                    Value::Dict(f)
                })
                .collect();
            let mut info = BTreeMap::new();
            info.insert(b"files".to_vec(), Value::List(files));
            info.insert(b"name".to_vec(), Value::str("show"));
            info.insert(b"piece length".to_vec(), Value::Int(1 << 18));
            info.insert(b"pieces".to_vec(), Value::Bytes(Vec::new()));
            let mut root = BTreeMap::new();
            root.insert(b"info".to_vec(), Value::Dict(info));
            Value::Dict(root).to_bytes()
        };
        let mut names: Vec<String> = (0..100_000).map(|i| format!("t{i:06}.flac")).collect();
        let t = std::time::Instant::now();
        assert_eq!(parse(&torrent(&names)).unwrap().files.len(), 100_000);
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "{:?}", t.elapsed());
        names.push("t000007.flac".into());
        assert!(parse(&torrent(&names)).unwrap_err().contains("listed twice"));
    }

    #[test]
    fn refuses_unsafe_torrents() {
        // Builds a one-file multi-file torrent with the given name, path and sizes.
        let make = |name: &str, path: &[&str], length: i64, piece: i64| {
            let mut file = BTreeMap::new();
            file.insert(b"length".to_vec(), Value::Int(length));
            file.insert(b"path".to_vec(), Value::List(path.iter().map(|p| Value::str(p)).collect()));
            let mut info = BTreeMap::new();
            info.insert(b"files".to_vec(), Value::List(vec![Value::Dict(file)]));
            info.insert(b"name".to_vec(), Value::str(name));
            info.insert(b"piece length".to_vec(), Value::Int(piece));
            info.insert(b"pieces".to_vec(), Value::Bytes(vec![0; 20]));
            let mut root = BTreeMap::new();
            root.insert(b"info".to_vec(), Value::Dict(info));
            Value::Dict(root).to_bytes()
        };
        assert!(parse(&make("show", &["d1", "t01.flac"], 10, 16384)).is_ok());
        assert!(parse(&make("show", &["..", "..", "evil"], 10, 16384)).is_err());
        assert!(parse(&make("show", &["a/b"], 10, 16384)).is_err());
        assert!(parse(&make("show", &["a\\b"], 10, 16384)).is_err());
        assert!(parse(&make("..", &["x"], 10, 16384)).is_err());
        assert!(parse(&make("show", &[], 10, 16384)).is_err());
        assert!(parse(&make("show", &["x"], -1, 16384)).is_err());
        assert!(parse(&make("show", &["x"], 10, 0)).is_err());
        assert!(parse(&make("show", &["x"], 10, -16384)).is_err());
        // One hash for 10 bytes in 16 KiB pieces: right. None, or two: refused.
        let with_pieces = |n: usize| {
            let mut t = decode(&make("show", &["x"], 10, 16384)).unwrap().0;
            if let Value::Dict(root) = &mut t {
                if let Some(Value::Dict(info)) = root.get_mut(b"info".as_slice()) {
                    info.insert(b"pieces".to_vec(), Value::Bytes(vec![0; 20 * n]));
                }
            }
            t.to_bytes()
        };
        assert!(parse(&with_pieces(1)).is_ok());
        assert!(parse(&with_pieces(0)).unwrap_err().contains("piece hashes"));
        assert!(parse(&with_pieces(2)).is_err());
        // Both file models at once.
        let mut t = decode(&make("show", &["x"], 10, 16384)).unwrap().0;
        if let Value::Dict(root) = &mut t {
            if let Some(Value::Dict(info)) = root.get_mut(b"info".as_slice()) {
                info.insert(b"length".to_vec(), Value::Int(10));
            }
        }
        assert!(parse(&t.to_bytes()).is_err());
        // A key given twice.
        assert!(decode(b"d4:infoi1e4:infoi2ee").unwrap_err().contains("twice"));
        // Non-canonical bencode.
        for bad in [&b"05:hello"[..], b"i+5e", b"i-0e", b"i03e", b"ie"] {
            assert!(decode(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
        assert!(decode(b"i-3e").is_ok() && decode(b"i0e").is_ok() && decode(b"0:").is_ok());
        // A single-file torrent of 10 bytes with no hashes (the reviewer's
        // example) never verifies as complete: it doesn't parse.
        let single = b"d4:infod6:lengthi10e4:name1:x12:piece lengthi16384e6:pieces0:ee";
        assert!(parse(single).is_err());
    }

    #[test]
    fn create_parse_verify() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("show");
        std::fs::create_dir_all(root.join("d1")).unwrap();
        std::fs::write(root.join("d1/t01.flac"), vec![1u8; 70_000]).unwrap();
        std::fs::write(root.join("info.txt"), b"setlist").unwrap();
        std::fs::write(root.join(".DS_Store"), b"junk").unwrap();
        // A project holds this computer's paths: never shared.
        std::fs::write(root.join("show.ttproj"), b"{}").unwrap();
        // A link to a file outside the folder isn't followed.
        #[cfg(unix)]
        {
            std::fs::write(dir.path().join("secret.txt"), b"key").unwrap();
            std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("secret.txt")).unwrap();
        }
        let opts = CreateOptions {
            trackers: vec!["http://tracker.example/announce".into()],
            private: true,
            ..Default::default()
        };
        let bytes = create(&root, &opts, |_, _| {}).unwrap();
        let t = parse(&bytes).unwrap();
        assert_eq!(t.name, "show");
        assert_eq!(t.files.len(), 2);
        assert!(t.private);
        assert_eq!(t.total_length(), 70_007);
        let r = verify(&t, dir.path(), |_, _| {}).unwrap();
        assert!(r.complete(), "{r:?}");

        // Damage a byte and check it is caught.
        let mut data = std::fs::read(root.join("d1/t01.flac")).unwrap();
        data[40_000] ^= 0xff;
        std::fs::write(root.join("d1/t01.flac"), data).unwrap();
        let r = verify(&t, dir.path(), |_, _| {}).unwrap();
        assert!(!r.complete());
        assert_eq!(r.damaged_files, vec!["show/d1/t01.flac".to_string()]);
    }

    #[test]
    fn damaged_pieces_name_each_file_they_cover_once() {
        // Many small files, several to a piece, and an empty one between.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("show");
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..300 {
            std::fs::write(root.join(format!("f{i:03}.txt")), vec![i as u8; 1000]).unwrap();
        }
        std::fs::write(root.join("f150a.txt"), b"").unwrap();
        let bytes = create(&root, &CreateOptions::default(), |_, _| {}).unwrap();
        let t = parse(&bytes).unwrap();
        assert!(verify(&t, dir.path(), |_, _| {}).unwrap().complete());
        // Damage every file: each is named once, in order.
        for i in 0..300 {
            std::fs::write(root.join(format!("f{i:03}.txt")), vec![!(i as u8); 1000]).unwrap();
        }
        let r = verify(&t, dir.path(), |_, _| {}).unwrap();
        let names: Vec<String> = t.files.iter().filter(|f| f.length > 0).map(|f| f.path.join("/")).collect();
        assert_eq!(r.damaged_files.len(), 300);
        assert!(r.damaged_files.iter().zip(&names).all(|(d, n)| d == &format!("show/{n}")), "{:?}", r.damaged_files);
    }

    /// BEP 47 padding files are zeros that clients don't write to disk:
    /// verify counts them as present.
    #[test]
    fn padding_files_need_not_be_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("show");
        std::fs::create_dir_all(&root).unwrap();
        let piece = 16_384u64;
        let a = vec![7u8; 1000];
        let b = vec![9u8; 500];
        std::fs::write(root.join("a.flac"), &a).unwrap();
        std::fs::write(root.join("b.flac"), &b).unwrap();
        let mut data = a.clone();
        data.resize(piece as usize, 0);
        data.extend(&b);
        let pieces: Vec<u8> = data.chunks(piece as usize).flat_map(|c| Sha1::digest(c).to_vec()).collect();
        let file = |path: &[&str], len: usize, attr: Option<&str>| {
            let mut d = BTreeMap::new();
            d.insert(b"length".to_vec(), Value::Int(len as i64));
            d.insert(b"path".to_vec(), Value::List(path.iter().map(|s| Value::str(s)).collect()));
            if let Some(a) = attr {
                d.insert(b"attr".to_vec(), Value::str(a));
            }
            Value::Dict(d)
        };
        let mut info = BTreeMap::new();
        info.insert(b"name".to_vec(), Value::str("show"));
        info.insert(b"piece length".to_vec(), Value::Int(piece as i64));
        info.insert(b"pieces".to_vec(), Value::Bytes(pieces));
        info.insert(
            b"files".to_vec(),
            Value::List(vec![
                file(&["a.flac"], 1000, None),
                file(&[".pad", "15384"], piece as usize - 1000, Some("p")),
                file(&["b.flac"], 500, None),
            ]),
        );
        let mut root_dict = BTreeMap::new();
        root_dict.insert(b"info".to_vec(), Value::Dict(info));
        let t = parse(&Value::Dict(root_dict).to_bytes()).unwrap();
        let r = verify(&t, dir.path(), |_, _| {}).unwrap();
        assert!(r.complete(), "{r:?}");
        std::fs::write(root.join("b.flac"), vec![8u8; 500]).unwrap();
        let r = verify(&t, dir.path(), |_, _| {}).unwrap();
        assert_eq!(r.damaged_files, vec!["show/b.flac".to_string()]);
    }
}
