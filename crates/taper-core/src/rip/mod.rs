//! Secure CD ripping.
//!
//! How a rip works ([`rip`]):
//!
//! 1. The drive's table of contents gives the tracks ([`Drive::read_toc`]).
//! 2. The audio is read twice, every sector ([`read_secure`]). Where the
//!    two reads differ, that stretch is read again (up to
//!    [`ReadOptions::max_rereads`] times, reading elsewhere on the disc
//!    in between so the drive can't answer from its cache) until each
//!    sector has three identical copies. A sector that never settles is
//!    kept as the most common copy and reported as suspicious; one that
//!    can't be read at all is left silent and reported. This is the
//!    "test and copy" plus "re-read on errors" approach of EAC and XLD.
//! 3. The drive's read offset is corrected ([`RipOptions::offset`]):
//!    every drive starts reading a little early or late, by a fixed number
//!    of samples per model. With the right correction, rips from different
//!    drives are bit-identical, and can be checked against AccurateRip.
//! 4. Each track is written (any output format), with its CRC32 and its
//!    AccurateRip checksums ([`accuraterip`]), which are compared with the
//!    database. A track that matches is very likely perfect.
//! 5. A log, a cue sheet and (for FLAC) an `.ffp` go with the tracks.
//!
//! The drive itself is reached through each system's own interface
//! (Linux: SCSI generic `SG_IO` on `/dev/sr0`; macOS: the `DKIOCCDREAD`
//! calls on `/dev/rdiskN`; Windows: `IOCTL_CDROM_RAW_READ` on `\\.\D:`),
//! with no extra libraries. Everything above the [`Drive`] trait is
//! system-independent and tested with a simulated drive.
//!
//! Not supported yet: hidden audio before track 1 (HTOA) is noted in the
//! log but not ripped, ISRCs and indexes aren't read from the subchannel,
//! and C2 error pointers aren't used.

pub mod accuraterip;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::disc::{DiscInfo, Toc, TocTrack, LEAD_IN};
use crate::error::{Error, Result};
use crate::format::PcmFormat;
use crate::ops::OutputSpec;
use crate::OutputFormat;
use accuraterip::{Checksummer, Checksums, Verdict};

/// Bytes in a CD audio sector (1/75 second).
pub const SECTOR: usize = 2352;
/// Sectors read at a time: under the 64 KiB many drives and systems allow.
pub const CHUNK: u32 = 26;

/// A CD drive, as the ripper needs it.
pub trait Drive {
    /// Vendor and model, as the drive reports them ("PIONEER BD-RW BDR-XD07").
    fn name(&self) -> String;
    /// The disc's table of contents.
    fn read_toc(&mut self) -> Result<DriveToc>;
    /// Reads `buf.len() / 2352` audio sectors starting at `lba` (sector 0
    /// is the usual start of track 1, address 150).
    fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()>;
}

/// A disc's table of contents as a drive reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveToc {
    pub toc: Toc,
    /// The control bits of each track (same order as `toc.tracks`):
    /// 0x01 pre-emphasis, 0x02 digital copy permitted, 0x04 data track.
    pub control: Vec<u8>,
}

impl DriveToc {
    /// Tracks recorded with pre-emphasis (their numbers).
    pub fn emphasized(&self) -> Vec<u8> {
        self.toc
            .tracks
            .iter()
            .zip(&self.control)
            .filter(|(t, c)| t.audio && *c & 1 != 0)
            .map(|(t, _)| t.number)
            .collect()
    }
}

/// Reads a full TOC (READ TOC format 2, with MSF addresses), the form all
/// three systems return: a 4-byte header, then 11-byte descriptors.
pub fn parse_full_toc(buf: &[u8]) -> Result<DriveToc> {
    if buf.len() < 4 {
        return Err(Error::msg("the drive returned no table of contents"));
    }
    let len = (u16::from_be_bytes([buf[0], buf[1]]) as usize + 2).min(buf.len());
    let mut tracks: Vec<(TocTrack, u8)> = Vec::new();
    let mut leadout = 0u32;
    for d in buf[4..len].chunks_exact(11) {
        let (adr, control, point) = (d[1] >> 4, d[1] & 0x0F, d[3]);
        if adr != 1 {
            continue;
        }
        let lba = (d[8] as u32 * 60 + d[9] as u32) * 75 + d[10] as u32;
        match point {
            1..=99 => {
                if !tracks.iter().any(|(t, _)| t.number == point) {
                    tracks.push((TocTrack { number: point, start: lba, audio: control & 0x04 == 0 }, control));
                }
            }
            // Lead-out of a session: the last one is the disc's.
            0xA2 => leadout = leadout.max(lba),
            _ => {}
        }
    }
    tracks.sort_by_key(|(t, _)| t.number);
    let toc = Toc { tracks: tracks.iter().map(|(t, _)| *t).collect(), leadout };
    toc.validate()?;
    if toc.audio_tracks().next().is_none() {
        return Err(Error::msg("this disc has no audio tracks"));
    }
    Ok(DriveToc { toc, control: tracks.iter().map(|(_, c)| *c).collect() })
}

/// A CD drive on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveInfo {
    /// What [`open`] takes: `/dev/sr0`, `/dev/rdisk4`, `D:`.
    pub path: String,
    /// Vendor and model, when the system says: the same as [`Drive::name`],
    /// so read offsets saved by name are found again.
    pub name: String,
}

