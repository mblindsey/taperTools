//! Setlist sources: setlist.fm plus band and fan sites, which are often more
//! accurate and carry show notes worth putting in an info file.
//!
//! Each site is a [`Source`]: it says which artists it covers, looks a show up
//! by artist and date, and reads its own show pages when given a link. A link
//! to any other page goes to the [generic reader](generic), which makes a
//! best guess (marked [`Setlist::guessed`]) for the user to check.
//!
//! Fan sites come and go, so:
//! - every setlist found is saved on this computer ([`cache`]) and used again
//!   without asking the site;
//! - a link that no longer answers is looked up in the Internet Archive's
//!   Wayback Machine ([`fetch::wayback`]).
//!
//! Sites with an API are read through it. Fan sites with only web pages
//! have a [reader each](pages) that knows the site's layout; any other page
//! goes to the generic reader. Every page reader first checks the site's
//! `robots.txt`.
//!
//! Nothing here runs unless the user asks for a lookup. Sites that need an
//! API key (setlist.fm, phish.net) use the user's own free key.

pub mod cache;
pub mod fetch;
pub mod generic;
pub mod pages;
pub mod songfish;

use crate::error::{Error, Result};
use crate::naming::ShowDate;
pub use crate::online::{Set, Setlist, Song};

/// The user's own API keys, for the sites that need one.
#[derive(Clone, Debug, Default)]
pub struct Keys {
    /// setlist.fm (free at <https://api.setlist.fm>).
    pub setlistfm: Option<String>,
    /// phish.net (free at <https://api.phish.net/keys>).
    pub phishnet: Option<String>,
}

impl Keys {
    /// Keys from a profile, with the `SETLISTFM_API_KEY` and
    /// `PHISHNET_API_KEY` environment variables winning.
    pub fn from_profile(p: Option<&crate::profile::Profile>) -> Keys {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Keys {
            setlistfm: env("SETLISTFM_API_KEY").or_else(|| p.and_then(|p| p.setlistfm_key.clone())),
            phishnet: env("PHISHNET_API_KEY").or_else(|| p.and_then(|p| p.phishnet_key.clone())),
        }
    }

    fn get(&self, k: KeyName) -> Option<&str> {
        match k {
            KeyName::SetlistFm => self.setlistfm.as_deref(),
            KeyName::PhishNet => self.phishnet.as_deref(),
        }
        .filter(|k| !k.trim().is_empty())
    }
}

/// Which of [`Keys`] a source needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyName {
    /// setlist.fm.
    SetlistFm,
    /// phish.net.
    PhishNet,
}

impl KeyName {
    /// Where to get a key.
    pub fn signup_url(self) -> &'static str {
        match self {
            KeyName::SetlistFm => "https://api.setlist.fm",
            KeyName::PhishNet => "https://api.phish.net/keys",
        }
    }
}

/// How a source is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// setlist.fm's API.
    SetlistFm,
    /// A Songfish fan site's open API (elgoose.net, allthings.umphreys.com,
    /// kglw.net ...) at `<site>/api/v2`.
    Songfish,
    /// phish.net's API (Songfish's older sibling; needs a key).
    PhishNet,
    /// A fan site with no API, read from its show pages ([`pages`]).
    Page,
}

/// One setlist site.
#[derive(Clone, Debug)]
pub struct Source {
    /// Short name for the command line: `setlistfm`, `phishnet`, `elgoose`.
    pub id: &'static str,
    /// As people know it: "phish.net".
    pub name: &'static str,
    /// The site, e.g. `https://elgoose.net`.
    pub site: &'static str,
    /// Artists it covers; empty means any artist.
    pub artists: &'static [&'static str],
    /// The host names its show links use.
    pub hosts: &'static [&'static str],
    /// How it's read.
    pub kind: Kind,
    /// The API key it needs, if any.
    pub key: Option<KeyName>,
}

