//! Audio CD tables of contents and disc lookups.
//!
//! A [`Toc`] (where each track starts on the disc, and where the disc ends)
//! identifies a CD. From it come the three IDs the online databases use:
//!
//! - the **MusicBrainz disc ID** ([`Toc::musicbrainz_id`]): SHA-1 of the
//!   TOC, in MusicBrainz's base64 variant;
//! - the **freedb / CDDB ID** ([`Toc::freedb_id`]) GnuDB still uses;
//! - the two **AccurateRip IDs** ([`Toc::accuraterip_ids`]) that name a
//!   disc's entry in the AccurateRip database of rip checksums.
//!
//! A TOC can be read from a CD drive (see the `cdrom` module), or rebuilt
//! from a disc's tracks ripped one file per track ([`Toc::from_track_lengths`])
//! or a single-file cue sheet ([`Toc::from_cue`]), so tracks ripped earlier
//! can be looked up too.
//!
//! [`lookup_musicbrainz`] and [`lookup_gnudb`] ask the two databases for the
//! disc's artist, title and track names. Parsing is kept apart from
//! fetching so it is tested offline. Neither runs unless the user asks for a
//! lookup. MusicBrainz needs no account and gets only the disc's TOC;
//! GnuDB requires each user's own email address in its requests (its rule,
//! against abuse), so it is used only when the user has given one.

use serde::Deserialize;
use sha1::{Digest, Sha1};

use crate::error::{Error, Result};
use crate::format::SECTOR_BYTES;
use crate::online::{agent, net_err, percent_encode};

/// Sectors (1/75 second) before track 1's usual start: the 2-second lead-in
/// gap every disc's addresses count from.
pub const LEAD_IN: u32 = 150;

