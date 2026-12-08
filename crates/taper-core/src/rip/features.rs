//! What a drive can do, and finding its read offset: EAC's drive feature
//! test and offset detection, without any online database.
//!
//! - [`test_drive`] checks a drive with any disc in it: whether it returns
//!   C2 error pointers, reads with "accurate stream" (every read of a spot
//!   starts at the same sample), keeps audio in a cache (so re-reads must
//!   read elsewhere first, as [`super::read_secure`] always does), and can
//!   read into the lead-out (overread).
//! - [`find_offset`] finds a drive's read offset from a *reference rip*:
//!   a track of the disc in the drive that was already ripped bit for bit
//!   with the right offset (by TaperTools on a drive whose offset is known,
//!   or by EAC or XLD). The disc's audio is lined up with the reference
//!   to the sample, and the shift is the offset.

use std::time::{Duration, Instant};

use super::{flush_cache, Drive, ReadOptions, CHUNK, SAMPLES_PER_SECTOR, SECTOR};
use crate::disc::{Toc, LEAD_IN};
use crate::error::{Error, Result};

/// The largest read offset looked for, in samples either way (5 sectors;
/// published drive offsets are all well inside it).
pub const MAX_OFFSET: i32 = 2940;

/// The audio part of the disc as sectors from 0: the first audio track's
/// start, the end of the audio, and the longest audio track's start and length.
fn audio_span(toc: &Toc) -> Option<(u32, u32, u32, u32)> {
    let end = toc.audio_leadout().saturating_sub(LEAD_IN);
    let first = toc.tracks.iter().find(|t| t.audio)?.start - LEAD_IN;
    let (i, t) = toc.tracks.iter().enumerate().filter(|(_, t)| t.audio).max_by_key(|(i, _)| toc.track_sectors(*i))?;
    Some((first, end, t.start - LEAD_IN, toc.track_sectors(i)))
}

/// Whether the drive reads with "accurate stream": a stretch read starting
/// one sector later gives the same audio, sample for sample. `trials`
/// spots of the disc's longest track are checked, with `flush` sectors read
/// elsewhere in between so the second read can't come from the drive's
/// cache. `None`: the disc is too short, or a read failed.
pub fn accurate_stream(drive: &mut dyn Drive, toc: &Toc, trials: u32, flush: u32) -> Option<bool> {
    let (first, end, start, len) = audio_span(toc)?;
    if len < 4 * CHUNK {
        return None;
    }
    let mut a = vec![0u8; CHUNK as usize * SECTOR];
    let mut b = a.clone();
    for i in 0..trials {
        let p = start + len / (trials + 1) * (i + 1) - CHUNK;
        drive.read_audio(p, &mut a).ok()?;
        flush_cache(drive, p, first, end, flush);
        drive.read_audio(p + 1, &mut b).ok()?;
        if a[SECTOR..] != b[..b.len() - SECTOR] {
            return Some(false);
        }
    }
    Some(true)
}

/// Whether re-read timings say the drive answers from a cache: for each
/// trial, how long a read took and how long reading the same sectors again
/// at once took. A drive without a cache has to wait for the disc to come
/// round again, so a re-read is no quicker; one with a cache answers a
/// re-read several times faster. `None` with no trials.
pub fn looks_cached(trials: &[(Duration, Duration)]) -> Option<bool> {
    if trials.is_empty() {
        return None;
    }
    let fast = trials.iter().filter(|(first, again)| *again * 4 < *first).count();
    Some(fast * 2 > trials.len())
}

/// What [`test_drive`] found. `None` where the test couldn't tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveTest {
    /// Vendor and model.
    pub name: String,
    /// It returns C2 error pointers.
    pub c2: bool,
    /// It reads with accurate stream.
    pub accurate_stream: Option<bool>,
    /// It keeps audio in a cache.
    pub caches: Option<bool>,
    /// It reads into the lead-out.
    pub overread: Option<bool>,
}

impl DriveTest {
    /// The results as lines for people.
    pub fn lines(&self) -> Vec<String> {
        let yn = |v: Option<bool>, yes: &str, no: &str| match v {
            Some(true) => yes.to_string(),
            Some(false) => no.to_string(),
            None => "couldn't tell with this disc".to_string(),
        };
        vec![
            format!("Drive:             {}", self.name),
            format!(
                "C2 error pointers: {}",
                if self.c2 { "yes: flagged sectors are re-read" } else { "no: every sector is still read twice" }
            ),
            format!(
                "Accurate stream:   {}",
                yn(
                    self.accurate_stream,
                    "yes: reads line up to the sample",
                    "no: reads start a few samples off, so secure rips need many re-reads"
                )
            ),
            format!(
                "Caches audio:      {}",
                yn(
                    self.caches,
                    "yes: TaperTools reads elsewhere before every re-read so it can't answer from its cache",
                    "probably not (TaperTools defeats the cache anyway)"
                )
            ),
            format!(
                "Overread:          {}",
                yn(
                    self.overread,
                    "yes: reads into the lead-out where the offset correction needs it",
                    "no: with a positive offset the last few samples of a disc are silent"
                )
            ),
        ]
    }
}