/// Every built-in source. Band and fan sites come before setlist.fm, which
/// covers everyone and is tried last.
pub fn sources() -> &'static [Source] {
    const fn songfish(
        id: &'static str,
        name: &'static str,
        site: &'static str,
        artists: &'static [&'static str],
        hosts: &'static [&'static str],
    ) -> Source {
        Source { id, name, site, artists, hosts, kind: Kind::Songfish, key: None }
    }
    const fn page(
        id: &'static str,
        name: &'static str,
        site: &'static str,
        artists: &'static [&'static str],
        hosts: &'static [&'static str],
    ) -> Source {
        Source { id, name, site, artists, hosts, kind: Kind::Page, key: None }
    }
    static SOURCES: &[Source] = &[
        Source {
            id: "phishnet",
            name: "phish.net",
            site: "https://phish.net",
            artists: &["Phish", "Trey Anastasio", "Trey Anastasio Band", "TAB", "Mike Gordon", "Page McConnell"],
            hosts: &["phish.net", "www.phish.net"],
            kind: Kind::PhishNet,
            key: Some(KeyName::PhishNet),
        },
        songfish("elgoose", "El Goose", "https://elgoose.net", &["Goose"], &["elgoose.net", "www.elgoose.net"]),
        songfish(
            "umphreys",
            "All Things Umphrey's",
            "https://allthings.umphreys.com",
            &["Umphrey's McGee", "Umphreys McGee", "UM"],
            &["allthings.umphreys.com"],
        ),
        songfish(
            "kglw",
            "KGLW.net",
            "https://kglw.net",
            &["King Gizzard & The Lizard Wizard", "King Gizzard and the Lizard Wizard", "King Gizzard", "KGLW"],
            &["kglw.net", "www.kglw.net"],
        ),
        songfish(
            "neighbortunes",
            "Neighbortunes",
            "https://neighbortunes.net",
            &["Neighbor"],
            &["neighbortunes.net", "www.neighbortunes.net"],
        ),
        songfish(
            "stoopidheads",
            "Stoopidheads",
            "https://stoopidheads.com",
            &["Slightly Stoopid"],
            &["stoopidheads.com", "www.stoopidheads.com"],
        ),
        page(
            "jerrybase",
            "JerryBase",
            "https://jerrybase.com",
            &[
                "Grateful Dead",
                "Jerry Garcia Band",
                "JGB",
                "Jerry Garcia",
                "Jerry Garcia and Merl Saunders",
                "Jerry Garcia and Friends",
                "Legion of Mary",
                "Reconstruction",
                "Old and In the Way",
                "Jerry Garcia Acoustic Band",
                "Jerry Garcia and David Grisman",
                "Jerry Garcia and John Kahn",
                "New Riders of the Purple Sage",
            ],
            &["jerrybase.com", "www.jerrybase.com"],
        ),
        page(
            "setlistsnet",
            "setlists.net",
            "https://www.setlists.net",
            &["Grateful Dead"],
            &["setlists.net", "www.setlists.net"],
        ),
        page(
            "deadandco",
            "Dead & Company DB",
            "http://www.deadandcodb.com",
            &["Dead & Company", "Dead and Company", "Dead & Co"],
            &["deadandcodb.com", "www.deadandcodb.com"],
        ),
        page(
            "dmb",
            "davematthewsband.com",
            "https://davematthewsband.com",
            &["Dave Matthews Band", "DMB", "Dave Matthews & Tim Reynolds", "Dave Matthews", "Dave & Tim"],
            &["davematthewsband.com", "www.davematthewsband.com"],
        ),
        page(
            "livefootsteps",
            "LiveFootsteps",
            "https://livefootsteps.org",
            &["Pearl Jam", "Eddie Vedder"],
            &["livefootsteps.org", "www.livefootsteps.org"],
        ),
        page(
            "cure",
            "cure-concerts.de",
            "https://www.cure-concerts.de",
            &["The Cure"],
            &["cure-concerts.de", "www.cure-concerts.de"],
        ),
        page(
            "billybase",
            "BillyBase",
            "https://billybase.net",
            &["Billy Strings"],
            &["billybase.net", "www.billybase.net"],
        ),
        Source {
            id: "setlistfm",
            name: "setlist.fm",
            site: "https://www.setlist.fm",
            artists: &[],
            hosts: &["setlist.fm", "www.setlist.fm"],
            kind: Kind::SetlistFm,
            key: Some(KeyName::SetlistFm),
        },
    ];
    SOURCES
}

