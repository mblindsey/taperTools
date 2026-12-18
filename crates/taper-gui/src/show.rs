//! The Show info tab: who recorded it (saved profiles), what the show was
//! (artist, date, venue...), the setlist, and a preview of the info file.
//! Nothing here writes files: Render writes the info file and the tags
//! from these details.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use super::*;
use taper_core::infofile::{self, HeaderStyle, InfoStyle, Numbering, ShowInfo, TimePrecision, TimeStyle, TrackLabel};
use taper_core::infolines::Source;
use taper_core::online::Setlist;
use taper_core::project::{Generated, PlannedTrack, Recording, Show as SavedShow};

/// A lookup's answer: setlists found online (one per site that had the
/// show; the first is used) or why none, and the sites that couldn't be
/// read, to open in the browser instead.
#[derive(Default)]
struct Lookup {
    found: Vec<Setlist>,
    /// Why nothing was found (starting with [`NOT_FOUND`] when the show
    /// just isn't online, so nearby shows can be offered).
    problem: Option<String>,
    browser: Vec<taper_core::setlists::BrowserLink>,
}

impl Lookup {
    fn one(r: Result<Setlist, String>) -> Lookup {
        match r {
            Ok(s) => Lookup { found: vec![s], ..Default::default() },
            Err(e) => Lookup { problem: Some(e), ..Default::default() },
        }
    }
}

/// Starts a lookup's answer when nothing was found for the date, so nearby
/// shows can be offered.
const NOT_FOUND: &str = "\u{0}not found\u{0}";

/// How many days either side of the show to look for a nearby one.
const NEARBY_DAYS: u32 = 3;

/// An online abbreviation lookup's answer: band, abbreviation, where it
/// came from, and notes on lookups that failed.
type AbbrAnswer = (String, String, String, Vec<String>);

#[derive(Default)]
pub(crate) struct ShowState {
    pub artist: String,
    /// The band's abbreviation for file and folder names.
    pub abbr: String,
    /// The abbreviation was filled in by TaperBench (not typed), so it
    /// follows the artist.
    pub abbr_auto: bool,
    /// Where the abbreviation came from ("built-in list", "etree wiki").
    pub abbr_source: String,
    /// The band the abbreviation was filled in for.
    abbr_for: String,
    /// What goes after the date in file and folder names.
    pub name_extra: String,
    /// An online abbreviation lookup: (band, abbreviation, where from, notes).
    abbr_rx: Option<Receiver<AbbrAnswer>>,
    /// Album title for the tags; empty uses "date venue".
    pub album: String,
    pub date: String,
    pub venue: String,
    pub city: String,
    pub genre: String,
    pub source: String,
    pub lineage: String,
    pub taper: String,
    pub transfer: String,
    /// Info file notes (one per line); also the tags' comment.
    pub notes: String,
    /// The cover: the show photo that is the tracks' album art (see
    /// [`crate::show_photos`]).
    pub cover: Option<PathBuf>,
    /// The show's other photos.
    pub photos: Vec<PathBuf>,
    /// Previews of the photos that egui can't load itself (HEIC).
    pub thumbs: crate::show_photos::Thumbs,
    /// Photos dropped or picked that couldn't be used, and why.
    pub photo_problem: String,
    /// A setlist page to read instead of looking the show up.
    pub setlist_url: String,
    /// The songs, one per line (" >" at the end for a segue). Filled from
    /// the lookup when there is one; the person can type or fix it.
    pub setlist_text: String,
    /// Add " >" to songs that go straight into the next one.
    pub segues: bool,
    /// Where the setlist came from (site and page), for the info file.
    pub setlist_site: String,
    pub setlist_page: String,
    /// What the lookup found or what went wrong.
    pub setlist_note: String,
    /// The last setlist found as (set, song, segue), to redo the text when
    /// "segues" changes.
    found: Vec<(Option<String>, String, bool)>,
    /// The text as last filled from `found`, to tell whether it was edited.
    filled: String,
    /// What the recorder wrote into the recording's first file (BWF,
    /// iXML, markers, timecode), shown for reference.
    pub recorder: Option<taper_core::bwf::RecorderMeta>,
    /// Where the microphones were.
    pub mic_location: String,
    /// The formats as typed; empty ones are filled in.
    pub format_recorded: String,
    pub format_seeded: String,
    /// Lines of your own under the header.
    pub extra_lines: String,
    /// The band's site, or its page for this show.
    pub band_site: String,
    /// The user's own setlist sources (Setlist › My setlist sources).
    pub sources: crate::setlist_sources::SourcesState,
    /// The last lookup by date found nothing: offer nearby shows.
    pub offer_nearby: bool,
    /// The lookup running is for nearby shows, not this one.
    nearby: bool,
    /// The other sites' setlists from the last lookup, to use instead.
    pub also_found: Vec<Setlist>,
    /// Sites the last lookup couldn't read (robots.txt, a bot check): they
    /// join Search in your browser.
    pub unreadable: Vec<taper_core::setlists::BrowserLink>,
    /// How the info file is laid out.
    pub style: InfoStyle,
    /// The info file as edited by hand, and the one TaperBench made when
    /// the edits started (see [`taper_core::project::Show::info_base`]).
    pub info_text: Option<String>,
    pub info_base: String,
    /// Render even when a disc is over-full.
    pub allow_overfull: bool,
    /// How the recording was recorded, read from its files once.
    recorded_from: Option<(Recording, Option<Source>)>,
    /// "Edit by hand" was unticked: asking before the edits go.
    pub confirm_drop: bool,
    rx: Option<Receiver<Lookup>>,
}

fn fill_empty(field: &mut String, v: Option<String>) {
    if field.trim().is_empty() {
        if let Some(v) = v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            *field = v;
        }
    }
}

/// One line for the info file's notes: the recorder, when it started, and
/// the start timecode.
fn recorder_note(m: &taper_core::bwf::RecorderMeta) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(r) = m.recorder() {
        parts.push(format!("Recorded on {r}"));
    }
    if let Some(b) = m.bext.as_ref().filter(|b| !b.origination_time.is_empty()) {
        parts.push(format!("started {} {}", b.origination_date, b.origination_time).replace("  ", " "));
    }
    if let (Some(tc), Some(rate)) = (m.start_timecode(), m.timecode_rate()) {
        parts.push(format!("timecode {tc} ({})", rate.label()));
    }
    if parts.is_empty() {
        return None;
    }
    let mut s = parts.join(", ");
    if let Some(c) = s.get_mut(0..1) {
        c.make_ascii_uppercase();
    }
    Some(s)
}

impl ShowState {
    /// For tests: a lookup that answers with `found`, as a lookup of the
    /// show's date (`nearby` false) or of nearby shows would.
    #[cfg(test)]
    pub(crate) fn answer_lookup(&mut self, found: Vec<Setlist>, nearby: bool) {
        let (tx, rx) = channel();
        tx.send(Lookup { found, ..Default::default() }).unwrap();
        self.rx = Some(rx);
        self.nearby = nearby;
        self.poll_setlist();
    }

