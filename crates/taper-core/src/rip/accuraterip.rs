//! AccurateRip: checksums of a ripped track, the database of other
//! people's checksums for the same disc, and finding a drive's read
//! offset from them.
//!
//! The database (run by Illustrate, the makers of dBpoweramp) holds, for
//! each disc, the checksums that rippers submitted for every track. A rip
//! whose checksum matches entries others submitted is very likely perfect:
//! the "confidence" is how many rips agree. Discs are found by the IDs in
//! [`crate::disc::Toc::accuraterip_ids`].

use crate::disc::Toc;
use crate::error::{Error, Result};
use crate::online::{agent, net_err};

/// Samples (stereo frames) per CD sector.
pub const SAMPLES_PER_SECTOR: usize = 588;

/// AccurateRip leaves out the first and last five sectors of the disc
/// (all but one sample of them at the start), where read offsets differ.
const SKIP: usize = 5 * SAMPLES_PER_SECTOR;

/// Largest read offset AccurateRip deals with, in samples.
pub const MAX_OFFSET: i32 = 2940;

/// A track's two AccurateRip checksums.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checksums {
    pub v1: u32,
    pub v2: u32,
}

/// Reads CD audio bytes (16-bit stereo, little-endian) as AccurateRip's
/// 32-bit samples: left in the low half, right in the high half.
pub fn samples(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
}

/// The checksums of one track's audio. `first` and `last` say whether it
/// is the disc's first or last audio track, whose outer five sectors don't
/// count.
pub fn checksums(audio: &[u8], first: bool, last: bool) -> Checksums {
    let mut c = Checksummer::new(audio.len() as u64 / 4, first, last);
    c.add(audio);
    c.result()
}

/// [`checksums`] a piece at a time, for tracks too long to hold in memory.
#[derive(Clone, Debug)]
pub struct Checksummer {
    i: u64,
    start: u64,
    end: u64,
    sums: Checksums,
    /// Bytes of a sample split between two pieces.
    carry: Vec<u8>,
}

impl Checksummer {
    /// For a track of `samples` samples (see [`checksums`] for `first` and `last`).
    pub fn new(samples: u64, first: bool, last: bool) -> Checksummer {
        Checksummer {
            i: 0,
            start: if first { SKIP as u64 - 1 } else { 0 },
            end: if last { samples.saturating_sub(SKIP as u64) } else { samples },
            sums: Checksums::default(),
            carry: Vec::new(),
        }
    }

    pub fn add(&mut self, mut bytes: &[u8]) {
        if !self.carry.is_empty() {
            let need = 4 - self.carry.len();
            let take = need.min(bytes.len());
            self.carry.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.carry.len() < 4 {
                return;
            }
            let c = std::mem::take(&mut self.carry);
            self.sample(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        }
        let whole = bytes.len() / 4 * 4;
        for s in samples(&bytes[..whole]) {
            self.sample(s);
        }
        self.carry.extend_from_slice(&bytes[whole..]);
    }

    fn sample(&mut self, s: u32) {
        if self.i >= self.start && self.i < self.end {
            let m = (self.i + 1) as u32;
            self.sums.v1 = self.sums.v1.wrapping_add(m.wrapping_mul(s));
            let p = s as u64 * m as u64;
            self.sums.v2 = self.sums.v2.wrapping_add((p & 0xFFFF_FFFF) as u32).wrapping_add((p >> 32) as u32);
        }
        self.i += 1;
    }

    pub fn result(&self) -> Checksums {
        self.sums
    }
}

/// One submission set for a disc: the checksum and confidence of each track.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Per track: (confidence, checksum).
    pub tracks: Vec<(u8, u32)>,
}

/// Reads a `dBAR-...bin` file: blocks of a 13-byte disc header (track
/// count, the two AccurateRip IDs, the freedb ID) and 9 bytes per track
/// (confidence, checksum, a checksum of frame 450 we don't use). Blocks for
/// another disc are skipped.
pub fn parse_dbar(bin: &[u8], toc: &Toc) -> Result<Vec<Entry>> {
    let count = toc.audio_tracks().count();
    let (id1, id2) = toc.accuraterip_ids();
    let block = 13 + 9 * count;
    let mut out = Vec::new();
    let mut rest = bin;
    while rest.len() >= 13 {
        let n = rest[0] as usize;
        let len = 13 + 9 * n;
        if n == 0 || rest.len() < len {
            break;
        }
        let le = |o: usize| u32::from_le_bytes([rest[o], rest[o + 1], rest[o + 2], rest[o + 3]]);
        if len == block && le(1) == id1 && le(5) == id2 {
            let tracks = (0..n).map(|t| (rest[13 + 9 * t], le(13 + 9 * t + 1))).collect();
            out.push(Entry { tracks });
        }
        rest = &rest[len..];
    }
    if out.is_empty() && !bin.is_empty() {
        return Err(Error::msg("AccurateRip's answer is for another disc"));
    }
    Ok(out)
}

