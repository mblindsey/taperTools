//! Band name abbreviations, as tapers use them at the start of show and
//! file names (`gd`, `ph`, `wsp`...). They're looked up in this order: your
//! own list, the built-in list of well-known trading bands, the etree wiki's
//! [BandAbbreviations](https://wiki.etree.org/index.php?page=BandAbbreviations)
//! page (fetched when needed and kept for 30 days, not shipped with
//! TaperBench, since the wiki reserves its rights), the band's Live Music
//! Archive collection, and last the band's initials.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Well-known etree abbreviations. Kept short on purpose: for other bands
/// the Live Music Archive's own item names are the better authority.
const BUILT_IN: &[(&str, &str)] = &[
    ("Grateful Dead", "gd"),
    ("Phish", "ph"),
    ("Widespread Panic", "wsp"),
    ("Dave Matthews Band", "dmb"),
    ("The String Cheese Incident", "sci"),
    ("String Cheese Incident", "sci"),
    ("The Allman Brothers Band", "abb"),
    ("Allman Brothers Band", "abb"),
    ("Jerry Garcia Band", "jgb"),
    ("Dark Star Orchestra", "dso"),
    ("moe.", "moe"),
    ("Medeski Martin & Wood", "mmw"),
    ("Medeski, Martin & Wood", "mmw"),
    ("Yonder Mountain String Band", "ymsb"),
    ("Trey Anastasio Band", "tab"),
    ("Tedeschi Trucks Band", "ttb"),
    // etree lists `dt`; `dtb` is Donna the Buffalo.
    ("Derek Trucks Band", "dt"),
    ("Keller Williams", "kw"),
    ("Joe Russo's Almost Dead", "jrad"),
    ("King Gizzard & The Lizard Wizard", "kglw"),
];

fn norm(s: &str) -> String {
    let s = s.to_lowercase().replace('&', "and");
    let s = s.strip_prefix("the ").unwrap_or(&s).to_string();
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The built-in abbreviation for a band, if there is one.
pub fn built_in(band: &str) -> Option<&'static str> {
    let n = norm(band);
    BUILT_IN.iter().find(|(b, _)| norm(b) == n).map(|(_, a)| *a)
}

/// A fallback: the band's initials (`Tea Leaf Green` gives `tlg`; a
/// one-word name is used whole).
pub fn initials(band: &str) -> String {
    let words: Vec<String> = band
        .split(|c: char| c.is_whitespace() || c == '-' || c == '/')
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase())
        .filter(|w| !w.is_empty() && w != "the" && w != "and")
        .collect();
    match words.as_slice() {
        [] => String::new(),
        [one] => crate::naming::sanitize(one),
        many => crate::naming::sanitize(&many.iter().filter_map(|w| w.chars().next()).collect::<String>()),
    }
}

/// Where an abbreviation came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbbrSource {
    /// From your own list in Settings (always wins).
    Yours,
    /// From TaperBench's built-in list of well-known bands.
    BuiltIn,
    /// From the etree wiki's BandAbbreviations page.
    Etree,
    /// The most common prefix in the band's Live Music Archive collection.
    LiveMusicArchive,
    /// Made from the band name's initials (a last resort).
    Initials,
}

impl AbbrSource {
    /// Where it came from, as the app and `taper abbr` say it.
    pub fn label(self) -> &'static str {
        match self {
            AbbrSource::Yours => "your list",
            AbbrSource::BuiltIn => "built-in list",
            AbbrSource::Etree => "etree wiki",
            AbbrSource::LiveMusicArchive => "Live Music Archive",
            AbbrSource::Initials => "initials (not an established abbreviation)",
        }
    }
}

/// The etree wiki's list of band abbreviations.
pub const ETREE_URL: &str = "https://wiki.etree.org/index.php?page=BandAbbreviations";

/// How long a fetched copy of the etree list is used before asking again.
pub const ETREE_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Read the etree wiki's BandAbbreviations table: (band, abbreviation)
/// pairs. Each row is band, the SHN DB abbreviation, others seen, notes;
/// the SHN DB one wins, and the first "others seen" stands in when it's
/// empty.
pub fn parse_etree(html: &str) -> Vec<(String, String)> {
    let cell_text = |c: &str| -> String {
        let mut out = String::new();
        let mut in_tag = false;
        for ch in c.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => out.push(c),
                _ => {}
            }
        }
        let out = out.replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"").replace("&nbsp;", " ");
        out.trim().trim_start_matches('[').trim_end_matches(']').trim_end_matches(']').trim().to_string()
    };
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    for (start, _) in lower.match_indices("<tr") {
        let end = lower[start..].find("</tr>").map_or(lower.len(), |e| start + e);
        let row = &html[start..end];
        let row_l = &lower[start..end];
        let cells: Vec<String> = row_l
            .match_indices("<td")
            .map(|(i, _)| {
                let open = row_l[i..].find('>').map_or(row.len(), |o| i + o + 1);
                let close = row_l[open..].find("</td>").map_or(row.len(), |c| open + c);
                cell_text(&row[open.min(row.len())..close.min(row.len())])
            })
            .collect();
        let [band, shn, rest @ ..] = cells.as_slice() else { continue };
        if band.is_empty() || band.eq_ignore_ascii_case("band") {
            continue;
        }
        let other = rest.first().and_then(|o| o.split([',', ' ']).find(|w| !w.is_empty())).unwrap_or("");
        let abbr = if shn.is_empty() || shn.starts_with('(') { other } else { shn.as_str() };
        let abbr = crate::naming::sanitize(abbr).to_lowercase();
        if !abbr.is_empty() {
            out.push((band.clone(), abbr));
        }
    }
    out
}

