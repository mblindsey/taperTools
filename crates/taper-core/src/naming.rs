//! Taper naming conventions (etree / Live Music Archive):
//!
//! * show folder: `abbr` + `yyyy-mm-dd` + optional `.source.taper.etc`
//!   (`gd1977-05-08.sbd.hicks.flac16`)
//! * track files: show prefix + `d<disc>t<track>` (`gd77-05-08d1t01.flac` or
//!   `gd1977-05-08d1t01.flac`), or `t<track>` for single-set shows
//! * lower case, no spaces, only `A-Z a-z 0-9 . _ -` (archive.org identifiers
//!   allow exactly these, up to 100 characters)

use std::fmt;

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
    /// Parses `1977-05-08`, `1977.05.08`, `77-05-08`, `5/8/77`, `05/08/1977`,
    /// `19770508`, or a date at the start of a taper name (`gd77-05-08d1t01`).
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
            // US style m/d/y.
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
    fn prefix(&self, style: YearStyle) -> String {
        let date = match (self.date, style) {
            (Some(d), YearStyle::Four) => d.long(),
            (Some(d), YearStyle::Two) => d.short(),
            (None, _) => String::new(),
        };
        format!("{}{}", sanitize(&self.abbr).to_lowercase(), date)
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
pub fn parse(name: &str) -> Option<(ShowName, Option<TrackNo>)> {
    let lower = name.to_lowercase();
    let abbr_len = lower.find(|c: char| c.is_ascii_digit())?;
    let abbr = lower[..abbr_len].trim_end_matches(['-', '_', '.', ' ']).to_string();
    if abbr.is_empty() || !abbr.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let rest = &lower[abbr_len..];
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let d = ShowDate { year: 1977, month: 5, day: 8 };
        for s in ["1977-05-08", "1977.05.08", "77-05-08", "5/8/77", "05/08/1977", "19770508"] {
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
    }
}