/// Fetches the disc's entries. `Ok(empty)` when the disc isn't in the
/// database yet.
pub fn fetch(toc: &Toc) -> Result<Vec<Entry>> {
    let url = toc.accuraterip_url();
    match agent().get(&url).call() {
        Ok(mut r) => {
            let bin = r.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| net_err("AccurateRip", e))?;
            parse_dbar(&bin, toc)
        }
        Err(ureq::Error::StatusCode(404)) => Ok(Vec::new()),
        Err(e) => Err(net_err("AccurateRip", e)),
    }
}

/// How a track compares with the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Matches: how many submissions agree (summed over matching entries),
    /// and which checksum version matched.
    Accurate { confidence: u32, v2: bool },
    /// The disc is in the database but this track matches no entry; the
    /// number of submissions there are for it.
    NoMatch { submissions: u32 },
    /// The disc isn't in the database.
    NotInDatabase,
}

/// Compares track `index` (0-based among audio tracks) with the entries.
pub fn verdict(entries: &[Entry], index: usize, sums: Checksums) -> Verdict {
    if entries.is_empty() {
        return Verdict::NotInDatabase;
    }
    let (mut c1, mut c2, mut all) = (0u32, 0u32, 0u32);
    for e in entries {
        let Some(&(conf, crc)) = e.tracks.get(index) else { continue };
        all += conf as u32;
        if crc != 0 && crc == sums.v1 {
            c1 += conf as u32;
        }
        if crc != 0 && crc == sums.v2 {
            c2 += conf as u32;
        }
    }
    match (c1, c2) {
        (0, 0) => Verdict::NoMatch { submissions: all },
        _ if c2 >= c1 => Verdict::Accurate { confidence: c2, v2: true },
        _ => Verdict::Accurate { confidence: c1, v2: false },
    }
}

