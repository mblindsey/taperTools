//! Upload a show folder to archive.org through its S3-like upload API, to
//! one of two places ([`Destination`]):
//!
//! * the **Live Music Archive** (the `etree` collection), for bands that
//!   have an LMA collection (the band gave the archive permission):
//!   [`crate::online::lookup_lma_band`] finds it;
//! * the **Taper's Section** (`taperssection`), the LMA's general
//!   collection for taper-friendly bands that have no LMA collection of
//!   their own. The archive's instructions
//!   (<https://archive.org/details/lmaupload>, "Uploading to Taper's
//!   Section") have these go to Community Audio (`opensource_audio`) with
//!   the subject `taperssection`, the band as creator, the show date as
//!   date and the info file as description; the LMA's admins then move them
//!   into the Taper's Section once or twice a week. FLAC is preferred, WAV
//!   and AIFF are allowed, lossy files are not, and an info file is
//!   expected.
//!
//! Each upload makes one archive.org *item*, named by its identifier (the
//! etree-style folder name, `gd1977-05-08.sbd.miller.flac16`), holding the
//! folder's files and the show's details as metadata: band, date, venue,
//! city, source, lineage, taper, setlist and notes, laid out the way LMA
//! items are.
//!
//! Uploads use the person's own archive.org S3 keys
//! (<https://archive.org/account/s3.php>), sent only to archive.org over
//! HTTPS, in the `authorization` header. [`Keys`] never prints the secret,
//! and nothing here writes the keys anywhere.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Error, IoContext, Result};
use crate::naming::ShowDate;
use crate::online::{net_err, percent_encode};

/// Where uploads go.
const S3: &str = "https://s3.us.archive.org";

/// An archive.org account's S3 keys.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Keys {
    /// The access key (not secret on its own).
    pub access: String,
    /// The secret key.
    pub secret: String,
}

impl Keys {
    /// Whether both keys are filled in.
    pub fn complete(&self) -> bool {
        !self.access.trim().is_empty() && !self.secret.trim().is_empty()
    }

    fn header(&self) -> String {
        format!("LOW {}:{}", self.access.trim(), self.secret.trim())
    }
}

/// Never shows the secret, so keys can't leak into a log by accident.
impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys").field("access", &self.access).field("secret", &"<hidden>").finish()
    }
}

/// Where on archive.org a show goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Destination {
    /// The Live Music Archive: the band's own LMA collection.
    #[default]
    Lma,
    /// The Taper's Section: taper-friendly bands with no LMA collection.
    TapersSection,
}

impl Destination {
    /// Its name, as the archive writes it.
    pub fn name(self) -> &'static str {
        match self {
            Destination::Lma => "Live Music Archive",
            Destination::TapersSection => "Taper's Section",
        }
    }
}

/// Community Audio, where Taper's Section uploads go first.
pub const COMMUNITY_AUDIO: &str = "opensource_audio";
/// The subject that marks an upload for the Taper's Section.
pub const TAPERS_SECTION_SUBJECT: &str = "taperssection";

/// What a look-up on the Live Music Archive found for the band, for the
/// Taper's Section's check that the band has no LMA collection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LmaCheck {
    /// Not looked up yet (or the artist changed since).
    #[default]
    NotChecked,
    /// The band has no LMA collection.
    NotOnLma,
    /// The band has this LMA collection: its shows go there instead.
    OnLma(String),
}

/// The show, as an archive.org item describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// Live Music Archive or Taper's Section.
    pub destination: Destination,
    /// The item's name on archive.org (it can't be changed after uploading).
    pub identifier: String,
    /// The band's LMA collection identifier, e.g. `GratefulDead` (LMA only).
    pub collection: String,
    /// Whether the band is on the LMA (Taper's Section only).
    pub lma_check: LmaCheck,
    /// The band, as the archive writes it.
    pub band: String,
    pub date: Option<ShowDate>,
    pub venue: String,
    /// "City, ST" or "City, Country".
    pub city: String,
    pub source: String,
    pub lineage: String,
    pub taper: String,
    pub transferer: String,
    /// Total running time, `h:mm:ss`.
    pub runtime: String,
    /// The songs, in order.
    pub setlist: Vec<String>,
    /// Free-form notes.
    pub notes: String,
    /// The info file's text: the Taper's Section's description.
    pub info_text: String,
    /// The band's permission and policy notes from its LMA collection (LMA
    /// only): see [`super::policy`].
    pub rights: String,
    /// Where the band's taping and sharing policy is written (a link, or
    /// where else it says so; Taper's Section only). It goes in the notes,
    /// for the LMA's admins.
    pub policy_url: String,
    /// More subjects (tags) for the item, separated by semicolons as on
    /// archive.org's upload form: `Team Kansasouri; bluegrass`. They go
    /// after `taperssection` (Taper's Section) or `Live concert` (LMA).
    pub extra_subjects: String,
    /// Other recordings of this show already on archive.org (see
    /// [`crate::online::recordings_of`]); this item itself left out.
    pub same_show: Vec<crate::online::Recording>,
}

impl Item {
    /// "Band Live at Venue on yyyy-mm-dd", as LMA titles are.
    pub fn title(&self) -> String {
        let mut t = format!("{} Live", self.band.trim());
        if !self.venue.trim().is_empty() {
            t.push_str(&format!(" at {}", self.venue.trim()));
        }
        if let Some(d) = self.date {
            t.push_str(&format!(" on {}", d.long()));
        }
        t
    }

    /// The item's metadata as (field, value) pairs, in order. Fields may
    /// repeat (collection, subject); empty ones are left out, as LMA asks.
    ///
    /// LMA items are `etree` items in the band's collection with the
    /// setlist as description. Taper's Section items are `audio` items in
    /// Community Audio with the subject `taperssection` and the info file
    /// as description, as the archive's upload instructions ask; the other
    /// fields are the same.
    pub fn metadata(&self) -> Vec<(String, String)> {
        let lma = self.destination == Destination::Lma;
        let mut m: Vec<(String, String)> = Vec::new();
        let mut put = |k: &str, v: &str| {
            let v = v.trim();
            if !v.is_empty() {
                m.push((k.to_string(), v.to_string()));
            }
        };
        if lma {
            put("mediatype", "etree");
            put("collection", &self.collection);
            put("collection", "etree");
        } else {
            put("mediatype", "audio");
            put("collection", COMMUNITY_AUDIO);
        }
        put("title", &self.title());
        put("creator", &self.band);
        if let Some(d) = self.date {
            // `year` is deprecated in archive.org's metadata schema: the
            // archive reads the year from `date`.
            put("date", &d.long());
        }
        put("venue", &self.venue);
        put("coverage", &self.city);
        put("source", &self.source);
        put("lineage", &self.lineage);
        put("taper", &self.taper);
        put("transferer", &self.transferer);
        put("runtime", &self.runtime);
        for s in self.subjects() {
            put("subject", &s);
        }
        if lma || self.info_text.trim().is_empty() {
            put("description", &self.setlist.join("\n"));
        } else {
            put("description", &self.info_text);
        }
        let policy = self.policy_url.trim();
        if !lma && !policy.is_empty() {
            let notes = self.notes.trim();
            let sep = if notes.is_empty() { "" } else { "\n" };
            put("notes", &format!("{notes}{sep}Band's taping and sharing policy: {policy}"));
        } else {
            put("notes", &self.notes);
        }
        m
    }

    /// The item's subjects, in order: `Live concert` (LMA, as its items
    /// have) or `taperssection` (Taper's Section, the one subject its guide
    /// asks for, as an item uploaded by hand has it), then
    /// [`Item::extra_subjects`], each once (case aside).
    pub fn subjects(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        out.push(match self.destination {
            Destination::Lma => "Live concert".into(),
            Destination::TapersSection => TAPERS_SECTION_SUBJECT.into(),
        });
        for s in self.extra_subjects.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(s)) {
                out.push(s.to_string());
            }
        }
        out
    }

    /// What must be fixed before uploading. Empty means ready.
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        for issue in crate::naming::check_identifier(&self.identifier) {
            p.push(format!("Identifier: {issue}."));
        }
        if self.identifier.len() < 5 {
            p.push("Identifier: archive.org needs at least 5 characters.".into());
        }
        // The Taper's Section's guide: Community Audio names the page after
        // a file, so set the URL to the LMA's etree style (band abbreviation,
        // then the show date), and carefully: it can never change.
        if self.destination == Destination::TapersSection && !self.identifier.trim().is_empty() {
            let etree = crate::naming::parse(self.identifier.trim())
                .is_some_and(|(n, track)| track.is_none() && !n.abbr.is_empty() && n.date == self.date);
            if !etree {
                p.push(
                    "Identifier: the Taper's Section asks for the LMA's etree style, the band's abbreviation then the \
                     show date (kx2024-09-20.aud.smith.flac16): click Suggest. It can't be changed after uploading."
                        .into(),
                );
            }
        }
        match self.destination {
            Destination::Lma => {
                // The collection only comes from a look-up that found the
                // band, which also brings its policy notes.
                let found = matches!(&self.lma_check, LmaCheck::OnLma(c) if *c == self.collection);
                if self.collection.trim().is_empty() || !found {
                    p.push(
                        "Click Find the band: only bands with a Live Music Archive collection can go there, and \
                         its policy notes must be read first."
                            .into(),
                    );
                } else if !is_identifier(&self.collection) {
                    p.push("The collection name has characters archive.org identifiers don't use.".into());
                } else {
                    p.extend(self.assessment().problems);
                }
            }
            // Only whether the band has an LMA collection counts here (its
            // shows belong there, and the uploader may not know it has
            // one): the permission and policy notes in it are the LMA's
            // business. The uploader confirms the band is taper-friendly
            // (see `confirmations`); the policy link is optional.
            Destination::TapersSection => match &self.lma_check {
                LmaCheck::NotChecked => p.push(
                    "Wait for TaperBench to check that the band has no Live Music Archive collection (or click Find \
                     the band): a band with one goes there instead."
                        .into(),
                ),
                LmaCheck::NotOnLma => {}
                LmaCheck::OnLma(c) => p.push(format!(
                    "This band already has a Live Music Archive collection ({c}): its shows go to the Live Music \
                     Archive, under its policy notes. The Taper's Section is for bands without one."
                )),
            },
        }
        if self.band.trim().is_empty() {
            p.push("Fill in the artist on Show info.".into());
        }
        if self.date.is_none() {
            p.push("Fill in the show date on Show info.".into());
        }
        // LMA requires these; "unknown" is the accepted answer.
        if self.venue.trim().is_empty() {
            p.push("Fill in the venue on Show info (\"unknown\" if you don't know it).".into());
        }
        if self.source.trim().is_empty() {
            p.push("Fill in the source on Show info (\"unknown\" if you don't know it).".into());
        }
        if self.setlist.is_empty() {
            p.push(format!("Add the setlist on Show info: the {} requires one.", self.destination.name()));
        }
        p.extend(super::policy::banned_sources(&self.source, &self.lineage));
        p
    }

    /// What the band's policy notes say about this show (LMA only).
    pub fn assessment(&self) -> super::policy::Assessment {
        if self.destination != Destination::Lma {
            return Default::default();
        }
        super::policy::assess(self.band.trim(), &self.rights, &self.source, self.date)
    }

    /// What the uploader must confirm before this upload, every time: the
    /// rules that TaperBench can't check, then what the band's policy notes
    /// ask (see [`super::policy::assess`]).
    pub fn confirmations(&self) -> Vec<String> {
        let mut c = vec![
            "This is a live recording: not a commercial release (CD, nugs.net, livedownloads, Bandcamp…) or a copy \
             of one."
                .to_string(),
            "It isn't a webstream or satellite radio rip, and wasn't made from MP3s or other lossy files.".into(),
        ];
        // Words in the source or lineage that may mean a source neither
        // collection takes (iTunes, or "no MP3"): the uploader says which.
        c.extend(super::policy::source_questions(&self.source, &self.lineage));
        match self.destination {
            Destination::Lma => {
                c.push(format!(
                    "I've read {}'s policy notes (above), and this show and its source follow them.",
                    self.band.trim()
                ));
                c.extend(self.assessment().confirm);
            }
            Destination::TapersSection => {
                c.push("It isn't studio material: no studio sessions or unreleased demos.".into());
                c.push(format!(
                    "{}'s written taping policy allows taping and non-commercial sharing of its shows.",
                    self.band.trim()
                ));
            }
        }
        let others = self.same_show.iter().filter(|r| r.identifier != self.identifier).count();
        if others > 0 {
            c.push(format!(
                "archive.org already has {others} recording{} of this show (listed above): this one isn't a copy of \
                 {}.",
                if others == 1 { "" } else { "s" },
                if others == 1 { "it" } else { "any of them" }
            ));
        }
        c
    }
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// archive.org's web uploader, opened with the item's details filled in
/// (<https://blog.archive.org/2013/02/08/presetting-metadata-with-the-new-beta-uploader/>):
/// the way the Taper's Section's guide uploads, with the green Upload
/// Files button, for anyone who'd rather drop the files on the page than
/// use S3 keys. Subjects are separated by commas there. The collection is
/// left to the uploader's default, Community Audio, as the guide says
/// (presetting a collection is only for its curators). A value too long
/// for an address (the info file as description, usually) is left out:
/// the second value is `true` when the description was, so the caller can
/// offer it to paste instead, as the guide does.
pub fn web_uploader_url(item: &Item) -> (String, bool) {
    const LONGEST: usize = 1500;
    let m = item.metadata();
    let mut subjects: Vec<&str> = Vec::new();
    let mut parts = vec![format!("identifier={}", percent_encode(item.identifier.trim()))];
    let mut description_left_out = false;
    for (k, v) in &m {
        match k.as_str() {
            "subject" => subjects.push(v),
            "mediatype" | "collection" | "runtime" => {}
            _ => {
                let enc = percent_encode(v);
                if enc.len() > LONGEST {
                    description_left_out |= k == "description";
                    continue;
                }
                parts.push(format!("{k}={enc}"));
            }
        }
    }
    if !subjects.is_empty() {
        parts.push(format!("subject={}", percent_encode(&subjects.join(","))));
    }
    (format!("https://archive.org/upload/?{}", parts.join("&")), description_left_out)
}