/// Sectors between the last audio track and the data session of an
/// Enhanced CD (CD-Extra): the multisession gap, which MusicBrainz and
/// AccurateRip leave out of the audio part's length.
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
    /// Checks the TOC makes sense: 1-99 tracks, numbered in order, each
    /// after the one before, all before the lead-out.
    pub fn validate(&self) -> Result<()> {
        if self.tracks.is_empty() || self.tracks.len() > 99 {
            return Err(Error::msg(format!("a CD has 1 to 99 tracks, not {}", self.tracks.len())));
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

    /// The TOC of a disc whose tracks were ripped one file per track, from
    /// their lengths in CD sectors (2352 bytes, 1/75 second). Hidden audio
    /// before track 1 and data tracks can't be seen in files, so a disc
    /// that has either gets different IDs.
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

    /// The TOC from a single-file cue sheet's INDEX 01 times and the audio
    /// file's length in sectors.
    pub fn from_cue(cue: &crate::cue::CueSheet, total_sectors: u32) -> Result<Toc> {
        let tracks = cue
            .tracks
            .iter()
            .map(|t| TocTrack {
                number: t.number.min(255) as u8,
                start: LEAD_IN.saturating_add(t.index1.min(u32::MAX as u64) as u32),
                audio: true,
            })
            .collect();
        let toc = Toc { tracks, leadout: LEAD_IN.saturating_add(total_sectors) };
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

    /// The MusicBrainz disc ID: SHA-1 over the first and last audio track
    /// numbers, the audio lead-out and 99 track starts (as upper-case hex),
    /// in base64 with `.`, `_` and `-` for `+`, `/` and `=`.
    pub fn musicbrainz_id(&self) -> String {
        let audio: Vec<&TocTrack> = self.audio_tracks().collect();
        let first = audio.first().map_or(1, |t| t.number);
        let last = audio.last().map_or(1, |t| t.number);
        let mut text = format!("{first:02X}{last:02X}{:08X}", self.audio_leadout());
        for i in 1..=99u8 {
            let start = audio.iter().find(|t| t.number == i).map_or(0, |t| t.start);
            text.push_str(&format!("{start:08X}"));
        }
        let digest = Sha1::digest(text.as_bytes());
        base64(&digest)
            .chars()
            .map(|c| match c {
                '+' => '.',
                '/' => '_',
                '=' => '-',
                c => c,
            })
            .collect()
    }

    /// The TOC as MusicBrainz's `toc` parameter: first and last audio track,
    /// audio lead-out, then each audio track's start.
    pub fn musicbrainz_toc(&self) -> String {
        let audio: Vec<&TocTrack> = self.audio_tracks().collect();
        let mut parts = vec![
            audio.first().map_or(1, |t| t.number).to_string(),
            audio.last().map_or(1, |t| t.number).to_string(),
            self.audio_leadout().to_string(),
        ];
        parts.extend(audio.iter().map(|t| t.start.to_string()));
        parts.join("+")
    }

    /// The freedb (CDDB) disc ID, as GnuDB uses it: a checksum of the
    /// tracks' start times in seconds, the disc's length and the track
    /// count. Every track counts here, data tracks included.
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

    /// The disc's two AccurateRip IDs. Addresses here count from the end
    /// of the lead-in (track 1 at 0), and only audio tracks count, but the
    /// end is the whole disc's lead-out, also on an Enhanced CD.
    pub fn accuraterip_ids(&self) -> (u32, u32) {
        let (mut id1, mut id2) = (0u32, 0u32);
        let mut count = 0u32;
        for (i, t) in self.audio_tracks().enumerate() {
            let off = t.start.saturating_sub(LEAD_IN);
            id1 = id1.wrapping_add(off);
            id2 = id2.wrapping_add(off.max(1).wrapping_mul(i as u32 + 1));
            count += 1;
        }
        let leadout = self.leadout.saturating_sub(LEAD_IN);
        id1 = id1.wrapping_add(leadout);
        id2 = id2.wrapping_add(leadout.wrapping_mul(count + 1));
        (id1, id2)
    }

    /// The AccurateRip database file for this disc.
    pub fn accuraterip_url(&self) -> String {
        let (id1, id2) = self.accuraterip_ids();
        let count = self.audio_tracks().count();
        format!(
            "http://www.accuraterip.com/accuraterip/{:x}/{:x}/{:x}/dBAR-{count:03}-{id1:08x}-{id2:08x}-{:08x}.bin",
            id1 & 0xF,
            (id1 >> 4) & 0xF,
            (id1 >> 8) & 0xF,
            self.freedb_id()
        )
    }

    /// Playing time of the audio, in seconds.
    pub fn seconds(&self) -> f64 {
        let first = self.audio_tracks().next().map_or(LEAD_IN, |t| t.start);
        self.audio_leadout().saturating_sub(first) as f64 / 75.0
    }
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A track's length in CD sectors, from its length in bytes of CD-quality
/// audio. Rounds up a partial sector (a file with a sector boundary
/// error), and says so in the second value.
pub fn sectors_of(bytes: u64) -> (u32, bool) {
    let whole = bytes.div_ceil(SECTOR_BYTES).min(u32::MAX as u64) as u32;
    (whole, bytes % SECTOR_BYTES != 0)
}

/// The TOC of a disc from its tracks, ripped one file per track (in disc
/// order), or from one file and a cue sheet. Files must be CD audio (44.1
/// kHz, 16-bit stereo). The second value lists warnings: tracks that don't
/// end on a sector boundary, whose IDs may then not match the disc.
pub fn toc_from_files(files: &[std::path::PathBuf], cue: Option<&std::path::Path>) -> Result<(Toc, Vec<String>)> {
    let mut lengths = Vec::new();
    let mut warnings = Vec::new();
    for f in files {
        let info = crate::audio::info(f)?;
        if !info.format.is_cd_quality() {
            return Err(Error::msg(format!("{}: not CD audio (44.1 kHz, 16-bit stereo)", f.display())));
        }
        let (sectors, partial) = sectors_of(info.data_len);
        if partial {
            warnings.push(format!("{}: doesn't end on a CD sector boundary (an SBE)", f.display()));
        }
        lengths.push(sectors);
    }
    let toc = match cue {
        Some(c) => {
            if files.len() != 1 {
                return Err(Error::msg("a cue sheet goes with one audio file"));
            }
            Toc::from_cue(&crate::cue::read(c)?, lengths[0])?
        }
        None => Toc::from_track_lengths(&lengths)?,
    };
    Ok((toc, warnings))
}

// ---------------------------------------------------------------- lookups

/// What a database says about a disc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscInfo {
    /// "MusicBrainz" or "GnuDB".
    pub source: String,
    pub artist: String,
    /// The album (release) title.
    pub title: String,
    /// Release date or year, as the database gives it.
    pub date: Option<String>,
    /// Extra detail to tell matches apart: country, label, format, genre.
    pub detail: Option<String>,
    /// Disc number and disc count, for a release of several discs.
    pub disc: Option<(u32, u32)>,
    pub tracks: Vec<TrackInfo>,
    /// The entry's page (MusicBrainz) or database key (GnuDB `genre/id`).
    pub url: String,
}

/// One track of a [`DiscInfo`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackInfo {
    pub title: String,
    /// The track's own artist, when it differs from the album's.
    pub artist: Option<String>,
}

#[derive(Deserialize)]
struct MbResponse {
    #[serde(default)]
    releases: Vec<MbRelease>,
}

#[derive(Deserialize)]
struct MbRelease {
    id: String,
    title: String,
    date: Option<String>,
    country: Option<String>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<MbCredit>,
    #[serde(default)]
    media: Vec<MbMedium>,
}

#[derive(Deserialize)]
struct MbCredit {
    name: String,
    #[serde(default)]
    joinphrase: String,
}

#[derive(Deserialize)]
struct MbMedium {
    #[serde(default)]
    position: u32,
    format: Option<String>,
    #[serde(default)]
    discs: Vec<MbDisc>,
    #[serde(default)]
    tracks: Vec<MbTrack>,
}

#[derive(Deserialize)]
struct MbDisc {
    id: String,
}

#[derive(Deserialize)]
struct MbTrack {
    title: String,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<MbCredit>,
}

fn credit(c: &[MbCredit]) -> String {
    c.iter().map(|a| format!("{}{}", a.name, a.joinphrase)).collect()
}

/// Reads MusicBrainz's answer to a disc ID lookup (JSON). Each release
/// gives one [`DiscInfo`], for its medium with this disc ID (or, for a
/// TOC-only match, the medium with this many tracks).
pub fn parse_musicbrainz(json: &str, disc_id: &str, track_count: usize) -> Result<Vec<DiscInfo>> {
    let r: MbResponse = serde_json::from_str(json).map_err(|e| Error::msg(format!("MusicBrainz's answer: {e}")))?;
    let mut out = Vec::new();
    for rel in r.releases {
        let media_count = rel.media.len() as u32;
        let medium = rel
            .media
            .iter()
            .find(|m| m.discs.iter().any(|d| d.id == disc_id))
            .or_else(|| rel.media.iter().find(|m| m.tracks.len() == track_count));
        let Some(m) = medium else { continue };
        let artist = credit(&rel.artist_credit);
        let tracks = m
            .tracks
            .iter()
            .map(|t| {
                let a = credit(&t.artist_credit);
                TrackInfo { title: t.title.clone(), artist: (!a.is_empty() && a != artist).then_some(a) }
            })
            .collect();
        let detail: Vec<&str> = [rel.country.as_deref(), m.format.as_deref()].into_iter().flatten().collect();
        out.push(DiscInfo {
            source: "MusicBrainz".into(),
            artist,
            title: rel.title,
            date: rel.date.filter(|d| !d.is_empty()),
            detail: (!detail.is_empty()).then(|| detail.join(", ")),
            disc: (media_count > 1).then_some((m.position, media_count)),
            tracks,
            url: format!("https://musicbrainz.org/release/{}", rel.id),
        });
    }
    Ok(out)
}

/// Looks the disc up in MusicBrainz. Its rules ask for at most one request
/// a second and a user agent that names the program, which TaperTools
/// sends; only the TOC goes with the request.
///
/// `TAPERTOOLS_MUSICBRAINZ_URL` points it at another MusicBrainz server
/// (a mirror you run yourself), for example `http://localhost:5000`.
pub fn lookup_musicbrainz(toc: &Toc) -> Result<Vec<DiscInfo>> {
    let id = toc.musicbrainz_id();
    let server = std::env::var("TAPERTOOLS_MUSICBRAINZ_URL").unwrap_or_else(|_| "https://musicbrainz.org".into());
    let url = format!(
        "{}/ws/2/discid/{}?toc={}&inc=artist-credits+recordings&fmt=json",
        server.trim_end_matches('/'),
        percent_encode(&id),
        toc.musicbrainz_toc()
    );
    let resp = agent().get(&url).call();
    let text = match resp {
        Ok(mut r) => r.body_mut().read_to_string().map_err(|e| net_err("MusicBrainz", e))?,
        // No release has this disc ID or TOC.
        Err(ureq::Error::StatusCode(404)) => return Ok(Vec::new()),
        Err(e) => return Err(net_err("MusicBrainz", e)),
    };
    parse_musicbrainz(&text, &id, toc.audio_tracks().count())
}

/// GnuDB's address (the CDDB protocol over HTTP).
const GNUDB_URL: &str = "https://gnudb.gnudb.org/~cddb/cddb.cgi";

/// The CDDB `hello` GnuDB asks for: the user's email address (as
/// `user host`), then the program and its version.
fn gnudb_hello(email: &str) -> Result<String> {
    let email = email.trim();
    let Some((user, host)) = email.split_once('@') else {
        return Err(Error::msg("GnuDB needs your email address (name@example.com)"));
    };
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_graphic() && c != '+');
    if !ok(user) || !ok(host) {
        return Err(Error::msg("GnuDB needs your email address (name@example.com)"));
    }
    Ok(format!("{}+{}+TaperTools+{}", percent_encode(user), percent_encode(host), env!("CARGO_PKG_VERSION")))
}

