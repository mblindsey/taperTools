//! The Live Music Archive's sharing rules, and the checks that help an
//! uploader follow them.
//!
//! archive.org doesn't screen uploads to the Live Music Archive or the
//! Taper's Section: its volunteer curators take items down after the fact,
//! when someone reports them (<https://help.archive.org/help/live-music-archive-etree-org/>).
//! A show that breaks a band's wishes can cost the LMA that band's
//! permission, or bring takedown notices, so TaperTools makes the uploader
//! read the rules and checks what it can before anything is sent:
//!
//! * [`RULES`] are the general rules, shown before the first upload (and
//!   again whenever [`RULES_VERSION`] goes up);
//! * each band's LMA collection keeps the band's permission and its
//!   *policy notes* in its `rights` metadata. Many start with a "Limited
//!   Flag" line naming the band's limits in the LMA's shorthand (`NoSBD`,
//!   `LimShows`, `LimUp`...; see
//!   <https://archive.org/post/1958/uploads-limited-by-certain-artists>).
//!   [`flags`] reads them, and [`assess`] turns them, with the show's source
//!   and date, into problems that stop the upload and statements the
//!   uploader must confirm;
//! * [`banned_sources`] finds sources neither collection takes (nugs,
//!   webstream and satellite rips, lossy files) in the source and lineage.

use crate::naming::ShowDate;

/// Bump when [`RULES`] change, so everyone reads them again.
pub const RULES_VERSION: u32 = 1;

/// One rule: a short heading and what it means.
pub struct Rule {
    pub title: &'static str,
    pub text: &'static str,
}

/// The rules of the Live Music Archive and its Taper's Section, in short,
/// from the archive's own pages (see [`RULES_LINKS`]).
pub const RULES: &[Rule] = &[
    Rule {
        title: "The band must allow it",
        text: "The Live Music Archive only takes bands that have given archive.org permission: they have an LMA \
               collection. Permission to tape is not permission to share on archive.org. Bands without a \
               collection can only go to the Taper's Section, and only if their written taping policy allows \
               taping and sharing.",
    },
    Rule {
        title: "Follow the band's policy notes",
        text: "Many bands limit what may go up: no soundboards or matrixes, audience tapes only, no FM, only \
               some dates, uploads by the band only, or approval first. The limits are in the policy notes on \
               the band's collection page, and they can change: read them before every upload.",
    },
    Rule {
        title: "Nothing commercial",
        text: "No commercial releases or copies of them: CDs, nugs.net downloads, livedownloads, CD Instant Live, \
               Bandcamp and the like. A show the band releases later may have to come down.",
    },
    Rule {
        title: "No stream or broadcast rips",
        text: "No rips of webstreams (YouTube, Facebook Live, nugs streams) or of XM / Sirius satellite radio, even \
               free ones.",
    },
    Rule {
        title: "Lossless only, from lossless sources",
        text: "FLAC, WAV, AIFF or SHN (the Taper's Section takes FLAC, WAV or AIFF). Nothing made from MP3 or other \
               lossy files. archive.org makes the MP3s itself.",
    },
    Rule {
        title: "Live shows only",
        text: "No studio material: no studio sessions or unreleased demos (the Taper's Section never takes them; \
               on the LMA only where the band allows it).",
    },
    Rule {
        title: "Strictly non-commercial",
        text: "Everything on the LMA is free to download and share, never to sell. Curators remove what breaks \
               these rules, and a band can withdraw its permission for everyone if its wishes are ignored.",
    },
];

/// Where the rules come from.
pub const RULES_LINKS: &[(&str, &str)] = &[
    ("The Live Music Archive's rules", "https://help.archive.org/help/live-music-archive-etree-org/"),
    ("The Taper's Section's rules", "https://archive.org/details/taperssection"),
    ("Upload guides (LMA and Taper's Section)", "https://archive.org/details/lmaupload"),
];