/// The usual LMA identifier: `abbrdate.source.taper.format`, e.g.
/// `gd1977-05-08.sbd.miller.flac16`. Empty parts are left out.
pub fn suggest_identifier(abbr: &str, date: Option<ShowDate>, parts: &[&str]) -> String {
    crate::naming::ShowName {
        abbr: abbr.to_string(),
        date,
        tags: parts.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
    .folder()
}

/// One header value: plain when it's printable ASCII, otherwise in
/// archive.org's `uri(...)` form (percent-encoded UTF-8), which also keeps
/// line breaks.
pub fn header_value(v: &str) -> String {
    if v.bytes().all(|b| (0x20..0x7f).contains(&b)) && !v.starts_with("uri(") {
        v.to_string()
    } else {
        format!("uri({})", percent_encode(v))
    }
}

/// The `x-archive-meta…` headers for `metadata`. A field that repeats is
/// numbered (`x-archive-meta01-collection`, `…02-…`); "_" in a name is
/// written "--", as HTTP header names can't hold underscores.
pub fn meta_headers(metadata: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (i, (k, v)) in metadata.iter().enumerate() {
        let name = k.replace('_', "--");
        let count = metadata.iter().filter(|(kk, _)| kk == k).count();
        let header = if count > 1 {
            let n = metadata[..=i].iter().filter(|(kk, _)| kk == k).count();
            format!("x-archive-meta{n:02}-{name}")
        } else {
            format!("x-archive-meta-{name}")
        };
        out.push((header, header_value(v)));
    }
    out
}

/// An item's metadata: (field, value) pairs, in order, fields repeating.
pub type Metadata = Vec<(String, String)>;

/// The longest value TaperBench sends in an `x-archive-meta…` header. A
/// Taper's Section item's description is the whole info file, which in
/// archive.org's `uri(...)` form easily runs past the 8 kB a header line
/// may hold, and archive.org then refuses the file outright ("400 Bad
/// Request"). Longer values go through the Metadata Write API once the
/// files are in: see [`split_metadata`].
pub const HEADER_VALUE_LIMIT: usize = 2048;

/// `metadata` split into what goes in the upload's headers and what is
/// written after the files, with the Metadata Write API: values whose
/// header would be longer than [`HEADER_VALUE_LIMIT`] (in practice the
/// description, and long notes). A repeated field stays together.
pub fn split_metadata(metadata: &[(String, String)]) -> (Metadata, Metadata) {
    let long: Vec<&str> = metadata
        .iter()
        .filter(|(k, v)| header_value(v).len() > HEADER_VALUE_LIMIT && EDITABLE.contains(&k.as_str()))
        .map(|(k, _)| k.as_str())
        .collect();
    metadata.iter().cloned().partition(|(k, _)| !long.contains(&k.as_str()))
}

/// The folder's files sorted into those to upload and those left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    /// Relative to the folder.
    pub upload: Vec<PathBuf>,
    /// Left out, with why.
    pub skipped: Vec<(PathBuf, String)>,
    /// Problems that stop the upload.
    pub problems: Vec<String>,
    /// Advice that doesn't stop it.
    pub warnings: Vec<String>,
    /// The picture archive.org will show next to the player (and make the
    /// item's thumbnail from): the first JPEG, PNG or GIF by name.
    pub player_picture: Option<PathBuf>,
}

/// Lossless formats the Taper's Section takes: FLAC (preferred), WAV and AIFF.
const TAPERS_SECTION_AUDIO: &[&str] = &["flac", "wav", "wave", "aif", "aiff", "aifc"];

/// Which of `folder`'s files go to `destination`. Lossless audio, text,
/// checksums, cue sheets and pictures go; torrents and TaperBench projects
/// stay. Lossy audio stops the upload (the archive makes its own MP3s, and
/// refuses MP3s next to lossless files). The Taper's Section also takes
/// only FLAC, WAV and AIFF, expects an info file (.txt), and asks for FLAC
/// fingerprints (.ffp) where it can have them.
///
/// Pictures go too (see [`super::photos`] for what archive.org does with
/// them). A picture whose contents don't match its name (a `.jpg` that is
/// really HEIC) stops the upload, as it stops archive.org making the MP3s;
/// pictures archive.org can't show (HEIC, WebP, TIFF), ones over the LMA's
/// 500 kB and ones that hold where they were taken get a warning.
///
/// WAV files get a warning for either place: archive.org doesn't carry a
/// WAV file's tags over to its MP3 and Ogg copies, so they come out
/// without track titles. Uploaders reported this on archive.org's forums (posts
/// 41069 and 429223); FLAC's tags carry over to the copies.
pub fn files(folder: &Path, destination: Destination) -> Result<Files> {
    let place = destination.name();
    let ts = destination == Destination::TapersSection;
    let mut out = Files::default();
    let mut audio = 0;
    let (mut flac, mut txt, mut ffp) = (false, false, false);
    let mut odd_names = Vec::new();
    let mut other_lossless = Vec::new();
    let mut wav = 0;
    let mut to_tag_check = Vec::new();
    let (mut not_shown, mut large, mut located) = (Vec::new(), Vec::new(), Vec::new());
    for f in super::folder_files(folder)? {
        let ext = f.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let name = f.to_string_lossy().to_string();
        // An .m4a may be Apple Lossless: lossless, but not a format either
        // place takes (and archive.org would treat it as lossy).
        if ext == "m4a" && crate::alac::is_alac(&folder.join(&f)) {
            out.problems.push(format!(
                "{name} is Apple Lossless (ALAC): the {place} takes FLAC{}. Convert it to FLAC first (Tools › \
                 Convert).",
                if ts { ", WAV or AIFF" } else { ", WAV, AIFF or SHN" }
            ));
            continue;
        }
        // Formats TaperBench reads that neither place takes.
        let what = match ext.as_str() {
            "dsf" | "dff" | "wsd" => Some("DSD (1-bit) audio"),
            "w64" => Some("Wave64"),
            "caf" => Some("Core Audio Format (CAF)"),
            "au" | "snd" => Some("Sun/NeXT AU audio"),
            _ => None,
        };
        if matches!(ext.as_str(), "wav" | "wave") {
            if let Some(o) = crate::wav::parse_layout(&folder.join(&f)).ok().and_then(|l| l.lossy_origin) {
                out.problems.push(format!(
                    "{name} was decoded from lossy {o} for listening: the {place} takes lossless recordings \
                     only. Move it out of the folder."
                ));
                continue;
            }
        }
        if let Some(what) = what {
            out.problems.push(format!(
                "{name} is {what}: the {place} takes FLAC{}. Convert it to FLAC first (Tools › Convert).",
                if ts { ", WAV or AIFF" } else { ", WAV, AIFF or SHN" }
            ));
            continue;
        }
        if super::LOSSY_EXTENSIONS.contains(&ext.as_str()) {
            out.problems.push(format!(
                "{name} is lossy audio: the {place} takes lossless files only and archive.org makes its own \
                 MP3s. Move it out of the folder."
            ));
            continue;
        }
        match ext.as_str() {
            "torrent" | crate::project::EXT => {
                out.skipped.push((f, "not part of the show".into()));
                continue;
            }
            _ => {}
        }
        if crate::audio::AUDIO_EXTENSIONS.contains(&ext.as_str()) {
            audio += 1;
            if TAPERS_SECTION_AUDIO.contains(&ext.as_str()) {
                to_tag_check.push(f.clone());
            }
            if ts && !TAPERS_SECTION_AUDIO.contains(&ext.as_str()) {
                other_lossless.push(name.clone());
            }
        }
        match ext.as_str() {
            "flac" => flac = true,
            "wav" | "wave" => wav += 1,
            "txt" => txt = true,
            "ffp" => ffp = true,
            _ => {}
        }
        if super::photos::SHOWN_EXTENSIONS.contains(&ext.as_str()) {
            let path = folder.join(&f);
            match super::photos::Kind::of_file(&path) {
                Ok(k) if k.matches_ext(&ext) => {
                    if std::fs::metadata(&path).is_ok_and(|m| m.len() > super::photos::LARGE_BYTES) {
                        large.push(name.clone());
                    }
                    if super::photos::file_has_location(&path) {
                        located.push(name.clone());
                    }
                }
                Ok(k) => out.problems.push(format!(
                    "{name} is named .{ext} but is {}{}: archive.org stops making the MP3s at a picture like \
                     that. Add the photo with Show photos above, which converts it, and remove this file.",
                    if k == super::photos::Kind::Other { "" } else { "a " },
                    k.name()
                )),
                Err(e) => out.problems.push(e.to_string()),
            }
        } else if super::photos::OTHER_PICTURE_EXTENSIONS.contains(&ext.as_str()) {
            not_shown.push(name.clone());
        }
        if name.chars().any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '\\'))) {
            odd_names.push(name);
        }
        out.upload.push(f);
    }
    if !odd_names.is_empty() {
        out.warnings.push(format!(
            "{} file name{} spaces or other characters archive.org can't rename or delete later ({}). The \
             {place} prefers etree-style names such as gd1977-05-08t01.flac: you can upload anyway, or rename \
             first.",
            odd_names.len(),
            if odd_names.len() == 1 { " has" } else { "s have" },
            odd_names.join(", ")
        ));
    }
    if !not_shown.is_empty() {
        out.warnings.push(format!(
            "archive.org shows only JPEG, PNG and GIF pictures, not {}. Add {} with Show photos above, which makes \
             JPEGs, then remove {}.",
            not_shown.join(", "),
            if not_shown.len() == 1 { "it" } else { "them" },
            if not_shown.len() == 1 { "it" } else { "them" },
        ));
    }
    if !large.is_empty() {
        out.warnings.push(format!(
            "The Live Music Archive asks for pictures under 500 kB: {} {} larger. Show photos above can shrink \
             photos to {} pixels.",
            large.join(", "),
            if large.len() == 1 { "is" } else { "are" },
            super::photos::MAX_SIDE
        ));
    }
    if !located.is_empty() {
        out.warnings.push(format!(
            "{} {} where {} taken (GPS position), which anyone can read once {} online. Show photos above can \
             remove it.",
            located.join(", "),
            if located.len() == 1 { "holds" } else { "hold" },
            if located.len() == 1 { "it was" } else { "they were" },
            if located.len() == 1 { "it's" } else { "they're" },
        ));
    }
    out.player_picture = super::photos::player_picture(&out.upload).cloned();
    if wav > 0 {
        out.warnings.push(format!(
            "{wav} WAV file{}: archive.org's MP3 and Ogg copies of WAV files come out without track titles or \
             other tags. FLAC keeps them: convert first (Tools › Convert), or upload anyway.",
            if wav == 1 { "" } else { "s" }
        ));
    }
    if audio == 0 {
        out.problems.push("No lossless audio in this folder: render the show first.".into());
    }
    if let Some(w) = untagged_warning(folder, &to_tag_check, place) {
        out.warnings.push(w);
    }
    if ts {
        if !other_lossless.is_empty() {
            out.problems.push(format!(
                "The Taper's Section takes FLAC (preferred), WAV or AIFF: convert {} first (Tools › Convert).",
                other_lossless.join(", ")
            ));
        }
        if audio > 0 && !txt {
            out.problems
                .push("No info file (.txt) in this folder: the Taper's Section asks for one. Render writes it.".into());
        }
        if flac && !ffp {
            out.warnings.push(
                "No FLAC fingerprints (.ffp): the Taper's Section asks for them if possible. Render or Tools › \
                 Checksums can make one."
                    .into(),
            );
        }
    }
    Ok(out)
}

