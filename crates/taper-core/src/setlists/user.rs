//! Setlist sources the user adds: fan sites TaperBench doesn't know, kept in
//! a plain text file (`setlist-sources.txt`) in a folder the user picks, so
//! it can be edited in TaperBench or in any text editor, and backed up or
//! shared like any other file.
//!
//! The file is INI-style: each source is a `[Name]` line followed by
//! `key = value` lines, and `#` starts a comment.
//!
//! ```text
//! [Everyday Companion]
//! artists = Widespread Panic
//! site = https://www.everydaycompanion.com
//! kind = link
//! show page = https://www.everydaycompanion.com/setlists/{yyyy}{mm}{dd}a.asp
//! robots.txt = respect
//! enabled = yes
//! notes = "a" is the day's first show
//! ```
//!
//! Kinds:
//! - `link` (the usual): TaperBench doesn't read the site. **Search in
//!   your browser** opens the **show page** (or **search page**) for the
//!   show ([`super::browser_links`]), and the user copies the setlist in
//!   ([`super::pasted`]), or pastes the show's link for the
//!   [generic reader](super::generic) to try. No parser per site, so
//!   nothing breaks when a site changes.
//! - `songfish`: a Songfish site's API at `<site>/api/v2`, the same one El
//!   Goose and KGLW.net share, looked up like a built-in site when the
//!   site's `robots.txt` allows it.
//!
//! Links take `{yyyy}`, `{yy}`, `{mm}`, `{dd}`, `{m}`, `{d}`, `{date}`
//! (`1997-03-11`), `{artist}` (as typed, percent-encoded) and
//! `{artist-slug}` (`widespread-panic`).
//!
//! A `[Built-in sources turned off]` section lists the ids of built-in
//! sources (`taper setlist --sources`) not to ask, one per line.
//!
//! Until the user has a file, TaperBench uses its [starter file](STARTER):
//! the sites found when this feature was made, with the ones whose
//! `robots.txt` asks programs to stay away left as links and their
//! automatic settings commented out, saying why.
//!
//! Songfish sources are asked before the built-in ones for the artists they
//! cover; ones with no artists are asked after the band sites, just before
//! setlist.fm. With `robots.txt = ignore` a pasted link's page is read, and
//! a Songfish source's API used, even where the site's `robots.txt` asks
//! programs not to: that's the user's choice, and following the site's
//! terms is then up to them. Sites behind a bot check and the etree tracker
//! and database ([`super::fetch::BROWSER_ONLY`]) are never read either way.
//!
//! Comments are kept when TaperBench writes the file: the comment lines
//! before a source stay with it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{fetch, generic, norm, songfish, Setlist};
use crate::error::{Error, IoContext, Result};
use crate::naming::ShowDate;

/// The sources file's name, in the folder the user picks.
pub const FILE_NAME: &str = "setlist-sources.txt";

/// The file TaperBench starts with, until the user saves their own.
pub const STARTER: &str = include_str!("setlist-sources.txt");

/// The heading of the section listing built-in sources turned off.
pub const TURNED_OFF_HEADING: &str = "Built-in sources turned off";

/// How a user's source is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UserKind {
    /// Looked up by hand: the show or search page opens in a browser.
    #[default]
    Link,
    /// A Songfish site's open API at `<site>/api/v2`.
    Songfish,
}

impl UserKind {
    /// Every kind, for pickers.
    pub const ALL: [UserKind; 2] = [UserKind::Link, UserKind::Songfish];

    /// As written in the file.
    pub fn label(self) -> &'static str {
        match self {
            UserKind::Link => "link",
            UserKind::Songfish => "songfish",
        }
    }

    fn parse(s: &str) -> Option<UserKind> {
        let s: String = s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        match s.as_str() {
            "songfish" | "songfishapi" | "api" => Some(UserKind::Songfish),
            "link" | "links" | "linkonly" | "showpage" | "page" | "manual" | "search" => Some(UserKind::Link),
            _ => None,
        }
    }
}

