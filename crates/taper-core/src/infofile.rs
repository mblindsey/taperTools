//! Etree-style info files: the plain-text sheet that travels with a show
//! (artist, date, venue, source, lineage, taper, track list with times,
//! notes, checksums). Filled in from the audio, its tags and names, a saved
//! profile and, when available, a setlist from setlist.fm or another
//! [setlist source](crate::setlists), whose show notes go into the notes.

use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::naming::ShowDate;
use crate::online::Setlist;
use crate::profile::Profile;

/// One track of the show, as listed in the info file.
#[derive(Clone, Debug, Default)]
pub struct TrackInfo {
    /// The audio file.
    pub path: PathBuf,
    /// Disc (set) number, from the file name or tags.
    pub disc: Option<u32>,
    /// Track number.
    pub track: u32,
    /// Song title.
    pub title: Option<String>,
    /// Song continues into the next track.
    pub segue: bool,
    /// Set the song belongs to (from a setlist).
    pub set: Option<String>,
    /// Length in seconds.
    pub seconds: f64,
}

/// Everything an info file says about a show.
#[derive(Clone, Debug, Default)]
pub struct ShowInfo {
    /// The band.
    pub artist: Option<String>,
    /// Show date.
    pub date: Option<ShowDate>,
    /// Venue name.
    pub venue: Option<String>,
    /// "City, ST" or "City, Country".
    pub city: Option<String>,
    /// Recording chain (microphones > preamp > recorder).
    pub source: Option<String>,
    /// Transfer chain from the recorder to these files.
    pub lineage: Option<String>,
    /// Who recorded it.
    pub taper: Option<String>,
    /// Who transferred it, when different.
    pub transfer: Option<String>,
    /// Audio format line, e.g. "FLAC, 24-bit / 48 kHz, 2 channels".
    pub format: Option<String>,
    /// Free-form note lines.
    pub notes: Vec<String>,
    /// The tracks, in order.
    pub tracks: Vec<TrackInfo>,
    /// Setlist shown separately when it could not be matched to the tracks.
    pub setlist: Option<Setlist>,
    /// Attribution: the site the setlist came from and its page.
    pub setlist_url: Option<String>,
    /// The site named in the attribution line ("setlist.fm", "phish.net").
    pub setlist_source: Option<String>,
    /// Checksum files to include, as (file name, contents).
    pub checksums: Vec<(String, String)>,
}

/// The first value that is set.
fn first<T: Clone>(items: impl IntoIterator<Item = Option<T>>) -> Option<T> {
    items.into_iter().flatten().next()
}

/// Read what the files themselves say: tags, taper names and lengths.
/// `files` should be in track order.
pub fn gather(files: &[PathBuf]) -> Result<ShowInfo> {
    let mut info = ShowInfo::default();
    let mut tags = Vec::new();
    let mut fmt_line = None;
    for (i, f) in files.iter().enumerate() {
        let t = if crate::tags::supported(f) { crate::tags::read(f).unwrap_or_default() } else { Default::default() };
        let a = crate::audio::info(f)?;
        if fmt_line.is_none() {
            let rate = a.format.sample_rate as f64 / 1000.0;
            let rate = if rate.fract() == 0.0 { format!("{rate:.0}") } else { format!("{rate:.1}") };
            fmt_line = Some(format!(
                "{}, {}-bit / {rate} kHz, {} channel{}",
                a.kind.name().to_uppercase(),
                a.format.bits_per_sample,
                a.format.channels,
                if a.format.channels == 1 { "" } else { "s" }
            ));
        }
        let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let parsed = crate::naming::parse(&stem);
        let (disc, track) = match (parsed.as_ref().and_then(|(_, t)| *t), t.track) {
            (Some((d, n)), _) => (d.or(t.disc), n),
            (None, Some(n)) => (t.disc, n),
            (None, None) => (t.disc, i as u32 + 1),
        };
        if info.date.is_none() {
            info.date = first([t.date.as_deref().and_then(ShowDate::parse), parsed.as_ref().and_then(|(n, _)| n.date)]);
        }
        info.tracks.push(TrackInfo {
            path: f.clone(),
            disc,
            track,
            title: t.title.clone(),
            seconds: a.data_len as f64 / a.format.bytes_per_sec() as f64,
            ..Default::default()
        });
        tags.push(t);
    }
    info.format = fmt_line;
    let extra = |key: &str| {
        tags.iter().find_map(|t| t.extra.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone()))
    };
    info.artist = first(tags.iter().map(|t| t.album_artist.clone().or(t.artist.clone())));
    info.venue = extra("VENUE");
    info.city = extra("LOCATION");
    info.source = extra("SOURCE");
    info.lineage = extra("LINEAGE");
    info.taper = extra("TAPER");
    info.transfer = extra("TRANSFERRED_BY").or(extra("TRANSFER"));
    Ok(info)
}