/// The tags every track should have: the Taper's Section's guide calls
/// tagging essential (artist, venue, date, city, equipment, setlist), and
/// archive.org's MP3 copies take their track titles from them.
fn untagged_warning(folder: &Path, files: &[PathBuf], place: &str) -> Option<String> {
    let mut untagged = 0;
    let mut missing: Vec<&str> = Vec::new();
    for f in files {
        // A file whose tags can't be read is left to the other checks.
        let Ok(t) = crate::tags::read(&folder.join(f)) else { continue };
        let has = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
        let venue =
            has(&t.album) || t.extra.iter().any(|(k, v)| k.eq_ignore_ascii_case("VENUE") && !v.trim().is_empty());
        let mut lacks = Vec::new();
        for (ok, name) in
            [(has(&t.artist), "artist"), (has(&t.title), "title"), (has(&t.date), "date"), (venue, "venue")]
        {
            if !ok {
                lacks.push(name);
            }
        }
        if !lacks.is_empty() {
            untagged += 1;
            for l in lacks {
                if !missing.contains(&l) {
                    missing.push(l);
                }
            }
        }
    }
    (untagged > 0).then(|| {
        format!(
            "{untagged} audio file{} no {} tag{}: the {place} asks for every track to be tagged with the artist, \
             venue, date and song title, and archive.org's MP3 copies take their titles from the tags. Render \
             tags the tracks from Show info, and Tools › Edit tags fixes files you already have.",
            if untagged == 1 { " has" } else { "s have" },
            missing.join(", "),
            if missing.len() == 1 { "" } else { "s" },
        )
    })
}

/// The folder's info file, the Taper's Section's description: the one
/// named after the folder, as Render writes it, else the first `.txt` that
/// isn't a checksum or fingerprint list.
pub fn info_file<'a>(folder: &Path, files: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let txt: Vec<&PathBuf> = files.iter().filter(|p| crate::util::has_ext(p, &["txt"])).collect();
    let named = crate::infofile::default_path(folder);
    let named = named.file_name();
    txt.iter()
        .find(|p| p.file_name() == named)
        .or_else(|| {
            txt.iter().find(|p| {
                let n = p.to_string_lossy().to_ascii_lowercase();
                !["ffp", "md5", "st5", "sha", "checksum", "fingerprint"].iter().any(|w| n.contains(w))
            })
        })
        .or(txt.first())
        .copied()
}

/// The total running time of the folder's lossless audio, as `h:mm:ss`.
pub fn runtime(folder: &Path, files: &[PathBuf]) -> String {
    let secs: f64 = files
        .iter()
        .filter(|f| crate::util::has_ext(f, crate::audio::AUDIO_EXTENSIONS))
        .filter_map(|f| crate::audio::info(&folder.join(f)).ok())
        .map(|i| i.data_len as f64 / i.format.bytes_per_sec().max(1) as f64)
        .sum();
    let s = secs.round() as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn agent(timeout: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_global(timeout)
        // Long uploads: give up only when the connection stalls.
        .timeout_per_write(Some(Duration::from_secs(120)))
        .timeout_recv_response(Some(Duration::from_secs(600)))
        .user_agent(concat!("TaperBench/", env!("CARGO_PKG_VERSION"), " (+https://github.com/mblindsey/taperbench)"))
        // Redirects are followed by hand, only to archive.org (the keys
        // must never go anywhere else).
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into()
}

/// Whether an identifier is already taken on archive.org.
pub fn identifier_taken(identifier: &str) -> Result<bool> {
    if !is_identifier(identifier) {
        return Err(Error::msg(format!("{identifier:?} isn't a valid archive.org identifier")));
    }
    let url = format!("https://archive.org/metadata/{identifier}");
    let body = crate::online::archive_get(&url, |a, url| a.get(url).call())?;
    taken_from_metadata(&body)
}

/// A missing item's metadata is `{}` (or the error "Couldn't locate
/// item"); an existing one has `metadata` or `created`. Anything else (not
/// JSON, another error, a reply of some other shape) says neither, and is
/// an error: taking it for "no such item" could start a new upload, or
/// send every file again.
fn taken_from_metadata(json: &str) -> Result<bool> {
    let unexpected = || Error::msg("archive.org gave an answer TaperBench doesn't understand: try again later");
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| unexpected())?;
    let obj = v.as_object().ok_or_else(unexpected)?;
    if obj.contains_key("metadata") || obj.contains_key("created") {
        return Ok(true);
    }
    if obj.is_empty() {
        return Ok(false);
    }
    match obj.get("error").and_then(|e| e.as_str()) {
        Some(e) if e.to_ascii_lowercase().contains("locate item") => Ok(false),
        Some(e) => Err(Error::msg(format!("archive.org answered: {e}"))),
        None => Err(unexpected()),
    }
}

/// A file already in an archive.org item: its name (`/` between folders)
/// and MD5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedFile {
    pub name: String,
    pub md5: String,
}

/// The files uploaded to an item (its originals, not the MP3s and other
/// copies archive.org makes), from its live metadata; `None` when there is
/// no such item.
pub fn item_files(identifier: &str) -> Result<Option<Vec<ArchivedFile>>> {
    if !is_identifier(identifier) {
        return Err(Error::msg(format!("{identifier:?} isn't a valid archive.org identifier")));
    }
    let url = format!("https://archive.org/metadata/{identifier}");
    let body = crate::online::archive_get(&url, |a, url| a.get(url).call())?;
    originals_from_metadata(&body)
}

/// An existing item's answer always lists its files: one without the list
/// can't say what the item holds, so it is an error, not an empty item.
fn originals_from_metadata(json: &str) -> Result<Option<Vec<ArchivedFile>>> {
    if !taken_from_metadata(json)? {
        return Ok(None);
    }
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| net_err("archive.org answer", e))?;
    let files = v["files"]
        .as_array()
        .ok_or_else(|| Error::msg("archive.org's answer for this item has no file list: try again later"))?;
    Ok(Some(
        files
            .iter()
            .filter(|f| f["source"].as_str() == Some("original"))
            .filter_map(|f| {
                Some(ArchivedFile {
                    name: f["name"].as_str()?.to_string(),
                    md5: f["md5"].as_str().unwrap_or_default().to_ascii_lowercase(),
                })
            })
            .collect(),
    ))
}

/// How many files archive.org is still taking into the item (its
/// `archive.php` tasks, queued or running), from the Tasks API: until
/// they're in, they're missing from the item's file list.
pub fn files_in_progress(keys: &Keys, identifier: &str) -> Result<usize> {
    if !is_identifier(identifier) {
        return Err(Error::msg(format!("{identifier:?} isn't a valid archive.org identifier")));
    }
    let url = format!("https://archive.org/services/tasks.php?identifier={identifier}&catalog=1&summary=0");
    let body = crate::online::archive_get(&url, |a, url| a.get(url).header("authorization", keys.header()).call())?;
    ingest_tasks(&body)
}

fn ingest_tasks(json: &str) -> Result<usize> {
    Ok(parse_tasks(json)?.iter().filter(|t| t.cmd == "archive.php" && t.state != TaskState::Done).count())
}

/// What finishing an earlier upload does with the folder's files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resume {
    /// Not on archive.org yet, or different there: these are sent.
    pub send: Vec<PathBuf>,
    /// Already on archive.org with the same MD5: skipped.
    pub already: Vec<PathBuf>,
    /// On archive.org with another MD5: sent again, and the old copy kept
    /// in the item's history.
    pub replace: Vec<PathBuf>,
    /// In the item but not in the folder (left alone).
    pub only_archived: Vec<String>,
}

/// Compare the folder's `files` with what the item already holds, by
/// name and MD5, as archive.org's `ia upload --checksum` does.
pub fn plan_resume(
    folder: &Path,
    files: &[PathBuf],
    archived: &[ArchivedFile],
    keep_going: impl Fn() -> bool,
) -> Result<Resume> {
    let mut plan = Resume::default();
    let mut seen = std::collections::BTreeSet::new();
    for f in files {
        if !keep_going() {
            return Err(Error::msg("stopped"));
        }
        let name = archive_name(f);
        seen.insert(name.clone());
        match archived.iter().find(|a| a.name == name) {
            None => plan.send.push(f.clone()),
            Some(a) => {
                let path = folder.join(f);
                let md5 = crate::checksum::compute(crate::checksum::ChecksumKind::Md5, &path)?;
                if md5.eq_ignore_ascii_case(&a.md5) {
                    plan.already.push(f.clone());
                } else {
                    plan.replace.push(f.clone());
                    plan.send.push(f.clone());
                }
            }
        }
    }
    let meta = |n: &str| n.ends_with("_meta.xml") || n.ends_with("_files.xml") || n.ends_with("_meta.sqlite");
    plan.only_archived =
        archived.iter().filter(|a| !seen.contains(&a.name) && !meta(&a.name)).map(|a| a.name.clone()).collect();
    Ok(plan)
}

/// A folder file's name in the item: its relative path with `/`.
fn archive_name(f: &Path) -> String {
    f.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Where a task archive.org runs on an item stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    Queued,
    Running,
    /// Paused by archive.org's staff.
    Paused,
    /// Failed ("red"): archive.org's staff look at these.
    Failed,
    Done,
}

/// A task archive.org runs on an item: taking files in (`archive.php`),
/// making the MP3s and other copies (`derive.php`), and so on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: u64,
    pub cmd: String,
    pub state: TaskState,
}

