//! Secure CD ripping, for archiving live recordings from CD-R and CD-RW.
//!
//! TaperBench rips CDs to archive live music that was stored or traded on
//! CD-R, as faithfully as the disc allows. It isn't for copying commercial
//! discs, so it asks no online databases: the disc's own CD-Text names the
//! tracks, and the checking is done by reading everything more than once.
//!
//! How a rip works ([`rip`]):
//!
//! 1. The drive's table of contents gives the tracks ([`Drive::read_toc`]),
//!    and [`details::read`] gathers the rest: CD-Text, the pre-emphasis
//!    flags, and the pregaps, including any hidden audio before track 1.
//! 2. The audio is read twice, every sector ([`read_secure`]). Where the
//!    two reads differ, that stretch is read again (up to
//!    [`ReadOptions::max_rereads`] times, reading elsewhere on the disc
//!    in between so the drive can't answer from its cache) until each
//!    sector has three identical copies (more at a higher [`Recovery`]
//!    level, like EAC's error recovery quality). A sector that never settles is
//!    kept as the most common copy and reported as suspicious; one that
//!    can't be read at all is left silent and reported. This is the
//!    "test and copy" plus "re-read on errors" approach of EAC and XLD.
//!    Where the drive reports C2 error pointers (its own "this byte may be
//!    wrong" flags after error correction, a good sign of fading CD-R
//!    dye), flagged sectors are re-read even when two reads agree, and
//!    flagged copies don't count as votes ([`ReadOptions::c2`]).
//!    Where a stretch keeps disagreeing, the drive is slowed down a step at
//!    a time and sped up again later ([`ReadOptions::slow_down`]).
//! 3. The drive's read offset is corrected ([`RipOptions::offset`]):
//!    every drive starts reading a little early or late, by a fixed number
//!    of samples per model. With the right correction, rips of one disc
//!    from different drives are bit-identical. Where the correction needs
//!    samples from past the disc's end, drives that can read into the
//!    lead-out do ([`ReadOptions::overread`]). [`find_offset`] finds a
//!    drive's offset from a reference rip, and [`test_drive`] checks what
//!    a drive can do (C2, accurate stream, cache, overread).
//! 4. Each track is written (any output format), or the whole disc as one
//!    image ([`RipOptions::image`]), and checked: its CRC32 and the first
//!    pass's CRC32 (EAC's copy and test CRCs), its peak level and quality
//!    ([`track_quality`]), and whether it is verified, unverified or has
//!    problems ([`Check`]). [`crate::repair::repair_rip`] can fill the
//!    problem spots in afterwards.
//! 5. A log (ending with a checksum of its text: [`check_log`]), a cue
//!    sheet and (for FLAC) an `.ffp` go with the tracks.
//!
//! The audio is read as one continuous stretch, so gapless (disc-at-once)
//! discs come out with their track boundaries exactly as burned and no
//! silence added. Gaps (such as the 2 seconds between tracks of a disc
//! burned track-at-once) stay at the end of the track before them, as on
//! the disc, and the cue sheet records where they start ([`cue_sheet`]).
//!
//! The drive itself is reached through each system's own interface
//! (Linux: SCSI generic `SG_IO` on `/dev/sr0`; macOS: the `DKIOCCDREAD`
//! calls on `/dev/rdiskN`; Windows: `IOCTL_CDROM_RAW_READ` on `\\.\D:`),
//! with no extra libraries. Everything above the [`Drive`] trait is
//! system-independent and tested with a simulated drive.

pub mod details;
mod features;

pub use features::{
    accurate_stream, find_offset, find_offset_from_file, looks_cached, test_drive, DriveTest, OffsetMatch, MAX_OFFSET,
};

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

/// What a failed table-of-contents read means, for the user.
const NO_DISC: &str = "no audio CD in the drive, or the drive can't read this disc (drives made before about \
                       1998 often can't read CD-RW: try another drive)";

/// [`Drive::set_speed`]'s "as fast as it goes".
pub const MAX_SPEED: u16 = 0xFFFF;
/// kB/s at 1x, CD audio's own rate.
pub const KBPS_1X: u16 = 176;
/// The read speed for CD-RW unless another is chosen: slow enough for the
/// weak reflection of a CD-RW to read well on most drives.
pub const CD_RW_SPEED: u16 = 4;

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
    /// Like [`Drive::read_audio`], also saying for each sector whether the
    /// drive flagged C2 errors in it. `Ok(None)`: the drive can't say.
    fn read_audio_c2(&mut self, lba: u32, buf: &mut [u8]) -> Result<Option<Vec<bool>>> {
        self.read_audio(lba, buf).map(|_| None)
    }
    /// CD-Text, as READ TOC format 5 returns it; `None` when the disc has
    /// none (or the drive can't read it).
    fn read_cd_text(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
    /// The ATIP (READ TOC format 4), which only recordable discs have;
    /// `None` for a pressed disc (or a drive that can't say).
    fn read_atip(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
    /// Sets the read speed in kB/s (176 is 1x; [`MAX_SPEED`] is as fast as
    /// the drive goes).
    fn set_speed(&mut self, _kbps: u16) -> Result<()> {
        Err(Error::msg("this drive's speed can't be set"))
    }
    /// The 96 bytes of raw P-W subchannel of the sector at `lba`.
    fn read_subchannel(&mut self, _lba: u32) -> Result<[u8; details::SUBCHANNEL]> {
        Err(Error::msg("this drive can't read the subchannel"))
    }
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
    // A length field under 2 leaves no descriptors (not a backwards range).
    for d in buf.get(4..len).unwrap_or_default().chunks_exact(11) {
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
    if demo_folder().is_some() {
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
pub const DEMO_ENV: &str = "TAPERBENCH_DEMO_DRIVE";
const DEMO_PATH: &str = "demo:";

/// The demo drive's folder set by [`set_demo_folder`], which wins over
/// [`DEMO_ENV`].
static DEMO_FOLDER: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Sets (or, with `None`, clears) the demo drive's folder for this process,
/// in place of [`DEMO_ENV`]: for tests, which mustn't change the
/// environment while other threads may be reading it.
pub fn set_demo_folder(dir: Option<PathBuf>) {
    *DEMO_FOLDER.lock().unwrap_or_else(|e| e.into_inner()) = dir;
}

/// The demo drive's folder: [`set_demo_folder`]'s, or else [`DEMO_ENV`]'s.
fn demo_folder() -> Option<PathBuf> {
    let set = DEMO_FOLDER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    set.or_else(|| std::env::var_os(DEMO_ENV).map(PathBuf::from))
}
const DEMO_NAME: &str = "TaperBench demo drive";

/// A made-up disc's CD-Text, codes, flags and pregaps: what the demo drive
/// and the tests' simulated drive answer with.
#[derive(Clone, Debug, Default)]
struct DiscExtras {
    cd_text: Option<Vec<u8>>,
    /// The ATIP, for a recordable disc.
    atip: Option<Vec<u8>>,
    control: Vec<u8>,
    /// Per track: sectors of index 00 before its start (for track 1, the
    /// hidden track: the TOC's start of track 1 already includes it).
    pregaps: Vec<u32>,
}

impl DiscExtras {
    /// The raw subchannel at `lba`: which track and index it is in.
    fn subchannel(&self, toc: &Toc, lba: u32) -> [u8; details::SUBCHANNEL] {
        let starts: Vec<u32> = toc.tracks.iter().map(|t| t.start - LEAD_IN).collect();
        let gap = |i: usize| if i == 0 { 0 } else { self.pregaps.get(i).copied().unwrap_or(0) };
        let control = |i: usize| self.control.get(i).copied().unwrap_or(0);
        let p = |track, index, control| details::QPosition { control, track, index, lba: lba as i64 };
        if lba >= toc.leadout - LEAD_IN {
            return details::encode_q(p(0xAA, 1, 0), lba - (toc.leadout - LEAD_IN));
        }
        let i = (0..starts.len()).rev().find(|&i| starts[i] <= lba + gap(i)).unwrap_or(0);
        let n = toc.tracks[i].number;
        if lba < starts[i] {
            details::encode_q(p(n, 0, control(i)), starts[i] - lba)
        } else {
            details::encode_q(p(n, 1, control(i)), lba - starts[i])
        }
    }
}

/// The demo drive: a folder's WAV files as the tracks of a disc. A file
/// whose name starts with `00` is hidden audio before track 1. An optional
/// `disc.cue` gives the disc's CD-Text (`TITLE`, `PERFORMER`), what it is
/// (`MEDIUM CD-R` or `MEDIUM CD-RW`), and per `TRACK`: `FLAGS PRE` and
/// `PREGAP mm:ss:ff` (how much of the end of the file before is this
/// track's pregap).
struct DemoDrive {
    toc: Toc,
    audio: Vec<u8>,
    extras: DiscExtras,
}

impl DemoDrive {
    fn open(dir: &Path) -> Result<DemoDrive> {
        let files = crate::util::expand_inputs(&[dir.to_path_buf()], &["wav"], false)?;
        let mut audio = Vec::new();
        let mut lengths = Vec::new();
        let mut hidden = 0;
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
            let sectors = ((audio.len() - before) / SECTOR) as u32;
            if lengths.is_empty() && hidden == 0 && f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("00"))
            {
                hidden = sectors;
            } else {
                lengths.push(sectors);
            }
        }
        let mut toc = Toc::from_track_lengths(&lengths)?;
        for t in &mut toc.tracks {
            t.start += hidden;
        }
        toc.leadout += hidden;
        let mut extras =
            DiscExtras { control: vec![0; lengths.len()], pregaps: vec![0; lengths.len()], ..Default::default() };
        extras.pregaps[0] = hidden;
        if let Ok(text) = std::fs::read_to_string(dir.join("disc.cue")) {
            demo_cue(&text, &mut extras, lengths.len());
        }
        Ok(DemoDrive { toc, audio, extras })
    }
}

/// Reads the demo drive's `disc.cue` (see [`DemoDrive`]).
fn demo_cue(text: &str, x: &mut DiscExtras, tracks: usize) {
    let mut titles = vec![None; tracks + 1];
    let mut performers = vec![None; tracks + 1];
    let mut t = 0usize;
    for line in text.lines() {
        let line = line.trim();
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        let value = rest.trim().trim_matches('"').to_string();
        match key.to_ascii_uppercase().as_str() {
            "TRACK" => t = value.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0).min(tracks),
            "TITLE" => titles[t] = Some(value),
            "PERFORMER" => performers[t] = Some(value),
            "MEDIUM" => {
                let rw = value.eq_ignore_ascii_case("CD-RW");
                x.atip = Some(vec![0, 26, 0, 0, 0x80, 0, if rw { 0x40 } else { 0 }, 0]);
            }
            "FLAGS" if t > 0 && value.to_ascii_uppercase().contains("PRE") => x.control[t - 1] |= 1,
            "PREGAP" if t > 1 => {
                let f: Vec<u32> = value.split(':').filter_map(|v| v.parse().ok()).collect();
                if let [m, s, fr] = f[..] {
                    x.pregaps[t - 1] = (m * 60 + s) * 75 + fr;
                }
            }
            _ => {}
        }
    }
    if titles.iter().chain(&performers).any(|s| s.is_some()) {
        x.cd_text = Some(details::encode_cd_text(&titles, &performers));
    }
}

impl Drive for DemoDrive {
    fn name(&self) -> String {
        DEMO_NAME.into()
    }
    fn read_toc(&mut self) -> Result<DriveToc> {
        Ok(DriveToc { toc: self.toc.clone(), control: self.extras.control.clone() })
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
    fn read_cd_text(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self.extras.cd_text.clone())
    }
    fn read_subchannel(&mut self, lba: u32) -> Result<[u8; details::SUBCHANNEL]> {
        Ok(self.extras.subchannel(&self.toc, lba))
    }
    fn read_atip(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self.extras.atip.clone())
    }
    fn set_speed(&mut self, _kbps: u16) -> Result<()> {
        Ok(())
    }
}

/// A folder of CD-quality WAVs as a disc, the way the demo drive plays
/// [`DEMO_ENV`]'s folder (the demo burner's discs are read back this way).
pub fn open_demo_folder(dir: &Path) -> Result<Box<dyn Drive>> {
    Ok(Box::new(DemoDrive::open(dir)?))
}

