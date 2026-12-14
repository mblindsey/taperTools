//! Taper naming conventions (etree / Live Music Archive):
//!
//! * show folder: `abbr` + `yyyy-mm-dd` + optional `.source.taper.etc`
//!   (`gd1977-05-08.sbd.hicks.flac16`)
//! * track files: show prefix + `d<disc>t<track>` (`gd77-05-08d1t01.flac` or
//!   `gd1977-05-08d1t01.flac`), or `t<track>` for single-set shows
//! * lower case, no spaces, only `A-Z a-z 0-9 . _ -` (archive.org identifiers
//!   allow exactly these, 5 to 100 characters)
//!
//! [`Naming`] is how Render names a show's folder and track files: patterns
//! of wildcards (`{abbr}{date}{extra}{disc}{set}t{track}` gives
//! `goose2026-11-04t01`), with the song title left out of file names unless
//! a pattern adds `{title}`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A concert date. Month and day may be unknown (`00`), as tapers write them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShowDate {
    /// Four-digit year.
    pub year: u16,
    /// 1-12, or 0 when unknown.
    pub month: u8,
    /// 1-31, or 0 when unknown.
    pub day: u8,
}

impl ShowDate {
    /// Parses `1977-05-08`, `1977.05.08`, `1977/05/08`, `77-05-08`, `5/8/77`,
    /// `05/08/1977`, `19770508`, or a date at the start of a taper name
    /// (`gd77-05-08d1t01`).
    pub fn parse(s: &str) -> Option<ShowDate> {
        let s = s.trim();
        let digits: Vec<&str> = s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).collect();
        let year_of = |y: &str| -> Option<u16> {
            let v: u16 = y.parse().ok()?;
            match y.len() {
                4 => Some(v),
                // Two-digit years: 50-99 are 1900s, the rest 2000s.
                2 => Some(if v >= 50 { 1900 + v } else { 2000 + v }),
                _ => None,
            }
        };
        let build = |y: u16, m: &str, d: &str| -> Option<ShowDate> {
            let (m, d): (u8, u8) = (m.parse().ok()?, d.parse().ok()?);
            (m <= 12 && d <= 31 && (1900..=2100).contains(&y)).then_some(ShowDate { year: y, month: m, day: d })
        };
        if s.contains('/') && digits.len() >= 3 {
            // A four-digit year first is y/m/d; otherwise US style m/d/y.
            if digits[0].len() == 4 {
                return build(year_of(digits[0])?, digits[1], digits[2]);
            }
            return build(year_of(digits[2])?, digits[0], digits[1]);
        }
        if digits.len() >= 3 && (digits[0].len() == 4 || digits[0].len() == 2) {
            if let Some(d) = build(year_of(digits[0])?, digits[1], digits[2]) {
                if digits[1].len() <= 2 && digits[2].len() <= 2 {
                    return Some(d);
                }
            }
        }
        let first = digits.first()?;
        if first.len() == 8 {
            return build(first[..4].parse().ok()?, &first[4..6], &first[6..8]);
        }
        None
    }

    /// `yyyy-mm-dd`, the form archive.org prefers.
    pub fn long(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `yy-mm-dd`, the traditional etree form.
    pub fn short(&self) -> String {
        format!("{:02}-{:02}-{:02}", self.year % 100, self.month, self.day)
    }
}

impl fmt::Display for ShowDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.long())
    }
}

/// Reduce text to the characters taper names and archive.org identifiers
/// allow: letters, digits, `.`, `_` and `-`; spaces and other characters
/// are dropped, accents folded. Leading dots are dropped too: archive.org
/// identifiers can't start with one, and as a file or folder name it would
/// hide the file or (for `.` and `..`) point at another folder.
pub fn sanitize(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = fold_accent(c);
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
        }
    }
    out.trim_start_matches('.').to_string()
}

pub(crate) fn fold_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'A',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'È' | 'É' | 'Ê' | 'Ë' => 'E',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'O',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
        'ñ' => 'n',
        'Ñ' => 'N',
        'ç' => 'c',
        'Ç' => 'C',
        'ý' | 'ÿ' => 'y',
        c => c,
    }
}

/// How the date is written in track names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum YearStyle {
    /// `gd1977-05-08d1t01` (archive.org's preference)
    #[default]
    Four,
    /// `gd77-05-08d1t01` (traditional)
    Two,
}

