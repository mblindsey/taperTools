//! How a recording's files fit together: files played one after another on
//! one track (a recorder that started a new file at its size limit),
//! and tracks played side by side (separate mics or recorders).
//!
//! A *layout* is a list of tracks; each track is a list of files joined end
//! to end. The joins are exact: every sample of every part, in order,
//! nothing added or dropped.

use std::path::{Path, PathBuf};

use crate::audio::{self, PcmRead};
use crate::error::{Error, Result};
use crate::format::PcmFormat;

/// Tracks side by side, each one or more files end to end.
pub type Layout = Vec<Vec<PathBuf>>;

/// Files read one after another as one stream. All must have the same format.
pub struct ConcatReader {
    parts: Vec<Box<dyn PcmRead>>,
    fmt: PcmFormat,
    total: u64,
    /// The part being read, and bytes read from it so far.
    cur: usize,
    got: u64,
    /// Zero bytes still owed to finish a frame a short part left unfinished.
    owed: usize,
}

impl ConcatReader {
    /// Join already opened readers (with `names` for error messages).
    pub fn new(parts: Vec<Box<dyn PcmRead>>, names: &[PathBuf]) -> Result<ConcatReader> {
        let fmt = parts.first().map(|p| p.format()).ok_or_else(|| Error::msg("no files to join"))?;
        for (i, p) in parts.iter().enumerate().skip(1) {
            if p.format() != fmt {
                let name = names.get(i).map(|n| n.display().to_string()).unwrap_or_else(|| format!("part {}", i + 1));
                let first = names.first().map(|n| n.display().to_string()).unwrap_or_else(|| "the first part".into());
                return Err(Error::msg(format!(
                    "{name} is {} but {first} is {}; files joined end to end must have the same format",
                    p.format(),
                    fmt
                )));
            }
        }
        let align = fmt.block_align() as u64;
        // Each part is counted in whole frames, as it is read.
        let total = parts.iter().map(|p| p.data_len().div_ceil(align) * align).sum();
        Ok(ConcatReader { parts, fmt, total, cur: 0, got: 0, owed: 0 })
    }
}

impl PcmRead for ConcatReader {
    fn format(&self) -> PcmFormat {
        self.fmt
    }

    fn data_len(&self) -> u64 {
        self.total
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.owed > 0 {
                let n = self.owed.min(buf.len());
                buf[..n].fill(0);
                self.owed -= n;
                return Ok(n);
            }
            let Some(part) = self.parts.get_mut(self.cur) else { return Ok(0) };
            let n = part.read(buf)?;
            if n > 0 {
                self.got += n as u64;
                return Ok(n);
            }
            // This part is done. A cut-off last frame is filled with silence
            // so the next part's samples stay on their own channels.
            let align = self.fmt.block_align() as u64;
            self.owed = ((align - self.got % align) % align) as usize;
            self.cur += 1;
            self.got = 0;
        }
    }
}

/// Open `paths` as one stream, end to end, keeping only `channels`
/// (0-based) of each when given.
pub fn open_parts(paths: &[PathBuf], channels: Option<&[usize]>) -> Result<Box<dyn PcmRead>> {
    let mut parts = Vec::new();
    for p in paths {
        parts.push(crate::polywav::open_channels(p, channels)?);
    }
    if parts.len() == 1 {
        return Ok(parts.pop().unwrap());
    }
    Ok(Box::new(ConcatReader::new(parts, paths)?))
}

/// Total frames of each track of a layout (files end to end).
pub fn track_frames(layout: &[Vec<PathBuf>]) -> Result<Vec<u64>> {
    layout
        .iter()
        .map(|t| {
            let mut frames = 0;
            for p in t {
                let r = audio::open(p)?;
                let align = r.format().block_align() as u64;
                frames += r.data_len().div_ceil(align);
            }
            Ok(frames)
        })
        .collect()
}

/// Where each file starts on its track, in frames, after the first.
pub fn part_starts(track: &[PathBuf]) -> Result<Vec<u64>> {
    let mut at = 0;
    let mut out = Vec::new();
    for (i, p) in track.iter().enumerate() {
        let r = audio::open(p)?;
        let align = r.format().block_align() as u64;
        if i > 0 {
            out.push(at);
        }
        at += r.data_len().div_ceil(align);
    }
    Ok(out)
}

