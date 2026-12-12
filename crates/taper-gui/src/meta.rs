//! What the Files list shows about each file (length, format, problems),
//! read on a background thread.
//!
//! Reading a header is quick on a local disk but can take a while on a
//! network share, and a Shorten file has to be decoded to learn its length.
//! So the list never reads files itself: it asks [`MetaReader`] and shows
//! "reading…" until the answer comes. Answers are kept by path together
//! with the file's size and modification time, so asking again after a job
//! reads only the files that changed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use eframe::egui;
use taper_core::audio::{self, AudioKind};
use taper_core::{infofile, tags, PcmFormat};

/// What the list knows about one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    /// Length, format and sample format, or a short note.
    pub summary: String,
    /// Problems shntool would flag, comma-separated.
    pub problems: String,
    /// The lossless format, when it is one TaperTools reads.
    pub kind: Option<AudioKind>,
    /// Its sample format, when it is lossless.
    pub format: Option<PcmFormat>,
    /// The lossy format the file is ("MP3"), or for a listening WAV
    /// TaperTools decoded from one, was: such files are only converted.
    pub lossy: Option<String>,
    /// Size on disk.
    pub size: u64,
}

/// A file's size and modification time: when both are as they were, the
/// details read before still hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
}

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    Some(Stamp { size: m.len(), modified: m.modified().ok() })
}

/// Read the details of `p` (this is the slow part).
pub fn describe(p: &Path) -> Details {
    let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    match audio::info(p) {
        Ok(i) => {
            let secs = i.data_len as f64 / i.format.bytes_per_sec() as f64;
            let mut probs = Vec::new();
            if i.format.is_cd_quality() && i.data_len % taper_core::SECTOR_BYTES != 0 {
                probs.push("SBE");
            }
            if i.format.is_cd_quality() && i.data_len < taper_core::SECTOR_BYTES * 75 * 4 {
                probs.push("short");
            }
            if i.truncated {
                probs.push("truncated");
            }
            if i.non_canonical {
                probs.push("header");
            }
            if i.extra_chunks {
                probs.push("extra chunks");
            }
            let lossy = if i.kind == AudioKind::Wav {
                taper_core::wav::parse_layout(p).ok().and_then(|l| l.lossy_origin)
            } else {
                None
            };
            let mut summary = format!("{}  {}  {}", infofile::length(secs), i.kind.name(), i.format);
            if i.kind.is_dsd() {
                summary.push_str("  (DSD: convert only)");
            }
            if let Some(o) = &lossy {
                summary.push_str(&format!("  (listening copy from {o}: convert only)"));
            }
            Details { summary, problems: probs.join(", "), kind: Some(i.kind), format: Some(i.format), lossy, size }
        }
        Err(_) => {
            if let Some(k) = taper_core::lossyread::detect(p) {
                let summary = format!("lossy {}: convert only", k.name());
                return Details {
                    summary,
                    problems: String::new(),
                    kind: None,
                    format: None,
                    lossy: Some(k.name().into()),
                    size,
                };
            }
            let (summary, problems) = match tags::read(p) {
                Ok(_) => ("lossy (tags only)".into(), String::new()),
                Err(e) => (String::new(), e.to_string()),
            };
            Details { summary, problems, kind: None, format: None, lossy: None, size }
        }
    }
}

/// Reads file details on a background thread, newest request last.
pub struct MetaReader {
    tx: Option<Sender<PathBuf>>,
    rx: Option<Receiver<(PathBuf, Details)>>,
    /// The files still wanted. A queued file that was removed from the list
    /// in the meantime is skipped.
    wanted: Arc<Mutex<HashSet<PathBuf>>>,
    /// For waking the window when details arrive.
    ctx: Arc<OnceLock<egui::Context>>,
}

impl Default for MetaReader {
    fn default() -> Self {
        MetaReader { tx: None, rx: None, wanted: Arc::new(Mutex::new(HashSet::new())), ctx: Arc::new(OnceLock::new()) }
    }
}

impl MetaReader {
    /// The window to repaint when details arrive (set once, from the frame loop).
    pub fn attach(&self, ctx: &egui::Context) {
        let _ = self.ctx.set(ctx.clone());
    }

