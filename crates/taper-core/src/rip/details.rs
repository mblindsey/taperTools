//! What a disc holds besides its audio, for archiving it faithfully:
//!
//! - **CD-Text** ([`CdText`]): album and track titles and performers that
//!   the disc itself carries, written by the CD burner or the pressing
//!   plant. Many traded CD-Rs of shows have it and nothing else, since no
//!   database knows them.
//! - **Pregaps** (index 00): the stretch before a track's start that a CD
//!   player counts down through. The table of contents only says where
//!   each track's index 01 is, so pregaps are found by reading the Q
//!   subchannel near each start ([`find_pregap`]). A pregap before track 1
//!   longer than the usual two seconds is **hidden audio** (HTOA) that a
//!   player only reaches by rewinding from track 1.
//!
//! - What the disc is: pressed, **CD-R** or **CD-RW** ([`Medium`]), from
//!   the ATIP that only recordable discs have. CD-RW reflects much less
//!   light than CD-R, so the ripper reads it more slowly and re-reads more.
//!
//! The pre-emphasis flag comes with the table of contents
//! ([`super::DriveToc::emphasized`]).
//!
//! Every part is optional: drives differ in what they can read, and the
//! ripper carries on without what isn't there ([`DiscDetails::notes`]).

use super::{Drive, DriveToc, Progress};
use crate::disc::{DiscInfo, TrackInfo, LEAD_IN};

/// Bytes of raw subchannel (P to W) that come with each sector.
pub const SUBCHANNEL: usize = 96;

/// The CRC that CD-Text packs and Q subchannel frames carry: CRC-16 CCITT
/// (polynomial 0x1021, starting at 0), stored inverted, high byte first.
fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    !crc
}

// ---------------------------------------------------------------- CD-Text

/// CD-Text from a disc (its first language block).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CdText {
    /// Titles: index 0 is the album's, then track 1, 2, ...
    pub titles: Vec<Option<String>>,
    /// Performers, in the same order.
    pub performers: Vec<Option<String>>,
    /// Songwriters, in the same order.
    pub songwriters: Vec<Option<String>>,
}

impl CdText {
    fn get(v: &[Option<String>], i: usize) -> Option<&str> {
        v.get(i).and_then(|s| s.as_deref())
    }

    /// The album's title.
    pub fn album(&self) -> Option<&str> {
        Self::get(&self.titles, 0)
    }

    /// The album's performer.
    pub fn performer(&self) -> Option<&str> {
        Self::get(&self.performers, 0)
    }

    /// Track `n`'s title (`n` from 1).
    pub fn title(&self, n: usize) -> Option<&str> {
        Self::get(&self.titles, n)
    }

    /// Track `n`'s performer.
    pub fn track_performer(&self, n: usize) -> Option<&str> {
        Self::get(&self.performers, n)
    }

    /// Nothing useful in it.
    pub fn is_empty(&self) -> bool {
        self.titles.iter().chain(&self.performers).all(|s| s.is_none())
    }

    /// The names (source "CD-Text") of `tracks` audio tracks, for file
    /// names and tags. A track's performer is kept only where it differs
    /// from the album's.
    pub fn to_disc_info(&self, tracks: usize) -> DiscInfo {
        let album_artist = self.performer().unwrap_or("").to_string();
        DiscInfo {
            source: "CD-Text".into(),
            artist: album_artist.clone(),
            title: self.album().unwrap_or("").to_string(),
            tracks: (1..=tracks)
                .map(|n| TrackInfo {
                    title: self.title(n).unwrap_or("").to_string(),
                    artist: self.track_performer(n).filter(|p| *p != album_artist).map(str::to_string),
                })
                .collect(),
        }
    }
}