/// One source the user added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserSource {
    /// As shown and credited in the info file: "Everyday Companion".
    pub name: String,
    /// The site, e.g. `https://www.everydaycompanion.com`. Links to its
    /// host are read as this source's.
    pub site: String,
    /// Artists it covers; empty means any artist.
    pub artists: Vec<String>,
    /// How it's read.
    pub kind: UserKind,
    /// The show's page, with blanks for the date and artist.
    pub show_page: String,
    /// A page to open in a browser to find a show by hand.
    pub search_page: String,
    /// Read pages only where the site's `robots.txt` allows.
    pub respect_robots: bool,
    /// Asked in lookups.
    pub enabled: bool,
    /// Anything the user wants to say about it.
    pub notes: String,
    /// The comment (and blank) lines just before its `[Name]` line, kept
    /// as they are.
    pub comments: Vec<String>,
    /// Lines in its section TaperBench doesn't read (unknown keys, comments
    /// among its lines), kept as they are.
    pub extra: Vec<String>,
}

impl Default for UserSource {
    fn default() -> Self {
        UserSource {
            name: String::new(),
            site: String::new(),
            artists: Vec::new(),
            kind: UserKind::default(),
            show_page: String::new(),
            search_page: String::new(),
            respect_robots: true,
            enabled: true,
            notes: String::new(),
            comments: Vec::new(),
            extra: Vec::new(),
        }
    }
}

/// The sources file, read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourcesFile {
    /// The user's sources, in the order they're asked.
    pub sources: Vec<UserSource>,
    /// Ids of built-in sources not to ask.
    pub turned_off: Vec<String>,
    /// Lines that couldn't be read, for showing the user.
    pub problems: Vec<String>,
    /// The comments before the first section.
    pub header: Vec<String>,
    /// The comment lines just before the turned-off section.
    pub turned_off_comments: Vec<String>,
    /// Comment lines after the last section.
    pub trailing: Vec<String>,
}

impl UserSource {
    /// A short id for the command line and the cache: `user-` and the
    /// name's letters and digits.
    pub fn id(&self) -> String {
        let s: String = self
            .name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        format!("user-{s}")
    }

    /// Whether this source covers `artist` (no artists: everyone).
    pub fn covers(&self, artist: &str) -> bool {
        covers(self.artists.iter().map(String::as_str), artist)
    }

    /// The site without a trailing `/`.
    pub(crate) fn site(&self) -> &str {
        self.site.trim().trim_end_matches('/')
    }

    /// The artist to credit when a page doesn't name one.
    fn first_artist(&self, asked: &str) -> String {
        if asked.trim().is_empty() {
            self.artists.first().cloned().unwrap_or_default()
        } else {
            asked.trim().to_string()
        }
    }

    /// Whether `url` is one of this source's pages: the site's host, or
    /// the show page's.
    pub fn handles_url(&self, url: &str) -> bool {
        let Some(h) = fetch::host(url) else { return false };
        let bare = |x: &str| x.strip_prefix("www.").unwrap_or(x).to_string();
        [self.site.as_str(), self.show_page.as_str()]
            .iter()
            .filter_map(|s| fetch::host(s.trim()))
            .any(|s| bare(&s) == bare(&h))
    }