/// The parts that make up a show's names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShowName {
    /// Band abbreviation, e.g. `gd`, `ph`, `wsp`.
    pub abbr: String,
    /// The show date.
    pub date: Option<ShowDate>,
    /// Extra folder-name parts after the date: source, taper, format
    /// (`["sbd", "miller", "flac16"]`).
    pub tags: Vec<String>,
    /// Two- or four-digit years in track names.
    pub year_style: YearStyle,
}

impl ShowName {
    /// The abbreviation and date. An abbreviation with a digit gets a hyphen
    /// before the date (`sts9-2026-11-04`), as in Render's names
    /// ([`Naming`]) and etree's naming standards.
    fn prefix(&self, style: YearStyle) -> String {
        let date = match (self.date, style) {
            (Some(d), YearStyle::Four) => d.long(),
            (Some(d), YearStyle::Two) => d.short(),
            (None, _) => String::new(),
        };
        let abbr = sanitize(&self.abbr).to_lowercase();
        let dash = if self.date.is_some() && abbr.chars().any(|c| c.is_ascii_digit()) { "-" } else { "" };
        format!("{abbr}{dash}{date}")
    }

    /// `gd1977-05-08.sbd.miller.flac16` (always a four-digit year).
    pub fn folder(&self) -> String {
        let mut s = self.prefix(YearStyle::Four);
        for t in &self.tags {
            let t = sanitize(t).to_lowercase();
            if !t.is_empty() {
                s.push('.');
                s.push_str(&t);
            }
        }
        s
    }

    /// Track file stem: `gd77-05-08d1t01`; disc `None` gives `gd77-05-08t01`.
    /// Tracks are two digits (three past 99).
    pub fn track(&self, disc: Option<u32>, track: u32) -> String {
        let t = if track > 99 { format!("{track:03}") } else { format!("{track:02}") };
        match disc {
            Some(d) => format!("{}d{d}t{t}", self.prefix(self.year_style)),
            None => format!("{}t{t}", self.prefix(self.year_style)),
        }
    }
}

/// Problems with a name under archive.org / etree rules.
pub fn check_identifier(name: &str) -> Vec<String> {
    let mut issues = Vec::new();
    if name.is_empty() {
        issues.push("empty".into());
    } else if name.len() < 5 {
        issues.push(format!("{} characters (archive.org needs at least 5)", name.len()));
    }
    if name.len() > 100 {
        issues.push(format!("{} characters (archive.org allows 100)", name.len()));
    }
    let bad: String = name.chars().filter(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))).collect();
    if !bad.is_empty() {
        let mut shown: Vec<char> = bad.chars().collect();
        shown.dedup();
        issues.push(format!(
            "characters not allowed: {}",
            shown.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(" ")
        ));
    }
    if name.starts_with(['.', '-', '_']) {
        issues.push("starts with punctuation".into());
    }
    issues
}

/// `(disc, track)` from a track name; disc is `None` for `t01`-style names.
pub type TrackNo = (Option<u32>, u32);

/// Pick apart an existing taper name such as `gd1977-05-08.sbd.miller.flac16`
/// or `ph97-11-22d2t03`. Returns the name and, for track names, `(disc, track)`.
/// An abbreviation with a digit is set off from the date by a hyphen
/// (`sts9-2026-11-04`, `311-1999-07-04`).
pub fn parse(name: &str) -> Option<(ShowName, Option<TrackNo>)> {
    let lower = name.to_lowercase();
    let first_digit = lower.find(|c: char| c.is_ascii_digit())?;
    parse_at(&lower, first_digit, first_digit).or_else(|| {
        let dash = first_digit + lower[first_digit..].find('-')?;
        parse_at(&lower, dash, dash + 1)
    })
}