/// The file sizes recorders split at, as their manuals give them (see the
/// guide's Recorders appendix): 4 GB (FAT32 and plain WAV can't pass 4 GiB;
/// Sony PCM-A10/D10, Marantz PMD661, MixPre II, Portacapture, FR-AV2), 2 GB
/// (most handhelds), 1.5 GB (Tascam HD-P2's default), 1 GB (Korg MR), 640 MB
/// and 512 MB (Zoom F8, Sound Devices 7-series), and the smaller sizes Tascam's
/// handhelds let you pick (64 MB to 256 MB). Manuals
/// say "2 GB" without saying 2,000,000,000 or 2 GiB, so both are covered.
const SPLIT_SIZES_MB: [u64; 9] = [64, 128, 256, 512, 640, 1024, 1536, 2048, 4096];

/// Split sizes below this (in MB) are only trusted when the file names
/// agree ([`numbered_parts`]): songs already cut into tracks often end near
/// 64, 128 or 256 MB (a 24/48 stereo song of 3:36 to 3:53 is about 64 MB),
/// while hardly any song file reaches 1 GB.
const NAMES_NEEDED_BELOW_MB: u64 = 1024;

/// How far under a split size (decimal, of the smaller reading) a file may
/// stop and still count as stopped there, in percent: recorders stop a little
/// short, by up to a write block or so.
const NEAR_LIMIT_PERCENT: u64 = 3;

/// The split size (in MB) a file this big (bytes on disk) stopped just
/// under, if any.
fn limit_hit(size: u64) -> Option<u64> {
    SPLIT_SIZES_MB.into_iter().find(|&mb| {
        let binary = mb << 20;
        let decimal = mb * 1_000_000;
        let low = decimal - decimal * NEAR_LIMIT_PERCENT / 100;
        (low..=binary).contains(&size)
    })
}

/// Whether a file this big (bytes on disk) stopped at a file size limit.
///
/// Only a guess: a file that happens to end just under one of these sizes
/// looks the same, some recorders split at a size of their own, and some stop
/// recording at the limit, so the Files tab shows what it found and lets the
/// user choose otherwise. Below 1 GB, [`group_parts`] also wants the names
/// to look like one recorder's numbered parts.
pub fn stopped_at_limit(size: u64) -> bool {
    limit_hit(size).is_some()
}

/// Whether `next` is named like the part a recorder wrote after `first`:
/// the same name with a part number added (`T01.WAV`, `T01_1.WAV`), or with
/// its number one higher (`DR0000_0001.WAV`, `DR0000_0002.WAV`). Track
/// names don't count: `gd77-05-08d1t01` and `t02`, `Track 01` and `Track
/// 02`, or two names that differ in more than a number (`01 Bertha`, `02
/// Greatest Story`).
pub fn numbered_parts(first: &Path, next: &Path) -> bool {
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().to_lowercase());
    let (Some(a), Some(b)) = (stem(first), stem(next)) else { return false };
    if a.starts_with("track") {
        return false;
    }
    // A part number added: `take` then `take_1`, `take-0001`, `take 2`.
    if let Some(rest) = b.strip_prefix(a.as_str()) {
        let mut chars = rest.chars();
        let sep = chars.next();
        let digits = chars.as_str();
        return matches!(sep, Some('_' | '-' | ' ' | '.'))
            && !digits.is_empty()
            && digits.bytes().all(|c| c.is_ascii_digit());
    }
    // The same name around one run of digits, one higher in `next`.
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let pre = ab.iter().zip(bb).take_while(|(x, y)| x == y).count();
    // Start the number at the first digit of its run.
    let pre = (0..=pre).rev().find(|&i| i == 0 || !ab[i - 1].is_ascii_digit()).unwrap_or(0);
    let run = |s: &[u8]| s[pre..].iter().take_while(|c| c.is_ascii_digit()).count();
    let (ra, rb) = (run(ab), run(bb));
    if ra == 0 || rb == 0 || ab[pre + ra..] != bb[pre + rb..] {
        return false;
    }
    // etree track numbers: `d1t01`, `gd77-05-08t01`.
    if pre >= 1 && ab[pre - 1] == b't' && (pre == 1 || !ab[pre - 2].is_ascii_alphabetic()) {
        return false;
    }
    let num = |s: &[u8], n: usize| std::str::from_utf8(&s[pre..pre + n]).ok()?.parse::<u64>().ok();
    matches!((num(ab, ra), num(bb, rb)), (Some(x), Some(y)) if y == x + 1)
}