/// Finds read offsets at which a track matches the database. `audio` is
/// the track's audio read with `margin` extra samples on each side
/// (at least [`MAX_OFFSET`]), from a drive with no offset correction, and
/// `index` its place among the audio tracks (it must be neither the
/// first nor the last, whose checksums leave samples out).
///
/// Returns (read offset correction in samples, confidence) for each
/// correction that matches, best first. A correction of +667 means the
/// track's audio starts 667 samples later in what the drive returned (the
/// drive delivers it late), so samples are taken 667 further on. The v1 checksum is slid one sample at a time, so all 5,881
/// offsets cost about two passes over the track.
pub fn find_offsets(audio: &[u8], margin: usize, entries: &[Entry], index: usize) -> Vec<(i32, u32)> {
    let s: Vec<u32> = samples(audio).collect();
    let max = MAX_OFFSET as usize;
    if margin < max || s.len() < 2 * margin + 1 {
        return Vec::new();
    }
    let n = s.len() - 2 * margin;
    let mut wanted: Vec<(u32, u32)> = Vec::new();
    for e in entries {
        if let Some(&(conf, crc)) = e.tracks.get(index) {
            if crc != 0 {
                wanted.push((crc, conf as u32));
            }
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    // Window starting at sample `b`: v1 = sum (j+1) * s[b+j], t = sum s[b+j].
    let b0 = margin - max;
    let (mut v1, mut t) = (0u32, 0u32);
    for j in 0..n {
        v1 = v1.wrapping_add((j as u32 + 1).wrapping_mul(s[b0 + j]));
        t = t.wrapping_add(s[b0 + j]);
    }
    let mut found: Vec<(i32, u32)> = Vec::new();
    for k in 0..=2 * max {
        let b = b0 + k;
        let conf: u32 = wanted.iter().filter(|w| w.0 == v1).map(|w| w.1).sum();
        if conf > 0 {
            // The audio starts `k - max` samples later than where it
            // should: that's the correction.
            found.push((k as i32 - MAX_OFFSET, conf));
        }
        if k < 2 * max {
            // Slide the window one sample on.
            v1 = v1.wrapping_sub(t).wrapping_add((n as u32).wrapping_mul(s[b + n]));
            t = t.wrapping_sub(s[b]).wrapping_add(s[b + n]);
        }
    }
    found.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.abs().cmp(&b.0.abs())));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::TocTrack;

    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed;
        (0..n * 4)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    /// The straightforward formula, for comparison.
    fn slow_v1(s: &[u32]) -> u32 {
        s.iter().enumerate().fold(0u32, |a, (i, &x)| a.wrapping_add((i as u32 + 1).wrapping_mul(x)))
    }

    #[test]
    fn checksums_follow_the_definition() {
        // Four samples: 1, 2, 3, 0xFFFFFFFF.
        let mut b = Vec::new();
        for s in [1u32, 2, 3, 0xFFFF_FFFF] {
            b.extend(s.to_le_bytes());
        }
        let c = checksums(&b, false, false);
        assert_eq!(c.v1, 1u32.wrapping_add(4).wrapping_add(9).wrapping_add(4u32.wrapping_mul(0xFFFF_FFFF)));
        // v2 adds the high half of each product: 4 * 0xFFFFFFFF = 3 << 32 | 0xFFFFFFFC.
        assert_eq!(c.v2, (1u32 + 4 + 9).wrapping_add(0xFFFF_FFFC).wrapping_add(3));
        // The first track skips its first 2939 samples, the last its last 2940.
        let audio = noise(10_000, 7);
        let s: Vec<u32> = samples(&audio).collect();
        let first = checksums(&audio, true, false).v1;
        let expect =
            s.iter().enumerate().skip(2939).fold(0u32, |a, (i, &x)| a.wrapping_add((i as u32 + 1).wrapping_mul(x)));
        assert_eq!(first, expect);
        let last = checksums(&audio, false, true).v1;
        assert_eq!(last, slow_v1(&s[..10_000 - 2940]));
        // Fed in odd-sized pieces, the result is the same.
        let mut c = Checksummer::new(10_000, true, false);
        for piece in audio.chunks(4097) {
            c.add(piece);
        }
        assert_eq!(c.result().v1, first);
    }

    fn toc() -> Toc {
        Toc {
            tracks: (0..3).map(|i| TocTrack { number: i + 1, start: 150 + i as u32 * 1000, audio: true }).collect(),
            leadout: 3150,
        }
    }

    fn dbar(toc: &Toc, sets: &[&[(u8, u32)]]) -> Vec<u8> {
        let (id1, id2) = toc.accuraterip_ids();
        let mut b = Vec::new();
        for set in sets {
            b.push(set.len() as u8);
            b.extend(id1.to_le_bytes());
            b.extend(id2.to_le_bytes());
            b.extend(toc.freedb_id().to_le_bytes());
            for &(c, crc) in *set {
                b.push(c);
                b.extend(crc.to_le_bytes());
                b.extend([0; 4]);
            }
        }
        b
    }

    #[test]
    fn database_entries_and_verdicts() {
        let toc = toc();
        let bin = dbar(&toc, &[&[(5, 10), (5, 20), (5, 30)], &[(2, 11), (2, 21), (2, 31)]]);
        let e = parse_dbar(&bin, &toc).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(verdict(&e, 1, Checksums { v1: 20, v2: 99 }), Verdict::Accurate { confidence: 5, v2: false });
        assert_eq!(verdict(&e, 1, Checksums { v1: 1, v2: 21 }), Verdict::Accurate { confidence: 2, v2: true });
        assert_eq!(verdict(&e, 2, Checksums { v1: 1, v2: 2 }), Verdict::NoMatch { submissions: 7 });
        assert_eq!(verdict(&[], 0, Checksums::default()), Verdict::NotInDatabase);
        // Another disc's file, and a damaged one.
        let mut other = toc.clone();
        other.leadout += 1;
        assert!(parse_dbar(&bin, &other).is_err());
        assert!(parse_dbar(&bin[..20], &toc).is_err());
    }

    #[test]
    fn finds_the_read_offset() {
        // A middle track of 20 sectors, and a drive that delivers audio 667
        // samples early, which needs a correction of -667.
        let margin = MAX_OFFSET as usize + 100;
        let track_len = 20 * SAMPLES_PER_SECTOR;
        let disc = noise(track_len + 2 * margin + 2000, 3);
        let truth = &disc[margin * 4..(margin + track_len) * 4];
        let crc = checksums(truth, false, false).v1;
        let entries = vec![Entry { tracks: vec![(1, 1), (9, crc), (1, 3)] }];
        let offset = 667usize;
        // What the drive returns for [start - margin, end + margin): shifted.
        let read = &disc[offset * 4..(offset + track_len + 2 * margin) * 4];
        let found = find_offsets(read, margin, &entries, 1);
        assert_eq!(found.first(), Some(&(-667, 9)), "{found:?}");
        // The sliding sums agree with the plain formula at every offset tried.
        let s: Vec<u32> = samples(read).collect();
        for k in [0usize, 1, 2000, 5880] {
            let b = margin - MAX_OFFSET as usize + k;
            let v = slow_v1(&s[b..b + track_len]);
            let e2 = vec![Entry { tracks: vec![(0, 0), (1, v), (0, 0)] }];
            assert!(find_offsets(read, margin, &e2, 1).iter().any(|f| f.0 == k as i32 - MAX_OFFSET));
        }
    }
}