/// Reads CD-Text as READ TOC format 5 returns it (on every system): a
/// 4-byte header, then 18-byte packs. Packs with a wrong CRC are skipped
/// (drives that don't check them return the CRC as read, or zero, which is
/// accepted). Only the first block (language) is read, and only
/// single-byte text (ISO 8859-1 or ASCII); Japanese (MS-JIS) blocks are
/// left out. Returns `None` when there is no text.
pub fn parse_cd_text(buf: &[u8]) -> Option<CdText> {
    if buf.len() < 4 {
        return None;
    }
    let len = (u16::from_be_bytes([buf[0], buf[1]]) as usize + 2).min(buf.len());
    // A length field under 2 leaves no packs (not a backwards range).
    let packs: Vec<&[u8]> = buf
        .get(4..len)
        .unwrap_or_default()
        .chunks_exact(18)
        .filter(|p| {
            let stored = u16::from_be_bytes([p[16], p[17]]);
            stored == 0 || stored == crc16(&p[..16])
        })
        .collect();
    // The block's character code, from its first size-information pack.
    let charset = packs.iter().find(|p| p[0] == 0x8F && (p[3] >> 4) & 7 == 0 && p[2] != 0).map_or(0, |p| p[4]);
    if charset == 0x80 {
        return None;
    }
    let mut out = CdText::default();
    for (kind, slot) in [(0x80u8, 0usize), (0x81, 1), (0x82, 2)] {
        // The block's packs of this kind, in order: their 12 text bytes run
        // on from one pack to the next, strings ending with NUL. The first
        // pack says which track its first string is for.
        let mine: Vec<&&[u8]> =
            packs.iter().filter(|p| p[0] == kind && (p[3] >> 4) & 7 == 0 && p[3] & 0x80 == 0).collect();
        let Some(first) = mine.first() else { continue };
        let mut track = (first[1] & 0x7F) as usize;
        let mut text: Vec<u8> = Vec::new();
        let mut strings: Vec<Option<String>> = Vec::new();
        let mut last_seq: Option<u8> = None;
        // Inside a string whose start was in a skipped pack.
        let mut skipping = false;
        for p in &mine {
            // Packs are numbered in order, so a gap is a pack skipped for a
            // bad CRC: its text is lost. Start again from this pack's own
            // track number, leaving out the strings cut short on either
            // side, rather than run the strings on and shift every later
            // one onto the wrong track.
            if last_seq.is_some_and(|q| p[2] != q.wrapping_add(1)) {
                text.clear();
                track = (p[1] & 0x7F) as usize;
                // Characters of its first string in earlier packs.
                skipping = p[3] & 0x0F != 0;
            }
            last_seq = Some(p[2]);
            for &b in &p[4..16] {
                if skipping {
                    if b == 0 {
                        skipping = false;
                        track += 1;
                    }
                    continue;
                }
                if b != 0 {
                    text.push(b);
                    continue;
                }
                if track > 99 {
                    break;
                }
                if strings.len() <= track {
                    strings.resize(track + 1, None);
                }
                // A lone TAB means "the same as the previous one".
                let s = if text == [9] {
                    track.checked_sub(1).and_then(|t| strings[t].clone())
                } else {
                    let s: String = text.iter().map(|&c| c as char).collect();
                    let s = s.trim().to_string();
                    (!s.is_empty()).then_some(s)
                };
                strings[track] = s;
                text.clear();
                track += 1;
            }
        }
        let target = match slot {
            0 => &mut out.titles,
            1 => &mut out.performers,
            _ => &mut out.songwriters,
        };
        *target = strings;
    }
    (!out.is_empty()).then_some(out)
}

/// Builds CD-Text packs (READ TOC format 5's answer) for titles and
/// performers, index 0 being the album's: the demo drive's and the tests'
/// way of having a disc with CD-Text.
pub fn encode_cd_text(titles: &[Option<String>], performers: &[Option<String>]) -> Vec<u8> {
    let mut packs: Vec<[u8; 18]> = Vec::new();
    for (kind, items) in [(0x80u8, titles), (0x81, performers)] {
        if items.iter().all(|s| s.is_none()) {
            continue;
        }
        let mut bytes: Vec<(u8, u8)> = Vec::new(); // (byte, its track)
        for (t, s) in items.iter().enumerate() {
            for c in s.as_deref().unwrap_or("").chars() {
                bytes.push((if (c as u32) < 256 { c as u8 } else { b'?' }, t as u8));
            }
            bytes.push((0, t as u8));
        }
        for (i, chunk) in bytes.chunks(12).enumerate() {
            let mut p = [0u8; 18];
            p[0] = kind;
            p[1] = chunk[0].1;
            p[2] = packs.len() as u8;
            // Characters of the first string already in earlier packs (max 15).
            let before = bytes[..i * 12].iter().rev().take_while(|b| b.1 == chunk[0].1).count();
            p[3] = before.min(15) as u8;
            for (j, b) in chunk.iter().enumerate() {
                p[4 + j] = b.0;
            }
            let c = crc16(&p[..16]);
            p[16..].copy_from_slice(&c.to_be_bytes());
            packs.push(p);
        }
    }
    let mut out = vec![0u8; 4];
    out[..2].copy_from_slice(&((packs.len() * 18 + 2) as u16).to_be_bytes());
    for p in packs {
        out.extend_from_slice(&p);
    }
    out
}

// ---------------------------------------------------------------- Q subchannel