/// The LMA's "Limited Flag" shorthand, as band policy notes write it, and
/// what each means.
pub const FLAGS: &[(&str, &str)] = &[
    ("ApproReq", "the band approves each recording before it goes up"),
    ("BandCurate", "the band curates its collection"),
    ("NotifyReq", "the band wants to be told about each upload"),
    ("CopyReq", "the band wants a copy of each recording"),
    ("LimUp", "only some people may upload"),
    ("LimRange", "only some dates may go up"),
    ("LimDates", "some dates may not go up"),
    ("LimShows", "some shows may not go up"),
    ("LimSongs", "some songs may not go up"),
    ("LimSpecial", "special limits: read the notes"),
    ("LimProject", "a project team manages the collection"),
    ("PhishPol", "some shows are off limits, as in Phish's former policy"),
    ("NoSBD", "no soundboard recordings"),
    ("LimSBD", "soundboard recordings only in some cases"),
    ("NoMatrix", "no matrix recordings"),
    ("LimMatrix", "matrix recordings only in some cases"),
    ("NoFOB", "no front-of-board recordings"),
    ("NoAUD", "no audience recordings"),
    ("NoFM", "no FM broadcasts"),
    ("LimFM", "FM broadcasts only in some cases"),
    ("NoMP3", "no MP3 copies"),
    ("NoStudio", "no studio recordings"),
    ("NoSides", "no side projects"),
];

/// The flags in a band's policy notes, in [`FLAGS`] order.
pub fn flags(rights: &str) -> Vec<&'static str> {
    let words: Vec<&str> = rights.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    FLAGS.iter().map(|(f, _)| *f).filter(|f| words.contains(f)).collect()
}

/// What a flag means, for showing next to it.
pub fn flag_meaning(flag: &str) -> &'static str {
    FLAGS.iter().find(|(f, _)| *f == flag).map(|(_, m)| *m).unwrap_or("")
}

/// What kind of recording a source chain describes, as far as the words
/// tell. A matrix counts as soundboard and audience both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceKind {
    pub sbd: bool,
    pub aud: bool,
    pub matrix: bool,
    pub fm: bool,
    pub fob: bool,
    /// The words say it's an audience recording (not only guessed from
    /// the lack of soundboard words).
    pub aud_stated: bool,
}

impl SourceKind {
    /// Read the kind from the source (and lineage) text.
    pub fn of(source: &str) -> SourceKind {
        let s = source.to_ascii_lowercase();
        let words: Vec<&str> = s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let has = |w: &str| words.contains(&w);
        let matrix = has("matrix") || has("mtx") || has("mx");
        let sbd = matrix || has("sbd") || s.contains("soundboard") || has("board") || has("dsbd");
        let fm = has("fm") || s.contains("broadcast") || has("radio");
        let fob = has("fob") || s.contains("front of board") || s.contains("front-of-board");
        let mics = has("aud") || s.contains("audience") || has("mics") || has("mic");
        let aud = matrix || fob || mics || (!sbd && !fm && !s.trim().is_empty());
        SourceKind { sbd, aud, matrix, fm, fob, aud_stated: mics && !sbd && !fm }
    }
}

/// Words in a source or lineage that mean a source neither collection
/// takes, and why.
const BANNED: &[(&[&str], &str)] = &[
    (&["nugs", "nugs.net"], "nugs.net downloads and stream rips are commercial"),
    (&["livedownloads", "instant live", "bandcamp"], "commercial downloads and releases aren't allowed"),
    (&["youtube", "youtu.be", "facebook live", "twitch"], "webstream rips aren't allowed"),
    (&["webcast", "webstream", "livestream", "live stream", "stream rip"], "webstream rips aren't allowed"),
    (&["siriusxm", "sirius", "xm"], "XM / Sirius satellite radio can't be hosted"),
    (&["spotify", "apple music", "itunes"], "commercial streams and downloads aren't allowed"),
    (&["mp3", "aac", "ogg", "opus"], "a source made from lossy files isn't lossless"),
];

