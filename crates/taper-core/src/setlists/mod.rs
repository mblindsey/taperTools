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
//! goes to the generic reader. Every page and API call first checks the
//! site's `robots.txt`, and a bot check stops it ([`fetch`]).
//!
//! Sites that keep programs out are opened in the user's browser instead
//! ([`browser_links`], [`Search::browser`]): the etree tracker's search
//! ([`btetree`]), the user's link sources, and any site a lookup couldn't
//! read. What the user copies there is pasted into the songs box and read
//! by [`pasted`].
//!
//! Users add sites of their own in a plain text file ([`user`]), and can
//! turn built-in ones off there. Built-in sources stay in code: most need a
//! reader that knows the site, and new ones reach everyone with updates.
//!
//! Nothing here runs unless the user asks for a lookup. Sites that need an
//! API key (setlist.fm, phish.net) use the user's own free key.

pub mod archive;
pub mod btetree;
pub mod cache;
pub mod fetch;
pub mod generic;
pub mod pages;
pub mod pasted;
pub mod songfish;
pub mod user;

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
    /// The Live Music Archive's search and metadata APIs ([`archive`]).
    Archive,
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

/// Every built-in source. Band and fan sites come before setlist.fm and the
/// Live Music Archive, which cover everyone and are tried last.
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
        songfish("meltbase", "Melt Base", "https://meltbase.com", &["Melt"], &["meltbase.com", "www.meltbase.com"]),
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
        // Taper track titles, so after setlist.fm's setlists; needs no key.
        Source {
            id: "lma",
            name: archive::NAME,
            site: "https://archive.org/details/etree",
            artists: &[],
            hosts: &["archive.org", "www.archive.org"],
            kind: Kind::Archive,
            key: None,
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
    let name = name.trim();
    source(name).is_some_and(|s| !s.artists.is_empty())
        || (!name.is_empty()
            && user::load().sources.iter().any(|s| s.name.trim().eq_ignore_ascii_case(name) && !s.artists.is_empty()))
}