/// Group files (in the order given) into recordings: a file that stopped
/// just under a recorder split size ([`stopped_at_limit`]) is joined with
/// the file after it when that one is in the same folder and has the same
/// format, and, for the sizes under 1 GB, is named as the recorder's next
/// part ([`numbered_parts`]). Everything else stands alone. Files that can't be read stand alone too.
pub fn group_parts(files: &[PathBuf]) -> Layout {
    group_parts_by(files, |f| {
        let fmt = audio::open(f).ok()?.format();
        Some((fmt, std::fs::metadata(f).map(|m| m.len()).unwrap_or(0)))
    })
}

/// [`group_parts`] with each file's sample format and size on disk from
/// `details` (`None` when it isn't audio TaperBench reads), for callers that
/// already know them and should not open the files again.
pub fn group_parts_by(files: &[PathBuf], details: impl Fn(&Path) -> Option<(PcmFormat, u64)>) -> Layout {
    let mut out: Layout = Vec::new();
    let mut prev: Option<(PathBuf, PcmFormat, Option<u64>)> = None;
    for f in files {
        let d = details(f);
        let fmt = d.map(|(fmt, _)| fmt);
        let hit = d.and_then(|(_, size)| limit_hit(size));
        let joins = match (&prev, fmt) {
            (Some((pp, pf, Some(mb))), Some(fmt)) => {
                *pf == fmt && pp.parent() == f.parent() && (*mb >= NAMES_NEEDED_BELOW_MB || numbered_parts(pp, f))
            }
            _ => false,
        };
        match out.last_mut() {
            Some(last) if joins => last.push(f.clone()),
            _ => out.push(vec![f.clone()]),
        }
        prev = fmt.map(|fmt| (f.clone(), fmt, hit));
    }
    out
}