/// [`parse`] with the abbreviation ending at `abbr_len` and the date
/// starting at `date_at`.
fn parse_at(lower: &str, abbr_len: usize, date_at: usize) -> Option<(ShowName, Option<TrackNo>)> {
    let abbr = lower[..abbr_len].trim_end_matches(['-', '_', '.', ' ']).to_string();
    if abbr.is_empty() || !abbr.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let rest = &lower[date_at..];
    // The date: yyyy-mm-dd or yy-mm-dd (separators '-' or '.').
    let date_len = rest
        .char_indices()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '-' || *c == '.')
        .map(|(i, c)| i + c.len_utf8())
        .last()?;
    // Separators between date fields only; don't swallow ".sbd".
    let mut date_str = &rest[..date_len];
    let parts: Vec<&str> = date_str.split(['-', '.']).collect();
    if parts.len() > 3 {
        let keep: usize = parts[..3].iter().map(|p| p.len()).sum::<usize>() + 2;
        date_str = &rest[..keep];
    }
    let date = ShowDate::parse(date_str)?;
    let year_style = if date_str.split(['-', '.']).next()?.len() == 2 { YearStyle::Two } else { YearStyle::Four };
    let mut rest = &rest[date_str.len()..];
    let mut track = None;
    if let Some(r) = rest.strip_prefix('d') {
        let dn: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Some(r2) = r[dn.len()..].strip_prefix('t') {
            let tn: String = r2.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !dn.is_empty() && !tn.is_empty() {
                track = Some((Some(dn.parse().ok()?), tn.parse().ok()?));
                rest = &r2[tn.len()..];
            }
        }
    } else if let Some(r) = rest.strip_prefix('t') {
        let tn: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !tn.is_empty() {
            track = Some((None, tn.parse().ok()?));
            rest = &r[tn.len()..];
        }
    }
    let tags = rest.split('.').filter(|t| !t.is_empty()).map(str::to_string).collect();
    Some((ShowName { abbr, date: Some(date), tags, year_style }, track))
}

/// What goes between the Name extra and the rest of a name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Separator {
    /// Nothing: `goose2026-11-04earlyt01`.
    #[default]
    None,
    /// `-`
    Hyphen,
    /// `.`
    Dot,
    /// `_`
    Underscore,
}

impl Separator {
    /// Every separator, in the order they're offered.
    pub const ALL: [Separator; 4] = [Separator::None, Separator::Hyphen, Separator::Dot, Separator::Underscore];

    /// The text it writes.
    pub fn as_str(self) -> &'static str {
        match self {
            Separator::None => "",
            Separator::Hyphen => "-",
            Separator::Dot => ".",
            Separator::Underscore => "_",
        }
    }

    /// How it reads in a list.
    pub fn label(self) -> &'static str {
        match self {
            Separator::None => "none",
            Separator::Hyphen => "-",
            Separator::Dot => ".",
            Separator::Underscore => "_",
        }
    }
}

/// How a title (or the artist) is written in a file name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TitleCase {
    /// `loose_ends-butter_rum`
    #[default]
    Lower,
    /// `Loose_Ends-Butter_Rum`
    AsTyped,
}

/// The track file pattern Render starts with: `goose2026-11-04t01`, with
/// `d1` and `s1` added when discs or set numbers are on.
pub const DEFAULT_FILE_NAMES: &str = "{abbr}{date}{extra}{disc}{set}t{track}";
/// The show folder pattern Render starts with: `goose2026-11-04`.
pub const DEFAULT_FOLDER_NAMES: &str = "{abbr}{date}{extra}";
/// The etree folder preset, with the format at the end: `goose2026-11-04.flac24`.
pub const FORMAT_FOLDER_NAMES: &str = "{abbr}{date}{extra}.{format}";

/// The wildcards file and folder patterns take, with what each writes and
/// where in the app its value is set (shown when hovering one on Render).
pub const WILDCARDS: [(&str, &str); 9] = [
    ("{abbr}", "band abbreviation (goose; sts9- when it has a digit), from Show info › Abbreviation"),
    ("{date}", "show date (2026-11-04), from Show info › Date"),
    (
        "{extra}",
        "Show info › Name extra (early, gefell) with the separators beside it; empty for most shows, and then \
         nothing is written",
    ),
    ("{disc}", "d1, d2... when Show info › Lay the show out on discs is on"),
    ("{set}", "s1, s2... when Set numbers in file names is on"),
    ("{track}", "track number (01)"),
    ("{title}", "the split's Title, from the Editor (loose_ends-butter_rum)"),
    ("{artist}", "the artist (goose), from Show info › Artist"),
    ("{format}", "flac16, flac24, wav16..., from File format and Bit depth"),
];

/// How Render names the show folder and its tracks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Naming {
    /// Track file names (without the extension), as wildcards.
    pub file_names: String,
    /// The show folder's name, as wildcards.
    pub folder_names: String,
    /// `s1`, `s2`... in track names (`{set}`), with tracks numbered from 01
    /// in each set.
    pub set_numbers: bool,
    /// How `{title}` and `{artist}` are written.
    pub title_case: TitleCase,
    /// `26-11-04` instead of `2026-11-04` in track names (folders always
    /// get four digits, as archive.org asks).
    pub two_digit_year: bool,
    /// Between the date and the Name extra.
    pub extra_before: Separator,
    /// After the Name extra.
    pub extra_after: Separator,
}