/// Letters and digits only, lower case, `&` read as "and": for comparing band
/// names.
pub(crate) fn norm(s: &str) -> String {
    s.replace('&', "and").to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

impl Source {
    /// Whether this site covers `artist` (sites with no list cover everyone).
    pub fn covers(&self, artist: &str) -> bool {
        user::covers(self.artists.iter().copied(), artist)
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
            Kind::Archive => archive::find(artist, date)?,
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
            Kind::Archive => archive::read_url(url),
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

    /// The page to open in a browser when the site can't be read
    /// automatically: a Songfish site's year of shows, setlist.fm's search
    /// for the artist, otherwise the site.
    pub fn browse_link(&self, artist: &str, date: ShowDate) -> Option<String> {
        Some(match self.kind {
            Kind::Songfish => format!("{}/setlists/{}", self.site, date.year),
            Kind::PhishNet => format!("https://phish.net/setlists/?year={}", date.year),
            Kind::SetlistFm => user::fill("https://www.setlist.fm/search?query={artist}", artist, Some(date)),
            Kind::Page => self.site.to_string(),
            Kind::Archive => return None,
        })
    }

    /// Whether the source can be used with these keys.
    pub fn usable(&self, keys: &Keys) -> bool {
        self.key.is_none_or(|k| keys.get(k).is_some())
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
    /// The user's own sources ([`user`]). `None` reads the user's sources
    /// file, except with `no_cache` (tests), which then uses none.
    pub user: Option<user::SourcesFile>,
}

impl Options {
    /// The user's sources: as given, or read from their file.
    fn user_sources(&self) -> std::borrow::Cow<'_, user::SourcesFile> {
        match &self.user {
            Some(f) => std::borrow::Cow::Borrowed(f),
            None if self.no_cache => std::borrow::Cow::Owned(user::SourcesFile::default()),
            None => std::borrow::Cow::Owned(user::load()),
        }
    }
}

/// A source to ask: built in, or one of the user's.
enum Candidate<'a> {
    Built(&'static Source),
    User(&'a user::UserSource),
}

/// Which sources to ask for `artist`, in order: the user's Songfish sources
/// for the artist, the built-in band and fan sites, the user's sources for any
/// artist, then setlist.fm. Turned-off and disabled sources are left out.
fn candidates<'a>(opts: &Options, mine: &'a user::SourcesFile, artist: &str) -> Result<Vec<Candidate<'a>>> {
    if let Some(id) = &opts.only {
        let id = id.trim();
        if let Some(u) =
            mine.sources.iter().find(|u| u.id().eq_ignore_ascii_case(id) || u.name.trim().eq_ignore_ascii_case(id))
        {
            return Ok(vec![Candidate::User(u)]);
        }
        return Ok(vec![Candidate::Built(
            source(id).ok_or_else(|| Error::msg(format!("no setlist source called {id:?}")))?,
        )]);
    }
    let off = |s: &Source| mine.is_turned_off(s.id);
    // Link sources aren't read: the app offers to open them instead.
    let usable = |u: &&user::UserSource| u.enabled && u.kind == user::UserKind::Songfish && u.covers(artist);
    let mut out: Vec<Candidate> =
        mine.sources.iter().filter(usable).filter(|u| !u.artists.is_empty()).map(Candidate::User).collect();
    let built: Vec<&'static Source> = sources().iter().filter(|s| s.covers(artist) && !off(s)).collect();
    out.extend(built.iter().filter(|s| !s.artists.is_empty()).map(|s| Candidate::Built(s)));
    out.extend(mine.sources.iter().filter(usable).filter(|u| u.artists.is_empty()).map(Candidate::User));
    out.extend(built.iter().filter(|s| s.artists.is_empty()).map(|s| Candidate::Built(s)));
    Ok(out)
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
    let mine = opts.user_sources();
    for c in candidates(opts, &mine, artist)? {
        if let Asked::Found(v) = ask(opts, &c, artist, date, &mut report) {
            return Ok((v.into_iter().next(), report));
        }
    }
    Ok((None, report))
}

/// What asking one source gave.
enum Asked {
    /// Its shows on the date, the artist asked for first.
    Found(Vec<Setlist>),
    /// Nothing on that date there.
    Nothing,
    /// It wasn't asked (no API key).
    Skipped,
    /// It couldn't be read: down, or it keeps programs out.
    Failed,
}

/// Ask one source (its saved copy first), saying what happened in `report`.
fn ask(opts: &Options, c: &Candidate, artist: &str, date: ShowDate, report: &mut Report) -> Asked {
    let (id, name, age) = match c {
        Candidate::Built(s) => (s.id.to_string(), s.name.to_string(), max_age(s)),
        Candidate::User(u) => (u.id(), u.name.clone(), None),
    };
    let key = cache::lookup_key(&id, artist, date);
    cache::purge_setlistfm();
    if !opts.no_cache && !opts.refresh {
        if let Some(v) = cache::load_fresh(&key, age).filter(|v| !v.is_empty()) {
            report.lines.push(format!("{name}: using the copy saved on this computer"));
            return Asked::Found(v);
        }
    }
    let found = match c {
        Candidate::Built(s) => {
            if !s.usable(&opts.keys) {
                let k = s.key.unwrap();
                report.lines.push(format!("{}: skipped (no API key; get a free one at {})", s.name, k.signup_url()));
                return Asked::Skipped;
            }
            s.find(&opts.keys, artist, date)
        }
        Candidate::User(u) => u.find(artist, date).map(|mut v| {
            v.sort_by_key(|s| norm(&s.artist) != norm(artist));
            v
        }),
    };
    match found {
        Ok(v) if !v.is_empty() => {
            if !opts.no_cache {
                if let Err(e) = cache::save(&key, &v) {
                    report.lines.push(format!("note: couldn't save a copy: {e}"));
                }
            }
            report.lines.push(format!("{name}: found {}", v[0].url));
            Asked::Found(v)
        }
        Ok(_) => {
            report.lines.push(format!("{name}: nothing for {artist} on {date}"));
            Asked::Nothing
        }
        Err(e) => {
            report.lines.push(format!("{name}: {e}"));
            Asked::Failed
        }
    }
}

/// A page to open in the user's browser, for a site TaperBench doesn't
/// (or can't) read itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserLink {
    /// The site, as people know it.
    pub name: String,
    /// The show's page, or the site's search for it.
    pub url: String,
    /// Why it's opened by hand, for a tooltip.
    pub why: String,
}