/// The CD drives found. On macOS only drives with a disc in them show.
pub fn drives() -> Vec<DriveInfo> {
    let mut v = system_drives();
    if std::env::var_os(DEMO_ENV).is_some() {
        v.push(DriveInfo { path: DEMO_PATH.into(), name: DEMO_NAME.into() });
    }
    v
}

fn system_drives() -> Vec<DriveInfo> {
    #[cfg(target_os = "linux")]
    return linux::drives();
    #[cfg(target_os = "macos")]
    return macos::drives();
    #[cfg(windows)]
    return windows::drives();
    #[allow(unreachable_code)]
    Vec::new()
}

/// Set to a folder of CD-quality WAV files (one per track), this adds a
/// "demo" drive that plays them as a disc: for trying the ripper, its
/// documentation's screenshots, and tests, without a CD drive.
pub const DEMO_ENV: &str = "TAPERTOOLS_DEMO_DRIVE";
const DEMO_PATH: &str = "demo:";
const DEMO_NAME: &str = "TaperTools demo drive";

/// The demo drive: a folder's WAV files as the tracks of a disc.
struct DemoDrive {
    toc: Toc,
    audio: Vec<u8>,
}

impl DemoDrive {
    fn open(dir: &Path) -> Result<DemoDrive> {
        let files = crate::util::expand_inputs(&[dir.to_path_buf()], &["wav"], false)?;
        let mut audio = Vec::new();
        let mut lengths = Vec::new();
        for f in &files {
            let mut r = crate::audio::open(f)?;
            if !r.format().is_cd_quality() {
                return Err(Error::msg(format!("{}: not CD audio", f.display())));
            }
            let before = audio.len();
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                audio.extend_from_slice(&buf[..n]);
            }
            // Each track fills whole sectors, as on a disc.
            audio.resize(before + (audio.len() - before).div_ceil(SECTOR) * SECTOR, 0);
            lengths.push(((audio.len() - before) / SECTOR) as u32);
        }
        Ok(DemoDrive { toc: Toc::from_track_lengths(&lengths)?, audio })
    }
}

impl Drive for DemoDrive {
    fn name(&self) -> String {
        DEMO_NAME.into()
    }
    fn read_toc(&mut self) -> Result<DriveToc> {
        Ok(DriveToc { toc: self.toc.clone(), control: vec![0; self.toc.tracks.len()] })
    }
    fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()> {
        let at = lba as usize * SECTOR;
        let end = at + buf.len();
        if end > self.audio.len() {
            return Err(Error::msg("read past the end of the disc"));
        }
        buf.copy_from_slice(&self.audio[at..end]);
        Ok(())
    }
}

/// Opens a drive by its [`DriveInfo::path`].
pub fn open(path: &str) -> Result<Box<dyn Drive>> {
    if path == DEMO_PATH {
        let dir = std::env::var_os(DEMO_ENV).ok_or_else(|| Error::msg("the demo drive isn't set up"))?;
        return Ok(Box::new(DemoDrive::open(Path::new(&dir))?));
    }
    #[cfg(target_os = "linux")]
    return Ok(Box::new(linux::LinuxDrive::open(path)?));
    #[cfg(target_os = "macos")]
    return Ok(Box::new(macos::MacDrive::open(path)?));
    #[cfg(windows)]
    return Ok(Box::new(windows::WinDrive::open(path)?));
    #[allow(unreachable_code)]
    Err(Error::msg(format!("{path}: CD drives aren't supported on this system")))
}

// ---------------------------------------------------------------- reading

/// How carefully to read.
#[derive(Clone, Debug)]
pub struct ReadOptions {
    /// Read everything twice and re-read where the reads differ (secure).
    /// Without it, one read (burst), relying on AccurateRip to show
    /// whether it was good.
    pub secure: bool,
    /// Most re-reads of a stretch whose reads disagree.
    pub max_rereads: u32,
    /// Sectors read elsewhere on the disc before each re-read, so the drive
    /// has to read the disc again instead of answering from its cache
    /// (3000 sectors is 7 MB, more than drives' caches).
    pub cache_flush_sectors: u32,
}

impl Default for ReadOptions {
    fn default() -> Self {
        ReadOptions { secure: true, max_rereads: 20, cache_flush_sectors: 3000 }
    }
}

/// What reading found, by sector (LBA).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadReport {
    /// Sectors whose reads disagreed but settled after re-reading.
    pub corrected: Vec<u32>,
    /// Sectors that never settled: the most common copy was kept.
    pub suspicious: Vec<u32>,
    /// Sectors the drive couldn't read at all: left silent.
    pub unreadable: Vec<u32>,
    /// Re-reads made.
    pub rereads: u32,
}

/// Progress while reading or writing.
#[derive(Clone, Debug)]
pub enum Progress {
    /// Starting a stage ("Reading", "Checking", "Writing track 3").
    Stage(String),
    /// Sectors done out of total, within the stage.
    Sectors(u64, u64),
    /// A line for the log as it happens.
    Note(String),
}

/// Reads one chunk, retrying, then sector by sector; sectors that can't
/// be read are zeroed and returned in the second value.
fn read_chunk(drive: &mut dyn Drive, lba: u32, buf: &mut [u8]) -> Vec<u32> {
    for _ in 0..3 {
        if drive.read_audio(lba, buf).is_ok() {
            return Vec::new();
        }
    }
    let mut bad = Vec::new();
    for (i, s) in buf.chunks_mut(SECTOR).enumerate() {
        let at = lba + i as u32;
        if (0..3).all(|_| drive.read_audio(at, s).is_err()) {
            s.fill(0);
            bad.push(at);
        }
    }
    bad
}