    /// Fill empty fields from a recording's tags, or the date from a
    /// taper-style file or folder name or the date the recorder wrote.
    pub fn prefill(&mut self, path: &Path) {
        self.recorder = taper_core::bwf::read_lenient(path);
        let tags = taper_core::tags::read(path).unwrap_or_default();
        let extra = |k: &str| tags.extra.iter().find(|(kk, _)| kk.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
        fill_empty(&mut self.artist, tags.album_artist.clone().or(tags.artist.clone()));
        fill_empty(&mut self.album, tags.album.clone());
        fill_empty(&mut self.genre, tags.genre.clone());
        fill_empty(&mut self.venue, extra("VENUE"));
        fill_empty(&mut self.city, extra("LOCATION"));
        let named = [path.file_stem(), path.parent().and_then(|p| p.file_name())]
            .into_iter()
            .flatten()
            .find_map(|n| taper_core::naming::parse(&n.to_string_lossy()).and_then(|(s, _)| s.date));
        let recorded = self.recorder.as_ref().and_then(|m| m.date()).and_then(|d| ShowDate::parse(&d));
        let date = tags.date.as_deref().and_then(ShowDate::parse).or(named).or(recorded).map(|d| d.long());
        fill_empty(&mut self.date, date);
    }

    /// The setlist's songs, as the split names use them (set headings
    /// such as "Set 1:" left out).
    pub fn songs(&self) -> Vec<String> {
        SavedShow { setlist: self.setlist_text.clone(), ..Default::default() }.songs()
    }

    /// The setlist found, one song per line under its set's heading.
    fn songs_text(&self) -> String {
        let mut out = Vec::new();
        let mut set = None;
        for (heading, name, segue) in &self.found {
            if heading.is_some() && *heading != set {
                out.push(format!("{}:", heading.as_deref().unwrap_or_default()));
                set.clone_from(heading);
            }
            out.push(if *segue && self.segues { format!("{name} >") } else { name.clone() });
        }
        out.join("\n")
    }

    /// How the recording was recorded (the poly WAV and ISO tracks used,
    /// see [`Source::read`]), read from its files once.
    pub fn recorded_from(&mut self, rec: &Recording) -> Option<Source> {
        if self.recorded_from.as_ref().map(|(r, _)| r) != Some(rec) {
            self.recorded_from = Some((rec.clone(), Source::read(rec)));
        }
        self.recorded_from.as_ref().and_then(|(_, s)| s.clone())
    }

    /// Turn segue marks on or off in a setlist that hasn't been edited.
    pub fn redo_segues(&mut self) {
        if !self.found.is_empty() && self.setlist_text == self.filled {
            self.setlist_text = self.songs_text();
            self.filled = self.setlist_text.clone();
        }
    }

    pub fn looking(&self) -> bool {
        self.rx.is_some()
    }

    /// Look the setlist up in the background: the link when there is one,
    /// otherwise by artist and date.
    pub fn start_setlist(&mut self, keys: taper_core::setlists::Keys, ctx: &egui::Context) {
        let url = self.setlist_url.trim().to_string();
        let artist = self.artist.trim().to_string();
        let date = ShowDate::parse(self.date.trim());
        if url.is_empty() && (artist.is_empty() || date.is_none()) {
            self.setlist_note = "Fill in the artist and the date (or paste the show's setlist link) first.".into();
            return;
        }
        self.nearby = false;
        self.offer_nearby = false;
        self.also_found.clear();
        self.unreadable.clear();
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.setlist_note = "Looking up the setlist…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let opts = taper_core::setlists::Options { keys, ..Default::default() };
            let res = if url.is_empty() {
                // One search, every site that covers the band.
                match taper_core::setlists::search(&opts, &artist, date.unwrap()) {
                    Ok(found) => Lookup {
                        problem: found.found.is_empty().then(|| {
                            format!(
                                "{NOT_FOUND}No setlist found online{}. Try Search in your browser, or type or \
                                 paste the songs below.",
                                if found.report.lines.is_empty() {
                                    String::new()
                                } else {
                                    format!(" ({})", found.report.lines.join("; "))
                                },
                            )
                        }),
                        found: found.found,
                        browser: found.browser,
                    },
                    Err(e) => Lookup::one(Err(format!(
                        "Setlist lookup failed: {e}. Type or paste the songs below, one per line."
                    ))),
                }
            } else {
                Lookup::one(taper_core::setlists::from_url(&opts, &url).map(|(s, _)| s).map_err(|e| e.to_string()))
            };
            let _ = tx.send(res);
            ctx.request_repaint();
        });
    }

    /// A setlist from a Live Music Archive recording names the band's
    /// abbreviation in its link (`gd1977-05-08...`): use it for file and
    /// folder names when the one we have is only the band's initials.
    fn take_abbr_from(&mut self, s: &Setlist) {
        let Some(a) = taper_core::setlists::archive::abbreviation_in(&s.url) else { return };
        let initials = self.abbr_source == taper_core::bands::AbbrSource::Initials.label();
        if (self.abbr_auto && initials) || self.abbr.trim().is_empty() {
            self.abbr = a;
            self.abbr_auto = true;
            self.abbr_source = "Live Music Archive (the setlist's recording)".into();
            self.abbr_for = self.artist.trim().to_string();
        }
    }

    /// Look for the artist's shows a few days either side of the date: many
    /// bands play much the same set night after night, so a nearby show's
    /// songs tell the taper what to listen for.
    pub fn start_nearby(&mut self, keys: taper_core::setlists::Keys, ctx: &egui::Context) {
        let artist = self.artist.trim().to_string();
        let Some(date) = ShowDate::parse(self.date.trim()) else { return };
        if artist.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.nearby = true;
        self.offer_nearby = false;
        self.setlist_note = format!("Looking for {artist}'s shows up to {NEARBY_DAYS} days either side…");
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let opts = taper_core::setlists::Options { keys, ..Default::default() };
            let res = Lookup::one(match taper_core::setlists::lookup_nearby(&opts, &artist, date, NEARBY_DAYS) {
                Ok((Some(s), _)) => Ok(s),
                Ok((None, _)) => Err(format!(
                    "No setlist found for {artist} within {NEARBY_DAYS} days either side either. Type the songs below."
                )),
                Err(e) => Err(format!("Lookup failed: {e}")),
            });
            let _ = tx.send(res);
            ctx.request_repaint();
        });
    }

    /// Look the band's abbreviation up online (the etree wiki's list, then
    /// the Live Music Archive) in the background.
    pub fn lookup_abbr(&mut self, ctx: &egui::Context, store: &taper_core::profile::Store) {
        let band = self.artist.trim().to_string();
        if band.is_empty() || self.abbr_rx.is_some() {
            return;
        }
        let store = store.clone();
        let (tx, rx) = channel();
        self.abbr_rx = Some(rx);
        self.abbr_source = "looking it up…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (a, src, notes) = taper_core::bands::resolve(&store, &band, true);
            let _ = tx.send((band, a, src.label().to_string(), notes));
            ctx.request_repaint();
        });
    }

    /// Take a finished abbreviation lookup, if it's still for this band.
    pub fn poll_abbr(&mut self) {
        let Some(rx) = &self.abbr_rx else { return };
        match rx.try_recv() {
            Ok((band, a, src, notes)) => {
                self.abbr_rx = None;
                if band == self.artist.trim() {
                    self.abbr = a;
                    self.abbr_auto = true;
                    self.abbr_source = if notes.is_empty() { src } else { format!("{src}; {}", notes.join("; ")) };
                } else {
                    self.abbr_source.clear();
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.abbr_rx = None;
                self.abbr_source.clear();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// Keep an abbreviation TaperBench filled in up to date with the
    /// artist, without going online: your list, the built-in list, or the
    /// band's initials. A typed one is left alone, and so is the box while
    /// you're typing in it (`editing`): emptying it to type another isn't
    /// a reason to fill it in again.
    pub fn sync_abbr(&mut self, store: &taper_core::profile::Store, editing: bool) {
        if !(self.abbr_auto || self.abbr.trim().is_empty()) || self.abbr_rx.is_some() || editing {
            return;
        }
        let band = self.artist.trim();
        let (a, src) = if band.is_empty() {
            (String::new(), String::new())
        } else {
            match taper_core::bands::resolve_offline(store, band) {
                Some((a, s)) => (a, s.label().to_string()),
                None => {
                    (taper_core::bands::initials(band), taper_core::bands::AbbrSource::Initials.label().to_string())
                }
            }
        };
        // An online answer for this band stays until the artist changes.
        let online = self.abbr_source.starts_with("etree") || self.abbr_source.starts_with("Live Music");
        if online && self.abbr_for == band {
            return;
        }
        if self.abbr != a || self.abbr_source != src {
            self.abbr = a;
            self.abbr_source = src;
        }
        self.abbr_auto = true;
        self.abbr_for = band.to_string();
    }

    /// Take a finished lookup: fill the setlist and any empty details.
    pub fn poll_setlist(&mut self) {
        let Some(rx) = &self.rx else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
        };
        self.rx = None;
        let nearby = std::mem::take(&mut self.nearby);
        if !nearby {
            self.unreadable = answer.browser;
        }
        let mut found = answer.found.into_iter();
        match (found.next(), answer.problem) {
            (Some(s), _) if nearby => {
                // Another show's songs: a guide to listen with, not this
                // show's setlist, so nothing else is filled in. The songs
                // are still the site's, so the credit names that show's page.
                if self.setlist_text.trim().is_empty() || self.setlist_text == self.filled {
                    self.found = songs_of(&s);
                    self.setlist_text = self.songs_text();
                    self.filled = self.setlist_text.clone();
                    self.setlist_site = nearby_credit(&s);
                    self.setlist_page = s.url.clone();
                }
                self.take_abbr_from(&s);
                self.setlist_note = format!(
                    "Nothing for this date, so these are the {} songs {} played on {}{} ({}): a nearby show, not \
                     yours. Many bands play much the same set night after night: listen for these in your \
                     recording and fix the list to match. Not much help for bands that change their sets every \
                     night.",
                    s.song_count(),
                    s.artist,
                    s.date,
                    s.venue.as_deref().map(|v| format!(" at {v}")).unwrap_or_default(),
                    s.source
                );
            }
            (Some(s), _) => {
                self.also_found = found.collect();
                self.use_setlist(&s, false);
            }
            (None, problem) => match problem.as_deref().map(|e| (e, e.strip_prefix(NOT_FOUND))) {
                Some((_, Some(rest))) => {
                    self.offer_nearby = true;
                    self.setlist_note = rest.to_string();
                }
                Some((e, None)) => self.setlist_note = e.to_string(),
                None => self.setlist_note.clear(),
            },
        }
    }

    /// Fill the songs box and any empty details from a setlist found
    /// online. `replace` (the user picked another site's) replaces songs
    /// the user has edited too.
    pub fn use_setlist(&mut self, s: &Setlist, replace: bool) {
        self.found = songs_of(s);
        if replace || self.setlist_text.trim().is_empty() || self.setlist_text == self.filled {
            self.setlist_text = self.songs_text();
            self.filled = self.setlist_text.clone();
        }
        fill_empty(&mut self.artist, Some(s.artist.clone()));
        fill_empty(&mut self.date, Some(s.date.long()));
        fill_empty(&mut self.venue, s.venue.clone());
        fill_empty(&mut self.city, s.city.clone());
        fill_empty(&mut self.notes, Some(taper_core::infofile::setlist_notes(s).join("\n")));
        self.take_abbr_from(s);
        self.setlist_site = if s.source.is_empty() { "setlist.fm".into() } else { s.source.clone() };
        self.setlist_page = s.url.clone();
        // A band's own site doubles as the band site link.
        if taper_core::setlists::is_band_site(&s.source) {
            fill_empty(&mut self.band_site, Some(s.url.clone()));
        }
        self.setlist_note = format!(
            "{} songs from {}{}. Check them and fix anything below.",
            self.found.len(),
            self.setlist_site,
            if s.guessed { " (read from the page as best it could)" } else { "" }
        );
    }

    /// Read a setlist pasted into the songs box (a torrent's description,
    /// an info file): its songs under their set headings, and its
    /// footnotes and notes added to Notes.
    pub fn read_pasted(&mut self) {
        let Some(p) = taper_core::setlists::pasted::parse(&self.setlist_text) else {
            self.setlist_note = "Couldn't find songs in the text: paste the show's description or info file into \
                                 the songs box (numbered tracks, or songs under Set 1: / Encore: headings), then \
                                 press Read pasted setlist."
                .into();
            return;
        };
        self.found.clear();
        self.setlist_text = p.to_text();
        self.filled.clear();
        // The pasted songs are the user's own: no site's credit.
        self.setlist_site.clear();
        self.setlist_page.clear();
        let mut added = 0;
        for n in &p.notes {
            if !self.notes.lines().any(|l| l.trim() == n.trim()) {
                if !self.notes.trim().is_empty() && !self.notes.ends_with('\n') {
                    self.notes.push('\n');
                }
                self.notes += n;
                added += 1;
            }
        }
        if let Some(d) = p.date {
            fill_empty(&mut self.date, Some(d.long()));
        }
        self.setlist_note = format!(
            "Read {} songs from the pasted text{}. Check them and fix anything below; add where it came from to \
             Notes if you like.",
            p.song_count(),
            match added {
                0 => String::new(),
                1 => ", and 1 note into Notes".into(),
                n => format!(", and {n} notes into Notes"),
            }
        );
    }

    /// The album title: as typed, or "date venue".
    pub fn album_title(&self) -> Option<String> {
        SavedShow::from(self).album_title()
    }

    /// The show's info: these details, a profile filling the gaps, and the
    /// tracks Render will write. The same as Render writes.
    pub fn info(
        &self,
        profile: Option<&taper_core::profile::Profile>,
        tracks: &[PlannedTrack],
        generated: Generated,
    ) -> ShowInfo {
        SavedShow::from(self).info(profile, tracks, generated)
    }

    /// What each track's ↺ would give back from the setlist: see
    /// [`SavedShow::sets_from_setlist`].
    pub fn sets_from_setlist(&self, tracks: &[PlannedTrack], shown: &[Option<String>]) -> Vec<Option<Option<String>>> {
        SavedShow::from(self).sets_from_setlist(tracks, shown)
    }
}

/// A setlist's songs as (set, song, segue).
fn songs_of(s: &Setlist) -> Vec<(Option<String>, String, bool)> {
    s.sets
        .iter()
        .flat_map(|set| {
            let name = (!set.name.trim().is_empty()).then(|| set.name.trim().to_string());
            set.songs.iter().map(move |g| (name.clone(), g.name.clone(), g.segue))
        })
        .collect()
}

fn p_name(n: &Option<String>) -> String {
    n.clone().unwrap_or_default()
}

impl App {
    pub(crate) fn current_profile(&self) -> Option<&taper_core::profile::Profile> {
        self.selected_profile.as_deref().and_then(|n| self.store.get(n))
    }

    /// Bring the chosen profile's info file style and file and folder
    /// names, where it keeps them: when a profile is chosen (on Show info or
    /// Tools), and for the default profile when the app starts.
    pub(crate) fn apply_profile_layout(&mut self) {
        if let Some(st) = self.current_profile().and_then(|p| p.info_style.clone()) {
            self.show.style = st;
        }
        if let Some(n) = self.current_profile().and_then(|p| p.naming.clone()) {
            self.render.naming = n;
        }
    }

    pub(crate) fn show_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Opens the recording (as the Editor does) to read what the recorder wrote.
        self.ensure_recording(ctx);
        help::heading(ui, "Show info", "tab.show");
        ui.label(
            "Details for the info file and the tags. Nothing is written here: Render writes them with the tracks. \
             Empty fields are left out, so fill in what you know.",
        );
        self.show.poll_setlist();
        let generated = self.generated_lines();
        egui::ScrollArea::vertical().id_salt("show").auto_shrink(false).show(ui, |ui| {
            help::section(ui, "Taper profile", "show.profile");
            ui.horizontal(|ui| {
                let l = ui.label("Use profile").help("show.profile");
                let current = self.selected_profile.clone().unwrap_or_else(|| "(none)".into());
                let before = self.selected_profile.clone();
                egui::ComboBox::from_id_salt("show-profile")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.selected_profile, None, "(none)");
                        for p in &self.store.profiles {
                            ui.selectable_value(&mut self.selected_profile, Some(p.name.clone()), &p.name);
                        }
                    })
                    .response
                    .labelled_by(l.id)
                    .help("show.profile");
                ui.weak("fills Source, Lineage and the credits when they're empty, and adds its lines and notes");
                // A profile's info file style and names come with it.
                if self.selected_profile != before {
                    self.apply_profile_layout();
                }
            });
            egui::CollapsingHeader::new("Edit profiles")
                .id_salt("profiles")
                .show(ui, |ui| self.profiles_editor(ui))
                .header_response
                .help("tab.profiles");

            ui.separator();
            help::section(ui, "The show", "show.details");
            let keys = taper_core::setlists::Keys::from_profile(self.current_profile());
            let profile = self.current_profile().cloned();
            let saved_site = self.store.band_sites.get(self.show.artist.trim()).cloned();
            let cursor_note = self.cursor_note();
            self.show.poll_abbr();
            let abbr_box = ui.make_persistent_id("show-abbr");
            let editing = ui.ctx().memory(|m| m.has_focus(abbr_box));
            self.show.sync_abbr(&self.store, editing);
            let mut lookup_abbr = false;
            let mut save_abbr = None;
            let sample_track = {
                let parts = self.name_parts();
                let n = &self.render.naming;
                let t = taper_core::naming::TrackParts { track: 1, ..Default::default() };
                (n.folder(&parts), n.track(&parts, &t))
            };
            let photo_base = self.photo_base();
            let naming = &mut self.render.naming;
            let s = &mut self.show;
            let mut remember_site = None;
            let hint = |v: &Option<String>| v.clone().unwrap_or_default();
            egui::Grid::new("show-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                field(ui, "Artist", "show.artist", &mut s.artist);
                let l = ui.label("Abbreviation").help("show.abbr");
                ui.horizontal(|ui| {
                    let r = ui
                        .add(
                            egui::TextEdit::singleline(&mut s.abbr)
                                .id(abbr_box)
                                .hint_text("goose")
                                .desired_width(90.0),
                        )
                        .labelled_by(l.id)
                        .help("show.abbr");
                    if r.changed() {
                        s.abbr_auto = false;
                        s.abbr_source.clear();
                    }
                    if r.lost_focus() && !s.abbr_auto && !s.abbr.trim().is_empty() && !s.artist.trim().is_empty() {
                        save_abbr = Some((s.artist.trim().to_string(), s.abbr.trim().to_string()));
                    }
                    if !s.abbr_source.is_empty() {
                        ui.weak(format!("from {}", s.abbr_source));
                    }
                    if ui
                        .add_enabled(!s.artist.trim().is_empty(), egui::Button::new("Look up online"))
                        .help("show.abbr")
                        .clicked()
                    {
                        lookup_abbr = true;
                    }
                });
                ui.end_row();
                let l = ui.label("Name extra").help("show.name_extra");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut s.name_extra)
                            .hint_text("early, late, a mic name")
                            .desired_width(140.0),
                    )
                    .labelled_by(l.id)
                    .help("show.name_extra");
                    for (label, id, sep) in [
                        ("before", "extra-before", &mut naming.extra_before),
                        ("after", "extra-after", &mut naming.extra_after),
                    ] {
                        let w = ui.weak(label);
                        egui::ComboBox::from_id_salt(id)
                            .width(56.0)
                            .selected_text(sep.label())
                            .show_ui(ui, |ui| {
                                for v in taper_core::naming::Separator::ALL {
                                    ui.selectable_value(sep, v, v.label());
                                }
                            })
                            .response
                            .labelled_by(w.id)
                            .help("show.name_extra");
                    }
                    if !sample_track.0.is_empty() {
                        ui.weak(format!("{}/{}", sample_track.0, sample_track.1));
                    }
                });
                ui.end_row();
                let l = ui.label("Date").help("show.date");
                ui.add(egui::TextEdit::singleline(&mut s.date).hint_text("yyyy-mm-dd").desired_width(f32::INFINITY))
                    .labelled_by(l.id)
                    .help("show.date");
                ui.end_row();
                field(ui, "Venue", "show.venue", &mut s.venue);
                // archive.org's `coverage`: "City, ST" in the US and Canada,
                // "City, Country" elsewhere (see taper_core::place).
                let l = ui.label("City").help("show.city");
                ui.vertical(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut s.city)
                            .hint_text("City, ST (US, Canada) or City, Country")
                            .desired_width(f32::INFINITY),
                    );
                    // Not while it's being typed in, so "Ithaca, " isn't
                    // taken for a finished entry.
                    let typing = r.has_focus();
                    r.labelled_by(l.id).help("show.city");
                    let better = if typing { None } else { taper_core::place::suggest(&s.city) };
                    if let Some(better) = better {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak("archive.org writes it");
                            if ui.button(format!("Use “{better}”")).help("show.city").clicked() {
                                s.city = better;
                            }
                        });
                    } else if !typing && taper_core::place::lacks_region(&s.city) {
                        ui.weak("Add the state or province (US, Canada) or the country: Ithaca, NY or London, England");
                    }
                });
                ui.end_row();
                let l = ui.label("Album title").help("show.album");
                let album_hint = format!("{} {}", s.date.trim(), s.venue.trim());
                ui.add(
                    egui::TextEdit::singleline(&mut s.album)
                        .hint_text(album_hint.trim().to_string())
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(l.id)
                .labelled_by(l.id).help("show.album");
                ui.end_row();
                field(ui, "Genre", "show.genre", &mut s.genre);
                let p = profile.as_ref();
                let label = |l: &str, fallback: &str| {
                    let l = l.trim().trim_end_matches(':').trim();
                    if l.is_empty() { fallback.to_string() } else { l.to_string() }
                };
                let taper_label = label(&s.style.taper_label, "Taper");
                let transfer_label = label(&s.style.transfer_label, "Transferred by");
                let location_label = label(&s.style.location_label, "Location");
                let recorded_label = label(&s.style.recorded_label, "Recorded @");
                let seeded_label = label(&s.style.seeded_label, "Seeded @");
                for (label, key, v, h) in [
                    ("Source", "show.source", &mut s.source, p.map(|p| hint(&p.source))),
                    ("Lineage", "show.lineage", &mut s.lineage, p.map(|p| hint(&p.lineage))),
                    (location_label.as_str(), "show.location", &mut s.mic_location, Some("SBD cage, FOB 20 ft...".into())),
                    (taper_label.as_str(), "show.taper", &mut s.taper, p.map(|p| hint(&p.taper))),
                    (transfer_label.as_str(), "show.transfer", &mut s.transfer, p.map(|p| hint(&p.transfer))),
                    (recorded_label.as_str(), "show.recorded", &mut s.format_recorded, generated.recorded.clone()),
                    (seeded_label.as_str(), "show.seeded", &mut s.format_seeded, generated.seeded.clone()),
                ] {
                    let l = ui.label(label).help(key);
                    ui.add(egui::TextEdit::singleline(v).hint_text(h.unwrap_or_default()).desired_width(f32::INFINITY))
                        .labelled_by(l.id)
                        .help(key);
                    ui.end_row();
                }
                let l = ui.label("Extra lines").help("show.extra_lines");
                ui.add(
                    egui::TextEdit::multiline(&mut s.extra_lines)
                        .hint_text(p.and_then(|p| p.extra_lines.clone()).unwrap_or_else(|| "TEAM NAME, or Key: value".into()))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(l.id)
                .help("show.extra_lines");
                ui.end_row();
                let l = ui.label("Notes").help("show.notes");
                ui.vertical(|ui| {
                    ui.add(egui::TextEdit::multiline(&mut s.notes).desired_rows(3).desired_width(f32::INFINITY))
                        .labelled_by(l.id)
                        .help("show.notes");
                    if let Some(line) = &cursor_note {
                        if ui
                            .button("Note at the Editor's cursor")
                            .on_hover_text(format!("Adds “{line}” to the notes, for you to finish"))
                            .help("show.note_at_cursor")
                            .clicked()
                        {
                            if !s.notes.trim().is_empty() && !s.notes.ends_with('\n') {
                                s.notes.push('\n');
                            }
                            s.notes += line;
                        }
                    }
                });
                ui.end_row();
                let l = ui.label("Band site").help("show.band_site");
                ui.horizontal(|ui| {
                    let hint = saved_site.clone().unwrap_or_else(|| "the band's site, or its page for this show".into());
                    ui.add(egui::TextEdit::singleline(&mut s.band_site).hint_text(hint).desired_width(360.0))
                        .labelled_by(l.id).help("show.band_site");
                    if s.band_site.trim().is_empty() {
                        if let Some(site) = &saved_site {
                            if ui.button("Use saved").help("show.band_site").clicked() {
                                s.band_site = site.clone();
                            }
                        }
                    } else if !s.artist.trim().is_empty()
                        && saved_site.as_deref() != Some(s.band_site.trim())
                        && ui.button("Remember for this band").help("show.band_site").clicked()
                    {
                        remember_site = Some((s.artist.trim().to_string(), s.band_site.trim().to_string()));
                    }
                });
                ui.end_row();
            });

            ui.separator();
            help::section(ui, "Photos", "show.photos");
            let problems = crate::show_photos::strip(ui, &mut s.cover, &mut s.photos, &s.thumbs, &photo_base);
            if !problems.is_empty() {
                s.photo_problem = format!("Not added: {}", problems.join("; "));
            }
            if !s.photo_problem.is_empty() {
                ui.horizontal(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, &s.photo_problem);
                    if crate::icons::remove(ui, "Dismiss").clicked() {
                        s.photo_problem.clear();
                    }
                });
            }

            if let Some(m) = &s.recorder {
                ui.separator();
                help::section(ui, "From the recorder", "show.recorder");
                ui.weak("What the recorder wrote into the recording (Broadcast WAV and iXML). Render keeps it in FLAC files, with each track's own timecode.");
                egui::Grid::new("recorder-grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                    for (k, v) in m.describe() {
                        ui.label(k);
                        ui.add(egui::Label::new(egui::RichText::new(v).monospace()).wrap());
                        ui.end_row();
                    }
                });
                if let Some(line) = recorder_note(m) {
                    let have = s.notes.lines().any(|l| l.trim() == line);
                    if ui
                        .add_enabled(!have, egui::Button::new("Add to notes"))
                        .on_hover_text(format!("Adds “{line}” to the notes, for the info file"))
                        .help("show.recorder")
                        .clicked()
                    {
                        if !s.notes.trim().is_empty() && !s.notes.ends_with('\n') {
                            s.notes.push('\n');
                        }
                        s.notes += &line;
                    }
                }
            }

            ui.separator();
            help::section(ui, "Setlist", "show.setlist");
            ui.horizontal_wrapped(|ui| {
                let looking = s.looking();
                if ui.add_enabled(!looking, egui::Button::new("Look up the setlist")).help("show.lookup").clicked() {
                    s.start_setlist(keys.clone(), ctx);
                }
                if looking {
                    ui.spinner();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut s.setlist_url)
                        .hint_text("or paste the show's setlist link")
                        .desired_width(300.0),
                )
                .help("show.setlist_url");
                if ui.checkbox(&mut s.segues, "mark segues >").help("show.segues").changed() {
                    s.redo_segues();
                }
            });
            if !s.setlist_note.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(&s.setlist_note).weak()).wrap());
            }
            // The credit the setlist's site asks for, wherever its songs are
            // used: shown here, saved in the project and written in the info
            // file as "Setlist from <site>: <page>".
            if !s.setlist_page.trim().is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Setlist from").help("show.setlist_credit");
                    let site = if s.setlist_site.is_empty() { "setlist.fm" } else { &s.setlist_site };
                    ui.hyperlink_to(site, s.setlist_page.trim()).help("show.setlist_credit");
                });
            }
            if s.offer_nearby
                && !s.looking()
                && ui
                    .button("Try nearby shows")
                    .on_hover_text("The same band's shows up to 3 days before and after")
                    .help("show.nearby")
                    .clicked()
            {
                s.start_nearby(keys.clone(), ctx);
            }
            // The other sites that had the show: use one of theirs instead.
            let mut pick = None;
            if !s.also_found.is_empty() && !s.looking() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Also found at").help("show.also_found");
                    for (i, f) in s.also_found.iter().enumerate() {
                        let b = ui
                            .button(format!("{} ({} songs)", f.source, f.song_count()))
                            .on_hover_text(format!("Use {}'s setlist instead: {}", f.source, f.url))
                            .help("show.also_found");
                        if b.clicked() {
                            pick = Some(i);
                        }
                    }
                });
            }
            if let Some(i) = pick {
                let f = s.also_found[i].clone();
                s.use_setlist(&f, true);
            }
            // Sites TaperBench doesn't (or can't) read: one menu that opens
            // the show's page or search in the browser.
            s.sources.refresh();
            let date = ShowDate::parse(s.date.trim());
            let mut links = s.unreadable.clone();
            links.extend(taper_core::setlists::browser_links(&s.sources.file, s.artist.trim(), date));
            if !links.is_empty() {
                let mut opened = None;
                ui.menu_button("Search in your browser", |ui| {
                    for l in &links {
                        if ui.button(&l.name).on_hover_text(format!("{}\n\n{}", l.url, l.why)).clicked() {
                            opened = Some(l.clone());
                            ui.close();
                        }
                    }
                })
                .response
                .help("show.open_at");
                if let Some(l) = opened {
                    ctx.open_url(egui::OpenUrl::new_tab(&l.url));
                    s.setlist_note = format!(
                        "Opened {} in your browser. Copy the show's setlist or description into the songs box, \
                         then press Read pasted setlist (or paste the show page's link above and look it up).",
                        l.name
                    );
                }
            }
            egui::CollapsingHeader::new("My setlist sources")
                .id_salt("my-setlist-sources")
                .show(ui, |ui| s.sources.ui(ui))
                .header_response
                .help("show.sources");
            ui.add(
                egui::TextEdit::multiline(&mut s.setlist_text)
                    .hint_text(
                        "One song per line. End a line with > when the song goes straight into the next. \
                         A line such as \"Set 2:\" or \"Encore:\" starts a set.",
                    )
                    .desired_rows(6)
                    .desired_width(f32::INFINITY),
            )
            .help("show.songs");
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!s.setlist_text.trim().is_empty(), egui::Button::new("Read pasted setlist"))
                    .help("show.read_pasted")
                    .clicked()
                {
                    s.read_pasted();
                }
                ui.weak("The Editor's split list names your tracks from these songs (its Fill names button).");
            });
            if lookup_abbr {
                let store = self.store.clone();
                self.show.lookup_abbr(ctx, &store);
            }
            if let Some((band, abbr)) = save_abbr {
                let abbr = taper_core::naming::sanitize(&abbr).to_lowercase();
                if !abbr.is_empty() && self.store.abbreviations.get(&band) != Some(&abbr) {
                    self.store.abbreviations.insert(band.clone(), abbr.clone());
                    self.status = match self.store.save() {
                        Ok(()) => format!("Saved {abbr} as the abbreviation for {band}"),
                        Err(e) => format!("Could not save: {e}"),
                    };
                    self.show.abbr_source = "your list".into();
                }
            }
            if let Some((band, site)) = remember_site {
                self.store.band_sites.insert(band.clone(), site);
                self.status = match self.store.save() {
                    Ok(()) => format!("Saved the band site for {band}"),
                    Err(e) => format!("Could not save: {e}"),
                };
            }

            ui.separator();
            self.tracks_section(ui, generated.clone());

            ui.separator();
            self.style_section(ui);

            ui.separator();
            self.preview_section(ui, generated);
        });
    }

    /// "d1t02 (Jack Straw) at 5:30 " for the track under the Editor's
    /// cursor, for a note on something heard there.
    fn cursor_note(&self) -> Option<String> {
        let (i, secs) = self.editor.cursor_in_track()?;
        let tracks = self.editor.planned_tracks();
        let info = self.show.info(self.current_profile(), &tracks, Default::default());
        let discs = info.discs();
        let n = match discs.get(i).copied().flatten() {
            Some(d) => {
                let first = discs.iter().position(|x| *x == Some(d)).unwrap_or(0);
                let k = if self.show.style.numbering == Numbering::PerDisc { i - first + 1 } else { i + 1 };
                format!("d{d}t{k:02}")
            }
            None => format!("t{:02}", i + 1),
        };
        let title = info.tracks.get(i).and_then(|t| t.title.clone()).unwrap_or_else(|| "?".into());
        let title = infofile::strip_footnotes(title.trim_end_matches('>').trim()).into_owned();
        Some(format!("{n} ({title}) at {} ", infofile::length(secs)))
    }

    /// The track list: each split's set and disc break, and the discs'
    /// lengths.
    fn tracks_section(&mut self, ui: &mut egui::Ui, generated: Generated) {
        help::section(ui, "Tracks", "show.tracks");
        ui.weak("One line per split in the Editor, as the info file lists them. Titles are edited in the Editor's split list.");
        let planned = self.editor.planned_tracks();
        let info = self.show.info(self.current_profile(), &planned, generated);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.show.style.discs, "Lay the show out on discs").help("show.discs");
            if self.show.style.discs {
                egui::ComboBox::from_id_salt("disc-size")
                    .selected_text(format!("{}-minute CD-R", self.show.style.disc_minutes))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.show.style.disc_minutes, 80, "80-minute CD-R");
                        ui.selectable_value(&mut self.show.style.disc_minutes, 74, "74-minute CD-R");
                    })
                    .response
                    .accessible_name("Disc size")
                    .help("show.disc_size");
                if ui.button("Suggest discs").help("show.suggest_discs").clicked() {
                    let input: Vec<(f64, Option<&str>, bool)> =
                        info.tracks.iter().map(|t| (t.seconds, t.set.as_deref(), t.segue)).collect();
                    let breaks = infofile::suggest_discs(&input, self.show.style.disc_minutes);
                    for (m, b) in self.editor.marks.iter_mut().zip(breaks) {
                        m.new_disc = b;
                    }
                }
                ui.checkbox(&mut self.show.allow_overfull, "Allow discs that are too long").help("show.overfull");
            }
        });
        let cap = infofile::disc_capacity(self.show.style.disc_minutes);
        let discs = info.discs();
        let shown: Vec<Option<String>> = info.tracks.iter().map(|t| t.set.clone()).collect();
        let back = self.show.sets_from_setlist(&planned, &shown);
        let mut changed = None;
        egui::Grid::new("show-tracks").num_columns(5).striped(true).spacing([12.0, 2.0]).show(ui, |ui| {
            ui.strong("#");
            ui.strong("Title");
            ui.strong("Set").help("show.track_set");
            if self.show.style.discs {
                ui.strong("New disc").help("show.new_disc");
            } else {
                ui.label("");
            }
            ui.strong("Length");
            ui.end_row();
            for (i, t) in info.tracks.iter().enumerate() {
                let Some(m) = self.editor.marks.get(i) else { break };
                ui.label(format!("{:02}", i + 1));
                let title = t.title.clone().unwrap_or_else(|| "?".into());
                ui.label(if t.segue && !title.ends_with('>') { format!("{title} >") } else { title });
                if let Some(set) = set_picker(
                    ui,
                    ("show-set", i),
                    t.set.as_deref(),
                    back[i].as_ref().map(|b| b.as_deref()),
                    "show.track_set",
                    i,
                ) {
                    changed = Some((i, Some(set), None));
                }
                if self.show.style.discs {
                    let mut nd = m.new_disc || (i == 0);
                    let r = ui.add_enabled(
                        i > 0,
                        egui::Checkbox::new(&mut nd, discs[i].map(|d| format!("disc {d}")).unwrap_or_default()),
                    );
                    if r.help("show.new_disc").changed() {
                        changed = Some((i, None, Some(nd)));
                    }
                } else {
                    ui.label("");
                }
                ui.label(infofile::length(t.seconds));
                ui.end_row();
            }
        });
        if let Some((i, set, nd)) = changed {
            if let Some(set) = set {
                self.editor.checkpoint();
                taper_core::project::pick_set(&mut self.editor.marks, &shown, i, &set);
            }
            if let Some(m) = self.editor.marks.get_mut(i) {
                if let Some(nd) = nd {
                    m.new_disc = nd;
                }
            }
        }
        if self.show.style.discs {
            ui.horizontal_wrapped(|ui| {
                for (d, f) in info.disc_lengths() {
                    let text = format!("Disc {d}: {}", infofile::frames_length(f));
                    if f > cap {
                        ui.colored_label(ui.visuals().error_fg_color, format!("{text} (too long)"))
                            .help("show.disc_size");
                    } else {
                        ui.label(text);
                    }
                }
            });
        }
    }

    /// The labels and layout of the info file.
    fn style_section(&mut self, ui: &mut egui::Ui) {
        let id = ui.make_persistent_id("info-style");
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| help::section(ui, "Info file style", "show.style"))
            .body(|ui| {
                let st = &mut self.show.style;
                egui::Grid::new("info-style-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    for (label, v) in [
                        ("Taper's label", &mut st.taper_label),
                        ("Transferer's label", &mut st.transfer_label),
                        ("Mic location label", &mut st.location_label),
                        ("Recorded format label", &mut st.recorded_label),
                        ("Seeded format label", &mut st.seeded_label),
                    ] {
                        let l = ui.label(label).help("show.labels");
                        ui.add(egui::TextEdit::singleline(v).hint_text("(line left out)").desired_width(200.0))
                            .labelled_by(l.id)
                            .help("show.labels");
                        ui.end_row();
                    }
                    let l = ui.label("Track numbers").help("show.track_style");
                    egui::ComboBox::from_id_salt("track-label")
                        .selected_text(match st.label {
                            TrackLabel::Dotted => "01. Title",
                            TrackLabel::Plain => "01 Title",
                            TrackLabel::Track => "t01 Title",
                            TrackLabel::DiscTrack => "d1t01 Title",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut st.label, TrackLabel::Dotted, "01. Title");
                            ui.selectable_value(&mut st.label, TrackLabel::Plain, "01 Title");
                            ui.selectable_value(&mut st.label, TrackLabel::Track, "t01 Title");
                            ui.selectable_value(&mut st.label, TrackLabel::DiscTrack, "d1t01 Title");
                        })
                        .response
                        .labelled_by(l.id)
                        .help("show.track_style");
                    ui.end_row();
                    let l = ui.label("Times").help("show.time_style");
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("time-style")
                            .selected_text(match st.time {
                                TimeStyle::Brackets => "Title [12:59]",
                                TimeStyle::Parens => "Title (12:59)",
                                TimeStyle::Column => "in a column",
                                TimeStyle::None => "none",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut st.time, TimeStyle::Brackets, "Title [12:59]");
                                ui.selectable_value(&mut st.time, TimeStyle::Parens, "Title (12:59)");
                                ui.selectable_value(&mut st.time, TimeStyle::Column, "in a column");
                                ui.selectable_value(&mut st.time, TimeStyle::None, "none");
                            })
                            .response
                            .labelled_by(l.id)
                            .help("show.time_style");
                        egui::ComboBox::from_id_salt("time-precision")
                            .selected_text(match st.precision {
                                TimePrecision::Seconds => "m:ss",
                                TimePrecision::Frames => "m:ss.ff (CD frames)",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut st.precision, TimePrecision::Seconds, "m:ss");
                                ui.selectable_value(&mut st.precision, TimePrecision::Frames, "m:ss.ff (CD frames)");
                            })
                            .response
                            .accessible_name("Time precision")
                            .help("show.time_style");
                    });
                    ui.end_row();
                    let l = ui.label("On discs").help("show.numbering");
                    egui::ComboBox::from_id_salt("numbering")
                        .selected_text(match st.numbering {
                            Numbering::PerDisc => "numbers restart on each disc",
                            Numbering::RunOn => "numbers run on",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut st.numbering, Numbering::PerDisc, "numbers restart on each disc");
                            ui.selectable_value(&mut st.numbering, Numbering::RunOn, "numbers run on");
                        })
                        .response
                        .labelled_by(l.id)
                        .help("show.numbering");
                    ui.end_row();
                    let l = ui.label("Header").help("show.header_style");
                    egui::ComboBox::from_id_salt("header-style")
                        .selected_text(match st.header {
                            HeaderStyle::Lines => "venue and city on their own lines",
                            HeaderStyle::VenueCity => "Venue - City on one line",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut st.header,
                                HeaderStyle::Lines,
                                "venue and city on their own lines",
                            );
                            ui.selectable_value(&mut st.header, HeaderStyle::VenueCity, "Venue - City on one line");
                        })
                        .response
                        .labelled_by(l.id)
                        .help("show.header_style");
                    ui.end_row();
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut st.seed_notes, "Seed notes").help("show.seed_notes");
                    ui.checkbox(&mut st.checksums, "Include checksums").help("show.include_checksums");
                    ui.checkbox(&mut st.len_table, "Include shntool len table").help("show.len_table");
                    ui.checkbox(&mut st.ascii_tags, "Plain ASCII tags").help("show.ascii_tags");
                });
                ui.horizontal(|ui| {
                    let name = self.selected_profile.clone();
                    if ui
                        .add_enabled(name.is_some(), egui::Button::new("Save as the profile's style"))
                        .help("show.save_style")
                        .clicked()
                    {
                        if let Some(p) =
                            name.as_deref().and_then(|n| self.store.profiles.iter_mut().find(|p| p.name == n))
                        {
                            p.info_style = Some(self.show.style.clone());
                            self.status = match self.store.save() {
                                Ok(()) => format!("Saved the info file style in {}", p_name(&name)),
                                Err(e) => format!("Could not save: {e}"),
                            };
                        }
                    }
                    if ui.button("Reset to the standard style").help("show.save_style").clicked() {
                        self.show.style = InfoStyle { discs: self.show.style.discs, ..Default::default() };
                    }
                });
            });
    }

    /// The info file, as Render would write it, or as edited by hand.
    fn preview_section(&mut self, ui: &mut egui::Ui, lines: Generated) {
        help::section(ui, "Info file preview", "show.preview");
        let generated = self.info_preview_with(lines);
        // Generated lines (Recorded @, Seeded @) the taper
        // hasn't changed follow the settings; changed ones stay as typed.
        if self.show.info_text.is_some() {
            let mut saved = SavedShow::from(&self.show);
            saved.catch_up_generated(&generated);
            self.show.info_text = saved.info_text;
            self.show.info_base = saved.info_base;
        }
        let mut by_hand = self.show.info_text.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut by_hand, "Edit by hand").help("show.edit_by_hand").changed() {
                if by_hand {
                    self.show.info_text = Some(generated.clone());
                    self.show.info_base = generated.clone();
                } else {
                    self.show.confirm_drop = true;
                }
            }
        });
        if self.show.confirm_drop {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, "Throw away your hand edits?");
                if ui.button("Throw them away").clicked() {
                    self.show.info_text = None;
                    self.show.confirm_drop = false;
                }
                if ui.button("Keep editing").clicked() {
                    self.show.confirm_drop = false;
                }
            });
        }
        match self.show.info_text.clone() {
            None => {
                ui.weak("What Render writes as the info file, with the track list from your splits in the Editor.");
                let mut text = generated;
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(12)
                        .interactive(false),
                )
                .accessible_name("Info file preview")
                .help("show.preview");
            }
            Some(mut text) => {
                ui.weak("Render writes this text as it is. Add footnote marks (* ^ #) and notes freely.");
                let splits = self.editor.marks.len();
                let typed = infofile::track_titles(&text);
                if generated != self.show.info_base {
                    ui.horizontal_wrapped(|ui| {
                        let what = if typed.len() != splits {
                            format!(
                                "The splits or details changed: {splits} splits, {} tracks in your text.",
                                typed.len()
                            )
                        } else {
                            "The splits or details changed since you started editing.".to_string()
                        };
                        ui.colored_label(ui.visuals().warn_fg_color, what);
                        if ui.button("Keep my text").help("show.edit_by_hand").clicked() {
                            self.show.info_base = generated.clone();
                        }
                        if ui.button("Update track lines only").help("show.edit_by_hand").clicked() {
                            text = infofile::replace_tracks(&text, &generated);
                            self.show.info_base = generated.clone();
                        }
                        if ui.button("Start over from the fields").help("show.edit_by_hand").clicked() {
                            text = generated.clone();
                            self.show.info_base = generated.clone();
                        }
                    });
                }
                let titles_differ = typed.len() == splits
                    && typed.iter().zip(&self.editor.marks).any(|(t, m)| t.trim() != m.title.trim());
                if titles_differ
                    && ui
                        .button("Use these titles")
                        .on_hover_text("Copies the track titles from your text to the splits (and so the tags). Footnote marks stay out of the tags.")
                        .help("show.use_titles")
                        .clicked()
                {
                    for (m, t) in self.editor.marks.iter_mut().zip(&typed) {
                        m.title = t.clone();
                    }
                    self.show.info_base = self.info_preview();
                }
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(16),
                )
                .accessible_name("Info file")
                .help("show.preview");
                self.show.info_text = Some(text);
            }
        }
    }

    /// The info file as Render would make it now (hand edits aside).
    pub(crate) fn info_preview(&mut self) -> String {
        let lines = self.generated_lines();
        self.info_preview_with(lines)
    }

    /// The info file's Recorded @ and Seeded @ lines, made from
    /// the recording, the Editor and Render's settings as they are now.
    pub(crate) fn generated_lines(&mut self) -> Generated {
        let rec = self.editor.recording().clone();
        let source = self.show.recorded_from(&rec);
        let out = self.planned_output_format();
        let p = self.project(None);
        Generated {
            recorded: source.as_ref().map(|s| s.recorded_line(&p.processing)),
            seeded: self.render.format_line(out),
        }
    }

    fn info_preview_with(&self, lines: Generated) -> String {
        let tracks = self.editor.planned_tracks();
        let mut info = self.show.info(self.current_profile(), &tracks, lines);
        if self.show.style.seed_notes {
            info.seed_notes = self.project(None).seed_notes(self.planned_output_format());
            info.seed_notes.push("Sector boundaries: checked when Render writes the files".into());
        }
        if self.show.style.checksums {
            info.checksums.push(("(checksum files)".into(), "added when Render writes them".into()));
        }
        if self.show.style.len_table {
            info.len_table = Some("(shntool len table, added when Render writes the files)".into());
        }
        info.render()
    }

    pub(crate) fn profiles_editor(&mut self, ui: &mut egui::Ui) {
        ui.label("Saved details that fill in info files and tags. Keep as many as you like (one per rig, say). Stored on this computer only.");
        ui.horizontal_wrapped(|ui| {
            for p in self.store.profiles.clone() {
                if ui.selectable_label(self.profile_edit.name == p.name, &p.name).help("profiles.pick").clicked() {
                    self.profile_edit = p;
                }
            }
            if ui.button("New").help("profiles.new").clicked() {
                self.profile_edit = Profile { name: "new profile".into(), ..Default::default() };
            }
        });
        let p = &mut self.profile_edit;
        // The boxes edit the profile's own text, untidied, so a space or
        // comma typed at the end stays put; "Save profile" tidies it.
        fn o(v: &mut Option<String>) -> &mut String {
            v.get_or_insert_with(String::new)
        }
        egui::Grid::new("prof").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            field(ui, "Profile name", "profiles.name", &mut p.name);
            field(ui, "Taper (name or handle)", "profiles.taper", o(&mut p.taper));
            field(ui, "Email (optional)", "profiles.email", o(&mut p.email));
            field(ui, "Source (recording chain)", "profiles.source", o(&mut p.source));
            field(ui, "Lineage (transfer chain)", "profiles.lineage", o(&mut p.lineage));
            field(ui, "Transfer by", "profiles.transfer", o(&mut p.transfer));
            field(ui, "Notes", "profiles.notes", o(&mut p.notes));
            let l = ui.label("Extra lines").help("profiles.extra_lines");
            ui.add(
                egui::TextEdit::multiline(o(&mut p.extra_lines))
                    .hint_text("Lines under every info file's header: a team name, or Key: value")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(l.id)
            .help("profiles.extra_lines");
            ui.end_row();
            ui.label("Folder tags (e.g. aud,schoeps)").help("profiles.folder_tags");
            crate::list_edit(ui, "profile-folder-tags", &mut p.folder_tags, ",", "aud,schoeps", f32::INFINITY)
                .help("profiles.folder_tags");
            ui.end_row();
            let l = ui.label("setlist.fm API key").help("profiles.setlistfm_key");
            ui.add(egui::TextEdit::singleline(o(&mut p.setlistfm_key)).password(true).desired_width(f32::INFINITY))
                .labelled_by(l.id)
                .help("profiles.setlistfm_key");
            ui.end_row();
            let l = ui.label("phish.net API key").help("profiles.phishnet_key");
            ui.add(egui::TextEdit::singleline(o(&mut p.phishnet_key)).password(true).desired_width(f32::INFINITY))
                .labelled_by(l.id)
                .help("profiles.phishnet_key");
            ui.end_row();
        });
        ui.horizontal(|ui| {
            ui.hyperlink_to("Get a free setlist.fm API key", "https://api.setlist.fm");
            ui.hyperlink_to("Get a free phish.net API key", "https://api.phish.net/keys");
        });
        ui.horizontal(|ui| {
            if ui.button("Save profile").help("profiles.save").clicked() && !self.profile_edit.name.trim().is_empty() {
                self.profile_edit = self.profile_edit.tidied();
                self.store.upsert(self.profile_edit.clone());
                if self.store.profiles.len() == 1 {
                    self.store.default = Some(self.profile_edit.name.clone());
                }
                if self.selected_profile.is_none() {
                    self.selected_profile = Some(self.profile_edit.name.clone());
                }
                self.status = match self.store.save() {
                    Ok(()) => format!("Saved profile {}", self.profile_edit.name),
                    Err(e) => format!("Could not save: {e}"),
                };
            }
            if ui.button("Make default").help("profiles.default").clicked() {
                self.store.default = Some(self.profile_edit.name.clone());
                let _ = self.store.save();
            }
            // A profile can't be undone, so the trash can asks first.
            let asking = egui::Id::unique("profile-delete-asking");
            let name = self.profile_edit.name.clone();
            if ui.data(|d| d.get_temp::<String>(asking)).as_deref() == Some(name.as_str()) {
                ui.label(format!("Delete {name}?"));
                if ui.button("Delete").help("profiles.delete").clicked() {
                    self.store.remove(&name);
                    let _ = self.store.save();
                    if self.selected_profile.as_deref() == Some(name.as_str()) {
                        self.selected_profile = None;
                    }
                    self.profile_edit = Profile::default();
                    ui.data_mut(|d| d.remove::<String>(asking));
                }
                if ui.button("Cancel").clicked() {
                    ui.data_mut(|d| d.remove::<String>(asking));
                }
            } else if crate::icons::delete(ui, "Delete this profile").help("profiles.delete").clicked() {
                ui.data_mut(|d| d.insert_temp(asking, name));
            }
        });
    }
}