/// Short text for a track of a layout: its file names joined with " + ".
pub fn describe_track(track: &[PathBuf]) -> String {
    track.iter().map(|p| file_name(p)).collect::<Vec<_>>().join(" + ")
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem {
        fmt: PcmFormat,
        data: Vec<u8>,
        pos: usize,
    }

    impl PcmRead for Mem {
        fn format(&self) -> PcmFormat {
            self.fmt
        }
        fn data_len(&self) -> u64 {
            self.data.len() as u64
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
            // Small reads, to cross part boundaries mid-buffer.
            let n = buf.len().min(self.data.len() - self.pos).min(5);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    fn fmt() -> PcmFormat {
        PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 16, float: false }
    }

    fn mem(data: Vec<u8>) -> Box<dyn PcmRead> {
        Box::new(Mem { fmt: fmt(), data, pos: 0 })
    }

    #[test]
    fn parts_join_byte_for_byte() {
        let a: Vec<u8> = (0..40u8).collect();
        let b: Vec<u8> = (40..100u8).collect();
        let mut r = ConcatReader::new(vec![mem(a), mem(b)], &[]).unwrap();
        assert_eq!(r.data_len(), 100);
        let mut out = vec![0u8; 256];
        let n = audio::read_full(&mut r, &mut out).unwrap();
        assert_eq!(n, 100);
        assert_eq!(out[..100], (0..100u8).collect::<Vec<_>>()[..]);
    }

    #[test]
    fn a_cut_off_frame_is_filled_with_silence() {
        // 6 bytes = one frame and half of the next (2 ch x 16 bit = 4 bytes a frame).
        let mut r = ConcatReader::new(vec![mem(vec![1; 6]), mem(vec![2; 4])], &[]).unwrap();
        assert_eq!(r.data_len(), 12);
        let mut out = vec![9u8; 32];
        let n = audio::read_full(&mut r, &mut out).unwrap();
        assert_eq!(&out[..n], &[1, 1, 1, 1, 1, 1, 0, 0, 2, 2, 2, 2]);
    }

    #[test]
    fn formats_must_match() {
        let other = Box::new(Mem { fmt: PcmFormat { bits_per_sample: 24, ..fmt() }, data: vec![], pos: 0 });
        assert!(ConcatReader::new(vec![mem(vec![]), other], &[]).is_err());
    }

    #[test]
    fn file_size_limits() {
        // 2 GiB and 4 GiB, as before.
        assert!(stopped_at_limit((2u64 << 30) - 1000));
        assert!(stopped_at_limit((4u64 << 30) - (40 << 20)));
        // "2 GB" read as 2,000,000,000.
        assert!(stopped_at_limit(1_999_900_000));
        // Tascam HD-P2's default 1.5 GB, Korg MR's 1 GB, a Tascam handheld set to 128 MB.
        assert!(stopped_at_limit((1536u64 << 20) - 4096));
        assert!(stopped_at_limit(1_000_000_000 - 65536));
        assert!(stopped_at_limit((128u64 << 20) - 512));
        // Past a size, or well short of one: not a split.
        assert!(!stopped_at_limit((2u64 << 30) + 1));
        assert!(!stopped_at_limit((1u64 << 30) + 1));
        assert!(!stopped_at_limit(1_800_000_000));
        assert!(!stopped_at_limit(100_000_000));
        assert!(!stopped_at_limit(10_000));
    }

    #[test]
    fn recorder_part_names() {
        let yes = |a: &str, b: &str| numbered_parts(Path::new(a), Path::new(b));
        // A part number added, or the take number one higher.
        assert!(yes("/c/T01.WAV", "/c/T01_1.WAV"));
        assert!(yes("/c/ZOOM0001.WAV", "/c/ZOOM0001-0001.WAV"));
        assert!(yes("/c/DR0000_0001.wav", "/c/DR0000_0002.wav"));
        assert!(yes("/c/DR0000_0009.wav", "/c/DR0000_0010.wav"));
        assert!(yes("/c/ZOOM0004_LR.WAV", "/c/ZOOM0005_LR.WAV"));
        // Track names, a gap in the numbers, or names that differ in more.
        assert!(!yes("/c/gd77-05-08d1t01.wav", "/c/gd77-05-08d1t02.wav"));
        assert!(!yes("/c/gd77-05-08t01.wav", "/c/gd77-05-08t02.wav"));
        assert!(!yes("/c/Track 01.wav", "/c/Track 02.wav"));
        assert!(!yes("/c/01 Bertha.wav", "/c/02 Greatest Story.wav"));
        assert!(!yes("/c/DR0000_0001.wav", "/c/DR0000_0003.wav"));
        assert!(!yes("/c/take.wav", "/c/taken.wav"));
    }

    #[test]
    fn small_split_sizes_need_part_names() {
        let near_64mb = (64u64 << 20) - 4096;
        let near_2gb = (2u64 << 30) - 4096;
        let group = |names: &[&str], size: u64| {
            let files: Vec<PathBuf> = names.iter().map(|n| PathBuf::from(format!("/c/{n}"))).collect();
            group_parts_by(&files, |_| Some((fmt(), size))).into_iter().map(|g| g.len()).collect::<Vec<_>>()
        };
        // Songs already cut into tracks that happen to end near 64 MB stay apart.
        assert_eq!(group(&["d1t01.wav", "d1t02.wav"], near_64mb), [1, 1]);
        // A Tascam set to 64 MB: its numbered parts join.
        assert_eq!(group(&["DR0000_0001.wav", "DR0000_0002.wav"], near_64mb), [2]);
        // At 2 GB, names don't matter.
        assert_eq!(group(&["d1t01.wav", "d1t02.wav"], near_2gb), [2]);
    }
}