impl ShowInfo {
    /// Fill gaps from a profile (it never overrides what the files say).
    pub fn apply_profile(&mut self, p: &Profile) {
        let fill = |slot: &mut Option<String>, v: &Option<String>| {
            if slot.is_none() {
                slot.clone_from(v);
            }
        };
        let taper = match (&p.taper, &p.email) {
            (Some(t), Some(e)) => Some(format!("{t} ({e})")),
            (t, _) => t.clone(),
        };
        fill(&mut self.taper, &taper);
        fill(&mut self.source, &p.source);
        fill(&mut self.lineage, &p.lineage);
        fill(&mut self.transfer, &p.transfer);
        if let Some(n) = &p.notes {
            self.notes.push(n.clone());
        }
    }

    /// Use a setlist: venue and city when missing, and song titles when the
    /// tracks are untitled and the song count matches. Returns whether the
    /// songs were matched to the tracks.
    pub fn apply_setlist(&mut self, s: Setlist, overwrite_titles: bool) -> bool {
        if self.venue.is_none() {
            self.venue.clone_from(&s.venue);
        }
        if self.city.is_none() {
            self.city.clone_from(&s.city);
        }
        if self.artist.is_none() && !s.artist.trim().is_empty() {
            self.artist = Some(s.artist.clone());
        }
        if self.date.is_none() {
            self.date = Some(s.date);
        }
        self.setlist_url = Some(s.url.clone());
        self.setlist_source = Some(if s.source.is_empty() { "setlist.fm".into() } else { s.source.clone() });
        self.notes.extend(setlist_notes(&s));
        let untitled = self.tracks.iter().all(|t| t.title.is_none());
        let matched = (untitled || overwrite_titles) && s.song_count() == self.tracks.len() && !self.tracks.is_empty();
        if matched {
            let songs = s.sets.iter().flat_map(|set| set.songs.iter().map(move |so| (set.name.clone(), so)));
            for (t, (set, song)) in self.tracks.iter_mut().zip(songs) {
                t.title = Some(song.name.clone());
                t.segue = song.segue;
                t.set = Some(set);
            }
        } else {
            self.setlist = Some(s);
        }
        matched
    }

    /// The show's line for a track, as written in the list: `d1t01`.
    fn track_label(t: &TrackInfo) -> String {
        match t.disc {
            Some(d) => format!("d{d}t{:02}", t.track),
            None => format!("t{:02}", t.track),
        }
    }