/// Opens a drive by its [`DriveInfo::path`].
pub fn open(path: &str) -> Result<Box<dyn Drive>> {
    if path == DEMO_PATH {
        let dir = demo_folder().ok_or_else(|| Error::msg("the demo drive isn't set up"))?;
        return Ok(Box::new(DemoDrive::open(&dir)?));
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
    /// Without it, one read (burst): faster, but nothing checks it.
    pub secure: bool,
    /// Most re-reads of a stretch whose reads disagree.
    pub max_rereads: u32,
    /// Sectors read elsewhere on the disc before each re-read, so the drive
    /// has to read the disc again instead of answering from its cache
    /// (3000 sectors is 7 MB, more than drives' caches).
    pub cache_flush_sectors: u32,
    /// Use the drive's C2 error pointers, where it has them: a sector the
    /// drive flags is re-read even when two reads agree, and flagged copies
    /// don't count as votes. Turn off for a drive whose C2 flags are
    /// unreliable (one that flags sectors on discs that read fine).
    pub c2: bool,
    /// Identical reads a sector needs, once its reads have disagreed,
    /// before it is accepted (and it must lead any other version by two).
    /// [`Recovery`] sets it with [`ReadOptions::max_rereads`].
    pub agree: u32,
    /// Read into the lead-out where the offset correction needs samples
    /// from past the disc's last sector, on drives that can. Without it (or
    /// on a drive that can't), those few samples are left silent.
    pub overread: bool,
    /// Slow the drive down where a stretch keeps reading differently (like
    /// EAC's "allow speed reduction during extraction"): a slower read
    /// often settles a worn or fading spot. The speed goes back up once the
    /// rip is past it ([`SLOW_STRETCH`]).
    pub slow_down: bool,
    /// The speed reading starts at, as a multiple of 1x (`None`: as fast as
    /// the drive goes). [`rip`] sets it; slowing down returns to it.
    pub speed: Option<u16>,
}

/// The speeds [`ReadOptions::slow_down`] steps down through, as multiples
/// of 1x.
pub const SLOW_STEPS: [u16; 5] = [16, 8, 4, 2, 1];
/// Sectors (30 seconds) read at the lower speed after a slow-down before
/// going back to the rip's own speed.
pub const SLOW_STRETCH: u32 = 30 * 75;

impl Default for ReadOptions {
    fn default() -> Self {
        let r = Recovery::Normal;
        ReadOptions {
            secure: true,
            max_rereads: r.max_rereads(),
            cache_flush_sectors: 3000,
            c2: true,
            agree: r.agree(),
            overread: true,
            slow_down: true,
            speed: None,
        }
    }
}

/// How hard to work on sectors whose reads disagree, like EAC's "error
/// recovery quality". Sectors whose two reads agree are accepted at any
/// level; these only change how a disagreement is settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Recovery {
    /// 3 identical reads, up to 20 re-reads: right for most CD-Rs.
    #[default]
    Normal,
    /// 5 identical reads, up to 40 re-reads.
    High,
    /// 8 identical reads, up to 82 re-reads (EAC's most).
    Highest,
}

impl Recovery {
    pub const ALL: [Recovery; 3] = [Recovery::Normal, Recovery::High, Recovery::Highest];
    /// [`ReadOptions::agree`] at this level.
    pub fn agree(self) -> u32 {
        match self {
            Recovery::Normal => 3,
            Recovery::High => 5,
            Recovery::Highest => 8,
        }
    }
    /// [`ReadOptions::max_rereads`] at this level.
    pub fn max_rereads(self) -> u32 {
        match self {
            Recovery::Normal => 20,
            Recovery::High => 40,
            Recovery::Highest => 82,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Recovery::Normal => "Normal",
            Recovery::High => "High",
            Recovery::Highest => "Highest",
        }
    }
    /// The level that `agree` reads belong to (the nearest at or below).
    pub fn from_agree(agree: u32) -> Recovery {
        Recovery::ALL.into_iter().rev().find(|r| r.agree() <= agree).unwrap_or(Recovery::Normal)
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
    /// Reads made to clear the drive's cache before a re-read that failed.
    /// The drive may then have answered the re-read from its cache, so the
    /// copies that agreed may be one read seen twice: the log says so.
    pub flush_failures: u32,
    /// Whether C2 error pointers were used (asked for, and the drive has them).
    pub c2_used: bool,
    /// Sectors the drive flagged with C2 errors at least once.
    pub c2: Vec<u32>,
    /// The CRC32 of each range asked for ([`read_secure`]'s `crc_ranges`)
    /// as the first pass read it: EAC's "test CRC". A track whose copy CRC
    /// (of the audio kept) differs had sectors corrected by re-reading.
    pub test_crcs: Vec<u32>,
    /// Re-reading, chunk by chunk: first sector, sectors, and how many
    /// times the chunk was read again. With the two passes every sector
    /// has, this gives each track's quality ([`track_quality`]).
    pub reread_chunks: Vec<(u32, u32, u32)>,
    /// Where the drive was slowed down ([`ReadOptions::slow_down`]): the
    /// sector, and the new speed as a multiple of 1x.
    pub slowed: Vec<(u32, u16)>,
}

/// A track's quality, as EAC gives it: the reads a perfect disc needs (two
/// of every sector) as a percentage of the reads made, from
/// [`ReadReport::reread_chunks`]. 100 % means no sector of sectors
/// `start..end` had to be read again.
pub fn track_quality(report: &ReadReport, start: u32, end: u32) -> f64 {
    let base = 2 * (end.saturating_sub(start)) as u64;
    if base == 0 {
        return 100.0;
    }
    let extra: u64 = report
        .reread_chunks
        .iter()
        .map(|&(lba, n, tries)| {
            let (a, b) = (lba.max(start), (lba + n).min(end));
            b.saturating_sub(a) as u64 * tries as u64
        })
        .sum();
    100.0 * base as f64 / (base + extra) as f64
}

/// The drive's speed while reading, for [`ReadOptions::slow_down`].
struct Speed {
    /// The rip's own speed (`None`: as fast as the drive goes).
    start: Option<u16>,
    now: Option<u16>,
    /// Where to go back to `start`.
    restore_at: Option<u32>,
    /// Slowing down is off, or the drive refused a speed: don't try.
    stuck: bool,
}

impl Speed {
    fn new(opts: &ReadOptions) -> Speed {
        Speed { start: opts.speed, now: opts.speed, restore_at: None, stuck: !opts.slow_down }
    }

    /// One step slower, if there is one. Returns whether the speed changed.
    fn lower(&mut self, drive: &mut dyn Drive, lba: u32, report: &mut ReadReport) -> bool {
        if self.stuck {
            return false;
        }
        let now = self.now;
        let Some(next) = SLOW_STEPS.into_iter().find(|&x| now.is_none_or(|n| x < n)) else { return false };
        if drive.set_speed(next.saturating_mul(KBPS_1X)).is_err() {
            self.stuck = true;
            return false;
        }
        self.now = Some(next);
        report.slowed.push((lba, next));
        true
    }

    /// Back to the rip's own speed once past the slow stretch.
    fn maybe_restore(&mut self, drive: &mut dyn Drive, lba: u32, progress: &mut dyn FnMut(Progress)) {
        if self.now == self.start || self.restore_at.is_some_and(|r| lba < r) {
            return;
        }
        self.restore_at = None;
        if drive.set_speed(self.start.map_or(MAX_SPEED, |x| x.saturating_mul(KBPS_1X))).is_ok() {
            self.now = self.start;
            progress(Progress::Note(format!(
                "back to {} at {}",
                self.start.map_or("full speed".to_string(), |x| format!("{x}x")),
                position(lba)
            )));
        } else {
            self.stuck = true;
        }
    }
}

/// CRC32s of byte ranges of a stream fed in order from its start, with
/// silence for whatever a range has before the stream's start or after its
/// end (as [`fill`] gives the tracks).
pub(crate) struct RangeCrcs {
    /// Start (may be negative) and length of each range, in bytes.
    ranges: Vec<(i64, u64)>,
    hashers: Vec<crc32fast::Hasher>,
    /// Bytes of each range hashed so far.
    done: Vec<u64>,
}

impl RangeCrcs {
    pub(crate) fn new(ranges: &[(i64, u64)]) -> RangeCrcs {
        RangeCrcs {
            ranges: ranges.to_vec(),
            hashers: vec![crc32fast::Hasher::new(); ranges.len()],
            done: vec![0; ranges.len()],
        }
    }

    fn zeros(h: &mut crc32fast::Hasher, mut n: u64) {
        let z = [0u8; 4096];
        while n > 0 {
            let k = n.min(z.len() as u64) as usize;
            h.update(&z[..k]);
            n -= k as u64;
        }
    }

    /// Feeds stream bytes `[pos, pos + data.len())`.
    pub(crate) fn feed(&mut self, pos: u64, data: &[u8]) {
        for (i, &(start, len)) in self.ranges.iter().enumerate() {
            let h = &mut self.hashers[i];
            if self.done[i] == 0 && start < 0 {
                let z = start.unsigned_abs().min(len);
                Self::zeros(h, z);
                self.done[i] = z;
            }
            let want = start + self.done[i] as i64;
            let (from, to) = (want.max(pos as i64), (start + len as i64).min(pos as i64 + data.len() as i64));
            if from == want && from < to {
                h.update(&data[(from - pos as i64) as usize..(to - pos as i64) as usize]);
                self.done[i] += (to - from) as u64;
            }
        }
    }

    /// The CRCs, with silence for what the stream didn't reach.
    pub(crate) fn finish(self) -> Vec<u32> {
        self.hashers
            .into_iter()
            .zip(self.ranges.iter().zip(self.done))
            .map(|(mut h, (&(_, len), done))| {
                Self::zeros(&mut h, len - done);
                h.finalize()
            })
            .collect()
    }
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

/// One read: with C2 flags when `c2`, returning the flagged sectors.
fn read_once(drive: &mut dyn Drive, lba: u32, buf: &mut [u8], c2: bool) -> Result<Vec<u32>> {
    if !c2 {
        return drive.read_audio(lba, buf).map(|_| Vec::new());
    }
    let flags = drive.read_audio_c2(lba, buf)?.unwrap_or_default();
    Ok(flags.iter().enumerate().filter(|(_, &f)| f).map(|(i, _)| lba + i as u32).collect())
}

/// Reads one chunk, retrying, then sector by sector. Returns the sectors
/// that can't be read (zeroed) and those the drive flagged with C2 errors.
fn read_chunk(drive: &mut dyn Drive, lba: u32, buf: &mut [u8], c2: bool) -> (Vec<u32>, Vec<u32>) {
    for _ in 0..3 {
        if let Ok(flagged) = read_once(drive, lba, buf, c2) {
            return (Vec::new(), flagged);
        }
    }
    let (mut bad, mut flagged) = (Vec::new(), Vec::new());
    for (i, s) in buf.chunks_mut(SECTOR).enumerate() {
        let at = lba + i as u32;
        match (0..3).find_map(|_| read_once(drive, at, s, c2).ok()) {
            Some(f) => flagged.extend(f),
            None => {
                s.fill(0);
                bad.push(at);
            }
        }
    }
    (bad, flagged)
}

/// Whether to use C2 pointers: asked for, and the drive returns them.
fn c2_available(drive: &mut dyn Drive, lba: u32, opts: &ReadOptions) -> bool {
    let mut b = vec![0u8; SECTOR];
    opts.c2 && matches!(drive.read_audio_c2(lba, &mut b), Ok(Some(_)))
}

/// Reads sectors elsewhere on the disc, so the drive's cache no longer
/// holds the ones about to be read again. Best effort: a read that fails
/// doesn't stop the rip, but the count of failed reads is returned for the
/// log ([`ReadReport::flush_failures`]).
fn flush_cache(drive: &mut dyn Drive, near: u32, first: u32, end: u32, sectors: u32) -> u32 {
    let span = end - first;
    let from = if near - first < span / 2 { end.saturating_sub(sectors).max(first) } else { first };
    let mut buf = vec![0u8; CHUNK as usize * SECTOR];
    let mut at = from;
    let mut failed = 0;
    while at < (from + sectors).min(end) {
        let n = CHUNK.min(end - at);
        if drive.read_audio(at, &mut buf[..n as usize * SECTOR]).is_err() {
            failed += 1;
        }
        at += n;
    }
    failed
}

/// CRC32s of byte ranges of a file (as [`RangeCrcs`]: silence outside it).
pub(crate) fn file_range_crcs(f: &mut File, ranges: &[(i64, u64)]) -> Result<Vec<u32>> {
    let io = |e: std::io::Error| Error::msg(format!("temporary file: {e}"));
    let mut crcs = RangeCrcs::new(ranges);
    f.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut pos = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        crcs.feed(pos, &buf[..n]);
        pos += n as u64;
    }
    Ok(crcs.finish())
}

/// Reads sectors `first..end` into `out` (from its start), as
/// [`ReadOptions`] says. `cancel` stops it between chunks. For each of
/// `crc_ranges` (start and length in bytes of `out`; the start may be
/// negative), the first pass's CRC32 goes into [`ReadReport::test_crcs`].
/// [`ReadOptions::speed`] should be the speed the drive is set to.
#[allow(clippy::too_many_arguments)]
pub fn read_secure(
    drive: &mut dyn Drive,
    first: u32,
    end: u32,
    out: &mut File,
    opts: &ReadOptions,
    crc_ranges: &[(i64, u64)],
    progress: &mut dyn FnMut(Progress),
    cancel: &dyn Fn() -> bool,
) -> Result<ReadReport> {
    let mut report = ReadReport { c2_used: c2_available(drive, first, opts), ..Default::default() };
    let c2 = report.c2_used;
    let total = (end - first) as u64;
    let mut buf = vec![0u8; CHUNK as usize * SECTOR];
    let mut crcs = Vec::new();
    let mut test = RangeCrcs::new(crc_ranges);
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
        let (bad, flagged) = read_chunk(drive, lba, b, c2);
        if opts.secure {
            // Re-read in the second pass; whether it is unreadable in the
            // end is decided there.
            for s in &bad {
                progress(Progress::Note(format!("couldn't read sector at {} on the first pass", position(*s))));
            }
        } else {
            for s in &bad {
                progress(Progress::Note(format!("unreadable sector at {}", position(*s))));
            }
            report.unreadable.extend(&bad);
        }
        crcs.push((crc32fast::hash(b), flagged.clone(), bad));
        report.c2.extend(flagged);
        test.feed((lba - first) as u64 * SECTOR as u64, b);
        out.write_all(b).map_err(io)?;
        lba += n;
        progress(Progress::Sectors((lba - first) as u64, total));
    }
    report.test_crcs = test.finish();
    if !opts.secure {
        report.c2.sort_unstable();
        report.c2.dedup();
        return Ok(report);
    }
    progress(Progress::Stage("Checking (pass 2 of 2)".into()));
    let mut lba = first;
    let mut first_copy = vec![0u8; CHUNK as usize * SECTOR];
    let mut speed = Speed::new(opts);
    for (crc, flagged_a, bad_a) in crcs {
        if cancel() {
            return Err(Error::msg("stopped"));
        }
        speed.maybe_restore(drive, lba, progress);
        let n = CHUNK.min(end - lba);
        let len = n as usize * SECTOR;
        let b = &mut buf[..len];
        let (bad, flagged_b) = read_chunk(drive, lba, b, c2);
        report.c2.extend(&flagged_b);
        if crc32fast::hash(b) != crc
            || !bad.is_empty()
            || !bad_a.is_empty()
            || !flagged_a.is_empty()
            || !flagged_b.is_empty()
        {
            let pos = (lba - first) as u64 * SECTOR as u64;
            out.seek(SeekFrom::Start(pos)).map_err(io)?;
            out.read_exact(&mut first_copy[..len]).map_err(io)?;
            let copies = [(&first_copy[..len], &flagged_a[..], &bad_a[..]), (&*b, &flagged_b[..], &bad[..])];
            let chosen = settle(drive, lba, first, end, copies, c2, opts, &mut speed, &mut report, progress);
            out.seek(SeekFrom::Start(pos)).map_err(io)?;
            out.write_all(&chosen).map_err(io)?;
            out.seek(SeekFrom::End(0)).map_err(io)?;
        }
        lba += n;
        progress(Progress::Sectors((lba - first) as u64, total));
    }
    report.unreadable.sort_unstable();
    report.unreadable.dedup();
    report.c2.sort_unstable();
    report.c2.dedup();
    Ok(report)
}