/// Sources the Live Music Archive and the Taper's Section don't take, found
/// in the source and lineage: each is the word and why.
pub fn banned_sources(source: &str, lineage: &str) -> Vec<String> {
    let text = format!("{source}\n{lineage}").to_ascii_lowercase();
    // Words, with "." and spaces kept as single separators, so "nugs.net"
    // and "facebook live" match as phrases and "xm" only as a word.
    let words: Vec<&str> =
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).filter(|w| !w.is_empty()).collect();
    let joined = format!(" {} ", words.join(" "));
    let mut out = Vec::new();
    for (names, why) in BANNED {
        if let Some(n) = names.iter().find(|n| {
            joined.contains(&format!(" {n} "))
                || words.iter().any(|w| w.trim_matches('.') == **n || w.split('.').any(|p| p == **n))
        }) {
            out.push(format!("The source or lineage mentions \"{n}\": {why}."));
        }
    }
    out
}

/// Where the policy notes mention the show's date: a few words around each
/// mention, for the uploader to check (bands list dates that are off
/// limits; the notes also date their own updates, so a mention is a reason
/// to look, not a verdict).
pub fn date_mentions(rights: &str, date: ShowDate) -> Vec<String> {
    if date.month == 0 || date.day == 0 {
        return Vec::new();
    }
    let chars: Vec<char> = rights.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() || (i > 0 && chars[i - 1].is_ascii_alphanumeric()) {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i;
        while end < chars.len() && (chars[end].is_ascii_digit() || matches!(chars[end], '-' | '/' | '.')) {
            end += 1;
        }
        let candidate: String = chars[start..end].iter().collect::<String>().trim_end_matches(['-', '/', '.']).into();
        let seps = candidate.chars().filter(|c| !c.is_ascii_digit()).count();
        if seps >= 2 && ShowDate::parse(&candidate) == Some(date) {
            let from = start.saturating_sub(60);
            let to = (end + 60).min(chars.len());
            let snippet: String = chars[from..to].iter().collect();
            let snippet = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
            out.push(format!(
                "{}{snippet}{}",
                if from > 0 { "…" } else { "" },
                if to < chars.len() { "…" } else { "" }
            ));
        }
        i = end.max(i + 1);
    }
    out
}

/// What the band's policy means for this show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assessment {
    /// Reasons the show can't go up. Empty means none found.
    pub problems: Vec<String>,
    /// Statements the uploader must confirm before uploading.
    pub confirm: Vec<String>,
}