/// Reads sectors elsewhere on the disc, so the drive's cache no longer
/// holds the ones about to be read again.
fn flush_cache(drive: &mut dyn Drive, near: u32, first: u32, end: u32, sectors: u32) {
    let span = end - first;
    let from = if near - first < span / 2 { end.saturating_sub(sectors).max(first) } else { first };
    let mut buf = vec![0u8; CHUNK as usize * SECTOR];
    let mut at = from;
    while at < (from + sectors).min(end) {
        let n = CHUNK.min(end - at);
        let _ = drive.read_audio(at, &mut buf[..n as usize * SECTOR]);
        at += n;
    }
}

/// Reads sectors `first..end` into `out` (from its start), as
/// [`ReadOptions`] says. `cancel` stops it between chunks.
pub fn read_secure(
    drive: &mut dyn Drive,
    first: u32,
    end: u32,
    out: &mut File,
    opts: &ReadOptions,
    progress: &mut dyn FnMut(Progress),
    cancel: &dyn Fn() -> bool,
) -> Result<ReadReport> {
    let mut report = ReadReport::default();
    let total = (end - first) as u64;
    let mut buf = vec![0u8; CHUNK as usize * SECTOR];
    let mut crcs = Vec::new();
    let io = |e: std::io::Error| Error::msg(format!("rip temporary file: {e}"));
    progress(Progress::Stage(if opts.secure { "Reading (pass 1 of 2)" } else { "Reading" }.into()));
    out.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut lba = first;
    while lba < end {
        if cancel() {
            return Err(Error::msg("stopped"));
        }
        let n = CHUNK.min(end - lba);
        let b = &mut buf[..n as usize * SECTOR];
        let bad = read_chunk(drive, lba, b);
        for s in &bad {
            progress(Progress::Note(format!("unreadable sector at {}", position(*s))));
        }
        report.unreadable.extend(bad);
        crcs.push(crc32fast::hash(b));
        out.write_all(b).map_err(io)?;
        lba += n;
        progress(Progress::Sectors((lba - first) as u64, total));
    }
    if !opts.secure {
        return Ok(report);
    }
    progress(Progress::Stage("Checking (pass 2 of 2)".into()));
    let mut lba = first;
    let mut first_copy = vec![0u8; CHUNK as usize * SECTOR];
    for crc in crcs {
        if cancel() {
            return Err(Error::msg("stopped"));
        }
        let n = CHUNK.min(end - lba);
        let len = n as usize * SECTOR;
        let b = &mut buf[..len];
        let bad = read_chunk(drive, lba, b);
        if crc32fast::hash(b) != crc || !bad.is_empty() {
            let pos = (lba - first) as u64 * SECTOR as u64;
            out.seek(SeekFrom::Start(pos)).map_err(io)?;
            out.read_exact(&mut first_copy[..len]).map_err(io)?;
            let chosen = settle(drive, lba, first, end, &first_copy[..len], b, opts, &mut report, progress);
            out.seek(SeekFrom::Start(pos)).map_err(io)?;
            out.write_all(&chosen).map_err(io)?;
            out.seek(SeekFrom::End(0)).map_err(io)?;
        }
        lba += n;
        progress(Progress::Sectors((lba - first) as u64, total));
    }
    report.unreadable.sort_unstable();
    report.unreadable.dedup();
    Ok(report)
}

/// Re-reads a chunk whose two reads differ until each sector has settled:
/// three identical copies, at least two more than any other version (or
/// two identical and no other). Returns the chosen data.
#[allow(clippy::too_many_arguments)]
fn settle(
    drive: &mut dyn Drive,
    lba: u32,
    first: u32,
    end: u32,
    a: &[u8],
    b: &[u8],
    opts: &ReadOptions,
    report: &mut ReadReport,
    progress: &mut dyn FnMut(Progress),
) -> Vec<u8> {
    let n = a.len() / SECTOR;
    // Per sector: the versions seen and how often.
    let mut votes: Vec<Vec<(Vec<u8>, u32)>> = vec![Vec::new(); n];
    let add = |votes: &mut Vec<Vec<(Vec<u8>, u32)>>, data: &[u8]| {
        for (i, s) in data.chunks(SECTOR).enumerate() {
            match votes[i].iter_mut().find(|(v, _)| v == s) {
                Some((_, c)) => *c += 1,
                None => votes[i].push((s.to_vec(), 1)),
            }
        }
    };
    let settled = |v: &Vec<(Vec<u8>, u32)>| {
        let mut c: Vec<u32> = v.iter().map(|x| x.1).collect();
        c.sort_unstable_by(|x, y| y.cmp(x));
        let (best, second) = (c[0], c.get(1).copied().unwrap_or(0));
        (best >= 2 && second == 0) || (best >= 3 && best >= second + 2)
    };
    add(&mut votes, a);
    add(&mut votes, b);
    let mut buf = vec![0u8; a.len()];
    let mut tries = 0;
    while tries < opts.max_rereads && !votes.iter().all(settled) {
        flush_cache(drive, lba, first, end, opts.cache_flush_sectors);
        if read_chunk(drive, lba, &mut buf).is_empty() {
            add(&mut votes, &buf);
        }
        tries += 1;
        report.rereads += 1;
    }
    let mut out = Vec::with_capacity(a.len());
    for (i, v) in votes.iter().enumerate() {
        let best = v.iter().max_by_key(|x| x.1).expect("at least one copy");
        let at = lba + i as u32;
        if !settled(v) {
            report.suspicious.push(at);
            progress(Progress::Note(format!("suspicious sector at {} (reads never agreed)", position(at))));
        } else if v.len() > 1 {
            report.corrected.push(at);
        }
        out.extend_from_slice(&best.0);
    }
    out
}