/// Re-reads a chunk whose two reads differ (or that the drive flagged with
/// C2 errors, or couldn't read) until each sector has settled:
/// [`ReadOptions::agree`] identical copies (3 unless asked for more), at
/// least two more than any other version (or two identical and no other).
/// A copy the drive flagged with C2 errors doesn't count; it is kept only
/// for when no clean copy ever comes. A read that failed doesn't count
/// either (its copy is only the silence put in its place): a sector no
/// read got is unreadable, and goes into [`ReadReport::unreadable`] here.
/// Returns the chosen data.
#[allow(clippy::too_many_arguments)]
fn settle(
    drive: &mut dyn Drive,
    lba: u32,
    first: u32,
    end: u32,
    copies: [(&[u8], &[u32], &[u32]); 2],
    c2: bool,
    opts: &ReadOptions,
    speed: &mut Speed,
    report: &mut ReadReport,
    progress: &mut dyn FnMut(Progress),
) -> Vec<u8> {
    let len = copies[0].0.len();
    let n = len / SECTOR;
    // Per sector: the clean versions seen and how often, and the last
    // flagged copy (the fallback).
    let mut votes: Vec<Vec<(Vec<u8>, u32)>> = vec![Vec::new(); n];
    let mut flagged_copy: Vec<Option<Vec<u8>>> = vec![None; n];
    // Sectors some read failed on.
    let mut failed = vec![false; n];
    let mut add = |votes: &mut Vec<Vec<(Vec<u8>, u32)>>, data: &[u8], flagged: &[u32], bad: &[u32]| {
        for (i, s) in data.chunks(SECTOR).enumerate() {
            if bad.contains(&(lba + i as u32)) {
                failed[i] = true;
                continue;
            }
            if flagged.contains(&(lba + i as u32)) {
                flagged_copy[i] = Some(s.to_vec());
                continue;
            }
            match votes[i].iter_mut().find(|(v, _)| v == s) {
                Some((_, c)) => *c += 1,
                None => votes[i].push((s.to_vec(), 1)),
            }
        }
    };
    let settled = |v: &Vec<(Vec<u8>, u32)>| {
        let mut c: Vec<u32> = v.iter().map(|x| x.1).collect();
        c.sort_unstable_by(|x, y| y.cmp(x));
        let (best, second) = (c.first().copied().unwrap_or(0), c.get(1).copied().unwrap_or(0));
        (best >= 2 && second == 0) || (best >= opts.agree.max(2) && best >= second + 2)
    };
    for (data, flagged, bad) in copies {
        add(&mut votes, data, flagged, bad);
    }
    let mut buf = vec![0u8; len];
    let mut tries = 0;
    // Slow down after every few re-reads that haven't settled it.
    let step = (opts.max_rereads / 5).max(3);
    while tries < opts.max_rereads && !votes.iter().all(settled) {
        if tries > 0 && tries % step == 0 && speed.lower(drive, lba, report) {
            progress(Progress::Note(format!(
                "slowed to {}x at {} (reads kept disagreeing)",
                speed.now.unwrap_or(1),
                position(lba)
            )));
        }
        report.flush_failures += flush_cache(drive, lba, first, end, opts.cache_flush_sectors);
        // The sectors this read got count, even when others in the chunk
        // failed.
        let (bad, flagged) = read_chunk(drive, lba, &mut buf, c2);
        report.c2.extend(&flagged);
        add(&mut votes, &buf, &flagged, &bad);
        tries += 1;
        report.rereads += 1;
    }
    if tries > 0 {
        report.reread_chunks.push((lba, n as u32, tries));
    }
    if speed.now != speed.start {
        // Stay slow for a while after the last slow-down or trouble spot.
        speed.restore_at = Some(lba + n as u32 + SLOW_STRETCH);
    }
    let mut out = Vec::with_capacity(len);
    for (i, v) in votes.iter().enumerate() {
        let at = lba + i as u32;
        let Some(best) = v.iter().max_by_key(|x| x.1) else {
            match &flagged_copy[i] {
                // Every copy was flagged: keep one, and say so.
                Some(copy) => {
                    report.suspicious.push(at);
                    progress(Progress::Note(format!(
                        "suspicious sector at {} (C2 errors on every read)",
                        position(at)
                    )));
                    out.extend_from_slice(copy);
                }
                // No read got it at all: silence.
                None => {
                    report.unreadable.push(at);
                    progress(Progress::Note(format!("unreadable sector at {}", position(at))));
                    out.extend_from_slice(&[0u8; SECTOR]);
                }
            }
            continue;
        };
        if !settled(v) {
            report.suspicious.push(at);
            progress(Progress::Note(format!("suspicious sector at {} (reads never agreed)", position(at))));
        } else if v.len() > 1 || flagged_copy[i].is_some() || failed[i] {
            report.corrected.push(at);
        }
        out.extend_from_slice(&best.0);
    }
    out
}

/// The disc sectors whose audio a piece of sectors `start..end` holds once
/// shifted by the read offset correction (`offset` samples): a sector
/// counts when any of its samples is one of the piece's.
fn used_sectors(start: u32, end: u32, offset: i32) -> (u32, u32) {
    let spc = SAMPLES_PER_SECTOR as i64;
    let first = (start as i64 * spc + offset as i64).div_euclid(spc).max(0);
    let last = (end as i64 * spc + offset as i64 + spc - 1).div_euclid(spc).max(0);
    (first as u32, last as u32)
}

/// A sector's place on the disc as m:ss.ff.
pub fn position(lba: u32) -> String {
    format!("{}:{:02}.{:02}", lba / 4500, lba / 75 % 60, lba % 75)
}

// ---------------------------------------------------------------- ripping

/// What to rip, and how.
#[derive(Clone, Debug)]
pub struct RipOptions {
    /// The drive's read offset correction in samples (as in published drive
    /// offset lists, e.g. +6 or +667). With it, rips of one disc from
    /// different drives are bit-identical; without it every track is
    /// shifted by a few samples (inaudible, but the checksums differ).
    pub offset: i32,
    pub read: ReadOptions,
    /// Output format and encoder settings (`dir` is ignored: see `dir`).
    pub spec: OutputSpec,
    /// Where the disc's folder goes.
    pub dir: PathBuf,
    /// Names and tags. When `None`, the disc's own CD-Text is used.
    pub info: Option<DiscInfo>,
    /// Only these track numbers (all when empty).
    pub tracks: Vec<u8>,
    /// Remove pre-emphasis from the tracks flagged with it. Off, they are
    /// kept exactly as on the disc (and flagged in the cue sheet), which is
    /// the faithful archive; players and editors that honour the flag
    /// de-emphasize on playback.
    pub deemphasize: bool,
    /// Read speed as a multiple of 1x (4 for 4x); `None` chooses: as fast
    /// as the drive goes, but [`CD_RW_SPEED`] for a CD-RW. Slower reads
    /// help with a fading or scratched CD-R too.
    pub speed: Option<u16>,
    /// Rip the whole disc to one file (a disc image) with a cue sheet that
    /// marks every track in it, like EAC's "Copy Image and Create CUE
    /// sheet", instead of a file per track. Every track is ripped.
    pub image: bool,
}

/// How well a ripped track is known to be right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// Secure mode: every sector read the same at least twice (re-read
    /// where it didn't), and none suspicious or unreadable.
    Verified,
    /// Read once (burst mode): probably right, but nothing compared it.
    Unverified,
    /// Some sectors never read the same twice, or couldn't be read.
    Problems,
}

impl Check {
    /// As the log says it.
    pub fn describe(self) -> &'static str {
        match self {
            Check::Verified => "verified by re-read (every sector read the same at least twice)",
            Check::Unverified => "unverified (read once)",
            Check::Problems => "NOT verified: problem sectors, see below",
        }
    }
}

/// One ripped track.
#[derive(Clone, Debug)]
pub struct TrackResult {
    /// Track number; 0 for hidden audio before track 1.
    pub number: u8,
    pub path: PathBuf,
    /// CRC32 of the track's audio as on the disc (like EAC's "Copy CRC"),
    /// before any de-emphasis.
    pub crc32: u32,
    /// CRC32 of the track as the first of the two passes read it (EAC's
    /// "Test CRC"); `None` in burst mode, which reads once. It differs from
    /// `crc32` where re-reading corrected sectors.
    pub test_crc: Option<u32>,
    pub check: Check,
    /// The track was de-emphasized.
    pub deemphasized: bool,
    /// Problem sectors inside this track, as m:ss.ff within the track.
    pub suspicious: Vec<String>,
    pub unreadable: Vec<String>,
    /// Sectors the drive flagged with C2 errors, as m:ss.ff within the track.
    pub c2: Vec<String>,
    /// The loudest sample of the track as on the disc (0 to 32768), as
    /// EAC's "peak level" gives it in percent ([`TrackResult::peak_percent`]).
    pub peak: u32,
    /// The track's quality in percent ([`track_quality`]); `None` when it
    /// was read once.
    pub quality: Option<f64>,
    /// In a disc image, where the track starts in it, in sectors.
    pub image_start: Option<u32>,
}

impl TrackResult {
    /// The peak level as a percentage of full scale.
    pub fn peak_percent(&self) -> f64 {
        self.peak as f64 * 100.0 / 32768.0
    }
}

/// What a rip did.
#[derive(Clone, Debug)]
pub struct RipReport {
    pub folder: PathBuf,
    pub tracks: Vec<TrackResult>,
    pub log: PathBuf,
    /// The log's text, also written to `log`.
    pub log_text: String,
    /// Every track verified (secure mode) or, in burst mode, read without
    /// errors.
    pub ok: bool,
}

/// The folder name for a disc: "Artist - Album" from CD-Text or the given
/// names, or the disc's freedb ID.
fn folder_name(info: Option<&DiscInfo>, toc: &Toc) -> String {
    let fallback = format!("Audio CD {:08x}", toc.freedb_id());
    let name = match info {
        Some(d) if !d.title.is_empty() && !d.artist.is_empty() => format!("{} - {}", d.artist, d.title),
        Some(d) if !d.title.is_empty() => d.title.clone(),
        _ => fallback.clone(),
    };
    let safe = crate::util::safe_file_name(name.trim(), '_');
    if safe.is_empty() {
        fallback
    } else {
        safe
    }
}