/// A Q subchannel frame of the current-position kind (mode 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QPosition {
    /// The 4 control bits: 0x01 pre-emphasis, 0x02 copy permitted, 0x04 data.
    pub control: u8,
    /// Track number (0xAA in the lead-out).
    pub track: u8,
    /// Index: 0 in a pregap, 1 and up in the track.
    pub index: u8,
    /// The absolute address, as a sector number (0 = 00:02:00).
    pub lba: i64,
}

fn bcd(b: u8) -> Option<u8> {
    let (h, l) = (b >> 4, b & 0x0F);
    (h < 10 && l < 10).then_some(h * 10 + l)
}

/// The 12 bytes of Q from a sector's 96 bytes of raw P-W subchannel: one
/// bit (bit 6) of each byte.
pub fn q_from_raw(sub: &[u8]) -> [u8; 12] {
    let mut q = [0u8; 12];
    for (i, &b) in sub.iter().take(SUBCHANNEL).enumerate() {
        if b & 0x40 != 0 {
            q[i / 8] |= 0x80 >> (i % 8);
        }
    }
    q
}

/// Decodes a Q frame; `None` if its CRC is wrong or it isn't a position
/// frame (mode 2 and 3 frames carry the MCN and ISRC instead, about one
/// sector in a hundred).
pub fn parse_q(q: &[u8; 12]) -> Option<QPosition> {
    if u16::from_be_bytes([q[10], q[11]]) != crc16(&q[..10]) || q[0] & 0x0F != 1 {
        return None;
    }
    let track = if q[1] == 0xAA { 0xAA } else { bcd(q[1])? };
    let (m, s, f) = (bcd(q[7])? as i64, bcd(q[8])? as i64, bcd(q[9])? as i64);
    Some(QPosition { control: q[0] >> 4, track, index: bcd(q[2])?, lba: (m * 60 + s) * 75 + f - LEAD_IN as i64 })
}

/// Builds the raw subchannel of a position frame (the demo drive and tests).
pub fn encode_q(p: QPosition, relative: u32) -> [u8; SUBCHANNEL] {
    let to_bcd = |v: u32| (((v / 10) << 4) | (v % 10)) as u8;
    let msf = |v: u32| [to_bcd(v / 4500), to_bcd(v / 75 % 60), to_bcd(v % 75)];
    let abs = msf((p.lba + LEAD_IN as i64).max(0) as u32);
    let rel = msf(relative);
    let track = if p.track == 0xAA { 0xAA } else { to_bcd(p.track as u32) };
    let mut q =
        [p.control << 4 | 1, track, to_bcd(p.index as u32), rel[0], rel[1], rel[2], 0, abs[0], abs[1], abs[2], 0, 0];
    let c = crc16(&q[..10]);
    q[10..].copy_from_slice(&c.to_be_bytes());
    let mut sub = [0u8; SUBCHANNEL];
    for (i, s) in sub.iter_mut().enumerate() {
        if q[i / 8] & (0x80 >> (i % 8)) != 0 {
            *s = 0x40;
        }
    }
    sub
}

/// The position frame at `lba`, trying the sector itself, then its
/// neighbours (a sector carrying the MCN or ISRC instead, or a damaged
/// frame). The answer's [`QPosition::lba`] says which sector it is.
fn q_near(drive: &mut dyn Drive, lba: u32) -> Option<QPosition> {
    for at in [lba as i64, lba as i64 - 1, lba as i64 + 1, lba as i64 - 2, lba as i64 + 2] {
        if at < 0 {
            continue;
        }
        for _ in 0..2 {
            if let Ok(sub) = drive.read_subchannel(at as u32) {
                if let Some(q) = parse_q(&q_from_raw(&sub)) {
                    return Some(q);
                }
            }
        }
    }
    None
}

/// The pregap (index 00) of the track that starts at `start` (a sector
/// number from 0, the TOC's start minus the lead-in), searching back as far
/// as `prev_start`, the previous track's start: its length in sectors,
/// `Some(0)` for none, `None` when the drive can't say (no subchannel, or
/// frames that never read cleanly).
///
/// Most discs have either no pregaps or two-second ones, so the sector just
/// before the start is checked first; only when it belongs to the new track
/// is the pregap's start searched for (by halves: a dozen or so reads).
pub fn find_pregap(drive: &mut dyn Drive, number: u8, start: u32, prev_start: u32) -> Option<u32> {
    if start <= prev_start + 1 {
        return Some(0);
    }
    let q = q_near(drive, start - 1)?;
    // Where the drive's frames are a sector or two off, the frame read may
    // be from the track itself (index 1): that is no pregap.
    if q.track != number || q.index != 0 {
        return Some(0);
    }
    // In the pregap: find the first sector that is. `lo` is known to be in
    // the previous track, `hi` in this track's pregap.
    let (mut lo, mut hi) = (prev_start, (q.lba.max(0) as u32).min(start - 1));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        let q = q_near(drive, mid)?;
        let at = q.lba.clamp(lo as i64 + 1, hi as i64 - 1).max(0) as u32;
        let at = if at <= lo || at >= hi { mid } else { at };
        if q.track == number {
            hi = at;
        } else {
            lo = at;
        }
    }
    Some(start - hi)
}