/// A sector's place on the disc as m:ss.ff.
pub fn position(lba: u32) -> String {
    format!("{}:{:02}.{:02}", lba / 4500, lba / 75 % 60, lba % 75)
}

// ---------------------------------------------------------------- ripping

/// What to rip, and how.
#[derive(Clone, Debug)]
pub struct RipOptions {
    /// The drive's read offset correction in samples (as in AccurateRip's
    /// drive list, e.g. +6 or +667).
    pub offset: i32,
    pub read: ReadOptions,
    /// Output format and encoder settings (`dir` is ignored: see `dir`).
    pub spec: OutputSpec,
    /// Where the disc's folder goes.
    pub dir: PathBuf,
    /// Names and tags from a lookup.
    pub info: Option<DiscInfo>,
    /// Only these track numbers (all when empty).
    pub tracks: Vec<u8>,
    /// Check the tracks against AccurateRip.
    pub accuraterip: bool,
}

/// One ripped track.
#[derive(Clone, Debug)]
pub struct TrackResult {
    pub number: u8,
    pub path: PathBuf,
    /// CRC32 of the track's audio (like EAC's "Copy CRC").
    pub crc32: u32,
    pub accuraterip: Checksums,
    pub verdict: Option<Verdict>,
    /// Problem sectors inside this track, as m:ss.ff within the track.
    pub suspicious: Vec<String>,
    pub unreadable: Vec<String>,
}

/// What a rip did.
#[derive(Clone, Debug)]
pub struct RipReport {
    pub folder: PathBuf,
    pub tracks: Vec<TrackResult>,
    pub log: PathBuf,
    /// The log's text, also written to `log`.
    pub log_text: String,
    /// Every track accurate (AccurateRip) or, without it, read without problems.
    pub ok: bool,
}

/// The folder name for a disc: "Artist - Album" from a lookup, or the
/// freedb ID.
fn folder_name(info: Option<&DiscInfo>, toc: &Toc) -> String {
    let name = match info {
        Some(d) => format!("{} - {}", d.artist, d.title),
        None => format!("Audio CD {:08x}", toc.freedb_id()),
    };
    let safe = crate::util::safe_file_name(name.trim(), '_');
    if safe.is_empty() {
        format!("Audio CD {:08x}", toc.freedb_id())
    } else {
        safe
    }
}