/// How the disc's tracks are separated, from the pregaps.
pub fn gap_kind(pregaps: &[Option<u32>]) -> &'static str {
    let gaps: Vec<u32> = pregaps.iter().skip(1).filter_map(|g| *g).collect();
    if gaps.is_empty() || gaps.len() + 1 < pregaps.len() {
        "not known (the drive didn't say)"
    } else if gaps.iter().all(|&g| g == 0) {
        "none: gapless (burned disc-at-once)"
    } else if gaps.iter().all(|&g| g == 150) {
        "2 seconds before every track (burned track-at-once, TAO)"
    } else {
        "as listed in the table of contents"
    }
}

/// A track to write: TOC index, and its range of sectors from 0.
struct Piece {
    /// Index into the TOC's tracks; `None` for the hidden track.
    ti: Option<usize>,
    number: u8,
    start: u32,
    end: u32,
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
    if opts.image && wanted.len() != audio.len() {
        return Err(Error::msg(
            "a disc image is of the whole disc: rip every track, or choose tracks without the image",
        ));
    }
    let det = details::read(drive, &dtoc, progress);
    let info = opts.info.clone().or_else(|| det.cd_text.as_ref().map(|t| t.to_disc_info(audio.len())));
    let mut notes = det.notes.clone();
    // A CD-RW is read slowly and re-read more.
    let rw = det.medium == details::Medium::CdRw;
    let mut eff = opts.clone();
    if rw {
        eff.read.max_rereads = eff.read.max_rereads.max(40);
    }
    let speed = opts.speed.or(rw.then_some(CD_RW_SPEED));
    let speed_text = match speed {
        Some(x) => match drive.set_speed(x.saturating_mul(KBPS_1X)) {
            Ok(()) => {
                eff.read.speed = Some(x);
                format!("{x}x{}", if rw && opts.speed.is_none() { " (slower for CD-RW)" } else { "" })
            }
            Err(e) => {
                notes.push(format!("the read speed couldn't be set to {x}x: {e}"));
                "as the drive chooses".into()
            }
        },
        None => "as fast as the drive goes".into(),
    };

    let disc_end = toc.audio_leadout().saturating_sub(LEAD_IN);
    let range = |ti: usize| {
        let s = toc.tracks[ti].start - LEAD_IN;
        (s, s + toc.track_sectors(ti))
    };
    let mut pieces: Vec<Piece> = Vec::new();
    // Hidden audio before track 1, when track 1 is ripped and the drive
    // can read it (many can't).
    let hidden = det.hidden_track();
    if hidden > 0 && wanted[0].0 == 0 {
        let mut probe = vec![0u8; SECTOR];
        if drive.read_audio(0, &mut probe).is_ok() {
            pieces.push(Piece { ti: None, number: 0, start: 0, end: hidden });
        } else {
            notes.push(format!(
                "the disc has {} of audio before track 1, but this drive can't read it",
                position(hidden)
            ));
        }
    }
    for &(_, ti, t) in &wanted {
        let (s, e) = range(ti);
        pieces.push(Piece { ti: Some(ti), number: t.number, start: s, end: e });
    }
    let (a, b) = (pieces[0].start, pieces[pieces.len() - 1].end);
    // Read a little more where the offset correction needs it.
    let ext = (opts.offset.unsigned_abs() as usize).div_ceil(SAMPLES_PER_SECTOR) as u32;
    let (ra, mut rb) = if opts.offset < 0 { (a.saturating_sub(ext), b) } else { (a, (b + ext).min(disc_end)) };
    // What the disc's edges cost, in samples: before its first sector (the
    // lead-in, which drives don't give) and after its last (the lead-out,
    // which some drives can read: overreading).
    let spc = SAMPLES_PER_SECTOR as i64;
    let short_start = (-(a as i64 * spc + opts.offset as i64)).max(0);
    let short_end = (b as i64 * spc + opts.offset as i64 - disc_end as i64 * spc).max(0);
    let mut edges = Vec::new();
    if short_start > 0 {
        edges.push(format!(
            "the first {short_start} samples of the disc lie in the lead-in, which drives can't read: they are silent"
        ));
    }
    if short_end > 0 {
        // Only past the disc's real end: a CD-Extra's audio is followed by
        // its data session, not by a lead-out.
        let can_try = eff.read.overread && toc.audio_leadout() == toc.leadout;
        let n = b + ext - disc_end;
        let mut probe = vec![0u8; n as usize * SECTOR];
        if can_try && drive.read_audio(disc_end, &mut probe).is_ok() {
            rb = b + ext;
            edges.push(format!("read into the lead-out for the last {short_end} samples of the disc (overread)"));
        } else {
            edges.push(format!(
                "the last {short_end} samples of the disc lie in the lead-out, which {}: they are silent",
                if !eff.read.overread {
                    "wasn't read (overread is off)"
                } else if can_try {
                    "this drive can't read"
                } else {
                    "is a data session on this disc"
                }
            ));
        }
    }
    let accurate = if eff.read.secure { accurate_stream(drive, toc, 2, eff.read.cache_flush_sectors) } else { None };
    if accurate == Some(false) {
        notes.push(
            "this drive doesn't read accurately (its reads start a few samples off each time), so reads disagree \
             often and need re-reading. A drive with \"accurate stream\" rips faster and more surely"
                .into(),
        );
    }

    let folder = opts.dir.join(folder_name(info.as_ref(), toc));
    std::fs::create_dir_all(&folder).map_err(|e| Error::msg(format!("{}: {e}", folder.display())))?;
    // A new file of our own, never one (or a link) already in the folder.
    let (tmp_path, mut tmp) = crate::util::create_exclusive(&folder, ".taperbench-rip-", ".raw")?;
    struct Remove<'a>(&'a Path);
    impl Drop for Remove<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }
    let _cleanup = Remove(&tmp_path);

    let shift = opts.offset as i64 * 4;
    let crc_starts: Vec<u32> = pieces.iter().map(|p| p.start).collect();
    let crc_ranges: Vec<(i64, u64)> = pieces
        .iter()
        .map(|p| ((p.start as i64 - ra as i64) * SECTOR as i64 + shift, (p.end - p.start) as u64 * SECTOR as u64))
        .collect();
    let started = std::time::SystemTime::now();
    let read = read_secure(drive, ra, rb, &mut tmp, &eff.read, &crc_ranges, progress, cancel);
    if speed.is_some() || (eff.read.secure && eff.read.slow_down) {
        let _ = drive.set_speed(MAX_SPEED);
    }
    let read = read?;
    if rw && !read.unreadable.is_empty() {
        notes.push(
            "some sectors of this CD-RW couldn't be read. Drives made before about 1998 (without \"MultiRead\") \
             can't read CD-RW reliably: try another drive, or a lower --speed"
                .into(),
        );
    }

    let raw_len = (rb - ra) as u64 * SECTOR as u64;
    // Where a piece's audio starts in the temporary file, in bytes.
    let at = |p: &Piece| (p.start as i64 - ra as i64) * SECTOR as i64 + shift;
    let bytes_of = |p: &Piece| (p.end - p.start) as u64 * SECTOR as u64;
    let emphasized = |p: &Piece| {
        p.ti.map_or_else(
            || dtoc.control.first().is_some_and(|c| c & 1 != 0),
            |ti| dtoc.control.get(ti).is_some_and(|c| c & 1 != 0),
        )
    };
    // Hidden audio that is all digital silence isn't worth a file: the cue
    // sheet keeps the gap instead. A disc image keeps it, as on the disc.
    let mut hidden_silent = false;
    if !opts.image {
        if let Some(h) = pieces.iter().position(|p| p.ti.is_none()) {
            let (_, peak) = piece_stats(&mut tmp, raw_len, at(&pieces[h]), bytes_of(&pieces[h]))?;
            if peak == 0 {
                hidden_silent = true;
                pieces.remove(h);
            }
        }
    }
    if opts.image && pieces.windows(2).any(|w| w[0].end != w[1].start) {
        return Err(Error::msg("this disc's audio tracks aren't one after another, so they can't make one image"));
    }
    let titles: Vec<Option<String>> = pieces
        .iter()
        .map(|p| match p.ti.and_then(|ti| audio.iter().position(|(i, _)| *i == ti)) {
            Some(ai) => info.as_ref().and_then(|d| d.tracks.get(ai)).map(|x| x.title.clone()).filter(|t| !t.is_empty()),
            None => Some("Hidden track".to_string()),
        })
        .collect();
    let folder_stem = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let ext = opts.spec.format.extension();
    let spec = OutputSpec { dir: None, ..opts.spec.clone() };
    // The files: each track on its own, or the whole disc as one image.
    let mut files: Vec<(PathBuf, std::ops::Range<usize>)> = Vec::new();
    if opts.image {
        files.push((folder.join(format!("{folder_stem}.{ext}")), 0..pieces.len()));
    } else {
        for (pi, piece) in pieces.iter().enumerate() {
            let base = match &titles[pi] {
                Some(tt) => format!("{:02} {}", piece.number, tt),
                None => format!("{:02} Track {:02}", piece.number, piece.number),
            };
            files.push((folder.join(format!("{}.{ext}", crate::util::safe_file_name(&base, '_'))), pi..pi + 1));
        }
    }
    // The de-emphasis filter runs on across tracks that follow each other
    // on the disc (in one image or from file to file), as the audio does:
    // starting it afresh at each track would tick there. Holds where the
    // last piece ended.
    let mut deemph: Option<(u32, crate::dsp::Deemphasis, crate::dsp::Quantizer)> = None;
    for (path, range) in &files {
        if cancel() {
            return Err(Error::msg("stopped"));
        }
        let first = &pieces[range.start];
        progress(Progress::Stage(if opts.image {
            "Writing the disc image".into()
        } else if first.number == 0 {
            "Writing the hidden track".into()
        } else {
            format!("Writing track {}", first.number)
        }));
        let total: u64 = pieces[range.clone()].iter().map(bytes_of).sum();
        let mut written_so_far = 0u64;
        crate::ops::write_audio(path, &spec, PcmFormat::CD, Some(total), |w| {
            for piece in &pieces[range.clone()] {
                let bytes = bytes_of(piece);
                if !(opts.deemphasize && emphasized(piece)) {
                    deemph = None;
                } else if deemph.as_ref().is_none_or(|d| d.0 != piece.start) {
                    deemph = Some((
                        piece.start,
                        crate::dsp::Deemphasis::new(PcmFormat::CD),
                        crate::dsp::Quantizer::new(PcmFormat::CD),
                    ));
                }
                let (mut floats, mut out) = (Vec::new(), Vec::new());
                let mut done = 0u64;
                let mut block = vec![0u8; 1 << 20];
                while done < bytes {
                    let n = (bytes - done).min(block.len() as u64) as usize;
                    fill(&mut tmp, raw_len, at(piece) + done as i64, &mut block[..n])?;
                    match deemph.as_mut() {
                        Some((_, de, q)) => {
                            floats.clear();
                            floats.extend(
                                block[..n].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0),
                            );
                            de.process(&mut floats);
                            out.clear();
                            q.quantize(&floats, &mut out);
                            w.write(&out)?;
                        }
                        None => w.write(&block[..n])?,
                    }
                    done += n as u64;
                    written_so_far += n as u64;
                    progress(Progress::Sectors(written_so_far / SECTOR as u64, total / SECTOR as u64));
                }
                if let Some(d) = deemph.as_mut() {
                    d.0 = piece.end;
                }
            }
            Ok(())
        })?;
        let tags = match &info {
            Some(info) if opts.image => Some(crate::tags::TagSet {
                artist: (!info.artist.is_empty()).then(|| info.artist.clone()),
                album: (!info.title.is_empty()).then(|| info.title.clone()),
                title: (!info.title.is_empty()).then(|| info.title.clone()),
                ..Default::default()
            }),
            Some(info) => match first.ti.and_then(|ti| audio.iter().position(|(i, _)| *i == ti)) {
                Some(ai) => Some(crate::disc::track_tags(info, ai)),
                None => Some(crate::tags::TagSet {
                    title: titles[range.start].clone(),
                    artist: (!info.artist.is_empty()).then(|| info.artist.clone()),
                    album: (!info.title.is_empty()).then(|| info.title.clone()),
                    track: Some(0),
                    ..Default::default()
                }),
            },
            None => None,
        };
        if let Some(t) = tags {
            let _ = crate::tags::write(path, &t, crate::tags::WriteMode::Merge);
        }
    }

    // Each track's checks, from the audio as on the disc.
    let mut results = Vec::new();
    for (pi, piece) in pieces.iter().enumerate() {
        let (s, e) = (piece.start, piece.end);
        let (crc, peak) = piece_stats(&mut tmp, raw_len, at(piece), bytes_of(piece))?;
        // The sectors this piece's audio came from: with an offset
        // correction its first or last samples come from the sector before
        // or after it (or from the lead-out), so a problem there is its
        // problem too, not no one's. Listed from the track's start (a
        // sector before it as 0:00.00).
        let (us, ue) = used_sectors(s, e, opts.offset);
        let in_track = |v: &[u32]| -> Vec<String> {
            v.iter().filter(|&&x| x >= us && x < ue).map(|&x| position(x.saturating_sub(s))).collect()
        };
        let (suspicious, unreadable) = (in_track(&read.suspicious), in_track(&read.unreadable));
        let check = if !suspicious.is_empty() || !unreadable.is_empty() {
            Check::Problems
        } else if opts.read.secure {
            Check::Verified
        } else {
            Check::Unverified
        };
        // `read`'s sectors count from `ra`.
        let path = files.iter().find(|(_, r)| r.contains(&pi)).map(|f| f.0.clone()).unwrap_or_default();
        results.push(TrackResult {
            number: piece.number,
            path,
            crc32: crc,
            test_crc: if opts.read.secure {
                crc_starts.iter().position(|&x| x == piece.start).and_then(|i| read.test_crcs.get(i)).copied()
            } else {
                None
            },
            check,
            deemphasized: opts.deemphasize && emphasized(piece),
            suspicious,
            unreadable,
            c2: in_track(&read.c2),
            peak,
            quality: opts.read.secure.then(|| track_quality(&read, s, e)),
            image_start: opts.image.then(|| s - pieces[0].start),
        });
    }
    let written: Vec<(&Piece, PathBuf)> = pieces.iter().zip(&results).map(|(p, r)| (p, r.path.clone())).collect();

    // Cue sheet, checksums and log.
    let stem = folder_stem;
    let cue = if opts.image {
        image_cue_sheet(&dtoc, &det, info.as_ref(), &pieces, &files[0].0, opts.deemphasize)
    } else {
        cue_sheet(&dtoc, &det, info.as_ref(), &written, hidden_silent.then_some(hidden), opts.deemphasize)
    };
    let _ = crate::util::write_file_replacing(&folder.join(format!("{stem}.cue")), cue.as_bytes());
    let paths: Vec<PathBuf> = files.iter().map(|(p, _)| p.clone()).collect();
    if opts.spec.format == OutputFormat::Flac {
        let ffp = folder.join(format!("{stem}.ffp"));
        if let Ok(text) = crate::checksum::create(crate::checksum::ChecksumKind::Ffp, &paths, &ffp, |_| {}) {
            let _ = crate::util::write_file_replacing(&ffp, text.as_bytes());
        }
    }
    let ok = results.iter().all(|r| r.check != Check::Problems);
    let drive_lines = DriveLines { accurate, edges: &edges };
    let log_text = sign_log(&log_text(
        drive.name(),
        &dtoc,
        &det,
        &notes,
        &eff,
        &speed_text,
        info.as_ref(),
        &read,
        &results,
        started,
        ok,
        &drive_lines,
    ));
    let log = folder.join(format!("{stem}.log"));
    crate::util::write_file_replacing(&log, log_text.as_bytes())?;
    Ok(RipReport { folder, tracks: results, log, log_text, ok })
}