/// A source by its [`Source::id`] (or its name, any case).
pub fn source(id: &str) -> Option<&'static Source> {
    sources().iter().find(|s| s.id.eq_ignore_ascii_case(id) || s.name.eq_ignore_ascii_case(id))
}

/// Whether the site named `name` (a [`Source`]'s id or name) is a band's
/// own or fan site, rather than setlist.fm, which covers every band: its
/// show page then doubles as the info file's band site link.
pub fn is_band_site(name: &str) -> bool {
    source(name.trim()).is_some_and(|s| !s.artists.is_empty())
}

/// Letters and digits only, lower case, `&` read as "and": for comparing band
/// names.
pub(crate) fn norm(s: &str) -> String {
    s.replace('&', "and").to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

impl Source {
    /// Whether this site covers `artist` (sites with no list cover everyone).
    pub fn covers(&self, artist: &str) -> bool {
        let a = norm(artist);
        let a = a.strip_prefix("the").filter(|r| !r.is_empty()).unwrap_or(&a);
        self.artists.is_empty()
            || self.artists.iter().any(|x| {
                let x = norm(x);
                x == a || x.strip_prefix("the") == Some(a)
            })
    }

    /// Whether `url` is one of this site's pages.
    pub fn handles_url(&self, url: &str) -> bool {
        fetch::host(url).is_some_and(|h| self.hosts.iter().any(|x| x.eq_ignore_ascii_case(&h)))
    }

    /// Look up a show on this site, without the cache.
    pub fn find(&self, keys: &Keys, artist: &str, date: ShowDate) -> Result<Vec<Setlist>> {
        let mut v = match self.kind {
            Kind::SetlistFm => crate::online::fetch_setlist(self.need_key(keys)?, artist, date)?,
            Kind::Songfish | Kind::PhishNet => songfish::fetch_date(self, keys, date)?,
            Kind::Page => pages::find(self, date)?,
        };
        // Sites list side projects and guests on the same date too: put the
        // artist asked for first.
        v.sort_by_key(|s| norm(&s.artist) != norm(artist));
        Ok(v)
    }

    /// Read one of this site's show links, without the cache.
    pub fn read_url(&self, keys: &Keys, url: &str) -> Result<Vec<Setlist>> {
        match self.kind {
            Kind::SetlistFm => {
                let id = crate::online::setlistfm_id(url)
                    .ok_or_else(|| Error::msg("that setlist.fm link isn't a setlist page"))?;
                crate::online::fetch_setlist_by_id(self.need_key(keys)?, &id)
            }
            Kind::Page => pages::read_url(self, url),
            Kind::Songfish | Kind::PhishNet => {
                let date = date_in_text(url).ok_or_else(|| {
                    Error::msg(format!("can't see a show date in that {} link; look the show up by date", self.name))
                })?;
                let slug = url.split(['?', '#']).next().unwrap_or(url).rsplit('/').next().unwrap_or("");
                let mut v = songfish::fetch_date(self, keys, date)?;
                // Several shows on one date: the link names the right one.
                if let Some(i) = v.iter().position(|s| s.url.ends_with(slug) && !slug.is_empty()) {
                    v.swap(0, i);
                }
                Ok(v)
            }
        }
    }

    fn need_key<'k>(&self, keys: &'k Keys) -> Result<&'k str> {
        let k = self.key.expect("only keyed sources ask");
        keys.get(k).ok_or_else(|| {
            Error::msg(format!(
                "{} needs your own free API key: get one at {} and save it in your profile",
                self.name,
                k.signup_url()
            ))
        })
    }

    /// Whether the source can be used with these keys.
    pub fn usable(&self, keys: &Keys) -> bool {
        self.key.map_or(true, |k| keys.get(k).is_some())
    }
}