    /// What's wrong with this source, if anything, in words.
    pub fn check(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("needs a name".into());
        }
        let link = |s: &str| s.starts_with("http://") || s.starts_with("https://");
        let any = [&self.show_page, &self.search_page, &self.site].iter().any(|s| link(s.trim()));
        match self.kind {
            UserKind::Songfish if !link(self.site.trim()) => {
                Some("a Songfish site needs its address (https://...)".into())
            }
            UserKind::Link if !any => Some("needs a show page, search page or site address (https://...)".into()),
            _ if !self.show_page.trim().is_empty() && !link(self.show_page.trim()) => {
                Some("the show page should start with https:// or http://".into())
            }
            _ => None,
        }
    }

    /// The page to open for a show: the show page when there's a date to
    /// fill in, else the search page, else the site.
    pub fn open_link(&self, artist: &str, date: Option<ShowDate>) -> Option<String> {
        let link = |s: &str| s.starts_with("http://") || s.starts_with("https://");
        // A link with date blanks needs a date.
        let ready = |t: &str| {
            link(t)
                && (date.is_some()
                    || !["{date}", "{yyyy}", "{yy}", "{mm}", "{dd}", "{m}", "{d}"].iter().any(|b| t.contains(b)))
        };
        let t = [self.show_page.trim(), self.search_page.trim(), self.site.trim()].into_iter().find(|t| ready(t))?;
        Some(fill(t, artist, date))
    }

    /// Look a show up on this source, without the cache: Songfish sites
    /// only; a link source says where to look instead.
    pub fn find(&self, artist: &str, date: ShowDate) -> Result<Vec<Setlist>> {
        if let Some(p) = self.check() {
            return Err(Error::msg(p));
        }
        match self.kind {
            UserKind::Songfish => {
                songfish::fetch_site(&self.name, self.site(), &self.first_artist(artist), date, self.respect_robots)
            }
            UserKind::Link => Err(Error::msg(format!(
                "{} is looked up by hand: open {} and copy the setlist, or paste the show's link",
                self.name,
                self.open_link(artist, Some(date)).unwrap_or_else(|| "the site".into())
            ))),
        }
    }

    /// Read one of this source's show links, without the cache.
    pub fn read_url(&self, url: &str) -> Result<Vec<Setlist>> {
        if self.kind == UserKind::Songfish && !self.site().is_empty() {
            let date = super::date_in_text(url).ok_or_else(|| {
                Error::msg(format!("can't see a show date in that {} link; look the show up by date", self.name))
            })?;
            let slug = url.split(['?', '#']).next().unwrap_or(url).rsplit('/').next().unwrap_or("");
            let mut v =
                songfish::fetch_site(&self.name, self.site(), &self.first_artist(""), date, self.respect_robots)?;
            if let Some(i) = v.iter().position(|s| s.url.ends_with(slug) && !slug.is_empty()) {
                v.swap(0, i);
            }
            return Ok(v);
        }
        let page = fetch::page_robots(url, self.respect_robots)?;
        let found = self.read_page(&page.text, url, "", super::date_in_text(url));
        found.map(|s| vec![s]).ok_or_else(|| Error::msg(format!("couldn't find a setlist on that {} page", self.name)))
    }

    /// The generic reader's guess at a page, credited to this source.
    fn read_page(&self, html: &str, url: &str, artist: &str, date: Option<ShowDate>) -> Option<Setlist> {
        let mut s = generic::parse(html, url)?;
        s.source = self.name.trim().to_string();
        // The artist asked for, or the page's own guess, or the first the
        // source lists.
        if !artist.trim().is_empty() || s.artist.trim().is_empty() {
            s.artist = self.first_artist(artist);
        }
        if let Some(d) = date {
            // The page is the show's own: its date wins over one read from
            // the page's text (which may be another show's, in a menu).
            s.date = d;
        }
        Some(s)
    }
}

/// Whether a list of artists covers `artist` (an empty list: everyone).
/// Case, punctuation, `&`/`and` and a leading "The" don't matter. A band
/// whose name has a comma ("Earth, Wind & Fire") comes out of a
/// comma-separated list in pieces: the pieces, side by side, match it too.
pub(crate) fn covers<'a>(list: impl Iterator<Item = &'a str>, artist: &str) -> bool {
    let a = norm(artist);
    let a = a.strip_prefix("the").filter(|r| !r.is_empty()).unwrap_or(&a).to_string();
    let list: Vec<String> = list.map(norm).collect();
    let is = |x: &str| x == a || x.strip_prefix("the") == Some(a.as_str());
    list.is_empty() || (0..list.len()).any(|i| (i..list.len()).any(|j| is(&list[i..=j].concat())))
}

/// Fill a link's blanks for a show.
pub fn fill(template: &str, artist: &str, date: Option<ShowDate>) -> String {
    let mut s = template.to_string();
    let slug: String = artist
        .to_lowercase()
        .replace('&', "and")
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '.'))
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    s = s.replace("{artist-slug}", &slug).replace("{artist}", &crate::online::percent_encode(artist.trim()));
    if let Some(d) = date {
        s = s
            .replace("{date}", &d.long())
            .replace("{yyyy}", &format!("{:04}", d.year))
            .replace("{yy}", &format!("{:02}", d.year % 100))
            .replace("{mm}", &format!("{:02}", d.month))
            .replace("{dd}", &format!("{:02}", d.day))
            .replace("{m}", &d.month.to_string())
            .replace("{d}", &d.day.to_string());
    }
    s
}