// ---------------------------------------------------------------- medium

/// What kind of disc it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Medium {
    /// No ATIP: a pressed CD, or a drive that doesn't say.
    #[default]
    Pressed,
    /// A CD-R.
    CdR,
    /// A CD-RW: about a third as reflective as CD-R, so harder to read.
    CdRw,
}

impl Medium {
    /// As the log and the app say it.
    pub fn name(self) -> &'static str {
        match self {
            Medium::Pressed => "CD (pressed, or the drive didn't say)",
            Medium::CdR => "CD-R",
            Medium::CdRw => "CD-RW",
        }
    }
}

/// The medium from the ATIP (READ TOC format 4, the same on every system):
/// only recordable discs have one, and bit 6 of its third byte is set on
/// CD-RW.
pub fn parse_atip(buf: Option<&[u8]>) -> Medium {
    match buf {
        Some(b) if b.len() >= 7 && u16::from_be_bytes([b[0], b[1]]) >= 6 => {
            if b[6] & 0x40 != 0 {
                Medium::CdRw
            } else {
                Medium::CdR
            }
        }
        _ => Medium::Pressed,
    }
}

// ---------------------------------------------------------------- together

/// Everything [`read`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscDetails {
    pub cd_text: Option<CdText>,
    pub medium: Medium,
    /// Each TOC track's pregap in sectors; for track 1, the audio before it
    /// beyond the usual two seconds (hidden track). `None`: not known.
    pub pregaps: Vec<Option<u32>>,
    /// What couldn't be read, for the log.
    pub notes: Vec<String>,
}

impl DiscDetails {
    /// Sectors of audio before track 1 (a hidden track), if any.
    pub fn hidden_track(&self) -> u32 {
        self.pregaps.first().copied().flatten().unwrap_or(0)
    }
}