/// What a lookup tried, for showing the user.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// One line per source tried or skipped.
    pub lines: Vec<String>,
}

impl Report {
    /// The lines without control characters: they can quote what a site sent.
    fn without_controls(mut self) -> Report {
        for l in &mut self.lines {
            *l = crate::online::without_controls(l);
        }
        self
    }
}

/// How to look a setlist up.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// API keys.
    pub keys: Keys,
    /// Only this source ([`Source::id`]); otherwise every source covering the
    /// artist, fan sites first.
    pub only: Option<String>,
    /// Ask the sites again even when a saved copy exists.
    pub refresh: bool,
    /// Don't save or use saved copies (tests).
    pub no_cache: bool,
}

/// How long a source's saved answers are used: setlist.fm's terms allow
/// caching only for short periods; other sites' copies are kept.
fn max_age(s: &Source) -> Option<std::time::Duration> {
    (s.id == "setlistfm").then_some(cache::SETLISTFM_MAX_AGE)
}

/// Find a show's setlist: the saved copy if there is one, otherwise each
/// source that covers the artist in turn until one has it. Control
/// characters (terminal escapes) in what the sites sent are removed.
pub fn lookup(opts: &Options, artist: &str, date: ShowDate) -> Result<(Option<Setlist>, Report)> {
    let (s, report) = lookup_raw(opts, artist, date)?;
    Ok((s.map(Setlist::without_controls), report.without_controls()))
}

fn lookup_raw(opts: &Options, artist: &str, date: ShowDate) -> Result<(Option<Setlist>, Report)> {
    let mut report = Report::default();
    let candidates: Vec<&Source> = match &opts.only {
        Some(id) => vec![source(id).ok_or_else(|| Error::msg(format!("no setlist source called {id:?}")))?],
        None => sources().iter().filter(|s| s.covers(artist)).collect(),
    };
    for s in candidates {
        let key = cache::lookup_key(s.id, artist, date);
        if !opts.no_cache && !opts.refresh {
            if let Some(v) = cache::load_fresh(&key, max_age(s)) {
                if let Some(first) = v.into_iter().next() {
                    report.lines.push(format!("{}: using the copy saved on this computer", s.name));
                    return Ok((Some(first), report));
                }
            }
        }
        if !s.usable(&opts.keys) {
            let k = s.key.unwrap();
            report.lines.push(format!("{}: skipped (no API key; get a free one at {})", s.name, k.signup_url()));
            continue;
        }
        match s.find(&opts.keys, artist, date) {
            Ok(v) if !v.is_empty() => {
                if !opts.no_cache {
                    if let Err(e) = cache::save(&key, &v) {
                        report.lines.push(format!("note: couldn't save a copy: {e}"));
                    }
                }
                report.lines.push(format!("{}: found {}", s.name, v[0].url));
                return Ok((v.into_iter().next(), report));
            }
            Ok(_) => report.lines.push(format!("{}: nothing for {artist} on {date}", s.name)),
            Err(e) => report.lines.push(format!("{}: {e}", s.name)),
        }
    }
    Ok((None, report))
}

/// Read a setlist from a link: a known site's show page through its API, any
/// other page with the generic reader. Saved copies are used first, and a
/// page that no longer answers is looked for in the Wayback Machine.
/// Control characters (terminal escapes) in the page are removed.
pub fn from_url(opts: &Options, url: &str) -> Result<(Setlist, Report)> {
    let (s, report) = from_url_raw(opts, url)?;
    Ok((s.without_controls(), report.without_controls()))
}