/// A track's set, picked from a list or typed, for the Editor's split list
/// and Show info's track table (both edit the same value). `shown` is the
/// set the info file shows, and `back` what ↺ would give the track back
/// from the setlist ([`taper_core::project::Show::sets_from_setlist`]),
/// `None` when the track has no pick of its own or giving it back would
/// change nothing. Such a set is grey with no ↺, so a pick that matches
/// the setlist looks like the setlist's; one that differs is white with a
/// ↺. Returns the new pick, or `Some("")` to give the
/// track back to the setlist; the caller applies it with
/// [`taper_core::project::pick_set`], so the rest of the old set follows.
pub(crate) fn set_picker(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug + Copy,
    shown: Option<&str>,
    back: Option<Option<&str>>,
    help_key: &str,
    track: usize,
) -> Option<String> {
    let mut pick = None;
    let text = shown.filter(|s| !s.is_empty()).unwrap_or("—");
    // Grey unless the pick is the taper's own: a pick the setlist would
    // give anyway looks like the setlist's, so white always comes with a ↺.
    let label = if back.is_none() { egui::RichText::new(text).weak() } else { egui::RichText::new(text) };
    let typed_id = ui.make_persistent_id((salt, "typed"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        egui::ComboBox::from_id_salt(salt)
            .selected_text(label)
            .width(72.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                for name in taper_core::project::SET_NAMES {
                    if ui.selectable_label(shown == Some(name), name).clicked() {
                        pick = Some(name.to_string());
                        ui.close();
                    }
                }
                ui.separator();
                let mut typed: String = ui.data(|d| d.get_temp(typed_id)).unwrap_or_default();
                let r = ui.add(egui::TextEdit::singleline(&mut typed).hint_text("Other name").desired_width(110.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !typed.trim().is_empty() {
                    pick = Some(typed.trim().to_string());
                    typed.clear();
                    ui.close();
                }
                ui.data_mut(|d| d.insert_temp(typed_id, typed));
            })
            .response
            .accessible_name(format!("Track {:02} set", track + 1))
            .help(help_key);
        if let Some(to) = back {
            let what = reset_tip(to);
            if crate::icons::reset(ui, &what).on_hover_text(&what).clicked() {
                pick = Some(String::new());
            }
        }
    });
    pick
}

/// The ↺ button's name and tooltip: the set it gives the track back.
pub(crate) fn reset_tip(to: Option<&str>) -> String {
    match to.filter(|s| !s.is_empty()) {
        Some(set) => format!("Back to the setlist: {set}"),
        None => "Back to the setlist: no set".to_string(),
    }
}

/// The credit for another night's songs used as a guide: the site, and
/// which show they are ("setlist.fm (songs of 2024-08-16, a nearby show)").
fn nearby_credit(s: &Setlist) -> String {
    let site = if s.source.is_empty() { "setlist.fm" } else { s.source.as_str() };
    format!("{site} (songs of {}, a nearby show)", s.date)
}