fn yes(v: &str) -> Option<bool> {
    match v.trim().to_lowercase().as_str() {
        "yes" | "y" | "true" | "on" | "1" => Some(true),
        "no" | "n" | "false" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// Read a sources file. Anything that can't be read is noted in
/// [`SourcesFile::problems`] (with its line number) and kept in the
/// source's [`extra`](UserSource::extra) lines, so nothing typed is lost
/// when TaperBench saves.
pub fn parse(text: &str) -> SourcesFile {
    let mut out = SourcesFile::default();
    // Which section we're in (the header is everything before the first).
    enum At {
        Top,
        Source,
        Off,
    }
    let mut at = At::Top;
    // Comment and blank lines waiting for the next section.
    let mut pending: Vec<String> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim_end();
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            match at {
                At::Top => out.header.push(line.to_string()),
                _ => pending.push(line.to_string()),
            }
            continue;
        }
        if let Some(name) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            let name = name.trim();
            // Comments right under a source's last line (no blank line
            // between) are that source's; the rest, after a blank line,
            // belong to this one. Blank lines around them are spacing.
            let attached = pending.iter().take_while(|l| !l.trim().is_empty()).count();
            let mine: Vec<String> = pending.drain(..attached).collect();
            match (&at, out.sources.last_mut()) {
                (At::Source, Some(prev)) => prev.extra.extend(mine),
                (At::Off, _) => out.turned_off.extend(mine.into_iter().map(|l| format!("\0{l}"))),
                _ => pending.splice(0..0, mine).for_each(drop),
            }
            while pending.first().is_some_and(|l| l.trim().is_empty()) {
                pending.remove(0);
            }
            while pending.last().is_some_and(|l| l.trim().is_empty()) {
                pending.pop();
            }
            let comments = std::mem::take(&mut pending);
            if name.eq_ignore_ascii_case(TURNED_OFF_HEADING) {
                at = At::Off;
                out.turned_off_comments = comments;
            } else {
                at = At::Source;
                out.sources.push(UserSource { name: name.to_string(), comments, ..Default::default() });
            }
            continue;
        }
        match at {
            At::Top => {
                out.problems.push(format!("line {}: {t:?} comes before any [Site name] line", n + 1));
                out.header.push(format!("# {t}"));
            }
            At::Off => {
                // Comments among the list stay where they are.
                out.turned_off.extend(pending.drain(..).filter(|l| !l.trim().is_empty()).map(|l| format!("\0{l}")));
                let id = t.trim_start_matches(['-', '*']).trim().trim_matches('`').trim();
                if !id.is_empty() {
                    out.turned_off.push(id.to_string());
                }
            }
            At::Source => {
                let s = out.sources.last_mut().expect("a source came first");
                // Comments among a source's lines stay with it.
                s.extra.extend(pending.drain(..).filter(|l| !l.trim().is_empty()));
                let Some((k, v)) = t.split_once('=').or_else(|| t.split_once(':')) else {
                    out.problems.push(format!("line {}: {t:?} isn't \"key = value\" (in [{}])", n + 1, s.name));
                    s.extra.push(format!("# {t}"));
                    continue;
                };
                let key: String = k.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
                let v = v.trim();
                let mut bad = |what: &str| {
                    out.problems.push(format!("line {}: {what} {v:?} (in [{}])", n + 1, s.name));
                };
                match key.as_str() {
                    "artists" | "artist" | "bands" | "band" => {
                        s.artists =
                            v.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect()
                    }
                    "site" | "website" | "url" => s.site = v.to_string(),
                    "kind" | "type" => match UserKind::parse(v) {
                        Some(k) => s.kind = k,
                        None => bad("kind should be link or songfish, not"),
                    },
                    "showpage" | "showlink" => s.show_page = v.to_string(),
                    "searchpage" | "search" => s.search_page = v.to_string(),
                    "robotstxt" | "robots" => match v.to_lowercase().as_str() {
                        "respect" | "obey" | "follow" | "yes" => s.respect_robots = true,
                        "ignore" | "no" => s.respect_robots = false,
                        _ => bad("robots.txt should be respect or ignore, not"),
                    },
                    "enabled" | "on" | "use" => match yes(v) {
                        Some(b) => s.enabled = b,
                        None => bad("enabled should be yes or no, not"),
                    },
                    "notes" | "note" => {
                        if !s.notes.is_empty() {
                            s.notes.push(' ');
                        }
                        s.notes.push_str(v);
                    }
                    _ => s.extra.push(line.trim().to_string()),
                }
            }
        }
    }
    // Comments right under the last section's lines are its own.
    let attached = pending.iter().take_while(|l| !l.trim().is_empty()).count();
    let mine: Vec<String> = pending.drain(..attached).collect();
    match (&at, out.sources.last_mut()) {
        (At::Source, Some(prev)) => prev.extra.extend(mine),
        (At::Off, _) => out.turned_off.extend(mine.into_iter().map(|l| format!("\0{l}"))),
        _ => pending.splice(0..0, mine).for_each(drop),
    }
    while pending.first().is_some_and(|l| l.trim().is_empty()) {
        pending.remove(0);
    }
    while pending.last().is_some_and(|l| l.trim().is_empty()) {
        pending.pop();
    }
    out.trailing = pending;
    while out.header.last().is_some_and(|l| l.trim().is_empty()) {
        out.header.pop();
    }
    for s in &out.sources {
        if let Some(p) = s.check() {
            out.problems.push(format!("[{}] {p}", s.name));
        }
    }
    out
}