impl Task {
    /// The task in plain words.
    pub fn what(&self) -> &str {
        match self.cmd.as_str() {
            "archive.php" => "taking in files",
            "derive.php" => "making the MP3s and other copies",
            "modify_xml.php" => "updating the details",
            "delete.php" => "deleting",
            "bup.php" => "backing up",
            "fixer.php" => "repairs",
            other => other,
        }
    }
}

/// The item's tasks (waiting, running or failed, then the most recent
/// finished ones), from the Tasks API.
pub fn item_tasks(keys: &Keys, identifier: &str) -> Result<Vec<Task>> {
    if !is_identifier(identifier) {
        return Err(Error::msg(format!("{identifier:?} isn't a valid archive.org identifier")));
    }
    let url = format!(
        "https://archive.org/services/tasks.php?identifier={identifier}&catalog=1&history=1&summary=0&limit=50"
    );
    let body = crate::online::archive_get(&url, |a, url| a.get(url).header("authorization", keys.header()).call())?;
    parse_tasks(&body)
}

/// The Tasks API's answer: `{"success": true, "value": {...}}`. Anything
/// else (not JSON, `success` false, no `value`) is an error, never "no
/// tasks": an upload is only finished once archive.org says it has
/// nothing left to take in.
fn parse_tasks(json: &str) -> Result<Vec<Task>> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|_| Error::msg("archive.org's task list couldn't be read: try again later"))?;
    if v.get("success").and_then(|s| s.as_bool()) == Some(false) || !v["value"].is_object() {
        let why = v["error"].as_str().unwrap_or("its answer has no task list");
        return Err(Error::msg(format!("archive.org's task list couldn't be read ({why}): try again later")));
    }
    let row = |t: &serde_json::Value, history: bool| {
        let id = t["task_id"].as_u64().or_else(|| t["task_id"].as_str()?.parse().ok()).unwrap_or(0);
        let state = if t["color"].as_str() == Some("red") || t["status"].as_str() == Some("error") {
            TaskState::Failed
        } else if history {
            TaskState::Done
        } else {
            match t["status"].as_str() {
                Some("running") => TaskState::Running,
                Some("paused") => TaskState::Paused,
                _ => TaskState::Queued,
            }
        };
        Some(Task { id, cmd: t["cmd"].as_str()?.to_string(), state })
    };
    let list = |k: &str, history: bool| -> Vec<Task> {
        v["value"][k].as_array().map(|a| a.iter().filter_map(|t| row(t, history)).collect()).unwrap_or_default()
    };
    let mut tasks = list("catalog", false);
    tasks.extend(list("history", true));
    Ok(tasks)
}

/// How often an item has been viewed or downloaded, from archive.org's
/// Views API (daily figures; robots left out where archive.org can tell).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Views {
    pub all_time: u64,
    pub last_30_days: u64,
    pub last_7_days: u64,
}

/// An item's views; `None` when archive.org has no figures for it yet.
pub fn item_views(identifier: &str) -> Result<Option<Views>> {
    if !is_identifier(identifier) {
        return Err(Error::msg(format!("{identifier:?} isn't a valid archive.org identifier")));
    }
    let url = format!("https://be-api.us.archive.org/views/v1/short/{identifier}");
    let body = crate::online::archive_get(&url, |a, url| a.get(url).call())?;
    Ok(parse_views(&body, identifier))
}

fn parse_views(json: &str, identifier: &str) -> Option<Views> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let r = v.get(identifier)?;
    if r["have_data"].as_bool() != Some(true) {
        return None;
    }
    let n = |k: &str| r[k].as_u64().unwrap_or(0);
    Some(Views { all_time: n("all_time"), last_30_days: n("last_30day"), last_7_days: n("last_7day") })
}

/// How an item on archive.org compares with the show folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemCheck {
    /// On archive.org with the same MD5.
    pub same: Vec<PathBuf>,
    /// Not on archive.org (yet).
    pub missing: Vec<PathBuf>,
    /// On archive.org with another MD5.
    pub different: Vec<PathBuf>,
    /// In the item but not in the folder.
    pub only_archived: Vec<String>,
    /// The item's tasks: see [`item_tasks`].
    pub tasks: Vec<Task>,
}

impl ItemCheck {
    /// Whether archive.org has every file, unchanged.
    pub fn complete(&self) -> bool {
        self.missing.is_empty() && self.different.is_empty()
    }

    /// Whether archive.org is still working on the item.
    pub fn busy(&self) -> bool {
        self.tasks.iter().any(|t| matches!(t.state, TaskState::Queued | TaskState::Running | TaskState::Paused))
    }

    /// The tasks that failed.
    pub fn failed(&self) -> Vec<&Task> {
        self.tasks.iter().filter(|t| t.state == TaskState::Failed).collect()
    }

    /// Whether archive.org has made the MP3s and other copies.
    pub fn derived(&self) -> bool {
        self.tasks.iter().any(|t| t.cmd == "derive.php" && t.state == TaskState::Done)
    }
}

/// Compare an uploaded item with the show folder, file by file and MD5 by
/// MD5, and read where archive.org's work on it stands. `None` when there
/// is no such item.
pub fn check_item(
    keys: &Keys,
    identifier: &str,
    folder: &Path,
    files: &[PathBuf],
    keep_going: impl Fn() -> bool,
) -> Result<Option<ItemCheck>> {
    let Some(archived) = item_files(identifier)? else { return Ok(None) };
    let plan = plan_resume(folder, files, &archived, keep_going)?;
    let tasks = if keys.complete() { item_tasks(keys, identifier)? } else { Vec::new() };
    Ok(Some(ItemCheck {
        same: plan.already,
        missing: plan.send.into_iter().filter(|f| !plan.replace.contains(f)).collect(),
        different: plan.replace,
        only_archived: plan.only_archived,
        tasks,
    }))
}

/// The details TaperBench may change on an uploaded item: the show's
/// description, never where it lives (`mediatype`, `collection`) or its
/// identifier, and not `runtime`, which archive.org measures itself.
pub const EDITABLE: &[&str] = &[
    "title",
    "creator",
    "date",
    "venue",
    "coverage",
    "source",
    "lineage",
    "taper",
    "transferer",
    "description",
    "notes",
];

/// One detail that differs: field, archive.org's value (`None` when the
/// item has none) and the show's.
pub type Change = (String, Option<serde_json::Value>, String);

/// An item's details (`metadata`) as archive.org has them now; `None`
/// when there is no such item.
pub fn item_metadata(identifier: &str) -> Result<Option<serde_json::Map<String, serde_json::Value>>> {
    if !is_identifier(identifier) {
        return Err(Error::msg(format!("{identifier:?} isn't a valid archive.org identifier")));
    }
    let url = format!("https://archive.org/metadata/{identifier}");
    let body = crate::online::archive_get(&url, |a, url| a.get(url).call())?;
    if !taken_from_metadata(&body)? {
        return Ok(None);
    }
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| net_err("archive.org answer", e))?;
    Ok(v.get("metadata").and_then(|m| m.as_object()).cloned().or_else(|| Some(Default::default())))
}

/// The [`EDITABLE`] details where the item and the show differ. A detail
/// the show leaves empty is left as it is on archive.org.
///
/// A Taper's Section item missing the subject `taperssection` also gets it
/// added to its subjects (the others kept), as the archive's guide asks of
/// an uploader who forgot it: the LMA's admins only move items that have it.
pub fn changes(current: &serde_json::Map<String, serde_json::Value>, item: &Item) -> Vec<Change> {
    let mut out = field_changes(current, item);
    if item.destination == Destination::TapersSection {
        let old = current.get("subject");
        let mut subjects: Vec<String> = match old {
            Some(serde_json::Value::String(s)) => s.split(';').map(|s| s.trim().to_string()).collect(),
            Some(serde_json::Value::Array(a)) => {
                a.iter().filter_map(|v| v.as_str()).flat_map(|s| s.split(';')).map(|s| s.trim().to_string()).collect()
            }
            _ => Vec::new(),
        };
        subjects.retain(|s| !s.is_empty());
        if !subjects.iter().any(|s| s.eq_ignore_ascii_case(TAPERS_SECTION_SUBJECT)) {
            subjects.insert(0, TAPERS_SECTION_SUBJECT.to_string());
            out.push(("subject".into(), old.cloned(), subjects.join(";")));
        }
    }
    out
}

fn field_changes(current: &serde_json::Map<String, serde_json::Value>, item: &Item) -> Vec<Change> {
    let wanted = item.metadata();
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("\n"),
        other => other.to_string(),
    };
    let norm = |s: &str| s.replace("\r\n", "\n").trim().to_string();
    EDITABLE
        .iter()
        .filter_map(|f| {
            let new = wanted.iter().filter(|(k, _)| k == f).map(|(_, v)| v.as_str()).collect::<Vec<_>>().join("\n");
            if new.trim().is_empty() {
                return None;
            }
            let old = current.get(*f);
            (old.map(|o| norm(&text(o))) != Some(norm(&new))).then(|| (f.to_string(), old.cloned(), new))
        })
        .collect()
}

/// The JSON Patch for `changes`: each replaced value is tested first, so
/// a detail someone changed meanwhile makes archive.org refuse the patch
/// instead of losing their change.
pub fn patch(changes: &[Change]) -> serde_json::Value {
    let mut ops = Vec::new();
    for (field, old, new) in changes {
        let path = format!("/{field}");
        match old {
            Some(old) => {
                ops.push(serde_json::json!({"op": "test", "path": path, "value": old}));
                ops.push(serde_json::json!({"op": "replace", "path": path, "value": new}));
            }
            None => ops.push(serde_json::json!({"op": "add", "path": path, "value": new})),
        }
    }
    serde_json::Value::Array(ops)
}

/// Change an item's details with archive.org's Metadata Write API. Returns
/// archive.org's task number (the change shows at once, and is written
/// shortly after).
pub fn update_metadata(keys: &Keys, identifier: &str, changes: &[Change]) -> Result<Option<u64>> {
    update_metadata_at("https://archive.org", keys, identifier, changes)
}

fn update_metadata_at(base: &str, keys: &Keys, identifier: &str, changes: &[Change]) -> Result<Option<u64>> {
    if !keys.complete() {
        return Err(Error::msg("Enter your archive.org S3 keys first."));
    }
    if !is_identifier(identifier) {
        return Err(Error::msg(format!("{identifier:?} isn't a valid archive.org identifier")));
    }
    // The subjects change only to add `taperssection` (see [`changes`]).
    let allowed = |f: &str, v: &str| {
        EDITABLE.contains(&f)
            || (f == "subject" && v.split(';').any(|s| s.trim().eq_ignore_ascii_case(TAPERS_SECTION_SUBJECT)))
    };
    if changes.iter().any(|(f, _, v)| !allowed(f, v)) {
        return Err(Error::msg("only the show's details can be changed"));
    }
    if changes.is_empty() {
        return Ok(None);
    }
    let body = patch(changes).to_string();
    let url = format!("{base}/metadata/{identifier}");
    let mut resp = agent(Some(Duration::from_secs(60)))
        .post(&url)
        .header("authorization", keys.header())
        .send_form([("-target", "metadata"), ("-patch", body.as_str())])
        .map_err(|e| net_err("archive.org", e))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if v["success"].as_bool() == Some(true) {
        return Ok(v["task_id"].as_u64());
    }
    let error = v["error"].as_str().unwrap_or_default();
    if error.starts_with("no changes") {
        return Ok(None);
    }
    Err(Error::msg(match (status, error) {
        (401 | 403, _) => "archive.org refused: these keys can't change that item (is it yours?)".to_string(),
        (429, _) => "archive.org is busy: try again in a few minutes".to_string(),
        (_, e) if e.contains("test") => "someone changed the item's details meanwhile: check again, then update".into(),
        (_, "") => format!("archive.org answered {status}"),
        (_, e) => format!("archive.org: {}", e.chars().take(300).collect::<String>()),
    }))
}