/// Where the fetched copy of the etree list is kept.
fn etree_cache() -> crate::error::Result<PathBuf> {
    Ok(crate::profile::config_dir()?.join("etree-abbreviations.html"))
}

/// The etree list: the copy saved in the last 30 days, else fetched (and
/// saved), else an older saved copy. Empty when none can be had.
pub fn etree_list() -> crate::error::Result<Vec<(String, String)>> {
    let path = etree_cache()?;
    let saved = std::fs::read_to_string(&path).ok();
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .is_some_and(|t| SystemTime::now().duration_since(t).map_or(true, |age| age <= ETREE_MAX_AGE));
    if let (true, Some(html)) = (fresh, &saved) {
        return Ok(parse_etree(html));
    }
    match crate::setlists::fetch::site_page(ETREE_URL, "the etree wiki") {
        Ok(Some(html)) if !parse_etree(&html).is_empty() => {
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = crate::util::write_file_replacing(&path, html.as_bytes());
            Ok(parse_etree(&html))
        }
        Ok(_) => Ok(saved.as_deref().map(parse_etree).unwrap_or_default()),
        Err(e) => match saved {
            Some(html) => Ok(parse_etree(&html)),
            None => Err(e),
        },
    }
}

/// The etree list's abbreviation for a band.
pub fn from_etree(list: &[(String, String)], band: &str) -> Option<String> {
    let n = norm(band);
    list.iter().find(|(b, _)| norm(b) == n).map(|(_, a)| a.clone())
}

/// Resolve an abbreviation without going online: your list, then the
/// built-in one. `None` means an online lookup (or initials) is needed.
pub fn resolve_offline(store: &crate::profile::Store, band: &str) -> Option<(String, AbbrSource)> {
    let n = norm(band);
    if let Some((_, a)) = store.abbreviations.iter().find(|(b, _)| norm(b) == n) {
        return Some((a.clone(), AbbrSource::Yours));
    }
    built_in(band).map(|a| (a.to_string(), AbbrSource::BuiltIn))
}

/// Resolve an abbreviation the whole way: your list, the built-in list,
/// then (with `online`) the etree wiki's list and the band's Live Music
/// Archive collection, and last the band's initials. Lookups that fail are
/// passed over; their errors come back as notes.
pub fn resolve(store: &crate::profile::Store, band: &str, online: bool) -> (String, AbbrSource, Vec<String>) {
    let mut notes = Vec::new();
    if let Some((a, src)) = resolve_offline(store, band) {
        return (a, src, notes);
    }
    if online {
        match etree_list() {
            Ok(list) => {
                if let Some(a) = from_etree(&list, band) {
                    return (a, AbbrSource::Etree, notes);
                }
            }
            Err(e) => notes.push(format!("etree wiki: {e}")),
        }
        match crate::online::lookup_lma_band(band) {
            Ok(Some(b)) => {
                if let Some(a) = b.abbreviation {
                    return (a, AbbrSource::LiveMusicArchive, notes);
                }
            }
            Ok(None) => notes.push(format!("{band} has no Live Music Archive collection")),
            Err(e) => notes.push(format!("Live Music Archive: {e}")),
        }
    }
    (initials(band), AbbrSource::Initials, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups() {
        assert_eq!(built_in("grateful dead"), Some("gd"));
        assert_eq!(built_in("String Cheese Incident"), Some("sci"));
        assert_eq!(built_in("Medeski Martin and Wood"), Some("mmw"));
        assert_eq!(initials("Tea Leaf Green"), "tlg");
        assert_eq!(initials("Lotus"), "lotus");
        assert_eq!(initials("The Band"), "band");
        let mut store = crate::profile::Store::default();
        store.abbreviations.insert("Phish".into(), "phish".into());
        assert_eq!(resolve_offline(&store, "phish"), Some(("phish".into(), AbbrSource::Yours)));
        assert_eq!(resolve_offline(&store, "Grateful Dead").unwrap().1, AbbrSource::BuiltIn);
        assert_eq!(resolve_offline(&store, "Unknown Group"), None);
        assert_eq!(built_in("Derek Trucks Band"), Some("dt"));
    }

    #[test]
    fn etree_table() {
        let html = r#"<table border="1"><tbody><tr><td> <strong>Band</strong> </td><td> <strong>Abbreviation</strong> </td></tr>
<tr><td> <a href="http://x">[3 Apples High]</a> </td><td> 3ah </td></tr>
<tr><td> <a href="http://x">[Alan Hertz and Friends]</a> </td><td> ahf </td><td> ahp,ah&amp;f </td><td>Notes</td></tr>
<tr><td> <a href="http://x">[El Buho]</a> </td><td> </td><td> buho </td></tr>
<tr><td> <a href="http://x">[Beanlan]</a>] </td><td> beanland  </td></tr>
<tr><td> <a href="http://x">[Bela Fleck &amp; the Flecktones]</a> </td><td> bfft </td></tr></tbody></table>"#;
        let list = parse_etree(html);
        assert_eq!(list.len(), 5, "{list:?}");
        assert_eq!(from_etree(&list, "3 Apples High").as_deref(), Some("3ah"));
        assert_eq!(from_etree(&list, "El Buho").as_deref(), Some("buho"));
        assert_eq!(from_etree(&list, "Beanlan").as_deref(), Some("beanland"));
        assert_eq!(from_etree(&list, "Bela Fleck and the Flecktones").as_deref(), Some("bfft"));
        assert_eq!(from_etree(&list, "Goose"), None);
    }
}
