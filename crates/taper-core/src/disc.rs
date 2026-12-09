//! Audio CD tables of contents, and the names a disc's tracks are given.
//!
//! A [`Toc`] says where each track starts on the disc and where the disc
//! ends, as a CD drive reports it (see [`crate::rip`]). [`DiscInfo`] holds
//! a disc's names (from its CD-Text) for tags and file names.
//!
//! TaperTools rips CDs to archive live recordings, so it asks no online
//! databases of commercial discs about them.

use crate::error::{Error, Result};

/// Sectors (1/75 second) before track 1's usual start: the 2-second lead-in
/// gap every disc's addresses count from.
pub const LEAD_IN: u32 = 150;

/// Sectors between the last audio track and the data session of an
/// Enhanced CD (CD-Extra): the multisession gap, which isn't audio.
pub const DATA_SESSION_GAP: u32 = 11_400;

/// One track in a [`Toc`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TocTrack {
    /// Track number (1-99).
    pub number: u8,
    /// Where it starts, in sectors from the start of the disc, including
    /// the 150-sector lead-in (so track 1 normally starts at 150).
    pub start: u32,
    /// An audio track (false for an Enhanced CD's data track).
    pub audio: bool,
}

/// A CD's table of contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toc {
    pub tracks: Vec<TocTrack>,
    /// Where the disc ends (the lead-out), in the same units as
    /// [`TocTrack::start`].
    pub leadout: u32,
}

impl Toc {
    /// Checks the TOC makes sense: 1-99 tracks, numbered in order, the
    /// first no earlier than 00:02:00 (where every CD's audio starts), each
    /// after the one before, all before the lead-out.
    pub fn validate(&self) -> Result<()> {
        if self.tracks.is_empty() || self.tracks.len() > 99 {
            return Err(Error::msg(format!("a CD has 1 to 99 tracks, not {}", self.tracks.len())));
        }
        if self.tracks[0].start < LEAD_IN {
            return Err(Error::msg("the table of contents puts track 1 before 00:02:00, where a CD's audio starts"));
        }
        let mut prev: Option<&TocTrack> = None;
        for t in &self.tracks {
            if let Some(p) = prev {
                if t.number != p.number + 1 || t.start <= p.start {
                    return Err(Error::msg("the table of contents' tracks are out of order"));
                }
            }
            prev = Some(t);
        }
        if self.leadout <= self.tracks.last().map_or(0, |t| t.start) {
            return Err(Error::msg("the table of contents ends before its last track"));
        }
        Ok(())
    }

    /// The TOC of a disc of tracks of these lengths in CD sectors (2352
    /// bytes, 1/75 second), track 1 at the usual start: for the demo drive
    /// and tests.
    pub fn from_track_lengths(sectors: &[u32]) -> Result<Toc> {
        let mut start = LEAD_IN;
        let mut tracks = Vec::new();
        for (i, &len) in sectors.iter().enumerate() {
            if len == 0 {
                return Err(Error::msg(format!("track {} is empty", i + 1)));
            }
            tracks.push(TocTrack { number: (i + 1).min(255) as u8, start, audio: true });
            start = start.saturating_add(len);
        }
        let toc = Toc { tracks, leadout: start };
        toc.validate()?;
        Ok(toc)
    }

    /// The audio tracks (all of them, except an Enhanced CD's data track).
    pub fn audio_tracks(&self) -> impl Iterator<Item = &TocTrack> {
        self.tracks.iter().filter(|t| t.audio)
    }

    /// Where the audio ends: the lead-out, or on an Enhanced CD the start
    /// of the data track less the gap between the sessions.
    pub fn audio_leadout(&self) -> u32 {
        match self.tracks.iter().find(|t| !t.audio && t.number > 1) {
            Some(data) => data.start.saturating_sub(DATA_SESSION_GAP),
            None => self.leadout,
        }
    }

    /// Length of track `index` (0-based, into [`Toc::tracks`]) in sectors,
    /// up to the next track (or the end of the audio).
    pub fn track_sectors(&self, index: usize) -> u32 {
        let start = self.tracks[index].start;
        let end = match self.tracks.get(index + 1) {
            Some(n) if n.audio => n.start,
            _ => self.audio_leadout(),
        };
        end.saturating_sub(start)
    }