impl Default for Naming {
    fn default() -> Self {
        Naming {
            file_names: DEFAULT_FILE_NAMES.into(),
            folder_names: DEFAULT_FOLDER_NAMES.into(),
            set_numbers: false,
            title_case: TitleCase::Lower,
            two_digit_year: false,
            extra_before: Separator::None,
            extra_after: Separator::None,
        }
    }
}

/// The show's part of every name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameParts {
    /// Band abbreviation (`goose`).
    pub abbr: String,
    pub date: Option<ShowDate>,
    /// The Name extra (`early`, `gefell`), empty for none.
    pub extra: String,
    pub artist: String,
    /// `flac16`, `flac24`, `wav24`... for `{format}`.
    pub format: String,
}

/// One track's part of its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackParts {
    /// The disc, when discs are on.
    pub disc: Option<u32>,
    /// The set, when set numbers are on.
    pub set: Option<u32>,
    /// The track number (counted from 1 on each disc or set).
    pub track: u32,
    /// The split's Title, as typed.
    pub title: String,
}

/// A song title (or band name) made safe for a file name: footnote marks
/// and a trailing segue mark dropped, " > " (or " -> ") written `-`, `&`
/// written `and`, spaces written `_`, accents folded, and anything else but
/// letters, digits, `.`, `_` and `-` dropped.
pub fn title_slug(title: &str, case: TitleCase) -> String {
    let t = crate::infofile::strip_footnotes(title);
    let t = t.trim().trim_end_matches('>').trim_end().trim_end_matches('-').trim_end();
    let songs: Vec<String> = t
        .split('>')
        .map(|p| p.trim().trim_end_matches('-').trim().replace('&', " and "))
        .filter(|p| !p.is_empty())
        .collect();
    let mut out = String::new();
    for c in songs.join("-").chars() {
        let c = fold_accent(c);
        if c.is_whitespace() {
            if !out.ends_with(['_', '-']) && !out.is_empty() {
                out.push('_');
            }
        } else if c == '-' && out.ends_with('_') {
            out.pop();
            out.push('-');
        } else if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
        }
    }
    let out = out.trim_matches(['_', '-', '.']).to_string();
    match case {
        TitleCase::Lower => out.to_lowercase(),
        TitleCase::AsTyped => out,
    }
}

/// A whole name made safe: spaces become `_`, only letters, digits, `.`,
/// `_` and `-` are kept, runs of `_` or `.` are joined (a Name extra with
/// `.` after it, then the etree preset's `.{format}`, gives one dot, not
/// two), and punctuation is trimmed
/// off both ends (archive.org identifiers can't start with it, and a
/// trailing dot is lost on Windows).
fn clean_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = fold_accent(c);
        let c = if c.is_whitespace() { '_' } else { c };
        if matches!(c, '_' | '.') && out.ends_with(c) {
            continue;
        }
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
        }
    }
    out.trim_matches(['_', '-', '.']).to_string()
}

