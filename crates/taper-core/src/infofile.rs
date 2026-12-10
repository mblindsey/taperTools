//! Etree-style info files: the plain-text sheet that travels with a show
//! (artist, date, venue, source, lineage, taper, track list with times,
//! notes). Filled in from the audio, its tags and names, a saved profile
//! and, when available, a setlist from setlist.fm or another
//! [setlist source](crate::setlists), whose show notes go into the notes.
//!
//! The layout follows etree's info file tips and the Live Music Archive's
//! guidelines: the show's four header lines, the source and credit lines,
//! then the tracks under their set (and, optionally, disc) headings with
//! their times, the total time, notes and links. Empty fields leave their
//! line out. [`InfoStyle`] holds the taper's choices: the labels, how times
//! and track numbers are written, and what is added at the end.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::naming::ShowDate;
use crate::online::Setlist;
use crate::profile::Profile;

/// One track of the show, as listed in the info file.
#[derive(Clone, Debug, Default)]
pub struct TrackInfo {
    /// The audio file.
    pub path: PathBuf,
    /// Disc number, from the file name or tags, or from the disc breaks.
    pub disc: Option<u32>,
    /// Track number.
    pub track: u32,
    /// Song title (several songs in one track are joined with " > ").
    pub title: Option<String>,
    /// Song continues into the next track.
    pub segue: bool,
    /// Set the song belongs to ("Set 1", "Encore").
    pub set: Option<String>,
    /// A new disc starts with this track (the taper's choice).
    pub new_disc: bool,
    /// Length in seconds.
    pub seconds: f64,
}

/// How times are written after each track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimeStyle {
    /// `02. Animal [12:59]`
    #[default]
    Brackets,
    /// `02. Animal (12:59)`
    Parens,
    /// The times lined up in a column.
    Column,
    /// No times.
    None,
}

/// How precise the times are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimePrecision {
    /// `12:59`, or `1:02:05` past an hour.
    #[default]
    Seconds,
    /// `12:59.38`: minutes, seconds and CD frames (75 a second), as
    /// shntool and CD Wave write them.
    Frames,
}

/// How tracks are numbered when the show is laid out on discs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Numbering {
    /// 01 again on each disc, as the `d2t01` file names are.
    #[default]
    PerDisc,
    /// One run of numbers through the whole show.
    RunOn,
}

/// What comes before each title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrackLabel {
    /// `01. Animal`
    #[default]
    Dotted,
    /// `01 Animal`
    Plain,
    /// `t01 Animal`
    Track,
    /// `d1t01 Animal`
    DiscTrack,
}

/// How the venue and city are written in the header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HeaderStyle {
    /// Artist, date, venue and city on four lines (the Live Music
    /// Archive's fields, in order).
    #[default]
    Lines,
    /// `Venue - City, ST` on one line.
    VenueCity,
}

/// A taper's choices for the info file: the labels and how the track list
/// is written. Saved with each show, and in a profile as its default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoStyle {
    /// The taper's line (archive.org's `taper`, "Taped by").
    pub taper_label: String,
    /// The transferer's line (archive.org's `transferer`).
    pub transfer_label: String,
    /// The line saying where the microphones were.
    pub location_label: String,
    /// The line with the format the show was recorded in.
    pub recorded_label: String,
    /// The line with the format of these files.
    pub seeded_label: String,
    pub time: TimeStyle,
    pub precision: TimePrecision,
    pub numbering: Numbering,
    pub label: TrackLabel,
    pub header: HeaderStyle,
    /// Lay the tracks out on discs, with a heading and time per disc.
    pub discs: bool,
    /// The discs' size in minutes: 80 or 74.
    pub disc_minutes: u32,
    /// Add the checksum files' contents at the end (they are written as
    /// their own files either way).
    pub checksums: bool,
    /// Add an `shntool len` table of the files at the end.
    pub len_table: bool,
    /// Add notes on what TaperTools did: fades, EQ, external plugins,
    /// normalizing, dither, resampling, the format change, sector
    /// boundaries. On unless the taper turns it off.
    pub seed_notes: bool,
    /// Tags in plain ASCII, for old players.
    pub ascii_tags: bool,
}

impl Default for InfoStyle {
    fn default() -> Self {
        InfoStyle {
            taper_label: "Recorded by".into(),
            transfer_label: "Transferred by".into(),
            location_label: "Location".into(),
            recorded_label: "Recorded @".into(),
            seeded_label: "Seeded @".into(),
            time: TimeStyle::default(),
            precision: TimePrecision::default(),
            numbering: Numbering::default(),
            label: TrackLabel::default(),
            header: HeaderStyle::default(),
            discs: false,
            disc_minutes: 80,
            checksums: false,
            len_table: false,
            seed_notes: true,
            ascii_tags: false,
        }
    }
}