    /// The disc's freedb (CDDB) ID: a checksum of the tracks' start times
    /// in seconds, the disc's length and the track count, every track
    /// counted. Cue sheets keep it as `REM DISCID`, and an unnamed rip's
    /// folder is named with it.
    pub fn freedb_id(&self) -> u32 {
        let digits = |mut n: u32| {
            let mut s = 0;
            while n > 0 {
                s += n % 10;
                n /= 10;
            }
            s
        };
        let n: u32 = self.tracks.iter().map(|t| digits(t.start / 75)).sum();
        let first = self.tracks.first().map_or(LEAD_IN, |t| t.start);
        let t = (self.leadout / 75).saturating_sub(first / 75);
        ((n % 0xFF) << 24) | (t << 8) | self.tracks.len() as u32
    }
}

/// A disc's names: album, performer and track titles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscInfo {
    /// Where the names came from ("CD-Text").
    pub source: String,
    /// The performer (the band).
    pub artist: String,
    /// The album: for a live recording usually the date and venue.
    pub title: String,
    pub tracks: Vec<TrackInfo>,
}

/// One track of a [`DiscInfo`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackInfo {
    pub title: String,
    /// The track's own performer, when it differs from the album's.
    pub artist: Option<String>,
}

/// Tags for track `index` (0-based): title, artist, album, track number
/// and count. Empty names are left unset, and only these fields are set,
/// so writing them with [`crate::tags::WriteMode::Merge`] keeps the rest.
pub fn track_tags(info: &DiscInfo, index: usize) -> crate::tags::TagSet {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let t = info.tracks.get(index);
    crate::tags::TagSet {
        title: t.and_then(|t| some(&t.title)),
        artist: t.and_then(|t| t.artist.clone()).or_else(|| some(&info.artist)),
        album_artist: t.and_then(|t| t.artist.as_ref()).and_then(|_| some(&info.artist)),
        album: some(&info.title),
        track: Some(index as u32 + 1),
        track_total: Some(info.tracks.len() as u32),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_tracks() -> Toc {
        Toc::from_track_lengths(&[18_901, 22_099]).unwrap()
    }

    #[test]
    fn toc_and_disc_id() {
        let toc = two_tracks();
        assert_eq!(toc.tracks[1].start, 19_051);
        assert_eq!(toc.leadout, 41_150);
        // Checked against libdiscid.
        assert_eq!(format!("{:08x}", toc.freedb_id()), "0d022202");
        assert_eq!(toc.track_sectors(0), 18_901);
        assert_eq!(toc.track_sectors(1), 22_099);
    }

    #[test]
    fn enhanced_cd_leaves_out_the_data_track() {
        let mut toc = two_tracks();
        let data_start = toc.leadout + DATA_SESSION_GAP;
        toc.tracks.push(TocTrack { number: 3, start: data_start, audio: false });
        toc.leadout = data_start + 5_000;
        toc.validate().unwrap();
        assert_eq!(toc.audio_leadout(), 41_150);
        assert_eq!(toc.track_sectors(1), 22_099);
        assert_eq!(toc.freedb_id() & 0xFF, 3);
    }

    #[test]
    fn bad_tocs_are_refused() {
        assert!(Toc::from_track_lengths(&[]).is_err());
        assert!(Toc::from_track_lengths(&[10, 0]).is_err());
        assert!(Toc::from_track_lengths(&[1; 100]).is_err());
        let toc = Toc { tracks: vec![TocTrack { number: 1, start: 150, audio: true }], leadout: 100 };
        assert!(toc.validate().is_err());
        // Track 1 before 00:02:00: every LBA (start - 150) would wrap.
        let toc = Toc { tracks: vec![TocTrack { number: 1, start: 0, audio: true }], leadout: 1000 };
        assert!(toc.validate().is_err());
    }

    #[test]
    fn tags_leave_out_empty_names() {
        let d = DiscInfo {
            artist: "Band".into(),
            tracks: vec![TrackInfo { title: String::new(), artist: Some("Guest".into()) }],
            ..Default::default()
        };
        let t = track_tags(&d, 0);
        assert_eq!(
            (t.title, t.artist.as_deref(), t.album_artist.as_deref(), t.album),
            (None, Some("Guest"), Some("Band"), None)
        );
    }
}