/// Fill in a pattern's wildcards with `value`; a wildcard it doesn't know
/// is left as written (and shows up in [`Naming::problems`]).
fn expand(pattern: &str, mut value: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open..];
        match after.find('}') {
            Some(close) => {
                let name = &after[1..close];
                match value(name) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&after[..=close]),
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(after);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The wildcards a pattern uses that aren't known.
pub fn unknown_wildcards(pattern: &str) -> Vec<String> {
    let known: Vec<&str> = WILDCARDS.iter().map(|(w, _)| w.trim_matches(['{', '}'])).collect();
    let mut bad = Vec::new();
    expand(pattern, |w| {
        if !known.contains(&w) {
            bad.push(format!("{{{w}}}"));
        }
        Some(String::new())
    });
    bad
}

impl Naming {
    /// The Name extra with its separators, or nothing.
    fn extra(&self, parts: &NameParts) -> String {
        let x = clean_name(&parts.extra);
        if x.is_empty() {
            return x;
        }
        format!("{}{x}{}", self.extra_before.as_str(), self.extra_after.as_str())
    }

    /// The band abbreviation as names start with it: lower case, with a
    /// hyphen before the date when it has a digit (`sts9-2026-11-04`), as
    /// etree's naming standards ask.
    fn abbr(&self, parts: &NameParts) -> String {
        let a = sanitize(&parts.abbr).to_lowercase();
        if parts.date.is_some() && a.chars().any(|c| c.is_ascii_digit()) {
            format!("{a}-")
        } else {
            a
        }
    }

    fn value(&self, w: &str, parts: &NameParts, track: Option<&TrackParts>, style: YearStyle) -> Option<String> {
        Some(match w {
            "abbr" => self.abbr(parts),
            "date" => match (parts.date, style) {
                (Some(d), YearStyle::Four) => d.long(),
                (Some(d), YearStyle::Two) => d.short(),
                (None, _) => String::new(),
            },
            "extra" => self.extra(parts),
            "artist" => title_slug(&parts.artist, self.title_case),
            "format" => clean_name(&parts.format).to_lowercase(),
            "disc" => track.and_then(|t| t.disc).map(|d| format!("d{d}")).unwrap_or_default(),
            "set" => {
                track.and_then(|t| t.set).filter(|_| self.set_numbers).map(|s| format!("s{s}")).unwrap_or_default()
            }
            "track" => match track {
                Some(t) if t.track > 99 => format!("{:03}", t.track),
                Some(t) => format!("{:02}", t.track),
                None => String::new(),
            },
            "title" => track.map(|t| title_slug(&t.title, self.title_case)).unwrap_or_default(),
            _ => return None,
        })
    }

    /// The show folder's name: `goose2026-11-04`. Always a four-digit year.
    pub fn folder(&self, parts: &NameParts) -> String {
        clean_name(&expand(&self.folder_names, |w| self.value(w, parts, None, YearStyle::Four)))
    }

    /// The name the info file, ffp and md5 take: the folder's, without a
    /// `{format}` suffix (`goose2026-11-04.txt` in `goose2026-11-04.flac24`).
    pub fn side_files(&self, parts: &NameParts) -> String {
        let bare = NameParts { format: String::new(), ..parts.clone() };
        self.folder(&bare)
    }

    /// A track file's name, without the extension: `goose2026-11-04t01`.
    pub fn track(&self, parts: &NameParts, track: &TrackParts) -> String {
        let style = if self.two_digit_year { YearStyle::Two } else { YearStyle::Four };
        clean_name(&expand(&self.file_names, |w| self.value(w, parts, Some(track), style)))
    }

    /// What's wrong with the patterns themselves: unknown wildcards, or a
    /// track pattern without `{track}` (every track would get one name).
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (what, p) in [("File names", &self.file_names), ("Folder name", &self.folder_names)] {
            let bad = unknown_wildcards(p);
            if !bad.is_empty() {
                out.push(format!("{what}: unknown wildcard {}", bad.join(", ")));
            }
        }
        if !self.file_names.contains("{track}") {
            out.push("File names: the pattern needs {track}, or every track gets the same name".into());
        }
        out
    }
}

/// Each track's set number, from its set's name: a new number at each new
/// set, with an encore counted as part of the set before it (Goose's encore
/// is `s2t06`). Tracks before any known set are in set 1.
pub fn set_numbers(sets: &[Option<String>]) -> Vec<u32> {
    let mut n = 0u32;
    let mut prev: Option<&str> = None;
    sets.iter()
        .map(|s| {
            let s = s.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if s.is_some() && s != prev {
                let encore = s.is_some_and(|s| s.to_lowercase().starts_with("encore"));
                if !(encore && n > 0) {
                    n += 1;
                }
                prev = s;
            }
            n.max(1)
        })
        .collect()
}