fn from_url_raw(opts: &Options, url: &str) -> Result<(Setlist, Report)> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(Error::msg("a setlist link starts with http:// or https://"));
    }
    let mut report = Report::default();
    let key = cache::url_key(url);
    let site = sources().iter().find(|s| s.handles_url(url));
    if !opts.no_cache && !opts.refresh {
        if let Some(s) = cache::load_fresh(&key, site.and_then(max_age)).and_then(|v| v.into_iter().next()) {
            report.lines.push("using the copy saved on this computer".into());
            return Ok((s, report));
        }
    }
    let found = match site {
        Some(s) => {
            report.lines.push(match s.kind {
                Kind::Page => format!("reading {}'s show page", s.name),
                _ => format!("reading it through the {} API", s.name),
            });
            s.read_url(&opts.keys, url)?
        }
        None => {
            let page = fetch::page(url)?;
            if let Some(w) = &page.wayback {
                report.lines.push(format!("the site didn't answer; using the Wayback Machine copy {w}"));
            }
            let s =
                generic::parse(&page.text, url).ok_or_else(|| Error::msg("couldn't find a setlist on that page"))?;
            report.lines.push(format!("read {} songs from the page; check them before use", s.song_count()));
            vec![s]
        }
    };
    let Some(first) = found.into_iter().next() else {
        return Err(Error::msg("no setlist found for that link"));
    };
    if !opts.no_cache {
        if let Err(e) = cache::save(&key, std::slice::from_ref(&first)) {
            report.lines.push(format!("note: couldn't save a copy: {e}"));
        }
    }
    Ok((first, report))
}