/// Samples (left and right) in a sector.
const SAMPLES_PER_SECTOR: usize = SECTOR / 4;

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

/// CRC32 and peak (the largest sample magnitude, 0 to 32768) of the raw
/// bytes `[at, at + len)` of the temporary file (silence outside it).
fn piece_stats(f: &mut File, raw_len: u64, at: i64, len: u64) -> Result<(u32, u32)> {
    let mut crc = crc32fast::Hasher::new();
    let mut peak = 0u32;
    let mut block = vec![0u8; 1 << 20];
    let mut done = 0u64;
    while done < len {
        let n = (len - done).min(block.len() as u64) as usize;
        fill(f, raw_len, at + done as i64, &mut block[..n])?;
        crc.update(&block[..n]);
        for b in block[..n].chunks_exact(2) {
            peak = peak.max(i16::from_le_bytes([b[0], b[1]]).unsigned_abs() as u32);
        }
        done += n as u64;
    }
    Ok((crc.finalize(), peak))
}

/// mm:ss:ff, as cue sheets write times.
fn cue_time(sectors: u32) -> String {
    format!("{:02}:{:02}:{:02}", sectors / 4500, sectors / 75 % 60, sectors % 75)
}

/// A cue sheet's first lines: the disc's ID, TaperBench, and its names.
fn cue_disc_head(toc: &Toc, info: Option<&DiscInfo>) -> String {
    let q = crate::cue::quote;
    let mut s =
        format!("REM DISCID {:08X}\nREM COMMENT \"TaperBench {}\"\n", toc.freedb_id(), env!("CARGO_PKG_VERSION"));
    if let Some(d) = info {
        if !d.artist.is_empty() {
            s.push_str(&format!("PERFORMER {}\n", q(&d.artist)));
        }
        if !d.title.is_empty() {
            s.push_str(&format!("TITLE {}\n", q(&d.title)));
        }
    }
    s
}

/// A cue sheet's `TRACK` line for the TOC's track `ti`, with its names and
/// flags (`PRE` only while the audio still has its pre-emphasis).
fn cue_track_head(dtoc: &DriveToc, info: Option<&DiscInfo>, ti: usize, deemphasized: bool) -> String {
    let q = crate::cue::quote;
    let toc = &dtoc.toc;
    let t = toc.tracks[ti];
    let ai = toc.tracks[..ti].iter().filter(|t| t.audio).count();
    let mut head = format!("  TRACK {:02} AUDIO\n", t.number);
    if let Some(tr) = info.and_then(|d| d.tracks.get(ai)) {
        if !tr.title.is_empty() {
            head.push_str(&format!("    TITLE {}\n", q(&tr.title)));
        }
        if let Some(a) = tr.artist.as_ref().or(info.map(|d| &d.artist)).filter(|a| !a.is_empty()) {
            head.push_str(&format!("    PERFORMER {}\n", q(a)));
        }
    }
    let control = dtoc.control.get(ti).copied().unwrap_or(0);
    let flags: Vec<&str> = [(control & 2 != 0, "DCP"), (control & 1 != 0 && !deemphasized, "PRE")]
        .iter()
        .filter(|f| f.0)
        .map(|f| f.1)
        .collect();
    if !flags.is_empty() {
        head.push_str(&format!("    FLAGS {}\n", flags.join(" ")));
    }
    head
}

/// The cue sheet of a disc image: one `FILE`, every track's `INDEX 01` at
/// its place in it, each gap as the track's `INDEX 00`, and hidden audio
/// before track 1 as track 1's `INDEX 00` at the image's start. Burning it
/// disc-at-once gives back the same disc.
fn image_cue_sheet(
    dtoc: &DriveToc,
    det: &details::DiscDetails,
    info: Option<&DiscInfo>,
    pieces: &[Piece],
    image: &Path,
    deemphasized: bool,
) -> String {
    let mut s = cue_disc_head(&dtoc.toc, info);
    let name = image.file_name().unwrap_or_default().to_string_lossy();
    s.push_str(&format!("FILE {} WAVE\n", crate::cue::quote(&name)));
    let origin = pieces.first().map_or(0, |p| p.start);
    let hidden = pieces.first().is_some_and(|p| p.ti.is_none());
    for p in pieces {
        let Some(ti) = p.ti else { continue };
        s.push_str(&cue_track_head(dtoc, info, ti, deemphasized));
        let at = p.start - origin;
        let gap = det.pregaps.get(ti).copied().flatten().unwrap_or(0);
        if ti == 0 && hidden {
            s.push_str("    INDEX 00 00:00:00\n");
        } else if ti > 0 && gap > 0 && gap <= at {
            s.push_str(&format!("    INDEX 00 {}\n", cue_time(at - gap)));
        }
        s.push_str(&format!("    INDEX 01 {}\n", cue_time(at)));
    }
    s
}

/// The rip's cue sheet: one file per track, with each track's pregap at the
/// end of the file before it (`INDEX 00`), where the disc has it, and the
/// hidden track as track 1's `INDEX 00` in a file of its own. Burning it
/// disc-at-once gives back the same disc, gaps and flags included.
fn cue_sheet(
    dtoc: &DriveToc,
    det: &details::DiscDetails,
    info: Option<&DiscInfo>,
    written: &[(&Piece, PathBuf)],
    silent_hidden: Option<u32>,
    deemphasized: bool,
) -> String {
    let toc = &dtoc.toc;
    let q = crate::cue::quote;
    let mut s = cue_disc_head(toc, info);
    let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut prev: Option<(usize, u32)> = None; // (TOC index, its length) of the file just listed
    let mut hidden_file: Option<String> = None;
    for (piece, path) in written {
        let Some(ti) = piece.ti else {
            hidden_file = Some(name(path));
            continue;
        };
        let head = cue_track_head(dtoc, info, ti, deemphasized);
        let gap = det.pregaps.get(ti).copied().flatten().unwrap_or(0);
        let file = format!("FILE {} WAVE\n", q(&name(path)));
        if ti == 0 {
            match (&hidden_file, silent_hidden) {
                (Some(h), _) => {
                    s.push_str(&format!("FILE {} WAVE\n{head}    INDEX 00 00:00:00\n{file}", q(h)));
                }
                (None, Some(g)) => s.push_str(&format!("{file}{head}    PREGAP {}\n", cue_time(g))),
                (None, None) => s.push_str(&format!("{file}{head}")),
            }
        } else if let Some((pti, plen)) = prev.filter(|&(pti, plen)| pti + 1 == ti && gap > 0 && gap < plen) {
            let _ = pti;
            s.push_str(&format!("{head}    INDEX 00 {}\n{file}", cue_time(plen - gap)));
        } else {
            s.push_str(&format!("{file}{head}"));
        }
        s.push_str("    INDEX 01 00:00:00\n");
        prev = Some((ti, piece.end - piece.start));
    }
    s
}