impl SourcesFile {
    /// The ids of the built-in sources turned off (comments left out).
    pub fn turned_off_ids(&self) -> impl Iterator<Item = &str> {
        self.turned_off.iter().filter(|t| !t.starts_with('\0')).map(|t| t.trim())
    }

    /// Whether the built-in source `id` is turned off.
    pub fn is_turned_off(&self, id: &str) -> bool {
        self.turned_off_ids().any(|t| t.eq_ignore_ascii_case(id))
    }

    /// Turn a built-in source off or back on.
    pub fn set_turned_off(&mut self, id: &str, off: bool) {
        if off && !self.is_turned_off(id) {
            self.turned_off.push(id.to_string());
        } else if !off {
            self.turned_off.retain(|t| t.starts_with('\0') || !t.trim().eq_ignore_ascii_case(id));
        }
    }
}

/// Write a sources file: the header comments (the starter file's, for a new
/// one), each source with its comments, then the built-ins turned off.
pub fn to_text(f: &SourcesFile) -> String {
    let mut out = String::new();
    let header: Vec<&str> = if f.header.iter().all(|l| l.trim().is_empty()) {
        STARTER.lines().take_while(|l| !l.trim_start().starts_with('[')).collect()
    } else {
        f.header.iter().map(String::as_str).collect()
    };
    let mut header: Vec<&str> = header;
    while header.last().is_some_and(|l| l.trim().is_empty()) {
        header.pop();
    }
    for l in header {
        out.push_str(l);
        out.push('\n');
    }
    let kv = |out: &mut String, k: &str, v: &str| out.push_str(&format!("{k} = {}\n", one_line(v)));
    for s in &f.sources {
        out.push('\n');
        for c in &s.comments {
            out.push_str(c);
            out.push('\n');
        }
        out.push_str(&format!("[{}]\n", one_line(&s.name).replace(['[', ']'], "")));
        if !s.artists.is_empty() {
            kv(&mut out, "artists", &s.artists.join(", "));
        }
        if !s.site.trim().is_empty() {
            kv(&mut out, "site", &s.site);
        }
        kv(&mut out, "kind", s.kind.label());
        if !s.show_page.trim().is_empty() {
            kv(&mut out, "show page", &s.show_page);
        }
        if !s.search_page.trim().is_empty() {
            kv(&mut out, "search page", &s.search_page);
        }
        if !s.respect_robots {
            kv(&mut out, "robots.txt", "ignore");
        }
        if !s.enabled {
            kv(&mut out, "enabled", "no");
        }
        if !s.notes.trim().is_empty() {
            kv(&mut out, "notes", &s.notes);
        }
        for l in &s.extra {
            out.push_str(l);
            out.push('\n');
        }
    }
    out.push('\n');
    for c in &f.turned_off_comments {
        out.push_str(c);
        out.push('\n');
    }
    out.push_str(&format!("[{TURNED_OFF_HEADING}]\n"));
    for t in &f.turned_off {
        match t.strip_prefix('\0') {
            Some(c) => out.push_str(c),
            None => out.push_str(&one_line(t)),
        }
        out.push('\n');
    }
    if !f.trailing.is_empty() {
        out.push('\n');
        for l in &f.trailing {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// A value on one line (a typed line break would start a new key).
fn one_line(s: &str) -> String {
    s.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Where the choice of folder is kept, in TaperBench's settings folder.
fn setting_path() -> Result<PathBuf> {
    Ok(crate::profile::config_dir()?.join("setlist-sources.toml"))
}

#[derive(Default, Serialize, Deserialize)]
struct Setting {
    folder: Option<PathBuf>,
}

/// The folder the sources file is in: the one the user picked, otherwise
/// TaperBench's settings folder.
pub fn folder() -> Result<PathBuf> {
    let picked = std::fs::read_to_string(setting_path()?)
        .ok()
        .and_then(|t| toml::from_str::<Setting>(&t).ok())
        .and_then(|s| s.folder)
        .filter(|f| !f.as_os_str().is_empty());
    match picked {
        Some(f) => Ok(f),
        None => crate::profile::config_dir(),
    }
}

/// Keep the sources file in `dir` from now on (`None`: back to the settings
/// folder). The file itself isn't moved or copied: pick a folder that has
/// one, or save to start one there.
pub fn set_folder(dir: Option<&Path>) -> Result<()> {
    let path = setting_path()?;
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    let text = toml::to_string(&Setting { folder: dir.map(Path::to_path_buf) })
        .map_err(|e| Error::msg(format!("couldn't save the folder: {e}")))?;
    crate::util::write_file_replacing(&path, text.as_bytes())
}

/// The sources file's path.
pub fn path() -> Result<PathBuf> {
    Ok(folder()?.join(FILE_NAME))
}

/// The sources file's text: the user's, or the [starter file](STARTER)
/// when they have none yet.
pub fn load_text() -> String {
    match path() {
        Ok(p) if p.exists() => std::fs::read(&p).map(|b| decode(&b)).unwrap_or_default(),
        _ => STARTER.to_string(),
    }
}

/// The sources file's text from its bytes, whatever editor saved it: UTF-8
/// (with or without a byte-order mark), UTF-16 with a byte-order mark
/// (Notepad's "Unicode"), or else Windows-1252, which older Windows editors
/// save as "ANSI". Nothing typed is lost, and TaperBench saves it back as
/// UTF-8.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return decode(rest);
    }
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return utf16(rest, u16::from_be_bytes);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| windows_1252(b)).collect(),
    }
}