/// Whether archive.org's upload queue is too busy for this account now.
fn over_limit(keys: &Keys, identifier: &str) -> bool {
    let url = format!("{S3}/?check_limit=1&accesskey={}&bucket={identifier}", percent_encode(keys.access.trim()));
    let Ok(mut resp) = agent(Some(Duration::from_secs(20))).get(&url).call() else { return false };
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(&body).ok().and_then(|v| v.get("over_limit")?.as_i64()) == Some(1)
}

/// The upload URL of `file` (relative to the folder) in the item.
pub fn file_url(identifier: &str, file: &Path) -> String {
    let parts: Vec<String> = file.components().map(|c| percent_encode(&c.as_os_str().to_string_lossy())).collect();
    format!("{S3}/{identifier}/{}", parts.join("/"))
}

/// What happens during an upload, for the log.
pub enum Event<'a> {
    /// Reading this file for its MD5, which archive.org checks on arrival.
    Checking(&'a Path),
    /// Starting this file.
    File(&'a Path),
    /// The archive is busy; waiting this many seconds before trying again.
    Waiting(u64),
    /// Writing the details too long to send with the files (see
    /// [`split_metadata`]): these fields.
    Details(&'a [String]),
    /// Those details couldn't be written yet (why): the files are in, and
    /// Update details on archive.org can write them later.
    DetailsLater(String),
}

/// Upload `files` (relative to `folder`) as a new archive.org item, in the
/// LMA or for the Taper's Section as `item.destination` says. The first file
/// creates the item with `item`'s metadata; the archive then derives the
/// MP3s once the last one is in. Each file goes with its MD5, which
/// archive.org checks on arrival. To finish an earlier upload, pass only
/// [`plan_resume`]'s `send`. `progress(done, total)` is in bytes;
/// returning `false` from `keep_going` stops the upload between blocks
/// (files already sent stay on archive.org). Returns the item's page.
pub fn upload(
    keys: &Keys,
    item: &Item,
    folder: &Path,
    files: &[PathBuf],
    note: impl FnMut(Event),
    progress: impl FnMut(u64, u64),
    keep_going: impl Fn() -> bool,
) -> Result<String> {
    let to = Endpoints { s3: S3, metadata: "https://archive.org", details_wait: Duration::from_secs(30) };
    put_files(&to, keys, item, folder, files, note, progress, keep_going)
}

/// Where [`put_files`] sends things (fakes in the tests).
struct Endpoints<'a> {
    s3: &'a str,
    metadata: &'a str,
    /// How long to wait before trying the long details again while
    /// archive.org is still making the new item.
    details_wait: Duration,
}

/// How many times to try writing the long details, [`Endpoints::details_wait`]
/// apart: about ten minutes with archive.org.
const DETAILS_TRIES: u32 = 20;

#[allow(clippy::too_many_arguments)]
fn put_files(
    to: &Endpoints,
    keys: &Keys,
    item: &Item,
    folder: &Path,
    files: &[PathBuf],
    mut note: impl FnMut(Event),
    mut progress: impl FnMut(u64, u64),
    keep_going: impl Fn() -> bool,
) -> Result<String> {
    if !keys.complete() {
        return Err(Error::msg("Enter your archive.org S3 keys first."));
    }
    if let Some(p) = item.problems().first() {
        return Err(Error::msg(p.clone()));
    }
    if files.is_empty() {
        return Err(Error::msg("Nothing to upload."));
    }
    let base = to.s3;
    let total = super::total_size(folder, files);
    // Long details (a Taper's Section description is the whole info file)
    // don't fit in a header: they're written once the files are in.
    let (short, long) = split_metadata(&item.metadata());
    let meta = meta_headers(&short);
    let agent = agent(None);
    let mut done = 0u64;
    for (i, f) in files.iter().enumerate() {
        note(Event::File(f));
        let path = folder.join(f);
        let len = std::fs::metadata(&path).at(&path)?.len();
        let last = i + 1 == files.len();
        // archive.org compares the file it receives with this MD5 and
        // refuses it (BadDigest) if a single byte differs. Hex, as
        // archive.org's own `ia` tool sends it.
        note(Event::Checking(f));
        let md5 = crate::checksum::compute(crate::checksum::ChecksumKind::Md5, &path)?;
        if !keep_going() {
            return Err(Error::msg("stopped"));
        }
        let mut headers: Vec<(String, String)> = vec![
            ("authorization".into(), keys.header()),
            ("x-archive-auto-make-bucket".into(), "1".into()),
            ("x-archive-size-hint".into(), total.to_string()),
            // Make the MP3s once, after the last file.
            ("x-archive-queue-derive".into(), if last { "1" } else { "0" }.into()),
            // Someone is waiting on this upload: archive.org's express queue,
            // used for every file of the item (mixing queues can reorder them).
            ("x-archive-interactive-priority".into(), "1".into()),
            // When finishing an earlier upload replaces a file, keep the old
            // copy in the item's history instead of losing it.
            ("x-archive-keep-old-version".into(), "1".into()),
            ("content-md5".into(), md5),
            // archive.org often redirects an upload to another server: ask
            // first, so a large file isn't sent twice.
            ("expect".into(), "100-continue".into()),
            ("content-length".into(), len.to_string()),
        ];
        headers.extend(meta.iter().cloned());
        let mut url = format!("{base}{}", &file_url(&item.identifier, f)[S3.len()..]);
        let mut attempt = 0u32;
        loop {
            if !keep_going() {
                return Err(Error::msg("stopped"));
            }
            let start = done;
            // Exactly the length in the content-length header, even if the
            // file grows meanwhile (a shrinking file fails the upload).
            let mut reader = Counting {
                inner: File::open(&path).at(&path)?.take(len),
                sent: 0,
                on: &mut |n| progress(start + n, total),
            };
            let mut req = agent.put(&url);
            for (k, v) in &headers {
                req = req.header(k.as_str(), v.as_str());
            }
            let stop = &keep_going;
            let mut guarded = Guarded { inner: &mut reader, keep_going: stop };
            let result = req.send(ureq::SendBody::from_reader(&mut guarded));
            if !keep_going() {
                return Err(Error::msg("stopped"));
            }
            let mut resp = match result {
                Ok(r) => r,
                Err(_) if attempt < 4 => {
                    // A dropped connection: try this file again.
                    attempt += 1;
                    let wait = 15 * attempt as u64;
                    note(Event::Waiting(wait));
                    sleep_unless_stopped(wait, &keep_going);
                    continue;
                }
                Err(e) => return Err(net_err("archive.org", e)),
            };
            let status = resp.status().as_u16();
            match status {
                200..=299 => break,
                301 | 302 | 303 | 307 | 308 => {
                    let to = resp.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                    if !archive_org_https(&to) || attempt >= 4 {
                        return Err(Error::msg(format!("archive.org sent the upload somewhere unexpected ({to})")));
                    }
                    attempt += 1;
                    url = to;
                }
                500 | 502 | 503 | 504 => {
                    // Read once: the spam check and the final error both need it.
                    let body = resp.body_mut().read_to_string().unwrap_or_default();
                    if status == 503 && is_spam(&body) {
                        // Retrying won't help: archive.org's spam filter stopped it.
                        return Err(Error::msg(format!(
                            "{}: archive.org's spam filter refused the upload. Write to info@archive.org (or \
                             LMA@archive.org) and ask them to look at your account.",
                            f.display()
                        )));
                    }
                    if attempt >= 6 {
                        return Err(Error::msg(explain(status, &body, f)));
                    }
                    attempt += 1;
                    // SlowDown: the archive's queue is busy. Wait longer each time.
                    let wait = 30 * attempt as u64;
                    note(Event::Waiting(wait));
                    sleep_unless_stopped(wait, &keep_going);
                    while base == S3 && over_limit(keys, &item.identifier) && keep_going() {
                        note(Event::Waiting(60));
                        sleep_unless_stopped(60, &keep_going);
                    }
                }
                _ => {
                    let body = resp.body_mut().read_to_string().unwrap_or_default();
                    return Err(Error::msg(explain(status, &body, f)));
                }
            }
        }
        done += len;
        progress(done, total);
    }
    if !long.is_empty() {
        write_long_details(to, keys, &item.identifier, &long, &mut note, &keep_going);
    }
    Ok(format!("https://archive.org/details/{}", item.identifier))
}

/// Write the details too long for the upload's headers with the Metadata
/// Write API. archive.org makes a new item a little after its first file
/// arrives, so this tries again for a while; if it still can't, the
/// upload stands and [`Event::DetailsLater`] says so.
fn write_long_details(
    to: &Endpoints,
    keys: &Keys,
    identifier: &str,
    long: &[(String, String)],
    note: &mut impl FnMut(Event),
    keep_going: &impl Fn() -> bool,
) {
    let mut fields: Vec<String> = Vec::new();
    for (k, _) in long {
        if !fields.contains(k) {
            fields.push(k.clone());
        }
    }
    note(Event::Details(&fields));
    // "add" sets a field whether or not the item has it already.
    let changes: Vec<Change> = fields
        .iter()
        .map(|f| {
            let v = long.iter().filter(|(k, _)| k == f).map(|(_, v)| v.as_str()).collect::<Vec<_>>().join("\n");
            (f.clone(), None, v)
        })
        .collect();
    let mut last = String::new();
    for attempt in 0..DETAILS_TRIES {
        if !keep_going() {
            last = "stopped".into();
            break;
        }
        if attempt > 0 {
            let secs = to.details_wait.as_secs();
            if secs > 0 {
                note(Event::Waiting(secs));
                sleep_unless_stopped(secs, keep_going);
            }
        }
        match update_metadata_at(to.metadata, keys, identifier, &changes) {
            Ok(_) => return,
            Err(e) => last = e.to_string(),
        }
    }
    note(Event::DetailsLater(last));
}

/// An archive.org error in plain words.
fn explain(status: u16, body: &str, file: &Path) -> String {
    let code = between(body, "<Code>", "</Code>").unwrap_or_default();
    let message = between(body, "<Message>", "</Message>").unwrap_or_default();
    let why = match (status, code.as_str()) {
        (403, "InvalidAccessKeyId") | (403, "SignatureDoesNotMatch") | (401, _) => {
            "archive.org didn't accept the S3 keys: copy them again from archive.org/account/s3.php".to_string()
        }
        (403, "AccessDenied") => "archive.org refused: this account can't add to that item or collection (is the \
             identifier someone else's, or the band's collection closed to uploads?)"
            .to_string(),
        (403, _) => "archive.org refused the upload (permission denied)".to_string(),
        (400, "BadDigest") | (400, "InvalidDigest") => "the file archive.org received doesn't match the one on \
             disk (its MD5 differs): did it change during the upload? Upload again to send it once more"
            .to_string(),
        _ => format!("archive.org answered {status}"),
    };
    let detail = if message.is_empty() { String::new() } else { format!(" ({message})") };
    format!("{}: {why}{detail}", file.display())
}

/// Whether a 503's body is archive.org's spam filter rather than a busy
/// queue.
fn is_spam(body: &str) -> bool {
    body.contains("appears to be spam")
}

fn between(s: &str, a: &str, b: &str) -> Option<String> {
    let start = s.find(a)? + a.len();
    let end = s[start..].find(b)? + start;
    Some(s[start..end].trim().chars().take(300).collect())
}

/// Only https URLs on archive.org itself may receive the keys.
fn archive_org_https(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    host == "archive.org" || host.ends_with(".archive.org")
}

fn sleep_unless_stopped(secs: u64, keep_going: &impl Fn() -> bool) {
    for _ in 0..secs * 4 {
        if !keep_going() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Counts the bytes read, for progress.
struct Counting<'a, R> {
    inner: R,
    sent: u64,
    on: &'a mut dyn FnMut(u64),
}

impl<R: Read> Read for Counting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.sent += n as u64;
        (self.on)(self.sent);
        Ok(n)
    }
}

