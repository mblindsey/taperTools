//! Where a show was: the City field, written the way archive.org's Live
//! Music Archive writes its `coverage` field.
//!
//! archive.org's metadata schema defines `coverage` only as "geographic or
//! subject area covered by item"; the Live Music Archive's own convention,
//! followed by its uploaders and by setlist sites, is:
//!
//! - United States and Canada: `City, ST`, with the two-letter postal code
//!   of the state or province (`Ithaca, NY`, `Toronto, ON`).
//! - Everywhere else: `City, Country` (`London, England`,
//!   `Amsterdam, Netherlands`), or `City, Region, Country` where the region
//!   helps (`Byron Bay, NSW, Australia`).
//!
//! [`suggest`] offers that form for what was typed; nothing here changes the
//! field on its own.

/// US states, DC and territories, and Canada's provinces and territories:
/// (postal code, full name).
const REGIONS: &[(&str, &str)] = &[
    ("AL", "Alabama"),
    ("AK", "Alaska"),
    ("AZ", "Arizona"),
    ("AR", "Arkansas"),
    ("CA", "California"),
    ("CO", "Colorado"),
    ("CT", "Connecticut"),
    ("DE", "Delaware"),
    ("DC", "District of Columbia"),
    ("FL", "Florida"),
    ("GA", "Georgia"),
    ("HI", "Hawaii"),
    ("ID", "Idaho"),
    ("IL", "Illinois"),
    ("IN", "Indiana"),
    ("IA", "Iowa"),
    ("KS", "Kansas"),
    ("KY", "Kentucky"),
    ("LA", "Louisiana"),
    ("ME", "Maine"),
    ("MD", "Maryland"),
    ("MA", "Massachusetts"),
    ("MI", "Michigan"),
    ("MN", "Minnesota"),
    ("MS", "Mississippi"),
    ("MO", "Missouri"),
    ("MT", "Montana"),
    ("NE", "Nebraska"),
    ("NV", "Nevada"),
    ("NH", "New Hampshire"),
    ("NJ", "New Jersey"),
    ("NM", "New Mexico"),
    ("NY", "New York"),
    ("NC", "North Carolina"),
    ("ND", "North Dakota"),
    ("OH", "Ohio"),
    ("OK", "Oklahoma"),
    ("OR", "Oregon"),
    ("PA", "Pennsylvania"),
    ("RI", "Rhode Island"),
    ("SC", "South Carolina"),
    ("SD", "South Dakota"),
    ("TN", "Tennessee"),
    ("TX", "Texas"),
    ("UT", "Utah"),
    ("VT", "Vermont"),
    ("VA", "Virginia"),
    ("WA", "Washington"),
    ("WV", "West Virginia"),
    ("WI", "Wisconsin"),
    ("WY", "Wyoming"),
    ("PR", "Puerto Rico"),
    ("GU", "Guam"),
    ("VI", "U.S. Virgin Islands"),
    ("AB", "Alberta"),
    ("BC", "British Columbia"),
    ("MB", "Manitoba"),
    ("NB", "New Brunswick"),
    ("NL", "Newfoundland and Labrador"),
    ("NS", "Nova Scotia"),
    ("NT", "Northwest Territories"),
    ("NU", "Nunavut"),
    ("ON", "Ontario"),
    ("PE", "Prince Edward Island"),
    ("QC", "Quebec"),
    ("SK", "Saskatchewan"),
    ("YT", "Yukon"),
];

/// Ways of writing the two countries whose places get a state or province
/// code instead of the country's name.
const HOME_COUNTRIES: &[&str] =
    &["US", "USA", "U.S.", "U.S.A.", "United States", "United States of America", "America", "Canada", "CAN"];

/// The postal code for a US state or Canadian province, from its code (any
/// case) or its full name.
fn region_code(s: &str) -> Option<&'static str> {
    let s = s.trim();
    let s = s.strip_suffix('.').unwrap_or(s);
    REGIONS.iter().find(|(code, name)| code.eq_ignore_ascii_case(s) || name.eq_ignore_ascii_case(s)).map(|(c, _)| *c)
}

fn is_home_country(s: &str) -> bool {
    HOME_COUNTRIES.iter().any(|c| c.eq_ignore_ascii_case(s.trim()))
}