/// `label value`: a label ending in `@`, `:` or `=` is followed by a space,
/// any other by `: `. An empty label hides the line.
fn labeled(label: &str, value: &str) -> Option<String> {
    let l = label.trim();
    if l.is_empty() {
        return None;
    }
    Some(if l.ends_with(['@', ':', '=']) { format!("{l} {value}") } else { format!("{l}: {value}") })
}

/// CD frames (sectors) a second.
pub const CD_FRAMES_PER_SEC: u64 = 75;

/// What a disc holds, in CD frames: 79:57.74 on an 80-minute CD-R, 74:00
/// on a 74-minute one.
pub fn disc_capacity(minutes: u32) -> u64 {
    if minutes >= 80 {
        359_849
    } else {
        u64::from(minutes) * 60 * CD_FRAMES_PER_SEC
    }
}

/// A track's length in CD frames, as a burner writes it: rounded up to a
/// whole sector.
pub fn cd_frames(seconds: f64) -> u64 {
    (seconds * CD_FRAMES_PER_SEC as f64 - 1e-6).ceil().max(0.0) as u64
}

/// A length from CD frames: `m:ss.ff` (minutes past 59 are kept, as
/// shntool writes them).
pub fn frames_length(frames: u64) -> String {
    let s = frames / CD_FRAMES_PER_SEC;
    format!("{}:{:02}.{:02}", s / 60, s % 60, frames % CD_FRAMES_PER_SEC)
}

/// Disc breaks for `tracks` as (seconds, set, segue): `true` where a new
/// disc should start. Uses as few discs as the show fits on; among those
/// layouts, it prefers breaks at set boundaries, then breaks after a track
/// that doesn't segue, so a segue is split only when nothing else fits. A
/// track longer than a disc gets one to itself.
pub fn suggest_discs(tracks: &[(f64, Option<&str>, bool)], minutes: u32) -> Vec<bool> {
    let cap = disc_capacity(minutes);
    let n = tracks.len();
    let frames: Vec<u64> = tracks.iter().map(|t| cd_frames(t.0)).collect();
    // What starting a disc at track b costs.
    let penalty = |b: usize| -> u64 {
        if b == 0 || tracks[b].1 != tracks[b - 1].1 {
            0
        } else if !tracks[b - 1].2 {
            10
        } else {
            100
        }
    };
    // best[i] = (discs, penalty) for tracks i.. ; next[i] = where the
    // disc after the one starting at i begins.
    let mut best = vec![(0u64, 0u64); n + 1];
    let mut next = vec![n; n + 1];
    for i in (0..n).rev() {
        let mut used = 0;
        let mut choice: Option<((u64, u64), usize)> = None;
        for j in i + 1..=n {
            used += frames[j - 1];
            if used > cap && j > i + 1 {
                break;
            }
            let (d, p) = best[j];
            let cost = (d + 1, p + if j < n { penalty(j) } else { 0 });
            if !choice.is_some_and(|(c, _)| cost >= c) {
                choice = Some((cost, j));
            }
        }
        let (cost, j) = choice.unwrap_or(((1, 0), i + 1));
        best[i] = cost;
        next[i] = j;
    }
    let mut breaks = vec![false; n];
    let mut i = 0;
    while i < n {
        let j = next[i];
        if j < n {
            breaks[j] = true;
        }
        i = j;
    }
    breaks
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
    /// "City, ST" or "City, Country" (archive.org's `coverage`).
    pub city: Option<String>,
    /// Recording chain (microphones > preamp > recorder).
    pub source: Option<String>,
    /// Transfer chain from the recorder to these files.
    pub lineage: Option<String>,
    /// Where the microphones were ("SBD cage", "FOB, 20 ft, center").
    pub mic_location: Option<String>,
    /// Who recorded it.
    pub taper: Option<String>,
    /// Who transferred it.
    pub transfer: Option<String>,
    /// The format the show was recorded in.
    pub format_recorded: Option<String>,
    /// The format of these files, e.g. "FLAC (level 8), 24-bit / 48 kHz, stereo".
    pub format_seeded: Option<String>,
    /// Lines of the taper's own under the header: "Key: value" or free text.
    pub extra_lines: Vec<String>,
    /// Free-form note lines.
    pub notes: Vec<String>,
    /// Notes on how these files were made (dither, fades...).
    pub seed_notes: Vec<String>,
    /// The tracks, in order.
    pub tracks: Vec<TrackInfo>,
    /// Setlist shown separately when it could not be matched to the tracks.
    pub setlist: Option<Setlist>,
    /// Attribution: the site the setlist came from and its page.
    pub setlist_url: Option<String>,
    /// The site named in the attribution line ("setlist.fm", "phish.net").
    pub setlist_source: Option<String>,
    /// The band's site, or its page for this show.
    pub band_site: Option<String>,
    /// Checksum files to include, as (file name, contents).
    pub checksums: Vec<(String, String)>,
    /// An `shntool len` table of the files.
    pub len_table: Option<String>,
    /// Labels and layout.
    pub style: InfoStyle,
}