/// Rips the disc in `drive`. See the module documentation for the steps.
pub fn rip(
    drive: &mut dyn Drive,
    opts: &RipOptions,
    progress: &mut dyn FnMut(Progress),
    cancel: &dyn Fn() -> bool,
) -> Result<RipReport> {
    let dtoc = drive.read_toc()?;
    let toc = &dtoc.toc;
    let audio: Vec<(usize, TocTrack)> = toc.tracks.iter().copied().enumerate().filter(|(_, t)| t.audio).collect();
    let wanted: Vec<(usize, usize, TocTrack)> = audio
        .iter()
        .enumerate()
        .filter(|(_, (_, t))| opts.tracks.is_empty() || opts.tracks.contains(&t.number))
        .map(|(ai, (ti, t))| (ai, *ti, *t))
        .collect();
    if wanted.is_empty() {
        return Err(Error::msg("none of the chosen tracks is an audio track on this disc"));
    }
    let disc_end = toc.audio_leadout().saturating_sub(LEAD_IN);
    let range = |ti: usize| {
        let s = toc.tracks[ti].start - LEAD_IN;
        (s, s + toc.track_sectors(ti))
    };
    let (a, b) = (range(wanted[0].1).0, range(wanted[wanted.len() - 1].1).1);
    // Read a little more where the offset correction needs it.
    let ext = (opts.offset.unsigned_abs() as usize).div_ceil(accuraterip::SAMPLES_PER_SECTOR) as u32;
    let (ra, rb) = if opts.offset < 0 { (a.saturating_sub(ext), b) } else { (a, (b + ext).min(disc_end)) };

    let folder = opts.dir.join(folder_name(opts.info.as_ref(), toc));
    std::fs::create_dir_all(&folder).map_err(|e| Error::msg(format!("{}: {e}", folder.display())))?;
    let tmp_path = folder.join(".tapertools-rip.raw");
    let mut tmp = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp_path)
        .map_err(|e| Error::msg(format!("{}: {e}", tmp_path.display())))?;
    struct Remove<'a>(&'a Path);
    impl Drop for Remove<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }
    let _cleanup = Remove(&tmp_path);

    let started = std::time::SystemTime::now();
    let read = read_secure(drive, ra, rb, &mut tmp, &opts.read, progress, cancel)?;

    let entries = if opts.accuraterip {
        progress(Progress::Stage("Asking AccurateRip".into()));
        match accuraterip::fetch(toc) {
            Ok(e) => Some(e),
            Err(e) => {
                progress(Progress::Note(format!("AccurateRip couldn't be reached: {e}")));
                None
            }
        }
    } else {
        None
    };

    let raw_len = (rb - ra) as u64 * SECTOR as u64;
    let shift = opts.offset as i64 * 4;
    let mut results = Vec::new();
    let mut written_paths = Vec::new();
    let n_audio = audio.len();
    for &(ai, ti, t) in &wanted {
        if cancel() {
            return Err(Error::msg("stopped"));
        }
        let (s, e) = range(ti);
        let title = opts.info.as_ref().and_then(|d| d.tracks.get(ai)).map(|x| x.title.clone());
        let base = match &title {
            Some(tt) => format!("{:02} {}", t.number, tt),
            None => format!("{:02} Track {:02}", t.number, t.number),
        };
        let name = format!("{}.{}", crate::util::safe_file_name(&base, '_'), opts.spec.format.extension());
        let path = folder.join(name);
        progress(Progress::Stage(format!("Writing track {}", t.number)));
        let bytes = (e - s) as u64 * SECTOR as u64;
        let mut ar = Checksummer::new(bytes / 4, ai == 0, ai == n_audio - 1);
        let mut crc = crc32fast::Hasher::new();
        let spec = OutputSpec { dir: None, ..opts.spec.clone() };
        crate::ops::write_audio(&path, &spec, PcmFormat::CD, Some(bytes), |w| {
            let start = s as i64 * SECTOR as i64 - ra as i64 * SECTOR as i64 + shift;
            let mut done = 0u64;
            let mut block = vec![0u8; 1 << 20];
            while done < bytes {
                let n = (bytes - done).min(block.len() as u64) as usize;
                fill(&mut tmp, raw_len, start + done as i64, &mut block[..n])?;
                ar.add(&block[..n]);
                crc.update(&block[..n]);
                w.write(&block[..n])?;
                done += n as u64;
                progress(Progress::Sectors(done / SECTOR as u64, bytes / SECTOR as u64));
            }
            Ok(())
        })?;
        if let Some(info) = &opts.info {
            let _ = crate::tags::write(&path, &crate::disc::track_tags(info, ai), crate::tags::WriteMode::Merge);
        }
        let sums = ar.result();
        let in_track =
            |v: &[u32]| -> Vec<String> { v.iter().filter(|&&x| x >= s && x < e).map(|&x| position(x - s)).collect() };
        results.push(TrackResult {
            number: t.number,
            path: path.clone(),
            crc32: crc.finalize(),
            accuraterip: sums,
            verdict: entries.as_ref().map(|en| accuraterip::verdict(en, ai, sums)),
            suspicious: in_track(&read.suspicious),
            unreadable: in_track(&read.unreadable),
        });
        written_paths.push(path);
    }

    // Cue sheet, checksums and log.
    let names: Vec<String> =
        written_paths.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
    let titles: Vec<Option<String>> = wanted
        .iter()
        .map(|&(ai, _, _)| opts.info.as_ref().and_then(|d| d.tracks.get(ai)).map(|x| x.title.clone()))
        .collect();
    let stem = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let cue = crate::cue::generate_per_file(&names, &titles);
    let _ = crate::util::write_file_replacing(&folder.join(format!("{stem}.cue")), cue.as_bytes());
    if opts.spec.format == OutputFormat::Flac {
        let ffp = folder.join(format!("{stem}.ffp"));
        if let Ok(text) = crate::checksum::create(crate::checksum::ChecksumKind::Ffp, &written_paths, &ffp, |_| {}) {
            let _ = crate::util::write_file_replacing(&ffp, text.as_bytes());
        }
    }
    let ok = results.iter().all(|r| {
        r.unreadable.is_empty()
            && match &r.verdict {
                Some(Verdict::Accurate { .. }) => true,
                Some(_) | None => r.suspicious.is_empty(),
            }
    });
    let log_text = log_text(drive.name(), &dtoc, opts, &read, &results, entries.is_some(), started, ok);
    let log = folder.join(format!("{stem}.log"));
    crate::util::write_file_replacing(&log, log_text.as_bytes())?;
    Ok(RipReport { folder, tracks: results, log, log_text, ok })
}

/// Copies raw bytes `[at, at + buf.len())` of the temporary file into
/// `buf`, with silence for what lies outside it (before the disc's start or
/// after its end, which drives can't read).
fn fill(f: &mut File, len: u64, at: i64, buf: &mut [u8]) -> Result<()> {
    buf.fill(0);
    let end = at + buf.len() as i64;
    let (from, to) = (at.max(0), end.min(len as i64));
    if from < to {
        let o = (from - at) as usize;
        f.seek(SeekFrom::Start(from as u64)).map_err(|e| Error::msg(format!("rip temporary file: {e}")))?;
        f.read_exact(&mut buf[o..o + (to - from) as usize])
            .map_err(|e| Error::msg(format!("rip temporary file: {e}")))?;
    }
    Ok(())
}