pub(crate) const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Words of `text` split where `sep` says, with their byte offsets.
fn tokens(text: &str, sep: impl Fn(char) -> bool) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        let is_sep = i == text.len() || sep(c);
        match (start, is_sep) {
            (None, false) => start = Some(i),
            (Some(s), true) => {
                out.push((s, &text[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// The first date written in text or a link: `1997-11-22`, `11/22/1997`,
/// `november-22-1997`, `November 22, 1997`, `22 November 1997`, `Nov 22 1997`.
pub fn date_in_text(text: &str) -> Option<ShowDate> {
    let lower = text.to_lowercase();
    let mut best: Option<(usize, ShowDate)> = None;
    let mut take = |pos: usize, d: ShowDate| {
        if best.map_or(true, |(p, _)| pos < p) {
            best = Some((pos, d));
        }
    };
    // Written months.
    let words = tokens(&lower, |c| !c.is_alphanumeric() && c != '.');
    let month = |w: &str| {
        let w = w.trim_end_matches('.');
        if w.len() < 3 {
            return None;
        }
        MONTHS.iter().position(|m| *m == w || (w.len() == 3 && m.starts_with(w)) || (w == "sept" && *m == "september"))
    };
    let day = |w: &str| {
        let w = w.trim_end_matches('.');
        let w = ["st", "nd", "rd", "th"].iter().find_map(|x| w.strip_suffix(x)).unwrap_or(w);
        w.parse::<u8>().ok().filter(|n| (1..=31).contains(n) && w.len() <= 2)
    };
    let year = |w: &str| w.parse::<u16>().ok().filter(|y| w.len() == 4 && (1900..=2100).contains(y));
    for (i, &(pos, w)) in words.iter().enumerate() {
        let Some(m) = month(w) else { continue };
        let m = m as u8 + 1;
        let at = |j: usize| words.get(j).map(|t| t.1);
        if let (Some(d), Some(y)) = (at(i + 1).and_then(day), at(i + 2).and_then(year)) {
            take(pos, ShowDate { year: y, month: m, day: d });
        }
        if let (Some((dpos, d)), Some(y)) =
            (i.checked_sub(1).and_then(|j| day(words[j].1).map(|d| (words[j].0, d))), at(i + 1).and_then(year))
        {
            take(dpos, ShowDate { year: y, month: m, day: d });
        }
    }
    // Numeric dates: only whole ones (yyyy-mm-dd or m/d/yy), so stray
    // numbers aren't read as dates.
    for (pos, tok) in tokens(text, |c| !(c.is_ascii_digit() || matches!(c, '-' | '/' | '.'))) {
        let tok = tok.trim_matches(['-', '/', '.']);
        let parts: Vec<&str> = tok.split(['-', '/', '.']).collect();
        let iso = parts.len() == 3 && parts[0].len() == 4 && parts[1].len() <= 2 && parts[2].len() <= 2;
        let us = parts.len() == 3
            && tok.contains('/')
            && parts[0].len() <= 2
            && parts[1].len() <= 2
            && matches!(parts[2].len(), 2 | 4);
        if iso || us {
            if let Some(d) = ShowDate::parse(tok).filter(|d| d.month > 0 && d.day > 0) {
                take(pos, d);
            }
        }
    }
    best.map(|(_, d)| d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_links_and_text() {
        let d = |s| date_in_text(s).map(|d| d.long());
        assert_eq!(
            d("https://phish.net/setlists/phish-november-22-1997-hersheypark-arena-hershey-pa-usa.html").as_deref(),
            Some("1997-11-22")
        );
        assert_eq!(d("umphreys-mcgee-october-10-2026-the-pabst-theater.html").as_deref(), Some("2026-10-10"));
        assert_eq!(d("Saturday, May 8, 1977 Barton Hall").as_deref(), Some("1977-05-08"));
        assert_eq!(d("8 May 1977").as_deref(), Some("1977-05-08"));
        assert_eq!(d("Sept. 3, 1988").as_deref(), Some("1988-09-03"));
        assert_eq!(d("show 1977-05-08 ok").as_deref(), Some("1977-05-08"));
        assert_eq!(d("on 5/8/77 in Ithaca").as_deref(), Some("1977-05-08"));
        assert_eq!(d("https://www.cure-concerts.de/concerts/1985-12-05.php").as_deref(), Some("1985-12-05"));
        assert_eq!(d("Track 12 of 20, 1990 songs"), None);
        assert_eq!(d("Mayday 12 1990"), None);
    }

    #[test]
    fn sources_cover_their_bands() {
        let s = source("umphreys").unwrap();
        assert!(s.covers("Umphrey's McGee"));
        assert!(!s.covers("Phish"));
        assert!(source("kglw").unwrap().covers("King Gizzard & the Lizard Wizard"));
        assert!(source("setlistfm").unwrap().covers("Anyone At All"));
        assert!(source("phishnet").unwrap().covers("phish"));
        assert!(source("phish.net").is_some());
        assert!(source("elgoose").unwrap().handles_url("https://elgoose.net/setlists/goose-december-31-2023.html"));
        assert!(!source("elgoose").unwrap().handles_url("https://notelgoose.net/x"));
        assert!(source("jerrybase").unwrap().covers("Jerry Garcia Band"));
        assert!(source("dmb").unwrap().covers("Dave Matthews Band"));
        assert!(source("cure").unwrap().covers("Cure"));
        assert!(source("livefootsteps").unwrap().handles_url("https://livefootsteps.org/setlist/?show_id=1148"));
        // JerryBase is asked before setlists.net for the Dead.
        let dead: Vec<&str> = sources().iter().filter(|s| s.covers("Grateful Dead")).map(|s| s.id).collect();
        assert_eq!(dead, ["jerrybase", "setlistsnet", "setlistfm"]);
        // Fan sites are tried before setlist.fm.
        assert_eq!(sources().last().unwrap().id, "setlistfm");
    }

    #[test]
    fn missing_key_is_skipped_not_fatal() {
        let opts = Options { no_cache: true, only: None, ..Default::default() };
        // Phish: phish.net and setlist.fm both need keys; nothing is asked.
        let (found, report) = lookup(&opts, "Phish", ShowDate::parse("1997-11-22").unwrap()).unwrap();
        assert!(found.is_none());
        assert_eq!(report.lines.len(), 2, "{:?}", report.lines);
        assert!(report.lines.iter().all(|l| l.contains("skipped")));
    }
}