/// The first value that is set.
fn first<T: Clone>(items: impl IntoIterator<Item = Option<T>>) -> Option<T> {
    items.into_iter().flatten().next()
}

/// "FLAC, 24-bit / 48 kHz, 2 channels" for a file of `kind` holding `fmt`;
/// more than two channels is a polyphonic file.
pub fn format_line(kind: &str, fmt: crate::format::PcmFormat) -> String {
    let rate = fmt.sample_rate as f64 / 1000.0;
    let rate = if rate.fract() == 0.0 { format!("{rate:.0}") } else { format!("{rate:.1}") };
    let poly = if fmt.channels > 2 && kind.eq_ignore_ascii_case("wav") { " (polyphonic)" } else { "" };
    format!(
        "{}, {}-bit{} / {rate} kHz, {} channel{}{poly}",
        kind.to_uppercase(),
        fmt.bits_per_sample,
        if fmt.float { " float" } else { "" },
        fmt.channels,
        if fmt.channels == 1 { "" } else { "s" }
    )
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
            fmt_line = Some(format_line(a.kind.name(), a.format));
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
    info.format_seeded = fmt_line;
    // Files named for more than one disc are laid out by disc.
    info.style.discs = info.tracks.iter().filter_map(|t| t.disc).collect::<std::collections::BTreeSet<_>>().len() > 1;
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

/// What a title looks like in a tag: footnote marks at the end (`*`, `^^`,
/// `#`) dropped, since the notes they point to aren't in the tag; control
/// characters and line breaks gone; spaces collapsed; and, with `ascii`,
/// accents folded, curly quotes straightened and anything else outside
/// ASCII dropped. Segue marks (`>`) stay: tags store any text.
pub fn tag_text(s: &str, ascii: bool) -> String {
    let t: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = strip_footnotes(&t).into_owned();
    if ascii {
        ascii_text(&t)
    } else {
        t
    }
}

/// Text in plain ASCII: accents folded, curly quotes and dashes
/// straightened, anything else outside ASCII dropped.
pub fn ascii_text(s: &str) -> String {
    let t: String = s
        .chars()
        .filter_map(|c| {
            let c = match c {
                '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{2032}' => '\'',
                '\u{201C}' | '\u{201D}' | '\u{201F}' | '\u{2033}' => '"',
                '\u{2013}' | '\u{2014}' => '-',
                c => crate::naming::fold_accent(c),
            };
            c.is_ascii().then_some(c)
        })
        .collect();
    // Keep line breaks (comments can have several lines); tidy the spaces.
    t.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
}

/// A title without the footnote marks at its end ("In Your Eyes *" or
/// "Use Me** >" keep only the title and the segue).
pub fn strip_footnotes(s: &str) -> std::borrow::Cow<'_, str> {
    let t = s.trim_end();
    let (body, segue) = match t.strip_suffix('>') {
        Some(b) => (b.trim_end(), true),
        None => (t, false),
    };
    let stripped = body.trim_end_matches(['*', '^', '#', '+', '~']).trim_end();
    if stripped.len() == body.len() || stripped.is_empty() {
        return std::borrow::Cow::Borrowed(t);
    }
    std::borrow::Cow::Owned(if segue { format!("{stripped} >") } else { stripped.to_string() })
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
        if let Some(x) = &p.extra_lines {
            let mine: Vec<String> = x.lines().map(str::trim_end).map(str::to_string).collect();
            let mine: Vec<String> = trim_blank(mine);
            if !mine.is_empty() {
                let show = std::mem::take(&mut self.extra_lines);
                self.extra_lines = mine;
                if !show.is_empty() {
                    self.extra_lines.push(String::new());
                    self.extra_lines.extend(show);
                }
            }
        }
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
        if self.band_site.is_none() && crate::setlists::is_band_site(&s.source) {
            self.band_site = Some(s.url.clone());
        }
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

    /// Each track's disc: from the disc breaks when any are set, else as
    /// the files are named (`None` when the show isn't laid out on discs).
    pub fn discs(&self) -> Vec<Option<u32>> {
        if !self.style.discs {
            return vec![None; self.tracks.len()];
        }
        if self.tracks.iter().any(|t| t.new_disc) || self.tracks.iter().all(|t| t.disc.is_none()) {
            let mut d = 1;
            return self
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    if t.new_disc && i > 0 {
                        d += 1;
                    }
                    Some(d)
                })
                .collect();
        }
        self.tracks.iter().map(|t| Some(t.disc.unwrap_or(1))).collect()
    }

    /// Each disc's number and length in CD frames, in order.
    pub fn disc_lengths(&self) -> Vec<(u32, u64)> {
        let mut out: Vec<(u32, u64)> = Vec::new();
        for (t, d) in self.tracks.iter().zip(self.discs()) {
            let Some(d) = d else { continue };
            match out.last_mut() {
                Some((n, f)) if *n == d => *f += cd_frames(t.seconds),
                _ => out.push((d, cd_frames(t.seconds))),
            }
        }
        out
    }

    /// Discs that don't fit on a disc of the chosen size.
    pub fn overfull_discs(&self) -> Vec<(u32, u64)> {
        let cap = disc_capacity(self.style.disc_minutes);
        self.disc_lengths().into_iter().filter(|(_, f)| *f > cap).collect()
    }

    /// A length as the style writes it.
    fn time(&self, seconds: f64) -> String {
        match self.style.precision {
            TimePrecision::Seconds => length(seconds),
            TimePrecision::Frames => frames_length(cd_frames(seconds)),
        }
    }

    /// `text [time]`, `text (time)` or plain text; column times are added
    /// by the caller.
    fn with_time(&self, text: &str, time: &str) -> String {
        match self.style.time {
            TimeStyle::Brackets => format!("{text} [{time}]"),
            TimeStyle::Parens => format!("{text} ({time})"),
            TimeStyle::Column | TimeStyle::None => text.to_string(),
        }
    }

    /// The info file text, in the layout etree and the Live Music Archive are
    /// used to: header lines, credits, then sets with numbered tracks and
    /// times (`>` marks a segue), the total, notes and links. Footnote marks
    /// typed into titles (`*`, `^`) are kept here.
    pub fn render(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        let st = &self.style;
        // Header block.
        let date = self.date.map(|d| d.long());
        match st.header {
            HeaderStyle::Lines => {
                out.extend([&self.artist, &date, &self.venue, &self.city].into_iter().flatten().cloned());
            }
            HeaderStyle::VenueCity => {
                out.extend([&self.artist, &date].into_iter().flatten().cloned());
                let place = [&self.venue, &self.city].into_iter().flatten().cloned().collect::<Vec<_>>().join(" - ");
                if !place.is_empty() {
                    out.push(place);
                }
            }
        }
        out.push(String::new());
        let credits: Vec<String> = [
            ("Source", &self.source),
            ("Lineage", &self.lineage),
            (st.location_label.as_str(), &self.mic_location),
            (st.taper_label.as_str(), &self.taper),
            (st.transfer_label.as_str(), &self.transfer),
            (st.recorded_label.as_str(), &self.format_recorded),
            (st.seeded_label.as_str(), &self.format_seeded),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).and_then(|v| labeled(k, v)))
        .collect();
        if !credits.is_empty() {
            out.extend(credits);
            out.push(String::new());
        }
        let extra = trim_blank(self.extra_lines.clone());
        if !extra.is_empty() {
            out.extend(extra);
            out.push(String::new());
        }
        self.render_tracks(&mut out);
        if let Some(s) = &self.setlist {
            out.push("Setlist:".into());
            for set in &s.sets {
                let songs: Vec<String> = set
                    .songs
                    .iter()
                    .map(|so| if so.segue { format!("{} >", so.name) } else { so.name.clone() })
                    .collect();
                let songs = songs.join(", ").replace(">,", ">");
                // A set with no name (the Live Music Archive's track list)
                // is the songs alone.
                out.push(if set.name.trim().is_empty() { songs } else { format!("{}: {songs}", set.name) });
            }
            out.push(String::new());
        }
        let mut notes = self.disc_notes();
        notes.extend(self.notes.iter().cloned());
        if !notes.is_empty() {
            out.push("Notes:".into());
            out.extend(notes);
            out.push(String::new());
        }
        if !self.seed_notes.is_empty() {
            out.push(SEED_NOTES.into());
            out.extend(self.seed_notes.iter().map(|n| format!("- {n}")));
            out.push(String::new());
        }
        let mut links = false;
        if let Some(u) = self.band_site.as_deref().filter(|u| !u.trim().is_empty()) {
            out.push(format!("Band Site: {}", u.trim()));
            links = true;
        }
        if let Some(u) = &self.setlist_url {
            out.push(format!("Setlist from {}: {u}", self.setlist_source.as_deref().unwrap_or("setlist.fm")));
            links = true;
        }
        if links {
            out.push(String::new());
        }
        for (name, text) in &self.checksums {
            out.push(format!("{name}:"));
            out.push(text.trim_end_matches('\n').to_string());
            out.push(String::new());
        }
        if let Some(t) = &self.len_table {
            out.push(t.trim_end_matches('\n').to_string());
            out.push(String::new());
        }
        out.push(format!("Info file made with TaperTools {}", env!("CARGO_PKG_VERSION")));
        let mut text = out.join("\n");
        text.push('\n');
        text
    }

    /// "Disc 2 needs an 80-minute CD-R" for each disc past 74 minutes.
    fn disc_notes(&self) -> Vec<String> {
        if !self.style.discs || self.style.disc_minutes < 80 {
            return Vec::new();
        }
        self.disc_lengths()
            .into_iter()
            // An over-full disc fits no CD-R: Render refuses it (or the
            // taper allowed it), so it gets no note here.
            .filter(|(_, f)| *f > disc_capacity(74) && *f <= disc_capacity(80))
            .map(|(d, _)| format!("Disc {d} needs an 80-minute CD-R."))
            .collect()
    }

    /// The track lines with their set and disc headings, and the total.
    fn render_tracks(&self, out: &mut Vec<String>) {
        if self.tracks.is_empty() {
            return;
        }
        let st = &self.style;
        let discs = self.discs();
        let disc_len = self.disc_lengths();
        // Set lengths, for the headings when the show is on discs: one per
        // heading, found the way the headings are below. A set runs to the
        // next heading, so tracks with no set after it (listed under it)
        // count toward it; tracks before the first heading count toward none.
        let mut set_len: Vec<f64> = Vec::new();
        let mut cur: Option<&str> = None;
        for t in &self.tracks {
            let set = t.set.as_deref().filter(|s| !s.trim().is_empty());
            if set.is_some() && set != cur {
                set_len.push(0.0);
                cur = set;
            }
            if let Some(secs) = set_len.last_mut() {
                *secs += t.seconds;
            }
        }
        // Lines as (text, time); column times are lined up after.
        let mut lines: Vec<(String, Option<String>)> = Vec::new();
        let mut cur_disc = None;
        let mut cur_set: Option<&str> = None;
        // Headings so far, counting this one: set_len[headings - 1].
        let mut headings = 0usize;
        let mut n = 0u32;
        for (i, t) in self.tracks.iter().enumerate() {
            let disc = discs[i];
            let new_disc = disc.is_some() && disc != cur_disc;
            if new_disc {
                if !lines.is_empty() {
                    lines.push((String::new(), None));
                }
                let d = disc.unwrap_or(1);
                let frames = disc_len.iter().find(|(k, _)| *k == d).map(|(_, f)| *f).unwrap_or(0);
                lines.push((format!("Disc {d}"), Some(self.time(frames as f64 / CD_FRAMES_PER_SEC as f64))));
                cur_disc = disc;
                if st.numbering == Numbering::PerDisc {
                    n = 0;
                }
            }
            let set = t.set.as_deref().filter(|s| !s.trim().is_empty());
            let set_changed = set.is_some() && set != cur_set;
            if set_changed {
                headings += 1;
            }
            if set_changed || (new_disc && set.is_some()) {
                if !lines.is_empty() && !new_disc {
                    lines.push((String::new(), None));
                }
                let name = set.unwrap_or_default().trim().trim_end_matches(':').to_string();
                let name = if set_changed { name } else { format!("{name} (cont.)") };
                // Set times are shown when the show is on discs (a set can
                // span two).
                let time =
                    (st.discs && set_changed).then(|| set_len.get(headings - 1).map(|s| self.time(*s))).flatten();
                lines.push((name, time));
                cur_set = set;
            }
            n += 1;
            let label = match st.label {
                TrackLabel::Dotted => format!("{n:02}."),
                TrackLabel::Plain => format!("{n:02}"),
                TrackLabel::Track => format!("t{n:02}"),
                TrackLabel::DiscTrack => format!("d{}t{n:02}", disc.unwrap_or(1)),
            };
            let title = t.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("?");
            let title =
                if t.segue && !title.trim_end().ends_with('>') { format!("{title} >") } else { title.to_string() };
            lines.push((format!("{label} {title}"), Some(self.time(t.seconds))));
        }
        let width = lines.iter().filter(|(_, t)| t.is_some()).map(|(s, _)| s.chars().count()).max().unwrap_or(0);
        for (text, time) in lines {
            out.push(match (time, st.time) {
                (Some(tm), TimeStyle::Column) => {
                    let pad = width + 2 - text.chars().count();
                    format!("{text}{}{tm:>9}", " ".repeat(pad)).trim_end().to_string()
                }
                (Some(tm), _) => self.with_time(&text, &tm),
                (None, _) => text,
            });
        }
        out.push(String::new());
        let total: f64 = self.tracks.iter().map(|t| t.seconds).sum();
        if st.time != TimeStyle::None {
            out.push(format!("Total time: {}", self.time(total)));
            out.push(String::new());
        }
    }
}