/// Check a show against a band's policy notes: its source, and its date.
pub fn assess(band: &str, rights: &str, source: &str, date: Option<ShowDate>) -> Assessment {
    let f = flags(rights);
    let has = |x: &str| f.contains(&x);
    let kind = SourceKind::of(source);
    let mut a = Assessment::default();
    let mut no = |flag: &str, applies: bool, what: &str| {
        if has(flag) && applies {
            a.problems.push(format!(
                "{band}'s policy notes say {flag}: {}. This show's source is {what}.",
                flag_meaning(flag)
            ));
        }
    };
    no("NoSBD", kind.sbd, "a soundboard (or a matrix with one)");
    no("NoMatrix", kind.matrix, "a matrix");
    no("NoAUD", kind.aud && !kind.matrix, "an audience recording");
    no("NoFM", kind.fm, "an FM broadcast");
    no("NoFOB", kind.fob, "front of board");
    let mut confirm = |s: String| a.confirm.push(s);
    if has("LimUp") {
        confirm(format!(
            "Only some people may upload {band}'s shows (LimUp): I am one of the uploaders the notes name."
        ));
    }
    if has("ApproReq") || has("BandCurate") || has("LimProject") {
        confirm(format!("{band} (or its project team) approves uploads: I have their approval for this one."));
    }
    if has("NotifyReq") {
        confirm(format!("{band} wants to be told about each upload: I'll let them know."));
    }
    if has("CopyReq") {
        confirm(format!("{band} wants a copy of each recording: I'll send them one."));
    }
    if (has("LimSBD") && kind.sbd) || (has("LimMatrix") && kind.matrix) || (has("LimFM") && kind.fm) {
        confirm(format!("{band} allows this kind of source only in some cases: the notes allow this one."));
    }
    if ["LimRange", "LimDates", "LimShows", "LimSongs", "LimSpecial", "PhishPol"].iter().any(|x| has(x)) {
        confirm(format!(
            "{band} limits which shows or songs may go up: this show is allowed, and none of it is \
                         commercially released."
        ));
    }
    if has("NoStudio") {
        confirm("This is a live show, not a studio recording.".into());
    }
    if has("NoSides") {
        confirm(format!("This is {band} itself, not a side project."));
    }
    // Sources the words don't settle.
    if (has("NoSBD") || has("NoMatrix") || has("NoFM")) && !kind.sbd && !kind.fm && !kind.aud_stated {
        let what = [("NoSBD", "a soundboard"), ("NoMatrix", "a matrix"), ("NoFM", "an FM broadcast")]
            .iter()
            .filter(|(x, _)| has(x))
            .map(|(_, w)| *w)
            .collect::<Vec<_>>()
            .join(" or ");
        confirm(format!("This recording is not {what}, or made from one."));
    }
    if let Some(d) = date {
        for m in date_mentions(rights, d) {
            confirm(format!("{band}'s policy notes mention {d}: \"{m}\". I've read them, and this show may go up."));
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPATCH: &str = "Limited Flag: NoSBD / LimShows May 2013 update: MP3 derivatives approved. Notes \
        Commercially released dates include the following that should not be uploaded here. 1995-12-05, \
        1998-11-19, 2000-01-26, 2004-07-31 band is defunct";
    const SCI: &str = "LimDates On 2006/10/24, SCI Fidelity asked us to remove 10/31/2000 from the collection. \
        Update 07/09/2010: 11/17/00 Atlanta has been removed. Audience taping only is allowed.";

    fn date(s: &str) -> ShowDate {
        ShowDate::parse(s).unwrap()
    }

    #[test]
    fn reads_flags() {
        assert_eq!(flags(DISPATCH), ["LimShows", "NoSBD"]);
        assert_eq!(flags("Limited Flag: LimRange + NoSBD + NoMatrix On November 3"), ["LimRange", "NoSBD", "NoMatrix"]);
        assert_eq!(flags(SCI), ["LimDates"]);
        assert!(flags("On March 2, 2012, The Hogs granted permission").is_empty());
        // Whole words only.
        assert!(flags("NoSBDs NoAUDIENCE").is_empty());
    }

    #[test]
    fn source_kinds() {
        assert!(SourceKind::of("SBD > DAT").sbd);
        assert!(!SourceKind::of("SBD > DAT").aud);
        let m = SourceKind::of("Matrix of SBD + AUD");
        assert!(m.matrix && m.sbd && m.aud);
        let a = SourceKind::of("Schoeps MK4 > Sound Devices MixPre-6");
        assert!(a.aud && !a.sbd && !a.fm);
        assert!(SourceKind::of("Pre-FM > tape").fm);
        assert!(SourceKind::of("FOB Neumann KM184").fob);
        assert_eq!(SourceKind::of(""), SourceKind::default());
        // A mic preamp isn't a "pre-FM" feed.
        assert!(!SourceKind::of("Schoeps MK4 > Grace V3 pre > MixPre-6").sbd);
    }

    #[test]
    fn soundboards_stop_for_nosbd_bands() {
        let a = assess("Dispatch", DISPATCH, "SBD > DAT", Some(date("1999-01-01")));
        assert_eq!(a.problems.len(), 1, "{a:?}");
        assert!(a.problems[0].contains("NoSBD"));
        let a = assess("Dispatch", DISPATCH, "Matrix of SBD + AUD", None);
        assert!(a.problems[0].contains("NoSBD"));
        // An audience tape goes, once the limited shows are confirmed.
        let a = assess("Dispatch", DISPATCH, "AKG C480 > Tascam DR-680", Some(date("1999-01-01")));
        assert!(a.problems.is_empty(), "{a:?}");
        assert!(a.confirm[0].contains("limits which shows"));
        // Mics without "AUD": the uploader says it isn't a soundboard.
        assert!(a.confirm[1].contains("not a soundboard"), "{a:?}");
        let a = assess("Dispatch", DISPATCH, "AUD: AKG C480 > Tascam DR-680", Some(date("1999-01-01")));
        assert_eq!(a.confirm.len(), 1, "{a:?}");
    }

    #[test]
    fn listed_dates_must_be_checked() {
        let a = assess("Dispatch", DISPATCH, "AUD", Some(date("1998-11-19")));
        assert!(a.confirm.iter().any(|c| c.contains("mention 1998-11-19") && c.contains("1998-11-19, 2000")), "{a:?}");
        // US style and two-digit years too.
        assert_eq!(date_mentions(SCI, date("2000-10-31")).len(), 1);
        assert_eq!(date_mentions(SCI, date("2000-11-17")).len(), 1);
        assert_eq!(date_mentions(SCI, date("2010-07-09")).len(), 1);
        assert!(date_mentions(SCI, date("2000-10-30")).is_empty());
        assert!(date_mentions(SCI, ShowDate { year: 2000, month: 0, day: 0 }).is_empty());
    }

    #[test]
    fn other_flags_ask_for_confirmation() {
        let a = assess("Captain Coconut", "Limited Flag: LimUp On June 22, 2005", "AUD", None);
        assert!(a.problems.is_empty());
        assert!(a.confirm[0].contains("LimUp"));
        let a = assess("SKCE", "Limited Flag: ApproReq + BandCurate / NoSBD", "AUD", None);
        assert!(a.confirm.iter().any(|c| c.contains("approval")));
        assert!(a.confirm.iter().all(|c| !c.contains("is not a soundboard")), "an audience tape is settled: {a:?}");
        // A source the words don't settle has to be confirmed.
        let a = assess("SKCE", "NoSBD", "DPA 4061 > Zoom F3", None);
        assert!(a.problems.is_empty(), "{a:?}");
        assert!(a.confirm[0].contains("not a soundboard"), "{a:?}");
        let a = assess("X", "NoFM", "unknown", None);
        assert!(a.confirm.iter().any(|c| c.contains("not an FM broadcast")), "{a:?}");
        // No flags, no limits.
        assert_eq!(assess("The Hogs", "The Hogs granted permission", "SBD", None), Assessment::default());
    }

    #[test]
    fn banned_sources_are_found() {
        let b = |s: &str, l: &str| banned_sources(s, l);
        assert_eq!(b("nugs.net 24/48 download", "").len(), 1);
        assert_eq!(b("SBD", "YouTube > 4K Video Downloader > flac").len(), 1);
        assert_eq!(b("SiriusXM Jam On", "").len(), 1);
        assert_eq!(b("XM radio", "").len(), 1);
        assert_eq!(b("AUD", "mp3 > Audacity > flac").len(), 1);
        assert!(b("AUD", "flac").is_empty());
        assert!(b("Schoeps MK4 > Sound Devices MixPre-6", "WAV > TaperTools > FLAC").is_empty());
        // Words, not pieces of words.
        assert!(b("Schoeps CMC6xm", "Saxman").is_empty());
        assert!(b("Pre-FM SBD > DAT", "Audiophile transfer").is_empty());
    }
}