/// A Windows-1252 byte as a character: Latin-1, but for the curly quotes,
/// dashes, € and the rest that Windows put at 0x80-0x9F.
fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

/// Read the sources file (the starter file when there's none yet).
pub fn load() -> SourcesFile {
    parse(&load_text())
}

/// Write `text` as the sources file, creating its folder. It's written to
/// a temporary file first and then moved into place, so a crash or a full
/// disk can't leave the user's file half written.
pub fn save_text(text: &str) -> Result<PathBuf> {
    let p = path()?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).at(d)?;
    }
    crate::util::write_file_replacing(&p, text.as_bytes())?;
    Ok(p)
}

/// Write the sources as the sources file.
pub fn save(f: &SourcesFile) -> Result<PathBuf> {
    save_text(&to_text(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# My own sources
# second header line

[Everyday Companion]
artists = Widespread Panic, Panic
site = https://www.everydaycompanion.com
kind = link
show page = https://www.everydaycompanion.com/setlists/{yyyy}{mm}{dd}a.asp
notes = one page per show

# Songfish, looked up for me.
[Go Set]
artists = Dogs in a Pile
site = https://go-set.net
kind = Songfish
robots.txt = ignore

[Brucebase]
artists = Bruce Springsteen
site = https://brucebase.wikidot.com
search page = https://brucebase.wikidot.com/{yyyy}
enabled = no
colour = blue
# kind = songfish

[Built-in sources turned off]
setlistsnet
# cure
- dmb

# the end
";

    #[test]
    fn reads_the_file() {
        let f = parse(SAMPLE);
        assert_eq!(f.problems, Vec::<String>::new());
        assert_eq!(f.header, ["# My own sources", "# second header line"]);
        assert_eq!(f.sources.len(), 3);
        let ec = &f.sources[0];
        assert_eq!(ec.name, "Everyday Companion");
        assert_eq!(ec.artists, ["Widespread Panic", "Panic"]);
        assert_eq!(ec.kind, UserKind::Link);
        assert!(ec.respect_robots && ec.enabled);
        assert_eq!(ec.notes, "one page per show");
        assert_eq!(ec.id(), "user-everyday-companion");
        assert_eq!(f.sources[1].comments, ["# Songfish, looked up for me."]);
        assert_eq!(f.sources[1].kind, UserKind::Songfish);
        assert!(!f.sources[1].respect_robots);
        assert!(!f.sources[2].enabled);
        assert_eq!(f.sources[2].kind, UserKind::Link, "a commented-out line changes nothing");
        assert_eq!(f.sources[2].extra, ["colour = blue", "# kind = songfish"]);
        assert!(f.sources[2].comments.is_empty());
        assert_eq!(f.turned_off_ids().collect::<Vec<_>>(), ["setlistsnet", "dmb"]);
        assert!(f.is_turned_off("DMB") && !f.is_turned_off("cure"));
        assert_eq!(f.trailing, ["# the end"]);
    }

    #[test]
    fn writes_what_it_reads_comments_and_all() {
        let f = parse(SAMPLE);
        let text = to_text(&f);
        let again = parse(&text);
        assert_eq!(again, f);
        assert_eq!(to_text(&again), text);
        assert!(text.contains("# Songfish, looked up for me.\n[Go Set]\n"), "{text}");
        assert!(text.contains("[Built-in sources turned off]\nsetlistsnet\n# cure\ndmb\n"), "{text}");
        assert!(text.contains("colour = blue\n# kind = songfish\n"), "{text}");
    }

    #[test]
    fn turning_built_ins_off_and_on() {
        let mut f = parse(SAMPLE);
        f.set_turned_off("lma", true);
        f.set_turned_off("setlistsnet", false);
        assert_eq!(f.turned_off_ids().collect::<Vec<_>>(), ["dmb", "lma"]);
        assert!(to_text(&f).contains("# cure\n"));
    }

    #[test]
    fn the_starter_file_reads_cleanly() {
        let f = parse(STARTER);
        assert_eq!(f.problems, Vec::<String>::new());
        assert!(f.sources.len() >= 15, "{}", f.sources.len());
        // Nothing in it is read automatically: every site is a link the
        // user opens, until they choose otherwise.
        assert!(f.sources.iter().all(|s| s.kind == UserKind::Link && s.respect_robots));
        // All on, but the newsreader, which has no page per show.
        let off: Vec<&str> = f.sources.iter().filter(|s| !s.enabled).map(|s| s.name.as_str()).collect();
        assert_eq!(off, ["Usenet newsreader"]);
        assert!(f.sources.iter().all(|s| s.check().is_none()));
        let go = f.sources.iter().find(|s| s.name == "Go Set").unwrap();
        assert!(go.extra.iter().any(|l| l == "# kind = songfish"));
        assert!(f.turned_off.is_empty());
        // Writing it back changes nothing a user would notice.
        assert_eq!(parse(&to_text(&f)), f);
        // A new file written from nothing starts with the starter's notes.
        assert!(to_text(&SourcesFile::default()).starts_with("# TaperBench: my setlist sources"));
    }

    #[test]
    fn problems_are_named() {
        let f = parse("stray\n[A]\nkind = telepathy\nenabled = maybe\nwhat\n[B]\nkind = link\nshow page = x.org/a\n");
        assert_eq!(f.problems.len(), 6, "{:?}", f.problems);
        assert!(f.problems[0].starts_with("line 1:"));
        assert!(f.problems.iter().any(|p| p.starts_with("[B] needs a show page")), "{:?}", f.problems);
    }

    #[test]
    fn fills_links() {
        let d = ShowDate::parse("1997-03-11");
        assert_eq!(
            fill("https://x.org/setlists/{yyyy}{mm}{dd}a.asp?y={yy}&m={m}&d={d}", "", d),
            "https://x.org/setlists/19970311a.asp?y=97&m=3&d=11"
        );
        assert_eq!(
            fill("https://x.org/{artist-slug}/{date}", "Umphrey's McGee", d),
            "https://x.org/umphreys-mcgee/1997-03-11"
        );
        assert_eq!(fill("https://x.org/?q={artist}", "Tea Leaf Green", None), "https://x.org/?q=Tea%20Leaf%20Green");
    }

    #[test]
    fn covers_and_links() {
        let f = parse(SAMPLE);
        let ec = &f.sources[0];
        assert!(ec.covers("widespread panic"));
        assert!(!ec.covers("Phish"));
        assert!(UserSource::default().covers("Anyone"));
        assert!(ec.handles_url("https://everydaycompanion.com/setlists/19970311a.asp"));
        assert!(!ec.handles_url("https://example.com/"));
        assert_eq!(
            f.sources[2].open_link("Bruce Springsteen", ShowDate::parse("1978-09-19")).as_deref(),
            Some("https://brucebase.wikidot.com/1978")
        );
        assert_eq!(
            ec.open_link("", ShowDate::parse("1997-03-11")).as_deref(),
            Some("https://www.everydaycompanion.com/setlists/19970311a.asp")
        );
        // No date yet: the site, not a link with blanks in it.
        assert_eq!(ec.open_link("", None).as_deref(), Some("https://www.everydaycompanion.com"));
    }

    #[test]
    fn band_names_with_commas_are_matched_whole() {
        let f = parse("[EWF]\nartists = Earth, Wind & Fire; Medeski, Martin & Wood\nsite = https://x.org\n");
        let s = &f.sources[0];
        assert!(s.covers("Earth, Wind & Fire"));
        assert!(s.covers("Earth Wind and Fire"));
        assert!(s.covers("Medeski, Martin & Wood"));
        assert!(!s.covers("Fire, Wind & Earth"));
        assert!(!s.covers("Phish"));
    }

    #[test]
    fn files_from_any_editor_are_read() {
        let text = "[Café Tacvba]\nartists = Café Tacvba\nsite = https://x.org\nnotes = “quoted” – dash\n";
        let want = parse(text);
        // UTF-8 with a byte-order mark: its first line is still a section.
        let bom = [b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat();
        assert_eq!(parse(&decode(&bom)), want);
        // Notepad's "Unicode" (UTF-16 little-endian, with a mark).
        let utf16: Vec<u8> =
            [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(parse(&decode(&utf16)), want);
        // Windows "ANSI" (Windows-1252): nothing is lost.
        let ansi: Vec<u8> = text
            .chars()
            .map(|c| match c {
                'é' => 0xE9,
                '“' => 0x93,
                '”' => 0x94,
                '–' => 0x96,
                c => c as u8,
            })
            .collect();
        assert_eq!(parse(&decode(&ansi)), want);
    }

    #[test]
    fn link_sources_say_what_to_do() {
        let f = parse(SAMPLE);
        let e = f.sources[2].find("Bruce Springsteen", ShowDate::parse("1978-09-19").unwrap()).unwrap_err();
        assert!(e.to_string().contains("copy the setlist"), "{e}");
    }

    #[test]
    fn reads_a_pasted_page_as_its_source() {
        let f = parse(SAMPLE);
        let html = "<html><body><h1>03/11/97 Dobson Arena, Vail, CO</h1>
            <p>Set 1: Machine, Little Kin, Radio Child, Conrad</p></body></html>";
        let d = ShowDate::parse("1997-03-11");
        let s = f.sources[0]
            .read_page(html, "https://www.everydaycompanion.com/setlists/19970311a.asp", "Widespread Panic", d)
            .unwrap();
        assert_eq!(s.source, "Everyday Companion");
        assert_eq!(s.artist, "Widespread Panic");
        assert_eq!(s.date, d.unwrap());
        assert!(s.guessed);
        assert_eq!(s.song_count(), 4);
    }
}