/// Tests the drive with the disc in it: C2 pointers, accurate stream,
/// caching and overread. Any audio CD will do; it takes a minute or so.
pub fn test_drive(drive: &mut dyn Drive, opts: &ReadOptions) -> Result<DriveTest> {
    let toc = drive.read_toc()?.toc;
    let (first, end, start, len) =
        audio_span(&toc).ok_or_else(|| Error::msg("this disc has no audio tracks to test with"))?;
    let mut buf = vec![0u8; CHUNK as usize * SECTOR];
    let c2 = matches!(drive.read_audio_c2(start, &mut buf), Ok(Some(_)));
    let accurate_stream = accurate_stream(drive, &toc, 3, opts.cache_flush_sectors);
    let mut trials = Vec::new();
    if len >= 8 * CHUNK {
        for i in 0..3 {
            let p = start + len / 4 * (i + 1) - CHUNK;
            flush_cache(drive, p, first, end, opts.cache_flush_sectors);
            // Read the stretch before, so the drive is already in place.
            if drive.read_audio(p - CHUNK, &mut buf).is_err() {
                continue;
            }
            let t = Instant::now();
            let ok = drive.read_audio(p, &mut buf).is_ok();
            let once = t.elapsed();
            let t = Instant::now();
            if ok && drive.read_audio(p, &mut buf).is_ok() {
                trials.push((once, t.elapsed()));
            }
        }
    }
    let overread = (toc.audio_leadout() == toc.leadout).then(|| {
        let mut b = vec![0u8; SECTOR];
        drive.read_audio(end, &mut b).is_ok()
    });
    Ok(DriveTest { name: drive.name(), c2, accurate_stream, caches: looks_cached(&trials), overread })
}

/// What [`find_offset`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OffsetMatch {
    /// The drive's read offset correction, in samples.
    pub offset: i32,
    /// The track of the disc that matched the reference.
    pub track: u8,
}

/// Sectors of the reference compared with the disc at each spot.
const WINDOW: u32 = 8;

/// Finds the drive's read offset from `reference`: the CD audio (16-bit
/// stereo, as in a WAV's data) of one track of the disc in the drive,
/// ripped bit for bit with the right offset correction. The track is found
/// by its length; then a stretch of the reference is looked for in the
/// disc's audio up to [`MAX_OFFSET`] samples either side.
pub fn find_offset(drive: &mut dyn Drive, reference: &[u8]) -> Result<OffsetMatch> {
    let toc = drive.read_toc()?.toc;
    let end = toc.audio_leadout().saturating_sub(LEAD_IN);
    let candidates: Vec<(u8, u32, u32)> = toc
        .tracks
        .iter()
        .enumerate()
        .filter(|(i, t)| t.audio && toc.track_sectors(*i) as usize * SECTOR == reference.len())
        .map(|(i, t)| (t.number, t.start - LEAD_IN, toc.track_sectors(i)))
        .collect();
    if candidates.is_empty() {
        return Err(Error::msg(format!(
            "no track on this disc is as long as the reference ({} samples). Use a track ripped from this same \
             disc, whole and offset-corrected (gaps kept at the end of the track before them, as TaperTools and \
             EAC rip by default)",
            reference.len() / 4
        )));
    }
    let margin = (MAX_OFFSET as u32).div_ceil(SAMPLES_PER_SECTOR as u32) + 1;
    let wlen = WINDOW as usize * SECTOR;
    let mut unclear = false;
    for (number, start, len) in candidates {
        if len < WINDOW + 2 {
            continue;
        }
        for frac in [(1, 2), (1, 3), (2, 3), (1, 4), (3, 4), (1, 8), (7, 8)] {
            let m = (len - WINDOW) * frac.0 / frac.1;
            let window = &reference[m as usize * SECTOR..m as usize * SECTOR + wlen];
            // A stretch of silence or a steady tone matches anywhere.
            let mut distinct: Vec<[u8; 4]> =
                window.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).take(2000).collect();
            distinct.sort_unstable();
            distinct.dedup();
            if distinct.len() < 200 {
                continue;
            }
            let at = start + m;
            if at < margin || at + WINDOW + margin > end {
                continue;
            }
            let n = (WINDOW + 2 * margin) as usize * SECTOR;
            let (mut a, mut b) = (vec![0u8; n], vec![0u8; n]);
            if drive.read_audio(at - margin, &mut a).is_err()
                || drive.read_audio(at - margin, &mut b).is_err()
                || a != b
            {
                continue;
            }
            let base = margin as i64 * SECTOR as i64;
            let found: Vec<i32> = (-MAX_OFFSET..=MAX_OFFSET)
                .filter(|k| {
                    let p = (base + *k as i64 * 4) as usize;
                    a[p..p + wlen] == *window
                })
                .collect();
            match found[..] {
                [k] => return Ok(OffsetMatch { offset: k, track: number }),
                [] => {}
                _ => unclear = true,
            }
        }
    }
    Err(Error::msg(if unclear {
        "the reference matches the disc at more than one offset (its audio repeats): try another track".to_string()
    } else {
        format!(
            "the reference doesn't match the disc within {MAX_OFFSET} samples either way: it may be from another \
             disc, not ripped bit for bit, or the disc reads differently each time here (try a cleaner disc)"
        )
    }))
}

/// [`find_offset`] with the reference read from an audio file (any format
/// TaperTools reads; it must be CD audio).
pub fn find_offset_from_file(drive: &mut dyn Drive, reference: &std::path::Path) -> Result<OffsetMatch> {
    let mut r = crate::audio::open(reference)?;
    if !r.format().is_cd_quality() {
        return Err(Error::msg(format!(
            "{}: not CD audio (16-bit, 44.1 kHz, stereo), so it isn't a rip of a CD",
            reference.display()
        )));
    }
    let mut pcm = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        pcm.extend_from_slice(&buf[..n]);
        if pcm.len() > 800 << 20 {
            return Err(Error::msg(format!("{}: longer than any CD", reference.display())));
        }
    }
    find_offset(drive, &pcm)
}