/// Ends the request with an error when the person presses Stop.
struct Guarded<'a, R, F> {
    inner: &'a mut R,
    keep_going: &'a F,
}

impl<R: Read, F: Fn() -> bool> Read for Guarded<'_, R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !(self.keep_going)() {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "stopped"));
        }
        self.inner.read(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> Item {
        Item {
            destination: Destination::Lma,
            identifier: "gd1977-05-08.sbd.miller.flac16".into(),
            collection: "GratefulDead".into(),
            lma_check: LmaCheck::OnLma("GratefulDead".into()),
            rights: "The band gave permission.".into(),
            band: "Grateful Dead".into(),
            date: ShowDate::parse("1977-05-08"),
            venue: "Barton Hall, Cornell University".into(),
            city: "Ithaca, NY".into(),
            source: "SBD > Reel > DAT".into(),
            lineage: "DAT > Wavelab > FLAC".into(),
            taper: "Betty Cantor-Jackson".into(),
            transferer: String::new(),
            runtime: "2:41:13".into(),
            setlist: vec!["New Minglewood Blues".into(), "Scarlet Begonias >".into(), "Fire on the Mountain".into()],
            notes: "Café recording\nsecond line".into(),
            ..Default::default()
        }
    }

    fn ts_item() -> Item {
        Item {
            destination: Destination::TapersSection,
            identifier: "kx2024-09-20.aud.smith.flac16".into(),
            collection: String::new(),
            lma_check: LmaCheck::NotOnLma,
            band: "King's X".into(),
            date: ShowDate::parse("2024-09-20"),
            venue: "The Vault".into(),
            city: "New Bedford, MA".into(),
            info_text: "King's X\n2024-09-20\nThe Vault\n".into(),
            rights: String::new(),
            policy_url: "https://kingsx.example/taping".into(),
            ..item()
        }
    }

    #[test]
    fn tapers_section_metadata_follows_the_archives_instructions() {
        let m = ts_item().metadata();
        let get = |k: &str| m.iter().filter(|(kk, _)| kk == k).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        assert_eq!(get("mediatype"), ["audio"]);
        assert_eq!(get("collection"), ["opensource_audio"]);
        assert_eq!(get("subject"), ["taperssection"]);
        assert_eq!(get("creator"), ["King's X"]);
        assert_eq!(get("date"), ["2024-09-20"]);
        assert_eq!(get("title"), ["King's X Live at The Vault on 2024-09-20"]);
        assert_eq!(get("description"), ["King's X\n2024-09-20\nThe Vault"]);
        assert!(ts_item().problems().is_empty(), "{:?}", ts_item().problems());
        let h = meta_headers(&m);
        assert!(h.contains(&("x-archive-meta-subject".into(), "taperssection".into())), "{h:?}");
        // No info file: the setlist stands in.
        let bare = Item { info_text: String::new(), ..ts_item() };
        assert!(bare.metadata().iter().any(|(k, v)| k == "description" && v.starts_with("New Minglewood")));
    }

    #[test]
    fn tapers_section_is_for_bands_without_an_lma_collection() {
        let unchecked = Item { lma_check: LmaCheck::NotChecked, ..ts_item() };
        assert!(unchecked.problems().join("\n").contains("Find the band"));
        let on = Item { lma_check: LmaCheck::OnLma("KingsX".into()), ..ts_item() };
        assert!(on.problems().join("\n").contains("(KingsX)"));
        // Only the collection's existence counts: not its notes, and the
        // policy link is optional; given, it goes in the notes.
        let none = Item { policy_url: " ".into(), rights: "Limited Flag: NoSBD".into(), ..ts_item() };
        assert!(none.problems().is_empty(), "{:?}", none.problems());
        let m = ts_item().metadata();
        let notes: Vec<_> = m.iter().filter(|(k, _)| k == "notes").map(|(_, v)| v.as_str()).collect();
        assert_eq!(
            notes,
            ["Café recording\nsecond line\nBand's taping and sharing policy: https://kingsx.example/taping"]
        );
        // The uploader confirms the band is taper-friendly.
        let c = ts_item().confirmations().join("\n");
        assert!(c.contains("studio") && c.contains("King's X's written taping policy"), "{c}");
    }

    #[test]
    fn lma_uploads_follow_the_bands_policy_notes() {
        // The collection must come from a look-up, which brings the notes.
        let typed = Item { lma_check: LmaCheck::NotChecked, ..item() };
        assert!(typed.problems().join("\n").contains("Find the band"));
        let other = Item { lma_check: LmaCheck::OnLma("Phish".into()), ..item() };
        assert!(other.problems().join("\n").contains("Find the band"));
        // A soundboard for a band that allows none stops the upload.
        let nosbd = Item { rights: "Limited Flag: NoSBD".into(), ..item() };
        assert!(nosbd.problems().join("\n").contains("NoSBD"), "{:?}", nosbd.problems());
        let aud = Item { source: "AUD: Schoeps MK4 > MixPre-6".into(), ..nosbd.clone() };
        assert!(aud.problems().is_empty(), "{:?}", aud.problems());
        // Every upload confirms the general rules and the notes; flags add more.
        assert_eq!(item().confirmations().len(), 3);
        let limited = Item { rights: "Limited Flag: LimUp + ApproReq".into(), ..item() };
        assert_eq!(limited.confirmations().len(), 5);
        // Sources neither collection takes.
        let nugs = Item { lineage: "nugs.net FLAC download".into(), ..item() };
        assert!(nugs.problems().join("\n").contains("nugs"));
    }

    #[test]
    fn tapers_section_checks_the_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("kx2024-09-20t01.flac"), b"x").unwrap();
        let ts = Destination::TapersSection;
        let f = files(dir, ts).unwrap();
        assert!(f.problems.iter().any(|p| p.contains("info file")), "{:?}", f.problems);
        assert!(f.warnings.iter().any(|w| w.contains(".ffp")), "{:?}", f.warnings);
        std::fs::write(dir.join("kx2024-09-20.txt"), b"x").unwrap();
        std::fs::write(dir.join("kx2024-09-20.ffp"), b"x").unwrap();
        let f = files(dir, ts).unwrap();
        assert!(f.problems.is_empty() && f.warnings.is_empty(), "{f:?}");
        std::fs::write(dir.join("kx2024-09-20t02.shn"), b"x").unwrap();
        let f = files(dir, ts).unwrap();
        assert!(f.problems.iter().any(|p| p.contains("kx2024-09-20t02.shn")), "{:?}", f.problems);
        // The LMA takes SHN, and doesn't ask for an info file.
        assert!(files(dir, Destination::Lma).unwrap().problems.is_empty());
    }

    #[test]
    fn formats_neither_place_takes_are_named() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for (name, what) in [("t01.dsf", "DSD"), ("t02.w64", "Wave64"), ("t03.caf", "CAF"), ("t04.au", "AU")] {
            std::fs::write(dir.join(name), b"x").unwrap();
            let f = files(dir, Destination::Lma).unwrap();
            assert!(f.problems.iter().any(|p| p.contains(name) && p.contains(what)), "{name}: {:?}", f.problems);
            assert!(!f.upload.iter().any(|u| u.ends_with(name)));
        }
    }

    #[test]
    fn untagged_tracks_get_a_warning() {
        use crate::audio::PcmWrite;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("kx2024-09-20.txt"), b"x").unwrap();
        let flac = dir.join("kx2024-09-20t01.flac");
        let wav = dir.join("t.wav");
        let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(&wav, crate::PcmFormat::CD).unwrap());
        w.write(&[0u8; 2352 * 4]).unwrap();
        w.finish().unwrap();
        crate::ops::convert(
            &wav,
            &flac,
            &crate::ops::OutputSpec { format: crate::OutputFormat::Flac, ..Default::default() },
        )
        .unwrap();
        std::fs::remove_file(&wav).unwrap();
        std::fs::write(dir.join("kx2024-09-20.ffp"), b"x").unwrap();
        let ts = Destination::TapersSection;
        let f = files(dir, ts).unwrap();
        let w = f.warnings.iter().find(|w| w.contains("tagged")).expect("a tags warning");
        assert!(w.starts_with("1 audio file has no artist, title, date, venue tags"), "{w}");
        assert!(f.problems.is_empty(), "a warning only: {:?}", f.problems);
        let t = crate::tags::TagSet {
            title: Some("Jeannie's Song".into()),
            artist: Some("King's X".into()),
            date: Some("2024-09-20".into()),
            album: Some("2024-09-20 The Vault".into()),
            ..Default::default()
        };
        crate::tags::write(&flac, &t, crate::tags::WriteMode::Merge).unwrap();
        let f = files(dir, ts).unwrap();
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    }

    #[test]
    fn finds_the_info_file() {
        let tmp = tempfile::tempdir().unwrap();
        let show = tmp.path().join("kx2024-09-20.aud.flac16");
        std::fs::create_dir(&show).unwrap();
        let p = |s: &str| PathBuf::from(s);
        let list = [p("checksums.txt"), p("kx2024-09-20.aud.flac16.txt"), p("notes.txt")];
        assert_eq!(info_file(&show, &list), Some(&list[1]));
        let list = [p("kx-ffp.txt"), p("kx-md5.txt"), p("readme.txt")];
        assert_eq!(info_file(&show, &list), Some(&list[2]));
        let list = [p("kx-ffp.txt")];
        assert_eq!(info_file(&show, &list), Some(&list[0]));
        assert_eq!(info_file(&show, &[p("t01.flac")]), None);
    }

    /// A long info file as the Taper's Section's description.
    fn long_info() -> String {
        let mut t = String::from(
            "King's X\n2024-09-20\nThe Vault, New Bedford, MA\n\nSource: Schoeps MK4 > KC5 > CMC6 > \
                                  Sound Devices MixPre-6 II (24/96)\n\n",
        );
        for i in 1..=40 {
            t.push_str(&format!("d1t{i:02} - A song with a fairly long name, number {i} [5:{i:02}]\n"));
        }
        t
    }

    /// archive.org's answer to a details change before it has made the item.
    fn not_made_yet() -> &'static str {
        let body = r#"{"success":false,"error":"no such item yet"}"#;
        Box::leak(
            format!("HTTP/1.1 400 Bad Request\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                .into_boxed_str(),
        )
    }

    #[test]
    fn long_details_go_after_the_files() {
        let item = Item { info_text: long_info(), ..ts_item() };
        let (short, long) = split_metadata(&item.metadata());
        assert_eq!(long.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["description"]);
        assert!(meta_headers(&short).iter().all(|(_, v)| v.len() <= HEADER_VALUE_LIMIT));
        assert!(short.iter().any(|(k, v)| k == "subject" && v == "taperssection"));
        // Short ones stay with the files.
        let (_, none) = split_metadata(&ts_item().metadata());
        assert!(none.is_empty(), "{none:?}");

        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t01.flac"), b"first").unwrap();
        let ok = "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        let answer = r#"{"success":true,"task_id":7}"#;
        let written: &'static str = Box::leak(
            format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len())
                .into_boxed_str(),
        );
        let not_yet = not_made_yet();
        let (base, server) = fake_archive(vec![ok, not_yet, written]);
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let mut events = Vec::new();
        let note = |e: Event| {
            events.push(match e {
                Event::Details(f) => format!("details {}", f.join(",")),
                Event::DetailsLater(why) => format!("later {why}"),
                _ => String::new(),
            })
        };
        put_files(&fake(&base), &keys, &item, tmp.path(), &[PathBuf::from("t01.flac")], note, |_, _| {}, || true)
            .unwrap();
        assert!(events.contains(&"details description".to_string()), "{events:?}");
        assert!(!events.iter().any(|e| e.starts_with("later")), "{events:?}");
        let seen = server.join().unwrap();
        let put = seen[0].to_ascii_lowercase();
        assert!(put.contains("x-archive-meta-subject: taperssection"), "{put}");
        assert!(!put.contains("x-archive-meta-description"), "{put}");
        // Tried again once archive.org had made the item.
        for req in &seen[1..] {
            assert!(req.starts_with("POST /metadata/kx2024-09-20.aud.smith.flac16 "), "{req}");
            assert!(req.contains("%2Fdescription") && req.contains("d1t40"), "{req}");
        }
    }

    #[test]
    fn long_details_that_cant_be_written_leave_the_upload_standing() {
        let item = Item { info_text: long_info(), ..ts_item() };
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t01.flac"), b"first").unwrap();
        let ok = "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        let no = not_made_yet();
        let mut answers = vec![ok];
        answers.extend(std::iter::repeat_n(no, DETAILS_TRIES as usize));
        let (base, server) = fake_archive(answers);
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let mut later = None;
        let note = |e: Event| {
            if let Event::DetailsLater(why) = e {
                later = Some(why);
            }
        };
        let page =
            put_files(&fake(&base), &keys, &item, tmp.path(), &[PathBuf::from("t01.flac")], note, |_, _| {}, || true);
        assert_eq!(page.unwrap(), "https://archive.org/details/kx2024-09-20.aud.smith.flac16");
        assert!(later.unwrap().contains("no such item yet"));
        server.join().unwrap();
    }

    #[test]
    fn opens_the_web_uploader_with_the_details() {
        let (url, left_out) = web_uploader_url(&ts_item());
        assert!(url.starts_with("https://archive.org/upload/?identifier=kx2024-09-20.aud.smith.flac16&"), "{url}");
        assert!(url.contains("&title=King%27s%20X%20Live%20at%20The%20Vault%20on%202024-09-20"), "{url}");
        assert!(url.contains("&creator=King%27s%20X") && url.contains("&date=2024-09-20"), "{url}");
        assert!(url.ends_with("&subject=taperssection"), "{url}");
        assert!(url.contains("&description=King%27s%20X%0A2024-09-20"), "{url}");
        assert!(!url.contains("collection") && !url.contains("mediatype"), "{url}");
        assert!(!left_out);
        let (url, left_out) = web_uploader_url(&Item { info_text: long_info(), ..ts_item() });
        assert!(left_out && !url.contains("description="), "{url}");
    }

    #[test]
    fn tapers_section_identifiers_are_etree_style() {
        let etree = |id: &str| {
            let i = Item { identifier: id.into(), ..ts_item() };
            !i.problems().iter().any(|p| p.contains("etree style"))
        };
        assert!(etree("kx2024-09-20"));
        assert!(etree("kx2024-09-20.aud.smith.flac16"));
        // A file's name, as Community Audio's uploader suggests, another
        // date, or no abbreviation.
        assert!(!etree("kx2024-09-20t01"));
        assert!(!etree("kx2024-09-21.aud.flac16"));
        assert!(!etree("2024-09-20.aud.flac16"));
        assert!(!etree("my_concert_recording"));
        // The LMA keeps its own checks.
        assert!(!Item { identifier: "my_concert_recording".into(), ..item() }
            .problems()
            .iter()
            .any(|p| p.contains("etree style")));
    }

    #[test]
    fn extra_subjects_go_after_the_required_ones() {
        let tagged = |d: Destination| Item {
            destination: d,
            extra_subjects: " Team Kansasouri; ;taperssection; live CONCERT ;bluegrass".into(),
            ..ts_item()
        };
        let get =
            |i: &Item| i.metadata().into_iter().filter(|(k, _)| k == "subject").map(|(_, v)| v).collect::<Vec<_>>();
        let ts = tagged(Destination::TapersSection);
        assert_eq!(get(&ts), ["taperssection", "Team Kansasouri", "live CONCERT", "bluegrass"]);
        // On the LMA, taperssection is only there if asked for.
        assert_eq!(get(&tagged(Destination::Lma)), ["Live concert", "Team Kansasouri", "taperssection", "bluegrass"]);
        let (url, _) = web_uploader_url(&ts);
        assert!(url.ends_with("&subject=taperssection%2CTeam%20Kansasouri%2Clive%20CONCERT%2Cbluegrass"), "{url}");
    }

    #[test]
    fn a_forgotten_taperssection_subject_is_added() {
        let current = serde_json::json!({ "title": ts_item().title(), "subject": ["Live concert", "rock"] });
        let c = changes(current.as_object().unwrap(), &ts_item());
        let s = c.iter().find(|(f, ..)| f == "subject").expect("subject added");
        assert_eq!(s.2, "taperssection;Live concert;rock");
        assert_eq!(s.1, Some(serde_json::json!(["Live concert", "rock"])));
        // Already there (any case, or in a ;-list): left alone.
        let has = serde_json::json!({ "subject": "Live concert; TapersSection" });
        assert!(!changes(has.as_object().unwrap(), &ts_item()).iter().any(|(f, ..)| f == "subject"));
        // Never on the LMA.
        assert!(!changes(current.as_object().unwrap(), &item()).iter().any(|(f, ..)| f == "subject"));
        // The Metadata Write API takes it, and no other subject change.
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let other = vec![("subject".to_string(), None, "rock".to_string())];
        assert!(update_metadata_at("http://127.0.0.1:9", &keys, "kx2024-09-20.aud.smith.flac16", &other)
            .unwrap_err()
            .to_string()
            .contains("only the show's details"));
    }

    #[test]
    fn wav_files_get_a_tags_warning() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("kx2024-09-20.txt"), b"x").unwrap();
        std::fs::write(dir.join("kx2024-09-20t01.wav"), b"x").unwrap();
        std::fs::write(dir.join("kx2024-09-20t02.WAV"), b"x").unwrap();
        for dest in [Destination::Lma, Destination::TapersSection] {
            let f = files(dir, dest).unwrap();
            // A warning, not a problem: both places take WAV.
            assert!(f.problems.is_empty(), "{:?}", f.problems);
            assert_eq!(f.warnings.len(), 1, "{:?}", f.warnings);
            assert!(f.warnings[0].starts_with("2 WAV files:"), "{}", f.warnings[0]);
            assert!(f.warnings[0].contains("track titles"), "{}", f.warnings[0]);
        }
        // FLAC alone gets no such warning.
        let flac = tempfile::tempdir().unwrap();
        std::fs::write(flac.path().join("kx2024-09-20t01.flac"), b"x").unwrap();
        let f = files(flac.path(), Destination::Lma).unwrap();
        assert!(!f.warnings.iter().any(|w| w.contains("WAV")), "{:?}", f.warnings);
    }

    #[test]
    fn metadata_matches_lma_items() {
        let m = item().metadata();
        let get = |k: &str| m.iter().filter(|(kk, _)| kk == k).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        assert_eq!(get("mediatype"), ["etree"]);
        assert_eq!(get("collection"), ["GratefulDead", "etree"]);
        assert_eq!(get("title"), ["Grateful Dead Live at Barton Hall, Cornell University on 1977-05-08"]);
        assert!(get("year").is_empty(), "year is deprecated: date carries it");
        assert_eq!(get("coverage"), ["Ithaca, NY"]);
        assert!(get("transferer").is_empty(), "empty fields are left out");
        assert_eq!(get("description"), ["New Minglewood Blues\nScarlet Begonias >\nFire on the Mountain"]);
        assert!(item().problems().is_empty());
    }

    #[test]
    fn headers_number_repeats_and_encode_text() {
        let h = meta_headers(&item().metadata());
        let get = |k: &str| h.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.as_str());
        assert_eq!(get("x-archive-meta-mediatype"), Some("etree"));
        assert_eq!(get("x-archive-meta01-collection"), Some("GratefulDead"));
        assert_eq!(get("x-archive-meta02-collection"), Some("etree"));
        assert_eq!(get("x-archive-meta-notes"), Some("uri(Caf%C3%A9%20recording%0Asecond%20line)"));
        assert_eq!(get("x-archive-meta-source"), Some("SBD > Reel > DAT"));
        assert_eq!(meta_headers(&[("my_field".into(), "x".into())])[0].0, "x-archive-meta-my--field");
        // A value that looks encoded is encoded again, so it stays as typed.
        assert_eq!(header_value("uri(x)"), "uri(uri%28x%29)");
    }

    #[test]
    fn problems_name_what_is_missing() {
        let mut it = item();
        it.collection.clear();
        it.setlist.clear();
        it.identifier = "gd 77!".into();
        let p = it.problems().join("\n");
        assert!(p.contains("collection"), "{p}");
        assert!(p.contains("setlist"), "{p}");
        assert!(p.contains("not allowed"), "{p}");
    }

    #[test]
    fn suggests_identifiers() {
        let d = ShowDate::parse("1977-05-08");
        assert_eq!(suggest_identifier("GD", d, &["sbd", "Miller", "", "flac16"]), "gd1977-05-08.sbd.miller.flac16");
    }

    #[test]
    fn sorts_folder_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("gd1977-05-08t01.flac"), b"x").unwrap();
        std::fs::write(dir.join("gd1977-05-08.txt"), b"x").unwrap();
        std::fs::write(dir.join("show.torrent"), b"x").unwrap();
        let f = files(dir, Destination::Lma).unwrap();
        assert_eq!(f.upload.len(), 2);
        assert_eq!(f.skipped.len(), 1);
        assert!(f.problems.is_empty());
        std::fs::write(dir.join("gd1977-05-08t01.mp3"), b"x").unwrap();
        std::fs::write(dir.join("Song & Dance.flac"), b"x").unwrap();
        let f = files(dir, Destination::Lma).unwrap();
        assert_eq!(f.problems.len(), 1, "{:?}", f.problems);
        assert_eq!(f.warnings.len(), 1, "{:?}", f.warnings);
        let empty = tempfile::tempdir().unwrap();
        assert!(!files(empty.path(), Destination::Lma).unwrap().problems.is_empty());
    }

    #[test]
    fn keys_stay_on_archive_org() {
        assert!(archive_org_https("https://ia800000.us.archive.org/x"));
        assert!(archive_org_https("https://s3.us.archive.org/x"));
        assert!(!archive_org_https("http://s3.us.archive.org/x"));
        assert!(!archive_org_https("https://archive.org.evil.com/x"));
        assert!(!archive_org_https("https://evil.com/?archive.org"));
        assert!(!archive_org_https("https://archive.org@evil.com/"));
        assert!(!archive_org_https("https://evilarchive.org/"));
        assert!(!format!("{:?}", Keys { access: "a".into(), secret: "s3cret".into() }).contains("s3cret"));
    }

    /// Uploads and details both to the fake archive.org, without waiting.
    fn fake(base: &str) -> Endpoints<'_> {
        Endpoints { s3: base, metadata: base, details_wait: Duration::ZERO }
    }

    /// A one-shot fake archive.org: answers each request with the next of
    /// `answers` and hands back what it received.
    fn fake_archive(answers: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0u8; len];
                r.read_exact(&mut body).unwrap();
                head.push_str(&String::from_utf8_lossy(&body));
                seen.push(head);
                let mut w = stream;
                w.write_all(answer.as_bytes()).unwrap();
            }
            seen
        });
        (base, handle)
    }

    #[test]
    fn uploads_each_file_with_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t01.flac"), b"first").unwrap();
        std::fs::write(tmp.path().join("info.txt"), b"second!").unwrap();
        let ok = "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        let (base, server) = fake_archive(vec![ok, ok]);
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let files = [PathBuf::from("t01.flac"), PathBuf::from("info.txt")];
        let mut last = (0, 0);
        let page =
            put_files(&fake(&base), &keys, &item(), tmp.path(), &files, |_| {}, |d, t| last = (d, t), || true).unwrap();
        assert_eq!(page, "https://archive.org/details/gd1977-05-08.sbd.miller.flac16");
        assert_eq!(last, (12, 12));
        let seen = server.join().unwrap();
        let first = seen[0].to_ascii_lowercase();
        assert!(first.starts_with("put /gd1977-05-08.sbd.miller.flac16/t01.flac "), "{first}");
        assert!(first.contains("authorization: low ak:sk"));
        assert!(first.contains("x-archive-meta01-collection: gratefuldead"));
        assert!(first.contains("x-archive-queue-derive: 0"));
        // MD5 of "first", checked by archive.org on arrival.
        assert!(first.contains("content-md5: 8b04d5e3775d298e78455efc5ca404d5"), "{first}");
        assert!(first.contains("x-archive-interactive-priority: 1"));
        assert!(first.contains("x-archive-keep-old-version: 1"));
        assert!(first.ends_with("first"));
        assert!(seen[1].contains("x-archive-queue-derive: 1"));
    }

    #[test]
    fn refuses_redirects_away_from_archive_org() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t01.flac"), b"x").unwrap();
        let away = "HTTP/1.1 307 Temporary Redirect\r\nlocation: https://evil.example/steal\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        let (base, server) = fake_archive(vec![away]);
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let e = put_files(
            &fake(&base),
            &keys,
            &item(),
            tmp.path(),
            &[PathBuf::from("t01.flac")],
            |_| {},
            |_, _| {},
            || true,
        )
        .unwrap_err();
        assert!(e.to_string().contains("unexpected"), "{e}");
        server.join().unwrap();
    }

    #[test]
    fn reports_refused_keys() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t01.flac"), b"x").unwrap();
        let no = "HTTP/1.1 403 Forbidden\r\ncontent-length: 69\r\nconnection: close\r\n\r\n<Error><Code>InvalidAccessKeyId</Code><Message>nope</Message></Error>";
        let (base, server) = fake_archive(vec![no]);
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let e = put_files(
            &fake(&base),
            &keys,
            &item(),
            tmp.path(),
            &[PathBuf::from("t01.flac")],
            |_| {},
            |_, _| {},
            || true,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("S3 keys") && !e.contains("SK"), "{e}");
        server.join().unwrap();
    }

    #[test]
    fn recordings_already_there_must_be_confirmed() {
        let rec =
            |id: &str| crate::online::Recording { identifier: id.into(), source: String::new(), taper: String::new() };
        let base = item().confirmations().len();
        // The item itself (finishing an upload) doesn't count.
        let own = Item { same_show: vec![rec("gd1977-05-08.sbd.miller.flac16")], ..item() };
        assert_eq!(own.confirmations().len(), base);
        let two =
            Item { same_show: vec![rec("gd1977-05-08.sbd.hicks.flac16"), rec("gd77-05-08.aud.x.shnf")], ..item() };
        let c = two.confirmations();
        assert_eq!(c.len(), base + 1);
        assert!(c.last().unwrap().contains("2 recordings"), "{c:?}");
    }

    #[test]
    fn reads_an_items_views() {
        let json = r#"{"gd77.flac16":{"have_data":true,"all_time":31565,"last_30day":361,"last_7day":84},
                       "new.item":{"have_data":false,"all_time":0,"last_30day":0,"last_7day":0}}"#;
        assert_eq!(
            parse_views(json, "gd77.flac16"),
            Some(Views { all_time: 31565, last_30_days: 361, last_7_days: 84 })
        );
        assert_eq!(parse_views(json, "new.item"), None);
        assert_eq!(parse_views(json, "other"), None);
    }

    #[test]
    fn reads_an_items_tasks() {
        let json = r#"{"success":true,"value":{
            "catalog":[{"task_id":11,"cmd":"archive.php","status":"running"},
                       {"task_id":"12","cmd":"derive.php","status":"queued"},
                       {"task_id":13,"cmd":"derive.php","status":"error","color":"red"}],
            "history":[{"task_id":9,"cmd":"archive.php","status":null}]}}"#;
        let tasks = parse_tasks(json).unwrap();
        let states: Vec<_> = tasks.iter().map(|t| (t.id, t.state)).collect();
        assert_eq!(
            states,
            [(11, TaskState::Running), (12, TaskState::Queued), (13, TaskState::Failed), (9, TaskState::Done)]
        );
        assert_eq!(tasks[1].what(), "making the MP3s and other copies");
        let check = ItemCheck { tasks, ..Default::default() };
        assert!(check.busy() && !check.derived());
        assert_eq!(check.failed().len(), 1);
        assert_eq!(ingest_tasks(json).unwrap(), 1);
        let done = ItemCheck {
            tasks: parse_tasks(r#"{"value":{"history":[{"task_id":1,"cmd":"derive.php"}]}}"#).unwrap(),
            ..Default::default()
        };
        assert!(done.derived() && !done.busy());
    }

    #[test]
    fn details_changes_are_tested_patches_of_the_shows_fields() {
        let current = serde_json::json!({
            "identifier": "gd1977-05-08.sbd.miller.flac16",
            "collection": ["GratefulDead", "etree"],
            "title": item().title(),
            "source": "SBD > Reel",
            "notes": ["old note"],
            "runtime": "2:30:00",
        });
        let current = current.as_object().unwrap();
        let c = changes(current, &item());
        let fields: Vec<&str> = c.iter().map(|(f, ..)| f.as_str()).collect();
        assert!(!fields.contains(&"title"), "unchanged: {fields:?}");
        assert!(fields.contains(&"source") && fields.contains(&"date") && fields.contains(&"creator"), "{fields:?}");
        assert!(!fields.iter().any(|f| ["collection", "mediatype", "identifier", "runtime"].contains(f)));
        let p = patch(&c);
        let ops = p.as_array().unwrap();
        let source = ops.iter().position(|o| o["path"] == "/source").unwrap();
        assert_eq!(ops[source]["op"], "test");
        assert_eq!(ops[source]["value"], "SBD > Reel");
        assert_eq!(ops[source + 1]["op"], "replace");
        assert!(ops.iter().any(|o| o["path"] == "/date" && o["op"] == "add"));
    }

    #[test]
    fn sends_details_changes_with_the_keys() {
        let answer = r#"{"success":true,"task_id":42,"log":"x"}"#;
        let ok: &'static str = Box::leak(
            format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len())
                .into_boxed_str(),
        );
        let (base, server) = fake_archive(vec![ok]);
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let c = vec![("notes".to_string(), None, "New note".to_string())];
        assert_eq!(update_metadata_at(&base, &keys, "gd77-05-08.flac16", &c).unwrap(), Some(42));
        let seen = server.join().unwrap();
        let req = seen[0].to_ascii_lowercase();
        assert!(req.starts_with("post /metadata/gd77-05-08.flac16 "), "{req}");
        assert!(req.contains("authorization: low ak:sk"));
        assert!(req.contains("-target=metadata"), "{req}");
        let bad = vec![("collection".to_string(), None, "other".to_string())];
        assert!(update_metadata_at(&base, &keys, "gd77-05-08.flac16", &bad).is_err());
    }

    #[test]
    fn stops_at_the_spam_filter() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t01.flac"), b"x").unwrap();
        let spam = "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 41\r\nconnection: close\r\n\r\nYour upload appears to be spam. Sorry.   ";
        let (base, server) = fake_archive(vec![spam]);
        let keys = Keys { access: "AK".into(), secret: "SK".into() };
        let e = put_files(
            &fake(&base),
            &keys,
            &item(),
            tmp.path(),
            &[PathBuf::from("t01.flac")],
            |_| {},
            |_, _| {},
            || true,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("spam filter"), "{e}");
        assert_eq!(server.join().unwrap().len(), 1, "no retries");
    }

    #[test]
    fn reads_an_items_files_and_tasks() {
        assert_eq!(originals_from_metadata("{}").unwrap(), None);
        let json = r#"{"created":1,"metadata":{},"files":[
            {"name":"gd77t01.flac","source":"original","md5":"ABC"},
            {"name":"gd77t01.mp3","source":"derivative","md5":"def"},
            {"name":"art/cover.jpg","source":"original","md5":"123"}]}"#;
        let files = originals_from_metadata(json).unwrap().unwrap();
        assert_eq!(
            files,
            [
                ArchivedFile { name: "gd77t01.flac".into(), md5: "abc".into() },
                ArchivedFile { name: "art/cover.jpg".into(), md5: "123".into() },
            ]
        );
        let tasks = r#"{"success":true,"value":{"catalog":[{"cmd":"archive.php"},{"cmd":"derive.php"},{"cmd":"archive.php"}]}}"#;
        assert_eq!(ingest_tasks(tasks).unwrap(), 2);
        assert_eq!(ingest_tasks(r#"{"success":true,"value":{}}"#).unwrap(), 0, "a valid empty queue");
        // An answer that can't be read is never taken for an empty queue.
        for bad in ["not json", "{}", r#"{"success":false,"error":"busy"}"#, r#"{"success":true}"#] {
            assert!(ingest_tasks(bad).is_err(), "{bad}");
        }
        // An item whose answer has no file list isn't taken as empty.
        assert!(originals_from_metadata(r#"{"created":1,"metadata":{}}"#).is_err());
        assert!(originals_from_metadata("<html>busy</html>").is_err());
    }

    #[test]
    fn finishing_an_upload_sends_only_whats_missing_or_changed() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("art")).unwrap();
        std::fs::write(tmp.path().join("t01.flac"), b"first").unwrap();
        std::fs::write(tmp.path().join("t02.flac"), b"changed").unwrap();
        std::fs::write(tmp.path().join("t03.flac"), b"new").unwrap();
        std::fs::write(tmp.path().join("art").join("cover.jpg"), b"first").unwrap();
        let archived = [
            ArchivedFile { name: "t01.flac".into(), md5: "8b04d5e3775d298e78455efc5ca404d5".into() },
            ArchivedFile { name: "t02.flac".into(), md5: "00000000000000000000000000000000".into() },
            ArchivedFile { name: "art/cover.jpg".into(), md5: "8B04D5E3775D298E78455EFC5CA404D5".into() },
            ArchivedFile { name: "old.txt".into(), md5: "1".into() },
            ArchivedFile { name: "id_meta.xml".into(), md5: "2".into() },
        ];
        let files: Vec<PathBuf> =
            ["t01.flac", "t02.flac", "t03.flac", "art/cover.jpg"].iter().map(PathBuf::from).collect();
        let plan = plan_resume(tmp.path(), &files, &archived, || true).unwrap();
        assert_eq!(plan.already, [PathBuf::from("t01.flac"), PathBuf::from("art/cover.jpg")]);
        assert_eq!(plan.send, [PathBuf::from("t02.flac"), PathBuf::from("t03.flac")]);
        assert_eq!(plan.replace, [PathBuf::from("t02.flac")]);
        assert_eq!(plan.only_archived, ["old.txt"]);
    }

    #[test]
    fn reads_archive_answers() {
        assert!(!taken_from_metadata("{}").unwrap());
        assert!(!taken_from_metadata(r#"{"error":"Couldn't locate item"}"#).unwrap());
        assert!(taken_from_metadata(r#"{"created":1,"metadata":{"identifier":"x"}}"#).unwrap());
        // Neither: never taken for a free identifier.
        for bad in
            ["", "<html>Service unavailable</html>", r#"{"error":"temporarily unavailable"}"#, r#"{"x":1}"#, "[]"]
        {
            assert!(taken_from_metadata(bad).is_err(), "{bad}");
        }
        let body = "<Error><Code>InvalidAccessKeyId</Code><Message>bad key</Message></Error>";
        let e = explain(403, body, Path::new("t01.flac"));
        assert!(e.contains("S3 keys") && e.contains("bad key"), "{e}");
        assert_eq!(file_url("id1", Path::new("art/cover 1.jpg")), "https://s3.us.archive.org/id1/art/cover%201.jpg");
    }
}