/// The rip log: drive, settings, disc IDs, and each track's result.
#[allow(clippy::too_many_arguments)]
fn log_text(
    drive: String,
    dtoc: &DriveToc,
    opts: &RipOptions,
    read: &ReadReport,
    tracks: &[TrackResult],
    asked_ar: bool,
    started: std::time::SystemTime,
    ok: bool,
) -> String {
    let toc = &dtoc.toc;
    let mut s = format!("TaperTools {} rip log\n\n", env!("CARGO_PKG_VERSION"));
    if let Ok(t) = started.duration_since(std::time::UNIX_EPOCH) {
        s.push_str(&format!("Started:            {} (seconds since 1970, UTC)\n", t.as_secs()));
    }
    s.push_str(&format!("Drive:              {drive}\n"));
    s.push_str(&format!("Read offset:        {:+} samples\n", opts.offset));
    s.push_str(&format!(
        "Read mode:          {}\n",
        if opts.read.secure {
            format!(
                "secure (two passes; up to {} re-reads, {} sectors read in between)",
                opts.read.max_rereads, opts.read.cache_flush_sectors
            )
        } else {
            "burst (one pass)".to_string()
        }
    ));
    s.push_str(&format!("Output:             {}\n", opts.spec.format.extension().to_uppercase()));
    if let Some(d) = &opts.info {
        s.push_str(&format!("Disc:               {} - {} ({})\n", d.artist, d.title, d.url));
    }
    let (a1, a2) = toc.accuraterip_ids();
    s.push_str(&format!(
        "MusicBrainz ID:     {}\nfreedb ID:          {:08x}\nAccurateRip IDs:    {a1:08x}-{a2:08x}\n\n",
        toc.musicbrainz_id(),
        toc.freedb_id()
    ));
    s.push_str("Table of contents\n  Track  Start     Length    Start sector\n");
    for (i, t) in toc.tracks.iter().enumerate() {
        let len = toc.track_sectors(i);
        s.push_str(&format!(
            "  {:>5}  {:<8}  {:<8}  {:>8}{}\n",
            t.number,
            position(t.start - LEAD_IN),
            position(len),
            t.start - LEAD_IN,
            if t.audio { "" } else { "  (data)" }
        ));
    }
    if let Some(first) = toc.tracks.first() {
        if first.start > LEAD_IN + 75 {
            s.push_str(&format!(
                "\nNote: the disc has {} of audio before track 1 (hidden track); it isn't ripped.\n",
                position(first.start - LEAD_IN)
            ));
        }
    }
    let emph = dtoc.emphasized();
    if !emph.is_empty() {
        s.push_str(&format!(
            "\nNote: tracks {emph:?} were recorded with pre-emphasis. Use De-emphasize (taper deemph) on them.\n"
        ));
    }
    s.push_str(&format!(
        "\nReading: {} re-reads; {} sectors corrected, {} suspicious, {} unreadable.\n",
        read.rereads,
        read.corrected.len(),
        read.suspicious.len(),
        read.unreadable.len()
    ));
    for t in tracks {
        s.push_str(&format!("\nTrack {:>2}  {}\n", t.number, t.path.file_name().unwrap_or_default().to_string_lossy()));
        s.push_str(&format!("  Copy CRC:         {:08X}\n", t.crc32));
        s.push_str(&format!(
            "  AccurateRip v1:   {:08X}\n  AccurateRip v2:   {:08X}\n",
            t.accuraterip.v1, t.accuraterip.v2
        ));
        let verdict = match &t.verdict {
            Some(Verdict::Accurate { confidence, v2 }) => {
                format!("accurately ripped (confidence {confidence}, {})", if *v2 { "v2" } else { "v1" })
            }
            Some(Verdict::NoMatch { submissions }) => {
                format!("NOT matching ({submissions} submissions in the database)")
            }
            Some(Verdict::NotInDatabase) => "disc not in the database".into(),
            None if asked_ar => "not checked (AccurateRip couldn't be reached)".into(),
            None => "not checked".into(),
        };
        s.push_str(&format!("  AccurateRip:      {verdict}\n"));
        if !t.suspicious.is_empty() {
            s.push_str(&format!("  Suspicious at:    {}\n", t.suspicious.join(", ")));
        }
        if !t.unreadable.is_empty() {
            s.push_str(&format!("  Unreadable at:    {}\n", t.unreadable.join(", ")));
        }
    }
    s.push_str(if ok {
        "\nAll tracks ripped without problems.\n"
    } else {
        "\nSome tracks have problems: see above.\n"
    });
    s
}