    /// Ask for the details of `paths`. Files read before and unchanged since
    /// are answered from memory.
    pub fn request(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let paths: Vec<PathBuf> = paths.into_iter().collect();
        if paths.is_empty() {
            return;
        }
        self.wanted.lock().unwrap_or_else(|e| e.into_inner()).extend(paths.iter().cloned());
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = channel::<PathBuf>();
            let (back, results) = channel();
            self.rx = Some(results);
            let wanted = self.wanted.clone();
            let ctx = self.ctx.clone();
            std::thread::Builder::new()
                .name("file-details".into())
                .spawn(move || worker(rx, back, wanted, ctx))
                .expect("can't start a thread");
            tx
        });
        for p in paths {
            let _ = tx.send(p);
        }
    }

    /// Only these files are still wanted: requests for others are dropped.
    pub fn keep_only<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) {
        let keep: HashSet<PathBuf> = paths.into_iter().map(Path::to_path_buf).collect();
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = keep;
    }

    /// Details that arrived since the last call.
    pub fn poll(&self) -> Vec<(PathBuf, Details)> {
        self.rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default()
    }
}

fn worker(
    rx: Receiver<PathBuf>,
    back: Sender<(PathBuf, Details)>,
    wanted: Arc<Mutex<HashSet<PathBuf>>>,
    ctx: Arc<OnceLock<egui::Context>>,
) {
    let mut cache: HashMap<PathBuf, (Stamp, Details)> = HashMap::new();
    for p in rx {
        if !wanted.lock().unwrap_or_else(|e| e.into_inner()).contains(&p) {
            continue;
        }
        let details = lookup(&mut cache, &p, describe);
        if back.send((p, details)).is_err() {
            return;
        }
        if let Some(ctx) = ctx.get() {
            ctx.request_repaint();
        }
    }
}

/// Details of `p` from `cache` when its size and time are unchanged, else
/// read with `read` (and remembered).
fn lookup(cache: &mut HashMap<PathBuf, (Stamp, Details)>, p: &Path, read: impl Fn(&Path) -> Details) -> Details {
    let now = stamp(p);
    if let (Some(now), Some((then, d))) = (now, cache.get(p)) {
        if now == *then {
            return d.clone();
        }
    }
    let d = read(p);
    match now {
        Some(s) => {
            cache.insert(p.to_path_buf(), (s, d.clone()));
        }
        None => {
            cache.remove(p);
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Duration;

    #[test]
    fn unchanged_files_are_not_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        std::fs::write(&p, b"not audio").unwrap();
        let reads = Cell::new(0);
        let read = |p: &Path| {
            reads.set(reads.get() + 1);
            describe(p)
        };
        let mut cache = HashMap::new();
        let first = lookup(&mut cache, &p, read);
        assert_eq!(lookup(&mut cache, &p, read), first);
        assert_eq!(reads.get(), 1);
        // A change in size (or time) reads it again.
        std::fs::write(&p, b"still not audio").unwrap();
        lookup(&mut cache, &p, read);
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn details_arrive_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("a.wav");
        let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
        let mut w = taper_core::wav::WavWriter::create(&wav, fmt).unwrap();
        taper_core::audio::PcmWrite::write(&mut w, &vec![0u8; 44100 * 4]).unwrap();
        taper_core::audio::PcmWrite::finish(Box::new(w)).unwrap();

        let mut m = MetaReader::default();
        m.request([wav.clone()]);
        let mut got = Vec::new();
        for _ in 0..500 {
            got.extend(m.poll());
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
        got.extend(m.poll());
        let paths: Vec<&PathBuf> = got.iter().map(|(p, _)| p).collect();
        assert!(paths.contains(&&wav), "{paths:?}");
        let d = &got.iter().find(|(p, _)| *p == wav).unwrap().1;
        assert_eq!(d.kind, Some(AudioKind::Wav));
        assert_eq!(d.format, Some(fmt));
        assert!(d.summary.contains("wav"), "{}", d.summary);
    }
}
