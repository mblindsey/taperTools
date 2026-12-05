//! Band name abbreviations, as tapers use them at the start of show and
//! file names (`gd`, `ph`, `wsp`...). The built-in list covers well-known
//! trading bands; anything else comes from your own list, the Live Music
//! Archive, or the band's initials.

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
    ("Derek Trucks Band", "dtb"),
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
    /// From TaperTools' built-in list of well-known bands.
    BuiltIn,
    /// The most common prefix in the band's Live Music Archive collection.
    LiveMusicArchive,
    /// Made from the band name's initials (a last resort).
    Initials,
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
    }
}