/// Finds the drive's read offset from a disc that is in the AccurateRip
/// database (a "key disc": any popular CD). Returns (correction, confidence)
/// candidates, best first; one with good confidence on two tracks is the
/// drive's offset.
pub fn detect_offset(drive: &mut dyn Drive, progress: &mut dyn FnMut(Progress)) -> Result<Vec<(i32, u32)>> {
    let dtoc = drive.read_toc()?;
    let toc = &dtoc.toc;
    let audio: Vec<usize> = toc.tracks.iter().enumerate().filter(|(_, t)| t.audio).map(|(i, _)| i).collect();
    if audio.len() < 3 {
        return Err(Error::msg("finding the offset needs a disc with at least three audio tracks"));
    }
    progress(Progress::Stage("Asking AccurateRip".into()));
    let entries = accuraterip::fetch(toc)?;
    if entries.is_empty() {
        return Err(Error::msg("this disc isn't in the AccurateRip database: try a popular commercial CD"));
    }
    // The two shortest middle tracks are the quickest to read.
    let mut middle: Vec<(usize, usize)> =
        audio[1..audio.len() - 1].iter().copied().enumerate().map(|(k, ti)| (k + 1, ti)).collect();
    middle.sort_by_key(|&(_, ti)| toc.track_sectors(ti));
    let margin_sectors = (accuraterip::MAX_OFFSET as usize).div_ceil(accuraterip::SAMPLES_PER_SECTOR) as u32 + 1;
    let margin = margin_sectors as usize * accuraterip::SAMPLES_PER_SECTOR;
    let mut all: Vec<(i32, u32)> = Vec::new();
    for &(ai, ti) in middle.iter().take(2) {
        let s = toc.tracks[ti].start - LEAD_IN - margin_sectors;
        let n = toc.track_sectors(ti) + 2 * margin_sectors;
        progress(Progress::Stage(format!("Reading track {}", toc.tracks[ti].number)));
        let mut buf = vec![0u8; n as usize * SECTOR];
        let mut at = 0;
        while at < n {
            let k = CHUNK.min(n - at);
            let _ = read_chunk(drive, s + at, &mut buf[at as usize * SECTOR..(at + k) as usize * SECTOR]);
            at += k;
            progress(Progress::Sectors(at as u64, n as u64));
        }
        for (off, conf) in accuraterip::find_offsets(&buf, margin, &entries, ai) {
            match all.iter_mut().find(|x| x.0 == off) {
                Some(x) => x.1 += conf,
                None => all.push((off, conf)),
            }
        }
    }
    all.sort_by_key(|x| std::cmp::Reverse(x.1));
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A simulated drive: a disc of noise, read with an offset, with some
    /// sectors that read wrong now and then (`flaky`) or never (`dead`).
    struct SimDrive {
        toc: Toc,
        audio: Vec<u8>,
        /// The drive delivers audio this many samples late (needs +offset).
        offset: i64,
        flaky: Vec<u32>,
        dead: Vec<u32>,
        /// How often each flaky sector has been read.
        reads: Cell<Vec<(u32, u32)>>,
    }

    impl SimDrive {
        fn new(lengths: &[u32], offset: i64) -> SimDrive {
            let toc = Toc::from_track_lengths(lengths).unwrap();
            let n = (toc.leadout - LEAD_IN) as usize * SECTOR;
            let mut x = 12345u32;
            let audio = (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                })
                .collect();
            SimDrive { toc, audio, offset, flaky: vec![], dead: vec![], reads: Cell::new(Vec::new()) }
        }
    }

    impl Drive for SimDrive {
        fn name(&self) -> String {
            "SIM DRIVE".into()
        }
        fn read_toc(&mut self) -> Result<DriveToc> {
            Ok(DriveToc { toc: self.toc.clone(), control: vec![0; self.toc.tracks.len()] })
        }
        fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()> {
            let n = buf.len() / SECTOR;
            if (lba..lba + n as u32).any(|s| self.dead.contains(&s)) {
                return Err(Error::msg("read error"));
            }
            for (i, b) in buf.iter_mut().enumerate() {
                let p = lba as i64 * SECTOR as i64 + i as i64 - self.offset * 4;
                *b = if p >= 0 && (p as usize) < self.audio.len() { self.audio[p as usize] } else { 0 };
            }
            let mut counts = self.reads.take();
            for s in &self.flaky {
                if !(lba..lba + n as u32).contains(s) {
                    continue;
                }
                let c = match counts.iter_mut().find(|x| x.0 == *s) {
                    Some(x) => {
                        x.1 += 1;
                        x.1
                    }
                    None => {
                        counts.push((*s, 1));
                        1
                    }
                };
                // The second and fifth reads of this sector come back damaged.
                if c == 2 || c == 5 {
                    let o = (*s - lba) as usize * SECTOR;
                    buf[o + 100] ^= 0x55;
                }
            }
            self.reads.set(counts);
            Ok(())
        }
    }

    fn read_all(p: &Path) -> Vec<u8> {
        let mut r = crate::audio::open(p).unwrap();
        let mut out = Vec::new();
        let mut buf = vec![0u8; 65536];
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                return out;
            }
            out.extend_from_slice(&buf[..n]);
        }
    }

    fn opts(dir: &Path, offset: i32) -> RipOptions {
        RipOptions {
            offset,
            read: ReadOptions { cache_flush_sectors: 30, ..Default::default() },
            spec: OutputSpec { format: OutputFormat::Wav, ..Default::default() },
            dir: dir.to_path_buf(),
            info: None,
            tracks: vec![],
            accuraterip: false,
        }
    }

    #[test]
    fn demo_drive_plays_a_folder_as_a_disc() {
        let dir = tempfile::tempdir().unwrap();
        let spec = OutputSpec::default();
        for (name, sectors) in [("01.wav", 3usize), ("02.wav", 2)] {
            crate::ops::write_audio(&dir.path().join(name), &spec, PcmFormat::CD, None, |w| {
                w.write(&vec![7u8; sectors * SECTOR - 4])
            })
            .unwrap();
        }
        let mut d = DemoDrive::open(dir.path()).unwrap();
        let toc = d.read_toc().unwrap().toc;
        assert_eq!(toc.tracks[1].start, 150 + 3);
        assert_eq!(toc.leadout, 150 + 5);
        let mut buf = vec![0u8; SECTOR];
        d.read_audio(2, &mut buf).unwrap();
        assert_eq!(buf[SECTOR - 5], 7);
        assert_eq!(buf[SECTOR - 1], 0);
        assert!(d.read_audio(5, &mut buf).is_err());
    }

    #[test]
    fn full_toc_is_read() {
        // Header, then descriptors: A0 (first track), A1 (last), A2 (lead-out),
        // tracks 1 and 2 (track 2 with pre-emphasis), and a non-ADR-1 entry.
        let mut b = vec![0, 0, 1, 1];
        let mut d = |adr_ctl: u8, point: u8, m: u8, s: u8, f: u8| {
            b.extend([1, adr_ctl, 0, point, 0, 0, 0, 0, m, s, f]);
        };
        d(0x10, 0xA0, 1, 0, 0);
        d(0x10, 0xA1, 2, 0, 0);
        d(0x10, 0xA2, 9, 8, 7);
        d(0x10, 1, 0, 2, 0);
        d(0x11, 2, 4, 12, 1);
        d(0x50, 3, 0, 0, 0);
        let len = (b.len() - 2) as u16;
        b[..2].copy_from_slice(&len.to_be_bytes());
        let t = parse_full_toc(&b).unwrap();
        assert_eq!(t.toc.tracks.len(), 2);
        assert_eq!(t.toc.tracks[0].start, 150);
        assert_eq!(t.toc.tracks[1].start, (4 * 60 + 12) * 75 + 1);
        assert_eq!(t.toc.leadout, (9 * 60 + 8) * 75 + 7);
        assert_eq!(t.emphasized(), vec![2]);
        assert!(parse_full_toc(&[0, 2, 1, 1]).is_err());
    }

    #[test]
    fn secure_read_settles_flaky_sectors_and_reports_dead_ones() {
        let mut d = SimDrive::new(&[200], 0);
        d.flaky = vec![57, 130];
        d.dead = vec![199];
        let dir = tempfile::tempdir().unwrap();
        let mut f =
            File::options().read(true).write(true).create(true).truncate(true).open(dir.path().join("raw")).unwrap();
        let rep = read_secure(
            &mut d,
            0,
            200,
            &mut f,
            &ReadOptions { cache_flush_sectors: 10, ..Default::default() },
            &mut |_| {},
            &|| false,
        )
        .unwrap();
        assert!(rep.suspicious.is_empty(), "{rep:?}");
        assert_eq!(rep.unreadable, vec![199]);
        assert!(rep.rereads > 0);
        let mut got = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut got).unwrap();
        assert_eq!(&got[..199 * SECTOR], &d.audio[..199 * SECTOR]);
        assert!(got[199 * SECTOR..].iter().all(|&b| b == 0));
    }

    #[test]
    fn rip_corrects_the_offset_and_writes_identical_tracks() {
        // A drive that delivers audio 30 samples late, corrected with +30.
        let mut d = SimDrive::new(&[100, 160, 90], 30);
        d.flaky = vec![120];
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), 30), &mut |_| {}, &|| false).unwrap();
        assert_eq!(rep.tracks.len(), 3);
        let truth = SimDrive::new(&[100, 160, 90], 0).audio;
        let toc = Toc::from_track_lengths(&[100, 160, 90]).unwrap();
        for (i, t) in rep.tracks.iter().enumerate() {
            let s = (toc.tracks[i].start - LEAD_IN) as usize * SECTOR;
            let e = s + toc.track_sectors(i) as usize * SECTOR;
            let got = read_all(&t.path);
            // The last 30 samples of the disc lie in the lead-out: silent.
            let want_end = if i == 2 { e - 30 * 4 } else { e };
            assert_eq!(&got[..want_end - s], &truth[s..want_end], "track {}", i + 1);
            assert_eq!(t.crc32, crc32fast::hash(&got));
            assert_eq!(t.accuraterip, accuraterip::checksums(&got, i == 0, i == 2));
        }
        assert!(rep.ok, "{}", rep.log_text);
        assert!(rep.log_text.contains("Read offset:        +30 samples"));
        let names: Vec<String> = std::fs::read_dir(&rep.folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().any(|n| n == "01 Track 01.wav"), "{names:?}");
        assert!(names.iter().any(|n| n.ends_with(".cue")));
        assert!(!names.iter().any(|n| n.ends_with(".raw")), "{names:?}");
    }

    #[test]
    fn rip_names_tracks_from_a_lookup_and_rips_a_choice_of_tracks() {
        let mut d = SimDrive::new(&[80, 80, 80], -12);
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(dir.path(), -12);
        o.read.secure = false;
        o.tracks = vec![2];
        o.info = Some(DiscInfo {
            artist: "The Band".into(),
            title: "Live/Loud".into(),
            tracks: ["One", "Two", "Three"]
                .iter()
                .map(|t| crate::disc::TrackInfo { title: t.to_string(), artist: None })
                .collect(),
            ..Default::default()
        });
        let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
        assert_eq!(rep.folder.file_name().unwrap(), "The Band - Live_Loud");
        assert_eq!(rep.tracks.len(), 1);
        assert_eq!(rep.tracks[0].path.file_name().unwrap(), "02 Two.wav");
        let truth = SimDrive::new(&[80, 80, 80], 0).audio;
        let got = read_all(&rep.tracks[0].path);
        assert_eq!(got, truth[80 * SECTOR..160 * SECTOR]);
        assert_eq!(crate::tags::read(&rep.tracks[0].path).unwrap().title.as_deref(), Some("Two"));
    }
}