/// What one search found: a setlist from every site that had the show,
/// and the sites to look at in the browser.
#[derive(Clone, Debug, Default)]
pub struct Search {
    /// One setlist per site that had the show, in the order the sites were
    /// asked (band and fan sites first). Each site's other shows that day
    /// (side projects, guests) are left out.
    pub found: Vec<Setlist>,
    /// Sites that couldn't be read automatically (their `robots.txt` asks
    /// programs not to, or a bot check stopped the lookup), to open in the
    /// browser instead.
    pub browser: Vec<BrowserLink>,
    /// What was tried.
    pub report: Report,
}

/// One search, many sites: ask every source that covers the artist (not
/// only until one has the show), so their setlists can be compared, and
/// list the ones that couldn't be read for the browser. Add
/// [`browser_links`] for the sites that are only ever opened by hand.
pub fn search(opts: &Options, artist: &str, date: ShowDate) -> Result<Search> {
    let mut out = Search::default();
    let mine = opts.user_sources();
    for c in candidates(opts, &mine, artist)? {
        let before = out.report.lines.len();
        match ask(opts, &c, artist, date, &mut out.report) {
            Asked::Found(v) => out.found.extend(v.into_iter().next().map(Setlist::without_controls)),
            Asked::Failed => {
                let why = out.report.lines.get(before).cloned().unwrap_or_default();
                let link = match c {
                    Candidate::Built(s) => s.browse_link(artist, date).map(|u| (s.name.to_string(), u)),
                    Candidate::User(u) => {
                        let site = u.site();
                        (!site.is_empty()).then(|| (u.name.clone(), format!("{site}/setlists/{}", date.year)))
                    }
                };
                if let Some((name, url)) = link {
                    out.browser.push(BrowserLink { name, url, why: crate::online::without_controls(&why) });
                }
            }
            Asked::Nothing | Asked::Skipped => {}
        }
    }
    out.report = out.report.without_controls();
    Ok(out)
}

/// The sites always opened by hand for a show, with no lookup: the etree
/// BitTorrent tracker's search ([`btetree`]), when there's a date, then the
/// user's own link sources for the artist ([`user::UserSource::open_link`]).
/// A user's own entry for the tracker is left out: the built-in search
/// also picks the band.
pub fn browser_links(mine: &user::SourcesFile, artist: &str, date: Option<ShowDate>) -> Vec<BrowserLink> {
    let mut out = Vec::new();
    if artist.trim().is_empty() {
        return out;
    }
    if let Some(d) = date.filter(|d| d.month > 0 && d.day > 0) {
        out.push(BrowserLink {
            name: "bt.etree.org".into(),
            url: btetree::search_url(artist, d),
            why: format!(
                "Searches the etree tracker for torrents dated {}{}, seeded or not. Open the show's torrent and \
                 copy its description into the songs box, then press Read pasted setlist. TaperBench never \
                 reads the tracker itself: its robots.txt asks programs to stay away.",
                btetree::date_words(d),
                if btetree::category(artist).is_some() { format!(" in {artist}") } else { String::new() }
            ),
        });
    }
    for s in mine.sources.iter().filter(|s| s.enabled && s.kind == user::UserKind::Link && s.covers(artist)) {
        if fetch::host(s.site()).is_some_and(|h| h.ends_with("bt.etree.org")) {
            continue;
        }
        if let Some(url) = s.open_link(artist, date) {
            let why = if s.notes.trim().is_empty() { "One of your setlist sources".into() } else { s.notes.clone() };
            out.push(BrowserLink { name: s.name.clone(), url, why });
        }
    }
    out
}