/// The `cddb query` command for a TOC.
fn gnudb_query(toc: &Toc) -> String {
    let mut cmd = format!("cddb+query+{:08x}+{}", toc.freedb_id(), toc.tracks.len());
    for t in &toc.tracks {
        cmd.push_str(&format!("+{}", t.start));
    }
    cmd.push_str(&format!("+{}", toc.leadout / 75));
    cmd
}

/// Reads the answer to `cddb query`: the matches as (genre, disc ID).
pub fn parse_cddb_query(text: &str) -> Result<Vec<(String, String)>> {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("").trim();
    let code = first.get(..3).unwrap_or("");
    let entry = |l: &str| {
        let mut it = l.split_whitespace();
        Some((it.next()?.to_string(), it.next()?.to_string()))
    };
    match code {
        // One exact match: "200 rock 7f0a2a09 Artist / Title".
        "200" => Ok(entry(&first[3..]).into_iter().collect()),
        // Several matches (exact 210, or close 211), a line each, ending ".".
        "210" | "211" => Ok(lines.take_while(|l| l.trim() != ".").filter_map(entry).collect()),
        "202" => Ok(Vec::new()),
        _ => Err(Error::msg(format!("GnuDB: {first}"))),
    }
}

/// Reads an xmcd entry (the answer to `cddb read`).
pub fn parse_xmcd(text: &str, key: &str) -> Result<DiscInfo> {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("").trim();
    if !first.starts_with("210") {
        return Err(Error::msg(format!("GnuDB: {first}")));
    }
    // Values can continue over several lines with the same key.
    let mut fields: Vec<(String, String)> = Vec::new();
    for l in lines.take_while(|l| l.trim() != ".") {
        if l.starts_with('#') {
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let v = v.replace("\\n", " ").replace("\\t", " ").replace("\\\\", "\\");
        match fields.iter_mut().find(|(fk, _)| fk == k) {
            Some((_, fv)) => fv.push_str(&v),
            None => fields.push((k.to_string(), v)),
        }
    }
    let get = |k: &str| fields.iter().find(|(fk, _)| fk == k).map(|(_, v)| v.trim().to_string());
    let dtitle = get("DTITLE").unwrap_or_default();
    let (artist, title) = match dtitle.split_once(" / ") {
        Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
        None => (dtitle.clone(), dtitle.clone()),
    };
    let mut tracks = Vec::new();
    for i in 0.. {
        let Some(t) = get(&format!("TTITLE{i}")) else { break };
        // Various-artists discs write "Artist / Title" per track.
        match t.split_once(" / ") {
            Some((a, tt))
                if artist.eq_ignore_ascii_case("various") || artist.eq_ignore_ascii_case("various artists") =>
            {
                tracks.push(TrackInfo { title: tt.trim().into(), artist: Some(a.trim().into()) })
            }
            _ => tracks.push(TrackInfo { title: t, artist: None }),
        }
    }
    Ok(DiscInfo {
        source: "GnuDB".into(),
        artist,
        title,
        date: get("DYEAR").filter(|y| !y.is_empty()),
        detail: get("DGENRE").filter(|g| !g.is_empty()),
        disc: None,
        tracks,
        url: key.to_string(),
    })
}

/// Looks the disc up in GnuDB, sending `email` as its rules require.
pub fn lookup_gnudb(toc: &Toc, email: &str) -> Result<Vec<DiscInfo>> {
    let hello = gnudb_hello(email)?;
    let get = |cmd: &str| -> Result<String> {
        let url = format!("{GNUDB_URL}?cmd={cmd}&hello={hello}&proto=6");
        agent()
            .get(&url)
            .call()
            .map_err(|e| net_err("GnuDB", e))?
            .body_mut()
            .read_to_string()
            .map_err(|e| net_err("GnuDB", e))
    };
    let mut out = Vec::new();
    for (genre, id) in parse_cddb_query(&get(&gnudb_query(toc))?)?.into_iter().take(10) {
        let key = format!("{genre}/{id}");
        let text = get(&format!("cddb+read+{}+{}", percent_encode(&genre), percent_encode(&id)))?;
        out.push(parse_xmcd(&text, &key)?);
    }
    Ok(out)
}

/// MusicBrainz, then GnuDB when an email address is given; matches from
/// both, MusicBrainz's first. A failure of one is reported only if the
/// other found nothing.
pub fn lookup(toc: &Toc, gnudb_email: Option<&str>) -> Result<Vec<DiscInfo>> {
    let mb = lookup_musicbrainz(toc);
    let gnu = gnudb_email.map(|e| lookup_gnudb(toc, e));
    let mut out = Vec::new();
    let mut errors = Vec::new();
    match mb {
        Ok(v) => out.extend(v),
        Err(e) => errors.push(e.to_string()),
    }
    match gnu {
        Some(Ok(v)) => out.extend(v),
        Some(Err(e)) => errors.push(e.to_string()),
        None => {}
    }
    if out.is_empty() && !errors.is_empty() {
        return Err(Error::msg(errors.join("; ")));
    }
    Ok(out)
}

/// Tags for track `index` (0-based) from a lookup: title, artist, album,
/// date, track and disc numbers. Only these fields are set, so writing
/// them with [`crate::tags::WriteMode::Merge`] keeps the rest.
pub fn track_tags(info: &DiscInfo, index: usize) -> crate::tags::TagSet {
    let t = info.tracks.get(index);
    crate::tags::TagSet {
        title: t.map(|t| t.title.clone()),
        artist: Some(t.and_then(|t| t.artist.clone()).unwrap_or_else(|| info.artist.clone())),
        album_artist: t.and_then(|t| t.artist.as_ref()).map(|_| info.artist.clone()),
        album: Some(info.title.clone()),
        date: info.date.clone(),
        track: Some(index as u32 + 1),
        track_total: Some(info.tracks.len() as u32),
        disc: info.disc.map(|d| d.0),
        disc_total: info.disc.map(|d| d.1),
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
    fn disc_ids_match_known_values() {
        // IDs checked against libdiscid, MusicBrainz's own library.
        let toc = two_tracks();
        assert_eq!(toc.tracks[1].start, 19_051);
        assert_eq!(toc.leadout, 41_150);
        assert_eq!(toc.musicbrainz_id(), "nZtWL1jHK9ont9QW7FB_iRqOIPw-");
        assert_eq!(format!("{:08x}", toc.freedb_id()), "0d022202");
        assert_eq!(toc.musicbrainz_toc(), "1+2+41150+150+19051");
        // AccurateRip: id1 = 0 + 18901 + 41000; id2 = 1*1 + 18901*2 + 41000*3.
        assert_eq!(toc.accuraterip_ids(), (59_901, 160_803));
        assert!(
            toc.accuraterip_url().ends_with("/d/f/9/dBAR-002-0000e9fd-00027423-0d022202.bin"),
            "{}",
            toc.accuraterip_url()
        );
        assert_eq!(toc.track_sectors(0), 18_901);
        assert_eq!(toc.track_sectors(1), 22_099);

        // libdiscid's own test disc.
        let starts = [
            150, 17510, 33275, 45910, 57805, 78310, 94650, 109580, 132010, 149160, 165115, 177710, 203325, 215555,
            235590,
        ];
        let mut lengths: Vec<u32> = starts.windows(2).map(|w| w[1] - w[0]).collect();
        lengths.push(258_725 - 235_590);
        let toc = Toc::from_track_lengths(&lengths).unwrap();
        assert_eq!(toc.musicbrainz_id(), "TqvKjMu7dMliSfmVEBtrL7sBSno-");
        assert_eq!(format!("{:08x}", toc.freedb_id()), "b60d770f");
    }

    /// A TOC written as in other tools' tests: hex track starts, then the
    /// lead-out; `data` marks the last start as a data track.
    fn hex_toc(starts: &[u32], leadout: u32, data: bool) -> Toc {
        let n = starts.len();
        let tracks = starts
            .iter()
            .enumerate()
            .map(|(i, &s)| TocTrack { number: i as u8 + 1, start: s, audio: !(data && i == n - 1) })
            .collect();
        let toc = Toc { tracks, leadout };
        toc.validate().unwrap();
        toc
    }

    #[test]
    fn accuraterip_ids_match_published_values() {
        // Published values (as in the cdtoc crate's tests).
        let toc = hex_toc(&[0x96, 0x2D2B, 0x6256, 0xB327], 0xD84A, false);
        assert_eq!(toc.accuraterip_ids(), (0x0002189a, 0x00087f33));
        assert_eq!(toc.freedb_id(), 0x1f02e004);
        assert_eq!(
            toc.accuraterip_url(),
            "http://www.accuraterip.com/accuraterip/a/9/8/dBAR-004-0002189a-00087f33-1f02e004.bin"
        );
        // An Enhanced CD: 13 audio tracks, then a data track.
        let toc = hex_toc(
            &[
                0x96, 0x3B5D, 0x78E3, 0xB441, 0xEC83, 0x134F4, 0x17225, 0x1A801, 0x1EA5C, 0x23B5B, 0x27CEF, 0x2B58B,
                0x2F974, 0x35D56,
            ],
            0x514C8,
            true,
        );
        assert_eq!(toc.accuraterip_ids(), (0x001802ed, 0x00f8ee31));
        assert_eq!(toc.freedb_id(), 0xb611560e);
        assert!(toc.accuraterip_url().contains("dBAR-013-001802ed-00f8ee31-b611560e.bin"));
    }

    #[test]
    fn enhanced_cd_leaves_out_the_data_track() {
        let mut toc = two_tracks();
        let data_start = toc.leadout + DATA_SESSION_GAP;
        toc.tracks.push(TocTrack { number: 3, start: data_start, audio: false });
        toc.leadout = data_start + 5_000;
        toc.validate().unwrap();
        // MusicBrainz sees the same audio as on the plain two-track disc...
        assert_eq!(toc.musicbrainz_id(), two_tracks().musicbrainz_id());
        // ...but freedb counts every track.
        assert_eq!(toc.freedb_id() & 0xFF, 3);
        assert_eq!(toc.track_sectors(1), 22_099);
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn bad_tocs_are_refused() {
        assert!(Toc::from_track_lengths(&[]).is_err());
        assert!(Toc::from_track_lengths(&[10, 0]).is_err());
        assert!(Toc::from_track_lengths(&[1; 100]).is_err());
        let toc = Toc { tracks: vec![TocTrack { number: 1, start: 150, audio: true }], leadout: 100 };
        assert!(toc.validate().is_err());
        assert_eq!(sectors_of(SECTOR_BYTES * 3), (3, false));
        assert_eq!(sectors_of(SECTOR_BYTES * 3 + 4), (4, true));
    }

    #[test]
    fn toc_from_a_cue_sheet() {
        let cue = crate::cue::parse(
            "FILE \"a.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 00 04:10:00\n    INDEX 01 04:12:01\n",
        )
        .unwrap();
        let toc = Toc::from_cue(&cue, 41_000).unwrap();
        assert_eq!(toc.tracks[1].start, 150 + (4 * 60 + 12) * 75 + 1);
        assert_eq!(toc.leadout, 41_150);
    }

    const MB: &str = r#"{"id":"nZtWL1jHK9ont9QW7FB_iRqOIPw-","sectors":41150,"offsets":[150,19051],
      "releases":[
        {"id":"r1","title":"Live at the Hall","date":"1999-04-02","country":"US",
         "artist-credit":[{"name":"The Band","joinphrase":" & "},{"name":"Guest","joinphrase":""}],
         "media":[
           {"position":1,"format":"CD","discs":[{"id":"other"}],"tracks":[{"title":"x","artist-credit":[]}]},
           {"position":2,"format":"CD","discs":[{"id":"nZtWL1jHK9ont9QW7FB_iRqOIPw-"}],
            "tracks":[{"title":"Opener","artist-credit":[{"name":"The Band","joinphrase":" & "},{"name":"Guest","joinphrase":""}]},
                      {"title":"Closer","artist-credit":[{"name":"Someone Else","joinphrase":""}]}]}]},
        {"id":"r2","title":"Nothing matches","media":[{"position":1,"tracks":[]}]}
      ]}"#;

    #[test]
    fn reads_musicbrainz_releases() {
        let v = parse_musicbrainz(MB, "nZtWL1jHK9ont9QW7FB_iRqOIPw-", 2).unwrap();
        assert_eq!(v.len(), 1);
        let d = &v[0];
        assert_eq!(d.artist, "The Band & Guest");
        assert_eq!(d.title, "Live at the Hall");
        assert_eq!(d.disc, Some((2, 2)));
        assert_eq!(d.detail.as_deref(), Some("US, CD"));
        assert_eq!(d.tracks[0], TrackInfo { title: "Opener".into(), artist: None });
        assert_eq!(d.tracks[1].artist.as_deref(), Some("Someone Else"));
        assert_eq!(d.url, "https://musicbrainz.org/release/r1");
        let tags = track_tags(d, 1);
        assert_eq!(tags.artist.as_deref(), Some("Someone Else"));
        assert_eq!(tags.album_artist.as_deref(), Some("The Band & Guest"));
        assert_eq!((tags.track, tags.track_total, tags.disc), (Some(2), Some(2), Some(2)));
        assert!(parse_musicbrainz("not json", "x", 1).is_err());
        assert!(parse_musicbrainz("{\"releases\":[]}", "x", 1).unwrap().is_empty());
    }

    #[test]
    fn reads_gnudb_answers() {
        assert_eq!(
            parse_cddb_query("200 rock 0d022202 The Band / Live\r\n").unwrap(),
            vec![("rock".to_string(), "0d022202".to_string())]
        );
        let many = "211 close matches found\r\nrock 0d022202 A / B\r\nmisc 0d022203 C / D\r\n.\r\n";
        assert_eq!(parse_cddb_query(many).unwrap().len(), 2);
        assert!(parse_cddb_query("202 No match found\r\n").unwrap().is_empty());
        assert!(parse_cddb_query("500 Command syntax error\r\n").is_err());

        let xmcd = "210 rock 0d022202 CD database entry follows\r\n# xmcd\r\nDISCID=0d022202\r\n\
                    DTITLE=The Band / Live at the Hall\r\nDYEAR=1999\r\nDGENRE=Rock\r\n\
                    TTITLE0=Opener\r\nTTITLE1=A very long title that goes \r\nTTITLE1=on and on\r\nEXTD=\r\n.\r\n";
        let d = parse_xmcd(xmcd, "rock/0d022202").unwrap();
        assert_eq!((d.artist.as_str(), d.title.as_str()), ("The Band", "Live at the Hall"));
        assert_eq!(d.date.as_deref(), Some("1999"));
        assert_eq!(d.tracks.len(), 2);
        assert_eq!(d.tracks[1].title, "A very long title that goes on and on");
        let va = "210 misc x\r\nDTITLE=Various / Sampler\r\nTTITLE0=Band A / Song\r\n.\r\n";
        assert_eq!(parse_xmcd(va, "k").unwrap().tracks[0].artist.as_deref(), Some("Band A"));
    }

    #[test]
    fn gnudb_needs_a_real_email_address() {
        assert!(gnudb_hello("").is_err());
        assert!(gnudb_hello("nobody").is_err());
        assert!(gnudb_hello("a b@c").is_err());
        assert!(gnudb_hello("me@example.com").unwrap().starts_with("me+example.com+TaperTools+"));
        assert_eq!(gnudb_query(&two_tracks()), "cddb+query+0d022202+2+150+19051+548");
    }
}