/// The rip log: drive, settings, disc, and each track's result.
#[allow(clippy::too_many_arguments)]
fn log_text(
    drive: String,
    dtoc: &DriveToc,
    det: &details::DiscDetails,
    notes: &[String],
    opts: &RipOptions,
    speed: &str,
    info: Option<&DiscInfo>,
    read: &ReadReport,
    tracks: &[TrackResult],
    started: std::time::SystemTime,
    ok: bool,
    drive_lines: &DriveLines,
) -> String {
    let toc = &dtoc.toc;
    let mut s = format!("TaperBench {} rip log\n\n", env!("CARGO_PKG_VERSION"));
    if let Ok(t) = started.duration_since(std::time::UNIX_EPOCH) {
        s.push_str(&format!("Started:            {} (seconds since 1970, UTC)\n", t.as_secs()));
    }
    s.push_str(&format!("Drive:              {drive}\n"));
    s.push_str(&format!("Disc:               {}\n", det.medium.name()));
    s.push_str(&format!("Read offset:        {:+} samples\n", opts.offset));
    s.push_str(&format!("Read speed:         {speed}\n"));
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
    if opts.read.secure {
        s.push_str(&format!(
            "Error recovery:     {} ({} identical reads settle a sector whose reads disagree)\n",
            Recovery::from_agree(opts.read.agree).name(),
            opts.read.agree.max(2)
        ));
    }
    s.push_str(&format!(
        "Accurate stream:    {}\n",
        match drive_lines.accurate {
            Some(true) => "yes",
            Some(false) => "no",
            None => "not tested",
        }
    ));
    s.push_str(&format!(
        "Overread:           {}\n",
        match (opts.read.overread, drive_lines.edges.iter().any(|e| e.contains("(overread)"))) {
            (_, true) => "into the lead-out",
            (true, false) => "on, where needed",
            (false, false) => "off",
        }
    ));
    s.push_str(&format!(
        "C2 error pointers:  {}\n",
        if read.c2_used {
            "used"
        } else if opts.read.c2 {
            "not available from this drive"
        } else {
            "off"
        }
    ));
    s.push_str(&format!(
        "Output:             {}{}\n",
        opts.spec.format.extension().to_uppercase(),
        if opts.image { ", the whole disc as one image with a cue sheet" } else { "" }
    ));
    if opts.read.secure {
        s.push_str(&format!(
            "Speed reduction:    {}\n",
            if opts.read.slow_down { "on (slower where reads keep disagreeing)" } else { "off" }
        ));
    }
    match &det.cd_text {
        Some(t) => s.push_str(&format!(
            "CD-Text:            {} - {}\n",
            t.performer().unwrap_or("(no performer)"),
            t.album().unwrap_or("(no title)")
        )),
        None => s.push_str("CD-Text:            none\n"),
    }
    if let Some(d) = info.filter(|d| d.source != "CD-Text") {
        s.push_str(&format!("Names:              {} - {} (given)\n", d.artist, d.title));
    }
    s.push_str(&format!("Disc ID:            {:08x}\n", toc.freedb_id()));
    s.push_str(&format!("Gaps:               {}\n\n", gap_kind(&det.pregaps)));
    s.push_str("Table of contents\n  Track  Start     Length    Start sector  Pregap\n");
    for (i, t) in toc.tracks.iter().enumerate() {
        let len = toc.track_sectors(i);
        let gap = match det.pregaps.get(i).copied().flatten() {
            Some(0) => String::new(),
            Some(g) => position(g),
            None => "?".into(),
        };
        let flags = match (t.audio, dtoc.control.get(i).is_some_and(|c| c & 1 != 0)) {
            (false, _) => "  (data)",
            (true, true) => "  (pre-emphasis)",
            _ => "",
        };
        let row = format!(
            "  {:>5}  {:<8}  {:<8}  {:>12}  {:<8}{flags}",
            t.number,
            position(t.start - LEAD_IN),
            position(len),
            t.start - LEAD_IN,
            gap
        );
        s.push_str(row.trim_end());
        s.push('\n');
    }
    if det.hidden_track() > 0 {
        s.push_str(&format!(
            "\nThe disc has {} of audio before track 1 (a hidden track).\n",
            position(det.hidden_track())
        ));
    }
    let emph = dtoc.emphasized();
    if !emph.is_empty() {
        s.push_str(&if opts.deemphasize {
            format!("\nTracks {emph:?} were recorded with pre-emphasis; it was removed (de-emphasized).\n")
        } else {
            format!(
                "\nTracks {emph:?} were recorded with pre-emphasis. They are kept as on the disc (FLAGS PRE in the \
                 cue sheet); de-emphasize them to hear them as intended.\n"
            )
        });
    }
    for e in drive_lines.edges {
        s.push_str(&format!("\nDisc edges: {e}.\n"));
    }
    for n in notes {
        s.push_str(&format!("\nNote: {n}.\n"));
    }
    s.push_str(&format!(
        "\nReading: {} re-reads; {} sectors corrected, {} suspicious, {} unreadable{}.\n",
        read.rereads,
        read.corrected.len(),
        read.suspicious.len(),
        read.unreadable.len(),
        if read.c2_used { format!(", {} flagged with C2 errors", read.c2.len()) } else { String::new() }
    ));
    if !read.slowed.is_empty() {
        // One entry per place: "16x, 8x, 4x at 0:01.03".
        let mut at: Vec<(u32, Vec<String>)> = Vec::new();
        for &(l, x) in &read.slowed {
            match at.last_mut() {
                Some((p, v)) if *p == l => v.push(format!("{x}x")),
                _ => at.push((l, vec![format!("{x}x")])),
            }
        }
        let at: Vec<String> = at.iter().map(|(l, v)| format!("{} at {}", v.join(", "), position(*l))).collect();
        s.push_str(&format!(
            "  Slowed down where reads kept disagreeing: {}. The speed went back up {} seconds after.\n",
            at.join(", "),
            SLOW_STRETCH / 75
        ));
    }
    if read.flush_failures > 0 {
        s.push_str(&format!(
            "  {} of the reads meant to clear the drive's cache before a re-read failed, so some re-reads may \
             have come from the cache: sectors corrected by re-reading are less certain.\n",
            read.flush_failures
        ));
    }
    for t in tracks {
        let label = if t.number == 0 { "Hidden".to_string() } else { format!("Track {:>2}", t.number) };
        s.push_str(&format!("\n{label}  {}\n", t.path.file_name().unwrap_or_default().to_string_lossy()));
        if let Some(at) = t.image_start {
            s.push_str(&format!("  Starts at:        {} in the image\n", position(at)));
        }
        if let Some(c) = t.test_crc {
            s.push_str(&format!("  Test CRC:         {c:08X}\n"));
        }
        s.push_str(&format!(
            "  Copy CRC:         {:08X}{}\n",
            t.crc32,
            match t.test_crc {
                Some(c) if c != t.crc32 => "  (differs from the test: sectors were corrected by re-reading)",
                _ => "",
            }
        ));
        s.push_str(&format!("  Peak level:       {:.1} %\n", t.peak_percent()));
        if let Some(q) = t.quality {
            s.push_str(&format!("  Track quality:    {:.1} %\n", (q * 10.0).floor() / 10.0));
        }
        s.push_str(&format!("  Check:            {}\n", t.check.describe()));
        if t.deemphasized {
            s.push_str("  De-emphasized:    yes (the CRC is of the audio as on the disc)\n");
        }
        if !t.suspicious.is_empty() {
            s.push_str(&format!("  Suspicious at:    {}\n", t.suspicious.join(", ")));
        }
        if !t.unreadable.is_empty() {
            s.push_str(&format!("  Unreadable at:    {}\n", t.unreadable.join(", ")));
        }
        if !t.c2.is_empty() {
            s.push_str(&format!("  C2 errors at:     {}\n", t.c2.join(", ")));
        }
    }
    s.push_str(if ok {
        "\nAll tracks ripped without problems.\n"
    } else {
        "\nSome tracks have problems: see above.\n"
    });
    s
}

/// What the log says about the drive and the disc's edges.
struct DriveLines<'a> {
    /// The drive reads accurately (see [`accurate_stream`]).
    accurate: Option<bool>,
    /// What happened at the disc's start and end, for the offset correction.
    edges: &'a [String],
}

/// The last line of a rip log, before its checksum.
const LOG_CHECKSUM: &str = "Log checksum (SHA-256): ";

/// The checksum of a log's text: SHA-256 of everything before the checksum
/// line, with Windows line ends read as plain ones.
fn log_digest(body: &str) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(body.replace("\r\n", "\n").as_bytes());
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// Adds the checksum line to a log, so a changed log can be told from the
/// one TaperBench wrote ([`check_log`]).
pub fn sign_log(text: &str) -> String {
    format!("{text}\n{LOG_CHECKSUM}{}\n", log_digest(&format!("{text}\n")))
}

/// What [`check_log`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogCheck {
    /// The log is as TaperBench wrote it.
    Unchanged,
    /// The log was changed after it was written.
    Changed,
    /// The log has no checksum (made by an older TaperBench, or not ours).
    NoChecksum,
}