    /// The info file text, in the layout etree and the Live Music Archive are
    /// used to: header lines, then sets with numbered tracks and times (`>`
    /// marks a segue), notes, and the checksum files at the end.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let mut line = |s: &str| {
            out.push_str(s);
            out.push('\n');
        };
        // Header block.
        for v in [&self.artist, &self.date.map(|d| d.long()), &self.venue, &self.city].into_iter().flatten() {
            line(v);
        }
        line("");
        let mut any = false;
        for (k, v) in [
            ("Source", &self.source),
            ("Lineage", &self.lineage),
            ("Taper", &self.taper),
            ("Transfer", &self.transfer),
            ("Format", &self.format),
        ] {
            if let Some(v) = v {
                line(&format!("{k}: {v}"));
                any = true;
            }
        }
        if any {
            line("");
        }
        // Track list, grouped by disc.
        let width = self.tracks.iter().map(|t| t.title.as_deref().unwrap_or("").chars().count() + 2).max().unwrap_or(0);
        let mut disc = None;
        let mut set: Option<&str> = None;
        let mut disc_total = 0.0;
        let total: f64 = self.tracks.iter().map(|t| t.seconds).sum();
        let multi_disc = self.tracks.iter().filter_map(|t| t.disc).collect::<std::collections::BTreeSet<_>>().len() > 1;
        for (i, t) in self.tracks.iter().enumerate() {
            if multi_disc && t.disc != disc {
                if disc.is_some() {
                    line(&format!("{:>w$}", length(disc_total), w = width + 13));
                    line("");
                }
                line(&format!("Disc {}", t.disc.unwrap_or(1)));
                disc = t.disc;
                disc_total = 0.0;
            }
            if let Some(s) = t.set.as_deref() {
                if set != Some(s) {
                    line(&format!("  {s}:"));
                    set = Some(s);
                }
            }
            let title = t.title.clone().unwrap_or_else(|| format!("Track {}", i + 1));
            let title = if t.segue { format!("{title} >") } else { title };
            line(&format!("{}  {:<w$}{:>7}", Self::track_label(t), title, length(t.seconds), w = width));
            disc_total += t.seconds;
        }
        if multi_disc {
            line(&format!("{:>w$}", length(disc_total), w = width + 13));
        }
        if !self.tracks.is_empty() {
            line("");
            line(&format!("Total time: {}", length(total)));
            line("");
        }
        if let Some(s) = &self.setlist {
            line("Setlist:");
            for set in &s.sets {
                let songs: Vec<String> = set
                    .songs
                    .iter()
                    .map(|so| if so.segue { format!("{} >", so.name) } else { so.name.clone() })
                    .collect();
                line(&format!("{}: {}", set.name, songs.join(", ").replace(">,", ">")));
            }
            line("");
        }
        if !self.notes.is_empty() {
            line("Notes:");
            for n in &self.notes {
                line(n);
            }
            line("");
        }
        if let Some(u) = &self.setlist_url {
            line(&format!("Setlist from {}: {u}", self.setlist_source.as_deref().unwrap_or("setlist.fm")));
            line("");
        }
        for (name, text) in &self.checksums {
            line(&format!("{name}:"));
            line(text.trim_end_matches('\n'));
            line("");
        }
        line(&format!("Info file made with TaperTools {}", env!("CARGO_PKG_VERSION")));
        out
    }
}

/// Note lines from a setlist: the show's notes, then each song note (sites
/// often give several songs the same footnote, so songs sharing one are
/// listed together), guests and covers.
pub fn setlist_notes(s: &Setlist) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(i) = &s.info {
        out.extend(i.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string));
    }
    let mut grouped: Vec<(String, Vec<&str>)> = Vec::new();
    for so in s.songs() {
        let mut add = |note: String| match grouped.iter_mut().find(|(n, _)| *n == note) {
            Some((_, songs)) => {
                if !songs.contains(&so.name.as_str()) {
                    songs.push(&so.name);
                }
            }
            None => grouped.push((note, vec![&so.name])),
        };
        if let Some(i) = so.info.as_deref().map(str::trim).filter(|i| !i.is_empty()) {
            add(i.to_string());
        }
        if let Some(g) = &so.guest {
            add(format!("with {g}"));
        }
        if let Some(c) = &so.cover_of {
            add(format!("{c} cover"));
        }
    }
    for (note, songs) in grouped {
        out.push(format!("{}: {note}", songs.join(", ")));
    }
    out
}