/// Lines without blank ones at either end.
fn trim_blank(mut v: Vec<String>) -> Vec<String> {
    while v.first().is_some_and(|l| l.trim().is_empty()) {
        v.remove(0);
    }
    while v.last().is_some_and(|l| l.trim().is_empty()) {
        v.pop();
    }
    v
}

/// The track lines of an info file, read back: each title (footnote marks
/// and segues kept) in order. A track line starts with a number (`01.`,
/// `1.`, `01`, `t01`, `d1t01`) and may end with a time (`[12:59]`,
/// `(12:59)` or a time on its own); set and disc headings are skipped.
pub fn track_titles(text: &str) -> Vec<String> {
    text.lines().filter_map(track_line_title).collect()
}

/// The title on one track line, or `None` for any other line.
pub fn track_line_title(line: &str) -> Option<String> {
    let l = line.trim();
    let rest = strip_track_label(l)?;
    let mut t = rest.trim().to_string();
    // A time at the end: "[12:59]", "(12:59)" or "12:59".
    for (open, close) in [('[', ']'), ('(', ')')] {
        if t.ends_with(close) {
            if let Some(p) = t.rfind(open) {
                if is_time(&t[p + 1..t.len() - 1]) {
                    t.truncate(p);
                }
            }
        }
    }
    if let Some(p) = t.rfind(char::is_whitespace) {
        if is_time(t[p..].trim()) {
            t.truncate(p);
        }
    }
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// What follows a track label (`01.`, `01`, `t01`, `d1t01`), if the line
/// starts with one.
fn strip_track_label(l: &str) -> Option<&str> {
    let lower = l.to_ascii_lowercase();
    let mut i = 0;
    let b = lower.as_bytes();
    if b.first() == Some(&b'd') {
        let dn = b[1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if dn > 0 && b.get(1 + dn) == Some(&b't') {
            i = 2 + dn;
        }
    } else if b.first() == Some(&b't') {
        i = 1;
    }
    let digits = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let mut j = i + digits;
    if b.get(j) == Some(&b'.') || b.get(j) == Some(&b')') {
        j += 1;
    }
    // A separator must follow: "01. Animal", "01 Animal", "d1t01 - Animal".
    let rest = &l[j..];
    if !rest.starts_with(char::is_whitespace) && !rest.starts_with('-') {
        return None;
    }
    // "12:59" alone isn't a track line.
    if is_time(l.split_whitespace().next().unwrap_or("")) {
        return None;
    }
    Some(rest.trim_start().trim_start_matches('-').trim_start())
}

/// `m:ss`, `h:mm:ss` or `m:ss.ff`.
pub(crate) fn is_time(s: &str) -> bool {
    let s = s.trim();
    let (main, frac) = match s.split_once('.') {
        Some((m, f)) => (m, Some(f)),
        None => (s, None),
    };
    let parts: Vec<&str> = main.split(':').collect();
    (2..=3).contains(&parts.len())
        && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        && frac.map_or(true, |f| !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()))
}

/// The run of lines from the first track, set or disc heading to the
/// "Total time" line, as (first line, last line) indexes.
fn track_block(lines: &[&str]) -> Option<(usize, usize)> {
    let first_track = lines.iter().position(|l| track_line_title(l).is_some())?;
    let mut start = first_track;
    // Headings just above the first track (sets, discs).
    while start > 0 && !lines[start - 1].trim().is_empty() {
        start -= 1;
    }
    let last_track = lines.iter().rposition(|l| track_line_title(l).is_some())?;
    let end = lines[last_track..]
        .iter()
        .position(|l| l.trim_start().starts_with("Total time"))
        .map(|p| last_track + p)
        .unwrap_or(last_track);
    Some((start, end))
}

/// A hand-edited info file with its track list replaced by the one in
/// `generated`, keeping the footnote marks typed after each title (by
/// position). Everything outside the track list stays as typed.
pub fn replace_tracks(edited: &str, generated: &str) -> String {
    let old: Vec<&str> = edited.lines().collect();
    let new: Vec<&str> = generated.lines().collect();
    let (Some((os, oe)), Some((ns, ne))) = (track_block(&old), track_block(&new)) else {
        return edited.to_string();
    };
    let marks: Vec<String> = old[os..=oe]
        .iter()
        .filter_map(|l| track_line_title(l))
        .map(|t| {
            let core = strip_footnotes(&t).into_owned();
            let core = core.trim_end_matches('>').trim_end();
            let body = t.trim_end_matches('>').trim_end();
            body.strip_prefix(core).unwrap_or("").trim().to_string()
        })
        .collect();
    let mut k = 0;
    let block: Vec<String> = new[ns..=ne]
        .iter()
        .map(|l| {
            let Some(title) = track_line_title(l) else { return l.to_string() };
            let mark = marks.get(k).cloned().unwrap_or_default();
            k += 1;
            if mark.is_empty() {
                return l.to_string();
            }
            let bare = title.trim_end_matches('>').trim_end();
            let marked = if title.ends_with('>') { format!("{bare} {mark} >") } else { format!("{bare} {mark}") };
            l.replacen(&title, &marked, 1)
        })
        .collect();
    let mut out: Vec<String> = old[..os].iter().map(|s| s.to_string()).collect();
    out.extend(block);
    out.extend(old[oe + 1..].iter().map(|s| s.to_string()));
    let mut text = out.join("\n");
    if edited.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// The Seed notes block's heading.
const SEED_NOTES: &str = "Seed notes:";

/// The labels of the lines TaperTools fills in by itself (Recorded @ and
/// Seeded @): the ones [`refresh_lines`] keeps up to date.
pub fn generated_labels(st: &InfoStyle) -> Vec<String> {
    [&st.recorded_label, &st.seeded_label].into_iter().filter_map(|l| labeled(l, "")).collect()
}

/// Bring the generated lines (those starting with one of `prefixes`, see
/// [`generated_labels`]) of a hand-edited info file up to date, and its
/// `base` with it. `base` is the info file as TaperTools made it when the
/// hand edits started (or last caught up) and `generated` as it makes it
/// now. A line still as it was in `base` takes its new value (or goes, or
/// comes, after the line it follows in `generated`); a line the taper
/// changed stays as they typed it. The Seed notes block is kept up to date
/// the same way, as a whole. Returns the new text and base.
pub fn refresh_lines(edited: &str, base: &str, generated: &str, prefixes: &[String]) -> (String, String) {
    let line_of = |text: &str, prefix: &str| text.lines().find(|l| l.starts_with(prefix)).map(str::to_string);
    let mut text: Vec<String> = edited.lines().map(str::to_string).collect();
    let mut new_base: Vec<String> = base.lines().map(str::to_string).collect();
    let gen: Vec<&str> = generated.lines().collect();
    for prefix in prefixes {
        let old = line_of(base, prefix);
        let new = line_of(generated, prefix);
        if old == new {
            continue;
        }
        match (old, new) {
            (Some(old), new) => {
                for lines in [&mut text, &mut new_base] {
                    if let Some(i) = lines.iter().position(|l| *l == old) {
                        match &new {
                            Some(n) => lines[i] = n.clone(),
                            None => {
                                lines.remove(i);
                            }
                        }
                    }
                }
            }
            (None, Some(new)) => {
                // A new line goes after the line it follows in `generated`,
                // when that line is still there.
                let Some(at) = gen.iter().position(|l| *l == new) else { continue };
                let Some(before) = at.checked_sub(1).map(|i| gen[i]) else { continue };
                for lines in [&mut text, &mut new_base] {
                    if let Some(i) = lines.iter().position(|l| l == before) {
                        lines.insert(i + 1, new.clone());
                    }
                }
            }
            (None, None) => {}
        }
    }
    // The Seed notes block, the same way: as a whole.
    let block = |lines: &[String]| -> Option<(usize, usize)> {
        let start = lines.iter().position(|l| l == SEED_NOTES)?;
        let len = lines[start..].iter().position(|l| l.trim().is_empty()).unwrap_or(lines.len() - start);
        Some((start, start + len))
    };
    let gen_lines: Vec<String> = gen.iter().map(|l| l.to_string()).collect();
    let old = block(&new_base).map(|(a, b)| new_base[a..b].to_vec());
    let new = block(&gen_lines).map(|(a, b)| gen_lines[a..b].to_vec());
    if old != new {
        for lines in [&mut text, &mut new_base] {
            match (&old, &new) {
                (Some(o), new) => {
                    let Some(at) = (0..lines.len()).find(|&i| lines[i..].starts_with(o)) else { continue };
                    match new {
                        Some(n) => {
                            lines.splice(at..at + o.len(), n.iter().cloned());
                        }
                        None => {
                            let end = (at + o.len() + 1).min(lines.len());
                            let end = if lines.get(at + o.len()).is_some_and(|l| l.trim().is_empty()) {
                                end
                            } else {
                                at + o.len()
                            };
                            lines.drain(at..end);
                        }
                    }
                }
                (None, Some(n)) => {
                    // Before the line that follows it in `generated`.
                    let (_, b) = block(&gen_lines).unwrap_or_default();
                    let Some(next) = gen_lines[b..].iter().find(|l| !l.trim().is_empty()) else { continue };
                    let Some(at) = lines.iter().position(|l| l == next) else { continue };
                    let mut add = n.clone();
                    add.push(String::new());
                    lines.splice(at..at, add);
                }
                (None, None) => {}
            }
        }
    }
    let join = |lines: Vec<String>, like: &str| {
        let mut t = lines.join("\n");
        if like.ends_with('\n') {
            t.push('\n');
        }
        t
    };
    (join(text, edited), join(new_base, base))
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
        s.style.discs = true;
        s.style.label = TrackLabel::DiscTrack;
        let text = s.render();
        for want in [
            "Grateful Dead\n1977-05-08\nBarton Hall\nIthaca, NY\n",
            "Source: SBD\n",
            "Recorded by: Betty (b@example.com)\n",
            "Disc 1 [10:04]\nSet 1 [10:04]\nd1t01 Scarlet Begonias > [5:01]",
            "Encore [5:04]\nd2t02 One More Saturday Night [5:04]",
            "Total time: 20:12",
            "Setlist from setlist.fm: https://www.setlist.fm/setlist/x.html",
        ] {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
    }

    #[test]
    fn set_times_skip_tracks_with_no_set() {
        // Tuning before Set 1 and between the sets has no set; each set's
        // heading still shows its own time, with the tuning after it.
        let mut s = show();
        for (t, set) in s.tracks.iter_mut().zip([None, Some("Set 1"), None, Some("Set 2")]) {
            t.set = set.map(str::to_string);
        }
        s.tracks[1].seconds = 600.0;
        s.tracks[2].seconds = 60.0;
        s.tracks[3].seconds = 420.0;
        s.style.discs = true;
        let text = s.render();
        for want in ["Set 1 [11:00]\n", "Set 2 [7:00]\n"] {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
    }

    #[test]
    fn unmatched_setlist_is_listed_separately() {
        let mut s = show();
        assert!(!s.apply_setlist(setlist(3), false));
        let text = s.render();
        assert!(text.contains("01. ? [5:01]"), "{text}");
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
    fn times_labels_and_columns() {
        let mut s = show();
        s.tracks[0].title = Some("Jack Straw".into());
        s.style.time = TimeStyle::Column;
        s.style.precision = TimePrecision::Frames;
        s.style.header = HeaderStyle::VenueCity;
        s.venue = Some("Barton Hall".into());
        s.city = Some("Ithaca, NY".into());
        s.style.taper_label = String::new();
        s.taper = Some("hidden".into());
        let text = s.render();
        assert!(text.contains("Barton Hall - Ithaca, NY\n"), "{text}");
        assert!(!text.contains("hidden"), "an empty label hides its line:\n{text}");
        assert!(text.contains("01. Jack Straw    5:01.30\n02. ?             5:02.30\n"), "{text}");
        assert_eq!(frames_length(cd_frames(3725.0)), "62:05.00");
    }

    #[test]
    fn track_lines_read_back() {
        for (line, want) in [
            ("01. Animal [12:59]", Some("Animal")),
            ("d1t02 Jack Straw   05:46.54", Some("Jack Straw")),
            ("1. Mike's Song >            (06:18)", Some("Mike's Song >")),
            ("08. In Your Eyes * (16:31)", Some("In Your Eyes *")),
            ("t03 - Silver Rising", Some("Silver Rising")),
            ("Set 1 [1:29:00]", None),
            ("Disc 2", None),
            ("12:59", None),
            ("2026-11-04", None),
        ] {
            assert_eq!(track_line_title(line).as_deref(), want, "{line}");
        }
    }

    #[test]
    fn lengths() {
        assert_eq!(length(59.6), "1:00");
        assert_eq!(length(3725.0), "1:02:05");
    }

    #[test]
    fn hand_edits_keep_up_with_untouched_generated_lines() {
        let st = InfoStyle::default();
        let prefixes = generated_labels(&st);
        let base = "Band\n\nSource: mics\nRecorded @ WAV, mono\nSeeded @ MP3, 48 kHz, 2 channels\n\nNotes:\n";
        // The taper fixed the Recorded @ line and added a note.
        let edited =
            "Band\n\nSource: mics\nRecorded @ 4-track poly, my words\nSeeded @ MP3, 48 kHz, 2 channels\n\nNotes:\nhi\n";
        let generated = "Band\n\nSource: mics\nRecorded @ WAV (BWF), 4-track poly WAV\nSeeded @ FLAC (level 8), 16-bit / 48 kHz, stereo\n\nNotes:\n";
        let (text, new_base) = refresh_lines(edited, base, generated, &prefixes);
        assert_eq!(
            text,
            "Band\n\nSource: mics\nRecorded @ 4-track poly, my words\nSeeded @ FLAC (level 8), 16-bit / 48 kHz, stereo\n\nNotes:\nhi\n"
        );
        assert_eq!(new_base, generated, "the base catches up, so nothing else looks changed");
        // A line that comes (or goes) follows too.
        let gone = "Band\n\nSource: mics\n\nNotes:\n";
        let (text, _) = refresh_lines(base, base, gone, &prefixes);
        assert_eq!(text, gone);
        let (text, _) = refresh_lines(gone, gone, base, &prefixes);
        assert_eq!(text, base);
        // The Seed notes follow as a block, unless the taper changed them.
        let base = "Band\n\nNotes:\nx\n\nSeed notes:\n- Converted from WAV to FLAC (level 8)\n\nInfo file made with TaperTools\n";
        let gen =
            "Band\n\nNotes:\nx\n\nSeed notes:\n- EQ\n- Converted from WAV to MP3\n\nInfo file made with TaperTools\n";
        let edited = base.replace("Notes:\nx", "Notes:\nx\ny");
        assert_eq!(refresh_lines(&edited, base, gen, &prefixes).0, gen.replace("Notes:\nx", "Notes:\nx\ny"));
        let mine = base.replace("level 8)", "level 8), by me");
        assert_eq!(refresh_lines(&mine, base, gen, &prefixes).0, mine);
        let none = "Band\n\nNotes:\nx\n\nInfo file made with TaperTools\n";
        assert_eq!(refresh_lines(base, base, none, &prefixes).0, none);
        assert_eq!(refresh_lines(none, none, gen, &prefixes).0, gen);
    }
}