/// The user's source that reads `url`: their Songfish site for its host
/// wins over a built-in one; a link-only source of theirs (which reads the
/// page with the general reader) only where no built-in reads that site, so
/// a setlist.fm link still goes through setlist.fm's API.
fn user_source_for<'a>(
    mine: &'a user::SourcesFile,
    built_in: Option<&Source>,
    url: &str,
) -> Option<&'a user::UserSource> {
    mine.sources
        .iter()
        .find(|u| u.enabled && u.handles_url(url) && (u.kind == user::UserKind::Songfish || built_in.is_none()))
}

/// The date `days` after (or before, when negative) `d`.
pub fn shift_date(d: ShowDate, days: i64) -> Option<ShowDate> {
    if d.month == 0 || d.day == 0 {
        return None;
    }
    // Days since 1970-01-01, and back (Howard Hinnant's civil-date method).
    let (y, m, dd) = (d.year as i64, d.month as i64, d.day as i64);
    let y0 = if m <= 2 { y - 1 } else { y };
    let era = y0.div_euclid(400);
    let yoe = y0 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + dd - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let z = era * 146_097 + doe + days;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Some(ShowDate { year: u16::try_from(year).ok()?, month: month as u8, day: day as u8 })
}

/// When a show can't be found: the nearest show by the same artist up to
/// `days` before or after it (the day before, the day after, two days
/// before ...). Many bands play much the same set night after night, so a
/// nearby show tells a taper what to listen for in their own recording. It
/// is another show's setlist: don't credit it as this one's.
pub fn lookup_nearby(opts: &Options, artist: &str, date: ShowDate, days: u32) -> Result<(Option<Setlist>, Report)> {
    let mut report = Report::default();
    for k in 1..=i64::from(days) {
        for d in [shift_date(date, -k), shift_date(date, k)].into_iter().flatten() {
            let (found, r) = lookup(opts, artist, d)?;
            report.lines.extend(r.lines.into_iter().map(|l| format!("{d}: {l}")));
            if found.is_some() {
                return Ok((found, report));
            }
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
    cache::purge_setlistfm();
    let mine = opts.user_sources();
    let site = sources().iter().find(|s| s.handles_url(url));
    let theirs = user_source_for(&mine, site, url);
    if !opts.no_cache && !opts.refresh {
        let age = if theirs.is_some() { None } else { site.and_then(max_age) };
        if let Some(s) = cache::load_fresh(&key, age).and_then(|v| v.into_iter().next()) {
            report.lines.push("using the copy saved on this computer".into());
            return Ok((s, report));
        }
    }
    let found = match (theirs, site) {
        (Some(u), _) => {
            report.lines.push(format!("reading it as {}'s page (one of your sources)", u.name));
            u.read_url(url)?
        }
        (None, Some(s)) => {
            report.lines.push(match s.kind {
                Kind::Page => format!("reading {}'s show page", s.name),
                _ => format!("reading it through the {} API", s.name),
            });
            s.read_url(&opts.keys, url)?
        }
        (None, None) => {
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
        if best.is_none_or(|(p, _)| pos < p) {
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
    fn dates_shift_across_months_and_years() {
        let d = |s| ShowDate::parse(s).unwrap();
        let f = |s, n| shift_date(d(s), n).unwrap().long();
        assert_eq!(f("1977-05-08", 1), "1977-05-09");
        assert_eq!(f("1977-05-01", -1), "1977-04-30");
        assert_eq!(f("1999-12-31", 1), "2000-01-01");
        assert_eq!(f("2000-03-01", -1), "2000-02-29");
        assert_eq!(f("1900-03-01", -1), "1900-02-28");
        assert_eq!(f("2024-08-17", -3), "2024-08-14");
        assert!(shift_date(ShowDate { year: 1977, month: 0, day: 0 }, 1).is_none());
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
        assert_eq!(dead, ["jerrybase", "setlistsnet", "setlistfm", "lma"]);
        // Fan sites are tried before setlist.fm and the Live Music Archive.
        assert_eq!(sources().last().unwrap().id, "lma");
        assert!(source("lma").unwrap().handles_url("https://archive.org/details/gd77-05-08.sbd.x"));
        assert!(source("meltbase").unwrap().covers("Melt"));
    }

    #[test]
    fn users_sources_come_first_and_can_turn_built_ins_off() {
        let mine = user::parse(
            "[Mine]\nartists = Grateful Dead\nkind = songfish\nsite = https://a.org\n\
             [Anyone]\nkind = songfish\nsite = https://b.org\n\
             [Off]\nartists = Grateful Dead\nkind = songfish\nsite = https://c.org\nenabled = no\n\
             [Just a link]\nartists = Grateful Dead\nsite = https://d.org\n\
             [Built-in sources turned off]\nsetlistsnet\n",
        );
        let opts = Options { no_cache: true, ..Default::default() };
        let names: Vec<String> = candidates(&opts, &mine, "Grateful Dead")
            .unwrap()
            .iter()
            .map(|c| match c {
                Candidate::Built(s) => s.id.to_string(),
                Candidate::User(u) => u.name.clone(),
            })
            .collect();
        assert_eq!(names, ["Mine", "jerrybase", "Anyone", "setlistfm", "lma"]);
        // --source names one of yours by name or id.
        let only = Options { only: Some("user-mine".into()), ..opts };
        assert!(matches!(candidates(&only, &mine, "x").unwrap()[..], [Candidate::User(u)] if u.name == "Mine"));
        // A link-only source says what to do instead of failing the lookup.
        let opts = Options { no_cache: true, user: Some(mine), only: Some("Just a link".into()), ..Default::default() };
        let (_, report) = lookup(&opts, "Grateful Dead", ShowDate::parse("1977-05-08").unwrap()).unwrap();
        assert!(report.lines[0].starts_with("Just a link: Just a link is looked up by hand"), "{:?}", report.lines);
    }

    #[test]
    fn built_in_readers_keep_their_links() {
        // The starter file's setlist.fm entry is a link to open, not a reader:
        // a pasted setlist.fm link still goes through setlist.fm's API.
        let starter = user::parse(user::STARTER);
        let fm = "https://www.setlist.fm/setlist/grateful-dead/1977/barton-hall-ithaca-ny-3bd6b8a4.html";
        let site = sources().iter().find(|s| s.handles_url(fm));
        assert_eq!(site.map(|s| s.id), Some("setlistfm"));
        assert!(user_source_for(&starter, site, fm).is_none());
        // A link source for a site nothing built in reads is credited.
        let ec = "https://www.everydaycompanion.com/setlists/19970311a.asp";
        let site = sources().iter().find(|s| s.handles_url(ec));
        assert_eq!(user_source_for(&starter, site, ec).map(|u| u.name.as_str()), Some("Everyday Companion"));
        // A Songfish source of the user's own wins over the built-in reader.
        let mine = user::parse("[My Goose]\nartists = Goose\nkind = songfish\nsite = https://elgoose.net\n");
        let goose = "https://elgoose.net/setlists/goose-december-31-2023-madison-square-garden.html";
        let site = sources().iter().find(|s| s.handles_url(goose));
        assert!(site.is_some());
        assert_eq!(user_source_for(&mine, site, goose).map(|u| u.name.as_str()), Some("My Goose"));
    }

    #[test]
    fn missing_key_is_skipped_not_fatal() {
        // phish.net and setlist.fm both need keys; without one nothing is
        // asked (each alone, so the test doesn't go online).
        for id in ["phishnet", "setlistfm"] {
            let opts = Options { no_cache: true, only: Some(id.into()), ..Default::default() };
            assert!(opts.user_sources().sources.is_empty());
            let (found, report) = lookup(&opts, "Phish", ShowDate::parse("1997-11-22").unwrap()).unwrap();
            assert!(found.is_none());
            assert_eq!(report.lines.len(), 1, "{:?}", report.lines);
            assert!(report.lines[0].contains("skipped"));
        }
    }
}