/// Spaces tidied: none around the ends, one between words, ", " between
/// parts.
fn tidy(s: &str) -> Vec<String> {
    s.split(',').map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|p| !p.is_empty()).collect()
}

/// The City field as the Live Music Archive writes it, or `None` when what
/// was typed already is (or there is nothing to go on).
///
/// - `Ithaca,NY`, `Ithaca ny`, `Ithaca, New York`, `Ithaca, NY, USA` all
///   become `Ithaca, NY`; `Toronto, Ontario, Canada` becomes `Toronto, ON`.
/// - Places elsewhere keep their country (`London, England`), with only the
///   spacing tidied.
pub fn suggest(city: &str) -> Option<String> {
    let parts = tidy(city);
    let out = match parts.as_slice() {
        [] => return None,
        // "Ithaca NY" or "Ithaca New York": a state or province at the end,
        // with no comma.
        [one] => {
            let words: Vec<&str> = one.split(' ').collect();
            (1..words.len())
                .rev()
                .filter(|&n| words.len() - n <= 4)
                .find_map(|n| {
                    let tail = words[n..].join(" ");
                    // A bare code only when typed as one (two letters), so
                    // "Kansas City" or "Long Beach" isn't taken apart.
                    let code = if tail.len() == 2 || tail.contains(' ') || tail.len() > 3 {
                        region_code(&tail)
                    } else {
                        None
                    }?;
                    Some(format!("{}, {code}", words[..n].join(" ")))
                })
                .unwrap_or_else(|| one.clone())
        }
        [place, region] => match region_code(region) {
            Some(code) => format!("{place}, {code}"),
            // "Ithaca NY, USA": the state is in the first part.
            None if is_home_country(region) => suggest(place).unwrap_or_else(|| place.clone()),
            None => format!("{place}, {region}"),
        },
        // "Ithaca, NY, USA" or "Toronto, Ontario, Canada": the country
        // goes; "Byron Bay, NSW, Australia" stays as it is.
        [place @ .., region, country] if is_home_country(country) && region_code(region).is_some() => {
            format!("{}, {}", place.join(", "), region_code(region).unwrap_or_default())
        }
        many => many.join(", "),
    };
    (out != city).then_some(out)
}

/// Whether the City field says only a city: no state, province or country.
pub fn lacks_region(city: &str) -> bool {
    let parts = tidy(city);
    parts.len() == 1 && !matches!(suggest(city), Some(s) if s.contains(','))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn us_and_canada_get_postal_codes() {
        for (typed, want) in [
            ("Ithaca,NY", "Ithaca, NY"),
            ("Ithaca ny", "Ithaca, NY"),
            ("  Ithaca ,  New York ", "Ithaca, NY"),
            ("Ithaca, new york", "Ithaca, NY"),
            ("Ithaca, NY, USA", "Ithaca, NY"),
            ("Ithaca NY, USA", "Ithaca, NY"),
            ("Ithaca, NY, United States", "Ithaca, NY"),
            ("Salt Lake City UT", "Salt Lake City, UT"),
            ("Washington, District of Columbia", "Washington, DC"),
            ("Toronto, Ontario, Canada", "Toronto, ON"),
            ("Montreal Quebec", "Montreal, QC"),
            ("San Juan, Puerto Rico", "San Juan, PR"),
        ] {
            assert_eq!(suggest(typed).as_deref(), Some(want), "{typed}");
        }
    }

    #[test]
    fn good_ones_and_other_countries_are_left_alone() {
        for good in [
            "Ithaca, NY",
            "Toronto, ON",
            "London, England",
            "Amsterdam, Netherlands",
            "Byron Bay, NSW, Australia",
            "Tokyo, Japan",
            "Kansas City",
            "New York",
            "Long Beach",
            "Paris, France",
        ] {
            assert_eq!(suggest(good), None, "{good}");
        }
        assert_eq!(suggest("London ,England").as_deref(), Some("London, England"));
        assert_eq!(suggest(""), None);
        assert_eq!(suggest("   "), None);
    }

    #[test]
    fn a_city_alone_is_noticed() {
        assert!(lacks_region("Ithaca"));
        assert!(lacks_region("Kansas City"));
        assert!(!lacks_region("Ithaca NY"), "a suggestion fixes it");
        assert!(!lacks_region("London, England"));
        assert!(!lacks_region(""));
    }
}