/// Checks a rip log against its checksum line. The checksum shows that a
/// log was edited or damaged after the rip; it can't prove who wrote it,
/// since anyone can compute it.
pub fn check_log(text: &str) -> LogCheck {
    let Some(at) = text.rfind(LOG_CHECKSUM) else { return LogCheck::NoChecksum };
    let given = text[at + LOG_CHECKSUM.len()..].trim();
    if given.eq_ignore_ascii_case(&log_digest(&text[..at])) {
        LogCheck::Unchanged
    } else {
        LogCheck::Changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Duration;

    /// A simulated drive: a disc of noise, read with an offset, with some
    /// sectors that read wrong now and then (`flaky`) or never (`dead`).
    struct SimDrive {
        toc: Toc,
        audio: Vec<u8>,
        /// The drive delivers audio this many samples late (needs +offset).
        offset: i64,
        flaky: Vec<u32>,
        dead: Vec<u32>,
        /// Sectors read wrong (and flagged with C2 errors) on their first
        /// two reads, when the drive reports C2.
        c2_flaky: Vec<u32>,
        /// The drive reports C2 error pointers.
        has_c2: bool,
        extras: DiscExtras,
        /// Read speeds set, in kB/s.
        speeds: Vec<u16>,
        /// Reads at or past the lead-out fail, as on most drives.
        no_overread: bool,
        /// Each read starts a few samples off (no accurate stream).
        jitter: bool,
        /// Sectors that read differently every time above 4x.
        slow_only: Vec<u32>,
        /// Sectors that read once, then never again (fading dye).
        fading: Vec<u32>,
        /// Sectors that fail their first `n` reads, then read well.
        late: Vec<(u32, u32)>,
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
            let extras = DiscExtras { control: vec![0; lengths.len()], ..Default::default() };
            SimDrive {
                toc,
                audio,
                offset,
                flaky: vec![],
                dead: vec![],
                c2_flaky: vec![],
                has_c2: false,
                extras,
                speeds: Vec::new(),
                no_overread: false,
                jitter: false,
                slow_only: vec![],
                fading: vec![],
                late: vec![],
                reads: Cell::new(Vec::new()),
            }
        }

        /// Counts a read of sector `s`, returning how many there have been.
        fn count(&self, s: u32) -> u32 {
            let mut counts = self.reads.take();
            let c = match counts.iter_mut().find(|x| x.0 == s) {
                Some(x) => {
                    x.1 += 1;
                    x.1
                }
                None => {
                    counts.push((s, 1));
                    1
                }
            };
            self.reads.set(counts);
            c
        }
    }

    impl Drive for SimDrive {
        fn name(&self) -> String {
            "SIM DRIVE".into()
        }
        fn read_toc(&mut self) -> Result<DriveToc> {
            Ok(DriveToc { toc: self.toc.clone(), control: self.extras.control.clone() })
        }
        fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()> {
            self.read_audio_c2(lba, buf).map(|_| ())
        }
        fn read_audio_c2(&mut self, lba: u32, buf: &mut [u8]) -> Result<Option<Vec<bool>>> {
            let n = buf.len() / SECTOR;
            if (lba..lba + n as u32).any(|s| self.dead.contains(&s)) {
                return Err(Error::msg("read error"));
            }
            for s in lba..lba + n as u32 {
                let fails = (self.fading.contains(&s) && self.count(s) > 1)
                    || self.late.iter().any(|&(l, k)| l == s && self.count(s) <= k);
                if fails {
                    return Err(Error::msg("read error"));
                }
            }
            if self.no_overread && lba + n as u32 > self.toc.leadout - LEAD_IN {
                return Err(Error::msg("read past the end of the disc"));
            }
            let jitter = if self.jitter { (self.count(u32::MAX) % 4) as i64 } else { 0 };
            for (i, b) in buf.iter_mut().enumerate() {
                let p = lba as i64 * SECTOR as i64 + i as i64 - (self.offset + jitter) * 4;
                *b = if p >= 0 && (p as usize) < self.audio.len() { self.audio[p as usize] } else { 0 };
            }
            let mut flags = vec![false; n];
            for &s in &self.flaky {
                // The second and fifth reads of this sector come back damaged.
                if (lba..lba + n as u32).contains(&s) && matches!(self.count(s), 2 | 5) {
                    buf[(s - lba) as usize * SECTOR + 100] ^= 0x55;
                }
            }
            let fast = self.speeds.last().is_none_or(|&k| k > 4 * KBPS_1X);
            for &s in &self.slow_only {
                if fast && (lba..lba + n as u32).contains(&s) {
                    buf[(s - lba) as usize * SECTOR + 9] ^= self.count(s) as u8 | 1;
                }
            }
            for &s in &self.c2_flaky {
                // Damaged the same way on its first two reads: two reads
                // agree, and only the C2 flags tell that they are wrong.
                if (lba..lba + n as u32).contains(&s) && self.count(s) <= 2 {
                    buf[(s - lba) as usize * SECTOR + 7] ^= 0x0F;
                    flags[(s - lba) as usize] = true;
                }
            }
            Ok(self.has_c2.then_some(flags))
        }
        fn read_cd_text(&mut self) -> Result<Option<Vec<u8>>> {
            Ok(self.extras.cd_text.clone())
        }
        fn read_subchannel(&mut self, lba: u32) -> Result<[u8; details::SUBCHANNEL]> {
            Ok(self.extras.subchannel(&self.toc, lba))
        }
        fn read_atip(&mut self) -> Result<Option<Vec<u8>>> {
            Ok(self.extras.atip.clone())
        }
        fn set_speed(&mut self, kbps: u16) -> Result<()> {
            self.speeds.push(kbps);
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
            deemphasize: false,
            speed: None,
            image: false,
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
        // A header whose length field says 0 or 1 (less than itself).
        assert!(parse_full_toc(&[0, 0, 1, 1]).is_err());
        assert!(parse_full_toc(&[0, 1, 1, 1, 0, 0]).is_err());
        // Track 1 at 00:00:00, before the 2-second lead-in.
        let mut b = vec![0, 0, 1, 1];
        b.extend([1, 0x10, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        b.extend([1, 0x10, 0, 0xA2, 0, 0, 0, 0, 5, 0, 0]);
        let len = (b.len() - 2) as u16;
        b[..2].copy_from_slice(&len.to_be_bytes());
        assert!(parse_full_toc(&b).is_err());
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
            &[],
            &mut |_| {},
            &|| false,
        )
        .unwrap();
        assert!(rep.suspicious.is_empty(), "{rep:?}");
        assert_eq!(rep.unreadable, vec![199]);
        assert!(rep.rereads > 0);
        // Re-reading near the start clears the cache from the end of the
        // disc, where 199 can't be read: those failures are counted.
        assert!(rep.flush_failures > 0, "{rep:?}");
        let mut got = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut got).unwrap();
        assert_eq!(&got[..199 * SECTOR], &d.audio[..199 * SECTOR]);
        assert!(got[199 * SECTOR..].iter().all(|&b| b == 0));
    }

    fn secure_read(d: &mut SimDrive, sectors: u32) -> (ReadReport, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let mut f =
            File::options().read(true).write(true).create(true).truncate(true).open(dir.path().join("raw")).unwrap();
        let o = ReadOptions { cache_flush_sectors: 10, max_rereads: 12, ..Default::default() };
        let rep = read_secure(d, 0, sectors, &mut f, &o, &[], &mut |_| {}, &|| false).unwrap();
        let mut got = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut got).unwrap();
        (rep, got)
    }

    /// A sector that failed every try of the first pass, then read well
    /// again and again: its audio is kept, and it isn't listed as
    /// unreadable (the log's "Unreadable at" would make Repair replace it).
    #[test]
    fn a_sector_that_reads_well_after_failing_is_not_unreadable() {
        let mut d = SimDrive::new(&[200], 0);
        // Three tries of the chunk and three of the sector fail: all of
        // the first pass.
        d.late = vec![(100, 6)];
        let (rep, got) = secure_read(&mut d, 200);
        assert!(rep.unreadable.is_empty(), "{rep:?}");
        assert!(rep.suspicious.is_empty(), "{rep:?}");
        assert!(rep.corrected.contains(&100), "{rep:?}");
        assert_eq!(got, d.audio[..200 * SECTOR]);
    }

    /// A sector that read once and then never again (fading dye): the one
    /// good read is kept and the sector called suspicious. The silence put
    /// in for the failed reads once outvoted it.
    #[test]
    fn a_failed_read_does_not_outvote_a_good_one() {
        let mut d = SimDrive::new(&[200], 0);
        d.fading = vec![100];
        let (rep, got) = secure_read(&mut d, 200);
        assert_eq!(rep.suspicious, vec![100], "{rep:?}");
        assert!(rep.unreadable.is_empty(), "{rep:?}");
        assert_eq!(got, d.audio[..200 * SECTOR]);
    }

    #[test]
    fn cache_clearing_reads_that_work_are_not_counted_as_failures() {
        let mut d = SimDrive::new(&[200], 0);
        d.flaky = vec![57, 130];
        let dir = tempfile::tempdir().unwrap();
        let mut f =
            File::options().read(true).write(true).create(true).truncate(true).open(dir.path().join("raw")).unwrap();
        let o = ReadOptions { cache_flush_sectors: 10, ..Default::default() };
        let rep = read_secure(&mut d, 0, 200, &mut f, &o, &[], &mut |_| {}, &|| false).unwrap();
        assert!(rep.rereads > 0 && rep.flush_failures == 0, "{rep:?}");
    }

    #[test]
    fn a_spot_that_reads_well_only_slowly_is_read_slowly_then_full_speed_again() {
        let mut d = SimDrive::new(&[3000], 0);
        d.slow_only = vec![100];
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), 0), &mut |_| {}, &|| false).unwrap();
        assert!(rep.ok, "{}", rep.log_text);
        assert_eq!(read_all(&rep.tracks[0].path), d.audio);
        // 16x, 8x, then 4x, where it reads well; full speed again later.
        let x = |k: u16| k * KBPS_1X;
        assert_eq!(d.speeds, vec![x(16), x(8), x(4), MAX_SPEED, MAX_SPEED], "{:?}", d.speeds);
        assert!(
            rep.log_text.contains("Slowed down where reads kept disagreeing: 16x, 8x, 4x at 0:01.03."),
            "{}",
            rep.log_text
        );
        assert!(rep.tracks[0].quality.unwrap() < 100.0);

        // Without slowing down, it never settles.
        let mut d = SimDrive::new(&[3000], 0);
        d.slow_only = vec![100];
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(dir.path(), 0);
        o.read.slow_down = false;
        let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
        assert!(!rep.ok);
        assert_eq!(rep.tracks[0].check, Check::Problems);
        assert!(rep.log_text.contains("Speed reduction:    off"));
    }

    /// Music-like CD audio (two tones, stereo) for `sectors` sectors.
    fn tones(sectors: usize) -> Vec<u8> {
        (0..sectors * SAMPLES_PER_SECTOR)
            .flat_map(|i| {
                let t = i as f64 / 44100.0;
                let l = 0.4 * (2.0 * std::f64::consts::PI * 440.0 * t).sin();
                let r = 0.3 * (2.0 * std::f64::consts::PI * 277.0 * t + 1.0).sin();
                [l, r].into_iter().flat_map(|v| ((v * 32767.0) as i16).to_le_bytes())
            })
            .collect()
    }

    #[test]
    fn unreadable_sectors_are_repaired_from_the_audio_around_them() {
        for image in [false, true] {
            let mut d = SimDrive::new(&[100, 300], 0);
            d.audio = tones(400);
            d.dead = vec![250];
            let dir = tempfile::tempdir().unwrap();
            let mut o = opts(dir.path(), 6);
            o.image = image;
            let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
            assert!(!rep.ok);
            let t = &rep.tracks[1];
            assert_eq!(t.unreadable, vec!["0:02.00".to_string()], "{}", rep.log_text);
            let fixed = crate::repair::repair_rip(&rep.log).unwrap();
            assert_eq!(fixed.len(), 1);
            assert!(matches!(fixed[0].spots[..], [crate::repair::SpotResult::Repaired(_)]), "{:?}", fixed[0].spots);
            let out = read_all(&fixed[0].output);
            let ripped = read_all(&t.path);
            assert_eq!(out.len(), ripped.len());
            // The track's sector 150 (disc sector 250) came out silent; read
            // with offset 6 on a drive with none, it starts 6 samples early.
            let base = if image { 100 * SECTOR } else { 0 };
            let bad = base + 150 * SECTOR - 6 * 4..base + 151 * SECTOR - 6 * 4;
            assert!(ripped[bad.clone()].iter().all(|&b| b == 0));
            assert_eq!(&out[..bad.start], &ripped[..bad.start]);
            assert_eq!(&out[bad.end..], &ripped[bad.end..]);
            // Filled in close to what the disc holds (offset-corrected truth).
            let truth = &d.audio[bad.start - base + 100 * SECTOR + 24..bad.end - base + 100 * SECTOR + 24];
            let err = out[bad.clone()]
                .chunks_exact(2)
                .zip(truth.chunks_exact(2))
                .map(|(a, b)| (i16::from_le_bytes([a[0], a[1]]) as i32 - i16::from_le_bytes([b[0], b[1]]) as i32).abs())
                .max()
                .unwrap();
            assert!(err < 300, "largest error {err} (of 32767)");
            assert!(fixed[0].output.parent().unwrap().ends_with("Repaired"));
        }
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
            // The last 30 samples of the disc come from overreading into the lead-out.
            assert_eq!(got, &truth[s..e], "track {}", i + 1);
            assert_eq!(t.crc32, crc32fast::hash(&got));
            assert_eq!(t.test_crc, Some(t.crc32));
            assert_eq!(t.check, Check::Verified);
            let peak = got.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() as u32).max();
            assert_eq!(Some(t.peak), peak);
            // Only track 2 (sector 120) had to be read again.
            assert_eq!(t.quality.unwrap() < 100.0, i == 1, "track {}: {:?}", i + 1, t.quality);
        }
        assert!(rep.ok, "{}", rep.log_text);
        assert!(rep.log_text.contains("Track quality:    100.0 %"), "{}", rep.log_text);
        assert!(rep.log_text.contains("Peak level:       100.0 %"), "{}", rep.log_text);
        assert!(rep.log_text.contains("Read offset:        +30 samples"));
        assert!(rep.log_text.contains("Overread:           into the lead-out"), "{}", rep.log_text);
        assert!(rep.log_text.contains("Accurate stream:    yes"));
        assert_eq!(check_log(&rep.log_text), LogCheck::Unchanged);
        assert_eq!(check_log(&std::fs::read_to_string(&rep.log).unwrap()), LogCheck::Unchanged);
        let names: Vec<String> = std::fs::read_dir(&rep.folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().any(|n| n == "01 Track 01.wav"), "{names:?}");
        assert!(names.iter().any(|n| n.ends_with(".cue")));
        assert!(!names.iter().any(|n| n.ends_with(".raw")), "{names:?}");
    }

    #[test]
    fn a_problem_in_an_offset_correction_sector_is_the_tracks_problem() {
        // Read offset +30: track 1's last 30 samples come from sector 100,
        // track 2's first sector. Ripping track 1 alone, that sector lies
        // outside it, yet its audio is in the track.
        let mut d = SimDrive::new(&[100, 160, 90], 30);
        d.dead = vec![100];
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(dir.path(), 30);
        o.tracks = vec![1];
        let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
        assert!(!rep.ok, "{}", rep.log_text);
        assert_eq!(rep.tracks[0].check, Check::Problems);
        assert_eq!(rep.tracks[0].unreadable, vec![position(100)]);

        // The same at the disc's end: the lead-out sector reads once (the
        // overread probe) and then fails.
        let mut d = SimDrive::new(&[100, 160, 90], 30);
        d.fading = vec![350];
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), 30), &mut |_| {}, &|| false).unwrap();
        assert!(!rep.ok, "{}", rep.log_text);
        assert_eq!(rep.tracks[2].check, Check::Problems);
        assert_eq!(rep.tracks[1].check, Check::Verified);

        // A negative offset: the sector before a track feeds its start.
        let mut d = SimDrive::new(&[100, 160, 90], -30);
        d.dead = vec![99];
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(dir.path(), -30);
        o.tracks = vec![2];
        let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
        assert!(!rep.ok, "{}", rep.log_text);
        assert_eq!(rep.tracks[0].check, Check::Problems);
    }

    #[test]
    fn used_sectors_follow_the_offset() {
        assert_eq!(used_sectors(100, 260, 0), (100, 260));
        assert_eq!(used_sectors(100, 260, 30), (100, 261));
        assert_eq!(used_sectors(100, 260, -30), (99, 260));
        assert_eq!(used_sectors(100, 260, 588), (101, 261));
        assert_eq!(used_sectors(100, 260, 589), (101, 262));
        assert_eq!(used_sectors(0, 10, -30), (0, 10));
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

    /// A disc with `hidden` sectors of audio before track 1, then tracks of
    /// `lengths` sectors.
    fn with_hidden(hidden: u32, lengths: &[u32]) -> SimDrive {
        let mut all = vec![hidden];
        all.extend_from_slice(lengths);
        let mut d = SimDrive::new(&all, 0);
        let mut toc = Toc::from_track_lengths(lengths).unwrap();
        for t in &mut toc.tracks {
            t.start += hidden;
        }
        toc.leadout += hidden;
        d.toc = toc;
        d.extras = DiscExtras { control: vec![0; lengths.len()], ..Default::default() };
        d
    }

    fn raw(path: &Path) -> File {
        File::options().read(true).write(true).create(true).truncate(true).open(path).unwrap()
    }

    #[test]
    fn c2_flags_catch_errors_that_read_the_same_twice() {
        let dir = tempfile::tempdir().unwrap();
        let o = ReadOptions { cache_flush_sectors: 10, ..Default::default() };
        // Without C2 the two identical wrong reads are believed...
        let mut d = SimDrive::new(&[120], 0);
        d.c2_flaky = vec![50];
        let mut f = raw(&dir.path().join("a"));
        let rep = read_secure(&mut d, 0, 120, &mut f, &o, &[], &mut |_| {}, &|| false).unwrap();
        assert!(!rep.c2_used);
        let mut got = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut got).unwrap();
        assert_ne!(got, d.audio);
        // ...with C2 they are re-read until clean copies agree.
        let mut d = SimDrive::new(&[120], 0);
        d.c2_flaky = vec![50];
        d.has_c2 = true;
        let mut f = raw(&dir.path().join("b"));
        let rep = read_secure(&mut d, 0, 120, &mut f, &o, &[], &mut |_| {}, &|| false).unwrap();
        assert!(rep.c2_used);
        assert_eq!(rep.c2, vec![50]);
        assert!(rep.suspicious.is_empty(), "{rep:?}");
        assert!(rep.corrected.contains(&50), "{rep:?}");
        let mut got = Vec::new();
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut got).unwrap();
        assert_eq!(got, d.audio);
    }

    #[test]
    fn rip_keeps_cd_text_gaps_hidden_audio_and_flags() {
        let mut d = with_hidden(40, &[80, 100, 90]);
        let s = |v: &str| Some(v.to_string());
        d.extras.cd_text = Some(details::encode_cd_text(
            &[s("1987-11-20 Old Hall"), s("Opening"), s("River Song"), s("Encore")],
            &[s("The Example Band"), None, None, None],
        ));
        d.extras.control[1] = 1; // track 2: pre-emphasis
        d.extras.pregaps = vec![40, 0, 30];
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), 0), &mut |_| {}, &|| false).unwrap();
        assert_eq!(rep.folder.file_name().unwrap(), "The Example Band - 1987-11-20 Old Hall");
        let names: Vec<_> =
            rep.tracks.iter().map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["00 Hidden track.wav", "01 Opening.wav", "02 River Song.wav", "03 Encore.wav"]);
        // The hidden track and track 1 are exactly the disc's audio, gapless.
        assert_eq!(read_all(&rep.tracks[0].path), d.audio[..40 * SECTOR]);
        assert_eq!(read_all(&rep.tracks[1].path), d.audio[40 * SECTOR..120 * SECTOR]);
        // Track 3's pregap stays at the end of track 2.
        assert_eq!(read_all(&rep.tracks[2].path), d.audio[120 * SECTOR..220 * SECTOR]);
        assert_eq!(crate::tags::read(&rep.tracks[1].path).unwrap().artist.as_deref(), Some("The Example Band"));
        let cue = std::fs::read_to_string(rep.folder.join("The Example Band - 1987-11-20 Old Hall.cue")).unwrap();
        let want = "FILE \"00 Hidden track.wav\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"Opening\"\n    PERFORMER \"The Example Band\"\n    INDEX 00 00:00:00\nFILE \"01 Opening.wav\" WAVE\n    INDEX 01 00:00:00\n";
        assert!(cue.contains(want), "{cue}");
        assert!(cue.contains("FLAGS PRE\n"), "{cue}");
        let want = "  TRACK 03 AUDIO\n    TITLE \"Encore\"\n    PERFORMER \"The Example Band\"\n    INDEX 00 00:00:70\nFILE \"03 Encore.wav\" WAVE\n    INDEX 01 00:00:00\n";
        assert!(cue.contains(want), "{cue}");
        assert!(
            rep.log_text.contains("CD-Text:            The Example Band - 1987-11-20 Old Hall"),
            "{}",
            rep.log_text
        );
        assert!(rep.log_text.contains("pre-emphasis"), "{}", rep.log_text);
        assert!(rep.log_text.contains("Check:            verified by re-read"));
        // The cue sheet reads back with its indexes.
        let back = crate::cue::parse(&cue).unwrap();
        assert_eq!(back.tracks.len(), 3);
    }

    #[test]
    fn deemphasis_runs_on_across_tracks() {
        // Tracks ripped one by one join up to exactly the disc image: the
        // filter isn't started afresh at each track.
        let rip_with = |image: bool| {
            let mut d = SimDrive::new(&[100, 100, 100], 0);
            d.audio = tones(300);
            d.extras.control = vec![1, 1, 1];
            let dir = tempfile::tempdir().unwrap();
            let mut o = opts(dir.path(), 0);
            o.read.secure = false;
            o.deemphasize = true;
            o.image = image;
            let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
            let mut all = Vec::new();
            for t in if image { &rep.tracks[..1] } else { &rep.tracks[..] } {
                all.extend(read_all(&t.path));
            }
            all
        };
        // The whole disc through one filter.
        let src = tones(300);
        let mut floats: Vec<f32> =
            src.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        crate::dsp::Deemphasis::new(PcmFormat::CD).process(&mut floats);
        let mut whole = Vec::new();
        crate::dsp::Quantizer::new(PcmFormat::CD).quantize(&floats, &mut whole);
        assert!(whole != src);
        assert!(rip_with(true) == whole, "the image differs from one continuous de-emphasis");
        assert!(rip_with(false) == whole, "tracks ripped one by one differ from one continuous de-emphasis");
    }

    #[test]
    fn silent_hidden_audio_becomes_a_pregap_and_deemphasis_is_offered() {
        let mut d = with_hidden(30, &[60, 60]);
        d.audio[..30 * SECTOR].fill(0);
        d.extras.control = vec![1, 1];
        d.extras.pregaps = vec![30, 0];
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(dir.path(), 0);
        o.deemphasize = true;
        let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
        assert_eq!(rep.tracks.len(), 2);
        let cue = std::fs::read_to_string(
            rep.folder.join(format!("{}.cue", rep.folder.file_name().unwrap().to_string_lossy())),
        )
        .unwrap();
        assert!(cue.contains("    PREGAP 00:00:30\n"), "{cue}");
        assert!(!cue.contains("FLAGS PRE"), "{cue}");
        let t = &rep.tracks[0];
        assert!(t.deemphasized);
        let raw = &d.audio[30 * SECTOR..90 * SECTOR];
        assert_eq!(t.crc32, crc32fast::hash(raw));
        assert_ne!(read_all(&t.path), raw);
        assert!(rep.log_text.contains("it was removed"));
    }

    #[test]
    fn gaps_tell_how_the_disc_was_burned() {
        assert!(gap_kind(&[Some(0), Some(0), Some(0)]).contains("disc-at-once"));
        assert!(gap_kind(&[Some(0), Some(150), Some(150)]).contains("TAO"));
        assert!(gap_kind(&[Some(0), Some(150), Some(20)]).contains("as listed"));
        assert!(gap_kind(&[Some(0), None, None]).contains("not known"));
    }

    #[test]
    fn demo_disc_cue_is_read() {
        let mut x = DiscExtras { control: vec![0; 3], pregaps: vec![0; 3], ..Default::default() };
        demo_cue(
            "MEDIUM CD-RW\nTITLE \"Show\"\nPERFORMER \"Band\"\nTRACK 02 AUDIO\n  TITLE \"Two\"\n  FLAGS PRE\n  PREGAP 00:02:00\n",
            &mut x,
            3,
        );
        assert_eq!(x.control, vec![0, 1, 0]);
        assert_eq!(x.pregaps, vec![0, 150, 0]);
        assert_eq!(details::parse_atip(x.atip.as_deref()), details::Medium::CdRw);
        let t = details::parse_cd_text(x.cd_text.as_ref().unwrap()).unwrap();
        assert_eq!((t.album(), t.performer(), t.title(2)), (Some("Show"), Some("Band"), Some("Two")));
    }

    #[test]
    fn cd_rw_is_read_slowly_and_re_read_more() {
        let mut d = SimDrive::new(&[60, 60], 0);
        d.extras.atip = Some(vec![0, 26, 0, 0, 0x80, 0, 0x40, 0]);
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), 0), &mut |_| {}, &|| false).unwrap();
        assert_eq!(d.speeds, vec![CD_RW_SPEED * KBPS_1X, MAX_SPEED]);
        assert!(rep.log_text.contains("Disc:               CD-RW"), "{}", rep.log_text);
        assert!(rep.log_text.contains("4x (slower for CD-RW)"), "{}", rep.log_text);
        assert!(rep.log_text.contains("up to 40 re-reads"), "{}", rep.log_text);
        // A CD-R at the speed asked for.
        let mut d = SimDrive::new(&[60], 0);
        d.extras.atip = Some(vec![0, 26, 0, 0, 0x80, 0, 0, 0]);
        let mut o = opts(dir.path(), 0);
        o.speed = Some(8);
        let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
        assert_eq!(d.speeds, vec![8 * KBPS_1X, MAX_SPEED]);
        assert!(rep.log_text.contains("Disc:               CD-R\n"), "{}", rep.log_text);
    }

    #[test]
    fn a_drive_that_cant_overread_leaves_the_last_samples_silent() {
        let mut d = SimDrive::new(&[100, 90], 30);
        d.no_overread = true;
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), 30), &mut |_| {}, &|| false).unwrap();
        let truth = SimDrive::new(&[100, 90], 0).audio;
        let got = read_all(&rep.tracks[1].path);
        let s = 100 * SECTOR;
        assert_eq!(&got[..got.len() - 30 * 4], &truth[s..truth.len() - 30 * 4]);
        assert!(got[got.len() - 30 * 4..].iter().all(|&b| b == 0));
        assert!(rep
            .log_text
            .contains("the last 30 samples of the disc lie in the lead-out, which this drive can't read"));
        // A negative offset can't reach before the disc's start at all.
        let mut d = SimDrive::new(&[100, 90], -12);
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), -12), &mut |_| {}, &|| false).unwrap();
        assert!(rep.log_text.contains("the first 12 samples of the disc lie in the lead-in"), "{}", rep.log_text);
    }

    #[test]
    fn test_and_copy_crcs_differ_where_re_reading_corrected_the_first_pass() {
        let mut d = SimDrive::new(&[80, 80], 0);
        d.has_c2 = true;
        d.c2_flaky = vec![100];
        let dir = tempfile::tempdir().unwrap();
        let rep = rip(&mut d, &opts(dir.path(), 0), &mut |_| {}, &|| false).unwrap();
        assert_eq!(rep.tracks[0].test_crc, Some(rep.tracks[0].crc32));
        assert_ne!(rep.tracks[1].test_crc, Some(rep.tracks[1].crc32));
        assert_eq!(rep.tracks[1].check, Check::Verified);
        assert!(rep.log_text.contains("differs from the test"), "{}", rep.log_text);
        // Burst mode reads once: no test CRC.
        let mut d = SimDrive::new(&[80], 0);
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(dir.path(), 0);
        o.read.secure = false;
        let rep = rip(&mut d, &o, &mut |_| {}, &|| false).unwrap();
        assert_eq!(rep.tracks[0].test_crc, None);
        assert!(!rep.log_text.contains("Test CRC"));
    }

    #[test]
    fn range_crcs_pad_with_silence_past_either_end() {
        let data: Vec<u8> = (0..100u8).collect();
        let mut r = RangeCrcs::new(&[(-8, 20), (10, 30), (90, 20)]);
        r.feed(0, &data[..37]);
        r.feed(37, &data[37..]);
        let mut a = vec![0u8; 8];
        a.extend_from_slice(&data[..12]);
        let mut c = data[90..].to_vec();
        c.extend_from_slice(&[0; 10]);
        assert_eq!(r.finish(), vec![crc32fast::hash(&a), crc32fast::hash(&data[10..40]), crc32fast::hash(&c)]);
    }

    #[test]
    fn higher_error_recovery_needs_more_reads_to_agree() {
        let run = |r: Recovery| {
            let mut d = SimDrive::new(&[200], 0);
            d.flaky = vec![57];
            let dir = tempfile::tempdir().unwrap();
            let mut f = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(dir.path().join("raw"))
                .unwrap();
            let o = ReadOptions {
                cache_flush_sectors: 10,
                agree: r.agree(),
                max_rereads: r.max_rereads(),
                ..Default::default()
            };
            let rep = read_secure(&mut d, 0, 200, &mut f, &o, &[], &mut |_| {}, &|| false).unwrap();
            assert!(rep.suspicious.is_empty(), "{rep:?}");
            assert_eq!(rep.corrected, vec![57]);
            rep.rereads
        };
        let (normal, highest) = (run(Recovery::Normal), run(Recovery::Highest));
        assert!(highest > normal, "{normal} {highest}");
        assert_eq!(Recovery::from_agree(5), Recovery::High);
        assert_eq!(ReadOptions::default().agree, 3);
    }

    #[test]
    fn drive_test_reports_accurate_stream_c2_and_overread() {
        let mut d = SimDrive::new(&[400, 300], 6);
        d.has_c2 = true;
        let o = ReadOptions { cache_flush_sectors: 30, ..Default::default() };
        let t = test_drive(&mut d, &o).unwrap();
        assert!(t.c2);
        assert_eq!(t.accurate_stream, Some(true));
        assert_eq!(t.overread, Some(true));
        assert!(t.caches.is_some());
        assert_eq!(t.lines().len(), 5);
        let mut d = SimDrive::new(&[400, 300], 6);
        d.jitter = true;
        d.no_overread = true;
        let t = test_drive(&mut d, &o).unwrap();
        assert!(!t.c2);
        assert_eq!(t.accurate_stream, Some(false));
        assert_eq!(t.overread, Some(false));
    }

    #[test]
    fn cache_is_told_by_quick_re_reads() {
        let ms = Duration::from_millis;
        assert_eq!(looks_cached(&[]), None);
        assert_eq!(looks_cached(&[(ms(40), ms(1)), (ms(40), ms(2)), (ms(40), ms(30))]), Some(true));
        assert_eq!(looks_cached(&[(ms(40), ms(60)), (ms(40), ms(50)), (ms(40), ms(1))]), Some(false));
    }

    #[test]
    fn offset_is_found_from_a_reference_rip() {
        let truth = SimDrive::new(&[300, 250, 200], 0).audio;
        let toc = Toc::from_track_lengths(&[300, 250, 200]).unwrap();
        let track = |i: usize| {
            let s = (toc.tracks[i].start - LEAD_IN) as usize * SECTOR;
            truth[s..s + toc.track_sectors(i) as usize * SECTOR].to_vec()
        };
        for off in [30i64, -12, 667, -1164, 0] {
            let mut d = SimDrive::new(&[300, 250, 200], off);
            let m = find_offset(&mut d, &track(1)).unwrap();
            assert_eq!(m, OffsetMatch { offset: off as i32, track: 2 });
        }
        let mut d = SimDrive::new(&[300, 250, 200], 6);
        assert!(find_offset(&mut d, &track(1)[..SECTOR * 10]).unwrap_err().to_string().contains("as long as"));
        let mut other = track(2);
        other.iter_mut().for_each(|b| *b = b.wrapping_add(1));
        assert!(find_offset(&mut d, &other).unwrap_err().to_string().contains("doesn't match"));
        assert!(find_offset(&mut d, &vec![0u8; 200 * SECTOR]).is_err());
    }

    #[test]
    fn log_checksum_shows_edits() {
        let log = sign_log("TaperBench rip log\n\nTrack  1\n  Copy CRC: 1234ABCD\n");
        assert_eq!(check_log(&log), LogCheck::Unchanged);
        assert_eq!(check_log(&log.replace('\n', "\r\n")), LogCheck::Unchanged);
        assert_eq!(check_log(&log.replace("1234ABCD", "1234ABCE")), LogCheck::Changed);
        assert_eq!(check_log("TaperBench rip log\n"), LogCheck::NoChecksum);
    }
}