/// `m:ss` or `h:mm:ss`, rounded to the nearest second.
pub fn length(seconds: f64) -> String {
    let s = seconds.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Info files are named after the show folder: `gd1977-05-08.sbd.hicks.txt`.
pub fn default_path(folder: &Path) -> PathBuf {
    let name = folder
        .canonicalize()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "info".into());
    folder.join(format!("{name}.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::online::{Set, Song};

    fn show() -> ShowInfo {
        ShowInfo {
            artist: Some("Grateful Dead".into()),
            date: ShowDate::parse("1977-05-08"),
            tracks: (1..=4)
                .map(|n| TrackInfo {
                    disc: Some(if n <= 2 { 1 } else { 2 }),
                    track: if n <= 2 { n } else { n - 2 },
                    seconds: 300.4 + n as f64,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn setlist(n: usize) -> Setlist {
        let song = |name: &str, segue| Song { name: name.into(), segue, cover_of: None, guest: None, info: None };
        let mut sets = vec![Set {
            name: "Set 1".into(),
            songs: vec![song("Scarlet Begonias", true), song("Fire on the Mountain", false)],
        }];
        sets.push(Set { name: "Set 2".into(), songs: vec![song("Estimated Prophet", false)] });
        if n == 4 {
            sets.push(Set { name: "Encore".into(), songs: vec![song("One More Saturday Night", false)] });
        }
        Setlist {
            source: "setlist.fm".into(),
            artist: "Grateful Dead".into(),
            date: ShowDate::parse("1977-05-08").unwrap(),
            venue: Some("Barton Hall".into()),
            city: Some("Ithaca, NY".into()),
            tour: None,
            sets,
            info: None,
            url: "https://www.setlist.fm/setlist/x.html".into(),
            guessed: false,
        }
    }

    #[test]
    fn renders_with_matched_setlist_and_profile() {
        let mut s = show();
        s.apply_profile(&Profile {
            taper: Some("Betty".into()),
            email: Some("b@example.com".into()),
            source: Some("SBD".into()),
            ..Default::default()
        });
        assert!(s.apply_setlist(setlist(4), false));
        let text = s.render();
        for want in [
            "Grateful Dead\n1977-05-08\nBarton Hall\nIthaca, NY\n",
            "Source: SBD\n",
            "Taper: Betty (b@example.com)\n",
            "Disc 1\n  Set 1:\nd1t01  Scarlet Begonias >",
            "  Encore:\nd2t02  One More Saturday Night",
            "Total time: 20:12",
            "Setlist from setlist.fm: https://www.setlist.fm/setlist/x.html",
        ] {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
    }

    #[test]
    fn unmatched_setlist_is_listed_separately() {
        let mut s = show();
        assert!(!s.apply_setlist(setlist(3), false));
        let text = s.render();
        assert!(text.contains("d1t01  Track 1"), "{text}");
        assert!(text.contains("Set 1: Scarlet Begonias > Fire on the Mountain"), "{text}");
    }

    #[test]
    fn setlist_notes_go_into_notes() {
        let mut s = show();
        let mut sl = setlist(4);
        sl.source = "phish.net".into();
        sl.info = Some("First show of the tour.".into());
        sl.sets[0].songs[0].info = Some("acoustic".into());
        sl.sets[0].songs[1].info = Some("acoustic".into());
        sl.sets[1].songs[0].guest = Some("Branford Marsalis".into());
        s.apply_setlist(sl, false);
        let text = s.render();
        for want in [
            "Notes:\nFirst show of the tour.\nScarlet Begonias, Fire on the Mountain: acoustic\nEstimated Prophet: with Branford Marsalis\n",
            "Setlist from phish.net: https://www.setlist.fm/setlist/x.html",
        ] {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
    }

    #[test]
    fn lengths() {
        assert_eq!(length(59.6), "1:00");
        assert_eq!(length(3725.0), "1:02:05");
    }
}