/// Track numbers counted from 1 in each group (disc, or disc and set):
/// a new group starts whenever its key changes.
pub fn numbers_within<K: PartialEq>(keys: &[K]) -> Vec<u32> {
    let mut n = 0;
    keys.iter()
        .enumerate()
        .map(|(i, k)| {
            n = if i > 0 && keys[i - 1] == *k { n + 1 } else { 1 };
            n
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let d = ShowDate { year: 1977, month: 5, day: 8 };
        for s in ["1977-05-08", "1977.05.08", "1977/05/08", "1977/5/8", "77-05-08", "5/8/77", "05/08/1977", "19770508"]
        {
            assert_eq!(ShowDate::parse(s), Some(d), "{s}");
        }
        assert_eq!(ShowDate::parse("2023-12-31").unwrap().short(), "23-12-31");
        assert_eq!(ShowDate::parse("1969-00-00").unwrap().long(), "1969-00-00");
        assert_eq!(ShowDate::parse("1977-13-08"), None);
    }

    #[test]
    fn names() {
        let n = ShowName {
            abbr: "GD".into(),
            date: ShowDate::parse("1977-05-08"),
            tags: vec!["SBD".into(), "Miller".into(), "flac 16".into()],
            year_style: YearStyle::Two,
        };
        assert_eq!(n.folder(), "gd1977-05-08.sbd.miller.flac16");
        assert_eq!(n.track(Some(1), 3), "gd77-05-08d1t03");
        assert_eq!(n.track(None, 12), "gd77-05-08t12");
        // A digit in the abbreviation gets a hyphen before the date, as in
        // Render's names, and the names parse back.
        let sts9 = ShowName { abbr: "STS9".into(), tags: vec![], ..n.clone() };
        assert_eq!(sts9.folder(), "sts9-1977-05-08");
        assert_eq!(sts9.track(Some(1), 3), "sts9-77-05-08d1t03");
        for name in [sts9.folder(), sts9.track(Some(1), 3)] {
            let (p, _) = parse(&name).unwrap();
            assert_eq!((p.abbr.as_str(), p.date), ("sts9", n.date), "{name}");
        }
        assert!(check_identifier(&n.folder()).is_empty());
        assert_eq!(check_identifier("Phish 1997/11/22").len(), 1);
        assert_eq!(sanitize("Café Wha? 2nd set"), "CafeWha2ndset");
    }

    #[test]
    fn parsing() {
        let (n, t) = parse("gd1977-05-08.sbd.hicks.4982.sbeok.shnf").unwrap();
        assert_eq!(n.abbr, "gd");
        assert_eq!(n.date.unwrap().long(), "1977-05-08");
        assert_eq!(n.tags, ["sbd", "hicks", "4982", "sbeok", "shnf"]);
        assert_eq!(t, None);
        let (n, t) = parse("ph97-11-22d2t03").unwrap();
        assert_eq!((n.abbr.as_str(), n.year_style, t), ("ph", YearStyle::Two, Some((Some(2), 3))));
        let (_, t) = parse("wsp2001-12-31t07").unwrap();
        assert_eq!(t, Some((None, 7)));
        assert!(parse("random file").is_none());
        let (n, t) = parse("311-1999-07-04d1t02").unwrap();
        assert_eq!((n.abbr.as_str(), n.date.unwrap().long(), t), ("311", "1999-07-04".into(), Some((Some(1), 2))));
        let (n, _) = parse("u2-87-04-02.sbd").unwrap();
        assert_eq!(
            (n.abbr.as_str(), n.year_style, n.tags.as_slice()),
            ("u2", YearStyle::Two, &["sbd".to_string()][..])
        );
    }

    #[test]
    fn render_names() {
        let n = Naming::default();
        let goose = NameParts {
            abbr: "goose".into(),
            date: ShowDate::parse("2026-11-04"),
            artist: "Goose".into(),
            format: "flac24".into(),
            ..Default::default()
        };
        let t = |disc, set, track, title: &str| TrackParts { disc, set, track, title: title.into() };
        assert_eq!(n.folder(&goose), "goose2026-11-04");
        assert_eq!(n.track(&goose, &t(None, Some(1), 1, "Intro_Banter")), "goose2026-11-04t01");
        assert_eq!(n.track(&goose, &t(Some(1), None, 1, "")), "goose2026-11-04d1t01");
        assert_eq!(n.track(&goose, &t(None, None, 123, "")), "goose2026-11-04t123");
        let early = NameParts { extra: "early".into(), ..goose.clone() };
        assert_eq!(n.track(&early, &t(None, None, 1, "")), "goose2026-11-04earlyt01");
        // The gefell upload: extra, "_" after it, set numbers.
        let gefell = NameParts { extra: "gefell".into(), ..goose.clone() };
        let sets = Naming { set_numbers: true, extra_after: Separator::Underscore, ..Naming::default() };
        assert_eq!(sets.track(&gefell, &t(None, Some(1), 2, "Animal")), "goose2026-11-04gefell_s1t02");
        assert_eq!(sets.track(&goose, &t(Some(1), Some(1), 1, "")), "goose2026-11-04d1s1t01");
        let dots = Naming { extra_before: Separator::Dot, extra_after: Separator::Dot, ..Naming::default() };
        let dpa = NameParts { extra: "dpa".into(), ..goose.clone() };
        assert_eq!(dots.track(&dpa, &t(None, None, 1, "")), "goose2026-11-04.dpa.t01");
        assert_eq!(dots.folder(&dpa), "goose2026-11-04.dpa");
        // Separators only appear with an extra.
        assert_eq!(dots.track(&goose, &t(None, None, 1, "")), "goose2026-11-04t01");
        // Set numbers off: {set} writes nothing.
        assert_eq!(n.track(&goose, &t(None, Some(2), 1, "")), "goose2026-11-04t01");
        let two = Naming { two_digit_year: true, ..Naming::default() };
        assert_eq!(two.track(&goose, &t(None, None, 1, "")), "goose26-11-04t01");
        assert_eq!(two.folder(&goose), "goose2026-11-04");
        // A digit in the abbreviation gets a hyphen before the date.
        let sts9 = NameParts { abbr: "STS9".into(), ..goose.clone() };
        assert_eq!(n.folder(&sts9), "sts9-2026-11-04");
        // Titles only when asked for.
        let titled = Naming { file_names: "{abbr}{date}t{track}_{title}".into(), ..Naming::default() };
        assert_eq!(
            titled.track(&goose, &t(None, None, 5, "Loose Ends > Butter Rum")),
            "goose2026-11-04t05_loose_ends-butter_rum"
        );
        let cased = Naming { title_case: TitleCase::AsTyped, ..titled.clone() };
        assert_eq!(cased.track(&goose, &t(None, None, 8, "In Your Eyes *")), "goose2026-11-04t08_In_Your_Eyes");
        assert_eq!(titled.track(&goose, &t(None, None, 4, "Butter Rum >")), "goose2026-11-04t04_butter_rum");
        assert_eq!(titled.track(&goose, &t(None, None, 4, "")), "goose2026-11-04t04");
        // The format suffix, and side files without it.
        let flac = Naming { folder_names: FORMAT_FOLDER_NAMES.into(), ..Naming::default() };
        assert_eq!(flac.folder(&goose), "goose2026-11-04.flac24");
        assert_eq!(flac.side_files(&goose), "goose2026-11-04");
        let early = NameParts { extra: "early".into(), ..goose.clone() };
        assert_eq!(flac.folder(&early), "goose2026-11-04early.flac24");
        // A dot after the Name extra and the preset's own dot make one.
        let dots_flac = Naming { folder_names: FORMAT_FOLDER_NAMES.into(), ..dots.clone() };
        assert_eq!(dots_flac.folder(&dpa), "goose2026-11-04.dpa.flac24");
        assert_eq!(dots_flac.side_files(&dpa), "goose2026-11-04.dpa");
        assert!(n.problems().is_empty());
        let bad = Naming { file_names: "{abbr}{dte}".into(), ..Naming::default() };
        assert_eq!(bad.problems().len(), 2, "{:?}", bad.problems());
    }

    #[test]
    fn title_slugs() {
        assert_eq!(title_slug("Café Wha? & Friends", TitleCase::Lower), "cafe_wha_and_friends");
        assert_eq!(
            title_slug("Scarlet Begonias -> Fire on the Mountain", TitleCase::Lower),
            "scarlet_begonias-fire_on_the_mountain"
        );
        assert_eq!(title_slug("Mr. Action", TitleCase::AsTyped), "Mr._Action");
        assert_eq!(title_slug("  ", TitleCase::Lower), "");
    }

    #[test]
    fn sets_and_numbers() {
        let s = |v: &[&str]| v.iter().map(|x| (!x.is_empty()).then(|| x.to_string())).collect::<Vec<_>>();
        assert_eq!(set_numbers(&s(&["Set 1", "Set 1", "Set 2", "Set 2", "Encore"])), [1, 1, 2, 2, 2]);
        assert_eq!(set_numbers(&s(&["", "Set 1", "Set 2", "Encore", "Encore 2"])), [1, 1, 2, 2, 2]);
        assert_eq!(set_numbers(&s(&["Encore"])), [1]);
        assert_eq!(numbers_within(&[1, 1, 2, 2, 2]), [1, 2, 1, 2, 3]);
        assert!(check_identifier("gd77").len() == 1);
    }
}