/// Reads what the disc is, its CD-Text and the pregaps. Nothing here
/// fails the rip: what the drive can't read is noted and left out.
pub fn read(drive: &mut dyn Drive, dtoc: &DriveToc, progress: &mut dyn FnMut(Progress)) -> DiscDetails {
    let toc = &dtoc.toc;
    let mut d = DiscDetails::default();
    progress(Progress::Stage("Reading CD-Text and gaps".into()));
    d.medium = parse_atip(drive.read_atip().ok().flatten().as_deref());
    match drive.read_cd_text() {
        Ok(Some(buf)) => d.cd_text = parse_cd_text(&buf),
        Ok(None) => {}
        Err(e) => d.notes.push(format!("CD-Text couldn't be read: {e}")),
    }
    // Pregaps: track 1's from the TOC, the others from the subchannel.
    let n = toc.tracks.len() as u64;
    let mut q_ok = true;
    for (i, t) in toc.tracks.iter().enumerate() {
        progress(Progress::Sectors(i as u64, n));
        let start = t.start.saturating_sub(LEAD_IN);
        let gap = if i == 0 {
            Some(start)
        } else if !t.audio || !toc.tracks[i - 1].audio || !q_ok {
            None
        } else {
            let prev = toc.tracks[i - 1].start - LEAD_IN;
            let g = find_pregap(drive, t.number, start, prev);
            if g.is_none() {
                q_ok = false;
                d.notes.push("pregaps couldn't be found: the drive didn't return the Q subchannel".into());
            }
            g
        };
        d.pregaps.push(gap);
    }
    progress(Progress::Sectors(n, n));
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_a_known_q_frame() {
        // A Q frame from a real disc (track 1, index 1, at 00:02:00), with
        // the CRC a drive returned for it.
        let q = [0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00];
        let crc = crc16(&q);
        let mut f = [0u8; 12];
        f[..10].copy_from_slice(&q);
        f[10..].copy_from_slice(&crc.to_be_bytes());
        let p = parse_q(&f).unwrap();
        assert_eq!((p.track, p.index, p.lba), (1, 1, 0));
        f[3] ^= 1;
        assert!(parse_q(&f).is_none());
    }

    #[test]
    fn q_survives_raw_subchannel() {
        let p = QPosition { control: 1, track: 12, index: 0, lba: 123_456 };
        let sub = encode_q(p, 75);
        assert_eq!(parse_q(&q_from_raw(&sub)), Some(p));
        // Other subchannels (P, R-W) in the other bits don't disturb it.
        let mut noisy = sub;
        for (i, b) in noisy.iter_mut().enumerate() {
            *b |= (i as u8).wrapping_mul(37) & 0xBF;
        }
        assert_eq!(parse_q(&q_from_raw(&noisy)), Some(p));
    }

    #[test]
    fn cd_text_round_trips() {
        let s = |v: &str| Some(v.to_string());
        let titles = vec![s("Live at the Old Hall, 1987-11-20"), s("Opening Jam"), None, s("Encore: Goodnight")];
        let performers = vec![s("The Example Band"), s("The Example Band"), s("The Example Band"), s("Guest Singer")];
        let buf = encode_cd_text(&titles, &performers);
        let t = parse_cd_text(&buf).unwrap();
        assert_eq!(t.album(), Some("Live at the Old Hall, 1987-11-20"));
        assert_eq!(t.performer(), Some("The Example Band"));
        assert_eq!(t.title(1), Some("Opening Jam"));
        assert_eq!(t.title(2), None);
        assert_eq!(t.title(3), Some("Encore: Goodnight"));
        let info = t.to_disc_info(3);
        assert_eq!(info.source, "CD-Text");
        assert_eq!(info.artist, "The Example Band");
        assert_eq!(info.tracks[0].artist, None);
        assert_eq!(info.tracks[2].artist.as_deref(), Some("Guest Singer"));
    }

    #[test]
    fn a_lost_cd_text_pack_doesnt_shift_later_titles() {
        let titles: Vec<Option<String>> =
            (0..8).map(|i| Some(if i == 0 { "The Show".into() } else { format!("Song number {i}") })).collect();
        let mut buf = encode_cd_text(&titles, &[]);
        // Break the CRC of the 4th pack (in the middle of track 3's title).
        let at = 4 + 3 * 18;
        assert_eq!(buf[at], 0x80);
        buf[at + 16] ^= 0xFF;
        let t = parse_cd_text(&buf).unwrap();
        assert_eq!(t.album(), Some("The Show"));
        for n in 1..8 {
            // Each title is either its own or missing, never another's.
            match t.title(n) {
                Some(got) => assert_eq!(got, format!("Song number {n}")),
                None => assert!((2..=4).contains(&n), "title {n} lost"),
            }
        }
        assert_eq!(t.title(7), Some("Song number 7"));
    }

    #[test]
    fn cd_text_handles_tabs_bad_crcs_and_latin1() {
        // Hand-made packs: album "Café" and track 1 "\t" (same as before),
        // then a pack with a broken CRC that must be ignored.
        let mut p1 = [0u8; 18];
        p1[0] = 0x80;
        p1[4..10].copy_from_slice(&[b'C', b'a', b'f', 0xE9, 0, 9]);
        p1[10] = 0;
        let c = crc16(&p1[..16]);
        p1[16..].copy_from_slice(&c.to_be_bytes());
        let mut p2 = [0u8; 18];
        p2[0] = 0x81;
        p2[4..8].copy_from_slice(b"Nope");
        p2[16] = 0x12;
        let mut buf = vec![0, 38, 0, 0];
        buf.extend_from_slice(&p1);
        buf.extend_from_slice(&p2);
        let t = parse_cd_text(&buf).unwrap();
        assert_eq!(t.album(), Some("Café"));
        assert_eq!(t.title(1), Some("Café"));
        assert!(t.performers.is_empty());
        assert!(parse_cd_text(&[0, 2, 0, 0]).is_none());
        // A length field under the header's own size.
        assert!(parse_cd_text(&[0, 0, 0, 0]).is_none());
        assert!(parse_cd_text(&[0, 1, 0, 0, 0x80]).is_none());
    }

    #[test]
    fn atip_tells_cd_r_from_cd_rw() {
        let mut b = vec![0, 26, 0, 0, 0x80, 0, 0, 0];
        assert_eq!(parse_atip(Some(&b)), Medium::CdR);
        b[6] = 0x40;
        assert_eq!(parse_atip(Some(&b)), Medium::CdRw);
        assert_eq!(parse_atip(None), Medium::Pressed);
        assert_eq!(parse_atip(Some(&[0, 2, 0, 0])), Medium::Pressed);
    }
}
