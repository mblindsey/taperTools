//! Internet lookups: setlists from setlist.fm, and band abbreviations and
//! Live Music Archive membership from archive.org. Parsing is kept apart
//! from fetching so it can be tested offline.
//!
//! Both services are optional: nothing here runs unless the user asks for a
//! lookup, and setlist.fm needs each user's own free API key (TaperBench has
//! none built in). Requests time out after 20 seconds, carry a TaperBench user
//! agent and send nothing about the user beyond the search itself.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::naming::ShowDate;

/// The product name in TaperBench's user agent (what `robots.txt` rules name).
pub(crate) const USER_AGENT_PRODUCT: &str = "TaperBench";

const USER_AGENT: &str =
    concat!("TaperBench/", env!("CARGO_PKG_VERSION"), " (+https://github.com/mblindsey/taperbench)");

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .user_agent(USER_AGENT)
        .build()
        .into()
}

pub(crate) fn net_err(what: &str, e: impl std::fmt::Display) -> Error {
    Error::msg(format!("{what}: {e}"))
}

pub(crate) fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------- setlist.fm

/// A show's setlist, from setlist.fm or another [setlist
/// source](crate::setlists).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setlist {
    /// The site it came from, as its users know it ("setlist.fm",
    /// "phish.net"); named in the info file as attribution.
    #[serde(default)]
    pub source: String,
    /// The artist as the site names it.
    pub artist: String,
    /// Show date.
    #[serde(with = "date_text")]
    pub date: ShowDate,
    /// Venue name.
    pub venue: Option<String>,
    /// "Ithaca, NY" or "Amsterdam, Netherlands".
    pub city: Option<String>,
    /// Tour name, if setlist.fm has one.
    pub tour: Option<String>,
    /// The sets in order (encores included).
    pub sets: Vec<Set>,
    /// Notes about the show.
    pub info: Option<String>,
    /// The setlist's page, which the sites ask for as attribution.
    pub url: String,
    /// Read from an arbitrary web page by the generic reader: worth checking
    /// before use.
    #[serde(default)]
    pub guessed: bool,
}

/// Dates are kept as `1977-05-08` text in saved setlists.
mod date_text {
    use crate::naming::ShowDate;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(d: &ShowDate, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&d.long())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<ShowDate, D::Error> {
        let s = String::deserialize(d)?;
        ShowDate::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("bad date {s:?}")))
    }
}

/// One set of a show (a set, or an encore).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Set {
    /// "Set 1", "Set 2", "Encore", or the set's own name.
    pub name: String,
    /// The songs in order.
    pub songs: Vec<Song>,
}

/// One song in a set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    /// Song title.
    pub name: String,
    /// Song continues into the next one (written "->" by tapers).
    pub segue: bool,
    /// Original artist, when the song is a cover.
    pub cover_of: Option<String>,
    /// Guest performer.
    pub guest: Option<String>,
    /// Other notes ("acoustic", "with tease of ...").
    pub info: Option<String>,
}

/// `s` without control characters other than line breaks and tabs. Text
/// from web pages and APIs can carry terminal escape sequences (ESC, BEL,
/// C1 codes), which `taper setlist` would otherwise print as they are.
pub(crate) fn without_controls(s: &str) -> String {
    s.chars().filter(|&c| !c.is_control() || c == '\n' || c == '\t').collect()
}

impl Setlist {
    /// The setlist with every control character removed from its text (see
    /// [`without_controls`]); setlists from the network go through this.
    pub fn without_controls(mut self) -> Setlist {
        let clean = |s: &mut String| *s = without_controls(s);
        let clean_opt = |s: &mut Option<String>| {
            if let Some(s) = s {
                *s = without_controls(s);
            }
        };
        clean(&mut self.source);
        clean(&mut self.artist);
        clean_opt(&mut self.venue);
        clean_opt(&mut self.city);
        clean_opt(&mut self.tour);
        clean_opt(&mut self.info);
        clean(&mut self.url);
        for set in &mut self.sets {
            clean(&mut set.name);
            for song in &mut set.songs {
                clean(&mut song.name);
                clean_opt(&mut song.cover_of);
                clean_opt(&mut song.guest);
                clean_opt(&mut song.info);
            }
        }
        self
    }

    /// Songs in all sets.
    pub fn song_count(&self) -> usize {
        self.sets.iter().map(|s| s.songs.len()).sum()
    }

    /// All songs in order, across sets.
    pub fn songs(&self) -> impl Iterator<Item = &Song> {
        self.sets.iter().flat_map(|s| s.songs.iter())
    }
}

#[derive(Deserialize)]
struct FmResponse {
    #[serde(default)]
    setlist: Vec<FmSetlist>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FmSetlist {
    event_date: String,
    artist: FmNamed,
    venue: Option<FmVenue>,
    tour: Option<FmNamed>,
    #[serde(default)]
    sets: FmSets,
    info: Option<String>,
    url: String,
}

#[derive(Deserialize)]
struct FmNamed {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FmVenue {
    name: Option<String>,
    city: Option<FmCity>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FmCity {
    name: Option<String>,
    state_code: Option<String>,
    country: Option<FmCountry>,
}

#[derive(Deserialize)]
struct FmCountry {
    code: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize, Default)]
struct FmSets {
    #[serde(default)]
    set: Vec<FmSet>,
}

#[derive(Deserialize)]
struct FmSet {
    name: Option<String>,
    encore: Option<u32>,
    #[serde(default)]
    song: Vec<FmSong>,
}

#[derive(Deserialize)]
struct FmSong {
    #[serde(default)]
    name: String,
    #[serde(default)]
    tape: bool,
    cover: Option<FmNamed>,
    with: Option<FmNamed>,
    info: Option<String>,
}

/// Parse a setlist.fm `search/setlists` JSON answer.
pub fn parse_setlists(json: &str) -> Result<Vec<Setlist>> {
    let r: FmResponse = serde_json::from_str(json).map_err(|e| net_err("setlist.fm answer", e))?;
    let mut out = Vec::new();
    for s in r.setlist {
        // setlist.fm writes dates dd-MM-yyyy.
        let parts: Vec<&str> = s.event_date.split('-').collect();
        let Some(date) =
            (parts.len() == 3).then(|| ShowDate::parse(&format!("{}-{}-{}", parts[2], parts[1], parts[0]))).flatten()
        else {
            continue;
        };
        let city = s.venue.as_ref().and_then(|v| v.city.as_ref()).map(|c| {
            let name = c.name.clone().unwrap_or_default();
            let region = match (&c.state_code, &c.country) {
                (Some(st), Some(FmCountry { code: Some(cc), .. })) if cc == "US" || cc == "CA" => st.clone(),
                (_, Some(FmCountry { name: Some(n), .. })) => n.clone(),
                (Some(st), _) => st.clone(),
                _ => String::new(),
            };
            if region.is_empty() {
                name
            } else {
                format!("{name}, {region}")
            }
        });
        let mut sets = Vec::new();
        let mut set_no = 0;
        for set in s.sets.set {
            let name = match (set.name.filter(|n| !n.trim().is_empty()), set.encore) {
                (Some(n), _) => n,
                (None, Some(e)) if e > 1 => format!("Encore {e}"),
                (None, Some(_)) => "Encore".into(),
                (None, None) => {
                    set_no += 1;
                    format!("Set {set_no}")
                }
            };
            let songs: Vec<Song> = set
                .song
                .into_iter()
                // Tape (pre-show music) entries aren't part of the performance.
                .filter(|so| !so.tape && !so.name.trim().is_empty())
                .map(|so| {
                    let segue = so.info.as_deref().is_some_and(|i| i.trim_start().starts_with('>'));
                    Song {
                        name: so.name.trim().to_string(),
                        segue,
                        cover_of: so.cover.map(|c| c.name),
                        guest: so.with.map(|w| w.name),
                        info: so.info.filter(|i| !i.trim().is_empty() && !i.trim_start().starts_with('>')),
                    }
                })
                .collect();
            if !songs.is_empty() {
                sets.push(Set { name, songs });
            }
        }
        out.push(Setlist {
            source: "setlist.fm".into(),
            artist: s.artist.name,
            date,
            venue: s.venue.and_then(|v| v.name),
            city,
            tour: s.tour.map(|t| t.name),
            sets,
            info: s.info,
            url: s.url,
            guessed: false,
        });
    }
    Ok(out)
}

/// Look up a show on setlist.fm with your own API key.
pub fn fetch_setlist(api_key: &str, artist: &str, date: ShowDate) -> Result<Vec<Setlist>> {
    let url = format!(
        "https://api.setlist.fm/rest/1.0/search/setlists?artistName={}&date={:02}-{:02}-{:04}&p=1",
        percent_encode(artist),
        date.day,
        date.month,
        date.year
    );
    let mut resp = agent()
        .get(&url)
        .header("x-api-key", api_key)
        .header("Accept", "application/json")
        .config()
        .http_status_as_error(false)
        // The key goes to setlist.fm only: a redirect elsewhere is an error
        // (ureq would carry the header along).
        .max_redirects(0)
        .build()
        .call()
        .map_err(|e| net_err("setlist.fm", e))?;
    match resp.status().as_u16() {
        200 => {}
        404 => return Ok(Vec::new()),
        401 | 403 => return Err(Error::msg("setlist.fm refused the API key (check it at https://api.setlist.fm)")),
        429 => return Err(Error::msg("setlist.fm rate limit reached; try again in a moment")),
        s => return Err(Error::msg(format!("setlist.fm answered HTTP {s}"))),
    }
    let text = resp.body_mut().read_to_string().map_err(|e| net_err("setlist.fm", e))?;
    let mut v = parse_setlists(&text)?;
    // The search is fuzzy on the artist; prefer exact name matches.
    v.sort_by_key(|s| !s.artist.eq_ignore_ascii_case(artist));
    Ok(v)
}

/// The setlist.fm id at the end of a setlist page's address
/// (`.../barton-hall-cornell-university-ithaca-ny-6bd6ca72.html` gives
/// `6bd6ca72`).
pub fn setlistfm_id(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    if !path.contains("setlist.fm/setlist/") {
        return None;
    }
    let last = path.rsplit('/').next()?.strip_suffix(".html")?;
    let id = last.rsplit('-').next()?;
    (!id.is_empty() && id.len() <= 16 && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| id.to_string())
}

/// Fetch one setlist.fm setlist by its id (see [`setlistfm_id`]).
pub fn fetch_setlist_by_id(api_key: &str, id: &str) -> Result<Vec<Setlist>> {
    let url = format!("https://api.setlist.fm/rest/1.0/setlist/{}", percent_encode(id));
    let mut resp = agent()
        .get(&url)
        .header("x-api-key", api_key)
        .header("Accept", "application/json")
        .config()
        .http_status_as_error(false)
        // The key goes to setlist.fm only: a redirect elsewhere is an error
        // (ureq would carry the header along).
        .max_redirects(0)
        .build()
        .call()
        .map_err(|e| net_err("setlist.fm", e))?;
    match resp.status().as_u16() {
        200 => {}
        404 => return Ok(Vec::new()),
        401 | 403 => return Err(Error::msg("setlist.fm refused the API key (check it at https://api.setlist.fm)")),
        429 => return Err(Error::msg("setlist.fm rate limit reached; try again in a moment")),
        s => return Err(Error::msg(format!("setlist.fm answered HTTP {s}"))),
    }
    let text = resp.body_mut().read_to_string().map_err(|e| net_err("setlist.fm", e))?;
    // A single setlist: wrap it so the search answer's parser reads it.
    parse_setlists(&format!("{{\"setlist\":[{text}]}}"))
}

// ---------------------------------------------------------------- archive.org

#[derive(Deserialize)]
struct IaSearch {
    response: IaResponse,
}

#[derive(Deserialize)]
struct IaResponse {
    #[serde(default)]
    docs: Vec<IaDoc>,
}

#[derive(Deserialize)]
struct IaDoc {
    identifier: String,
    title: Option<serde_json::Value>,
    rights: Option<serde_json::Value>,
}

fn ia_search(query: &str, fields: &[&str], rows: u32) -> Result<String> {
    archive_get(&ia_search_url(query, fields, rows), |a, url| a.get(url).call())
}

/// archive.org's advanced search link for `query`, returning `fields`: each
/// field name is encoded on its own, so no name can break the link.
fn ia_search_url(query: &str, fields: &[&str], rows: u32) -> String {
    let fl: String = fields.iter().map(|f| format!("&fl[]={}", percent_encode(f))).collect();
    format!("https://archive.org/advancedsearch.php?q={}{fl}&rows={rows}&output=json", percent_encode(query))
}

/// The longest archive.org may ask us to wait before we give up and say so.
const LONGEST_WAIT: u64 = 120;

/// How long archive.org asks us to wait: its `Retry-After` header in
/// seconds (an HTTP date, or none, counts as 30).
pub(crate) fn retry_after(resp: &ureq::http::Response<ureq::Body>) -> u64 {
    resp.headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(30)
}

/// GET from archive.org, honoring its "slow down" answers (429 and 503,
/// with `Retry-After`) as its guidelines for automated clients ask: wait as
/// long as it says, up to two minutes, and try again twice. `send` makes the
/// request (so callers can add headers). Returns the body of a 200 answer.
pub(crate) fn archive_get(
    url: &str,
    send: impl Fn(&ureq::Agent, &str) -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .user_agent(USER_AGENT)
        .http_status_as_error(false)
        // Keys may be in the request: never follow archive.org elsewhere.
        .max_redirects(0)
        .build()
        .into();
    for attempt in 0.. {
        let mut resp = send(&agent, url).map_err(|e| net_err("archive.org", e))?;
        match resp.status().as_u16() {
            200 => return resp.body_mut().read_to_string().map_err(|e| net_err("archive.org", e)),
            429 | 503 => {
                let wait = retry_after(&resp);
                if attempt >= 2 || wait > LONGEST_WAIT {
                    return Err(Error::msg(format!(
                        "archive.org is busy and asks us to wait {}: try again then",
                        if wait >= 120 { format!("{} minutes", wait.div_ceil(60)) } else { format!("{wait} seconds") }
                    )));
                }
                std::thread::sleep(std::time::Duration::from_secs(wait));
            }
            s => return Err(Error::msg(format!("archive.org answered HTTP {s}"))),
        }
    }
    unreachable!()
}

/// A band collection's policy notes (its `rights`) as archive.org has them
/// now, from the Metadata API: archive.org's search index, which
/// [`lookup_lma_band`] searches, can be hours or days behind.
pub fn collection_rights(collection: &str) -> Result<String> {
    if !is_ia_identifier(collection) {
        return Err(Error::msg(format!("{collection:?} isn't an archive.org identifier")));
    }
    let json = archive_get(&format!("https://archive.org/metadata/{collection}/metadata"), |a, url| a.get(url).call())?;
    rights_from_metadata(&json)
}

/// The `rights` in a partial Metadata API answer (`{"result": {...}}`).
fn rights_from_metadata(json: &str) -> Result<String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| net_err("archive.org answer", e))?;
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        return Err(Error::msg(format!("archive.org: {e}")));
    }
    let r = &v["result"]["rights"];
    let text = match r {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    Ok(without_controls(&text))
}

/// Whether two sets of policy notes say the same (spacing aside).
pub fn same_rights(a: &str, b: &str) -> bool {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    words(a) == words(b)
}

fn is_ia_identifier(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A recording of a show already on archive.org.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    pub identifier: String,
    /// Its source chain, as its page gives it.
    pub source: String,
    pub taper: String,
}

/// Recordings of the band's show on `date` already on archive.org: in the
/// band's LMA collection when `collection` is given, else in the Taper's
/// Section or anywhere in Community Audio (on its way there with the
/// subject `taperssection`, or uploaded without it, which the LMA's admins
/// may still move). The LMA's curators remove duplicates of a recording.
pub fn recordings_of(collection: Option<&str>, band: &str, date: ShowDate) -> Result<Vec<Recording>> {
    let q = match collection {
        Some(c) => {
            if !is_ia_identifier(c) {
                return Err(Error::msg(format!("{c:?} isn't an archive.org identifier")));
            }
            format!("collection:{c} AND date:{}", date.long())
        }
        None => {
            let phrase: String = band.chars().filter(|c| !matches!(c, '"' | '\\')).collect();
            format!(
                "(collection:taperssection OR subject:taperssection OR collection:opensource_audio) AND date:{} AND \
                 creator:(\"{phrase}\")",
                date.long()
            )
        }
    };
    parse_recordings(&ia_search(&q, &["identifier", "source", "taper"], 50)?)
}

fn parse_recordings(json: &str) -> Result<Vec<Recording>> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| net_err("archive.org answer", e))?;
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => without_controls(s),
        serde_json::Value::Array(a) => {
            without_controls(&a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("; "))
        }
        _ => String::new(),
    };
    Ok(v["response"]["docs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|d| {
            let id = d["identifier"].as_str()?;
            is_ia_identifier(id).then(|| Recording {
                identifier: id.to_string(),
                source: text(&d["source"]),
                taper: text(&d["taper"]),
            })
        })
        .collect())
}

/// Live Music Archive collections: each one's identifier, title and
/// rights (the band's permission and policy notes, control characters
/// removed; empty when it has none).
pub fn parse_collections(json: &str) -> Result<Vec<(String, String, String)>> {
    let r: IaSearch = serde_json::from_str(json).map_err(|e| net_err("archive.org answer", e))?;
    let text = |v: Option<serde_json::Value>, all: bool| match v {
        Some(serde_json::Value::String(s)) => s,
        Some(serde_json::Value::Array(a)) => {
            let parts = a.iter().filter_map(|v| v.as_str());
            if all {
                parts.collect::<Vec<_>>().join("\n")
            } else {
                parts.take(1).collect()
            }
        }
        _ => String::new(),
    };
    Ok(r.response
        .docs
        .into_iter()
        .map(|d| (d.identifier, text(d.title, false), without_controls(&text(d.rights, true))))
        .collect())
}

/// The most common abbreviation among a collection's item identifiers
/// (`gd1977-05-08.sbd...` gives `gd`).
pub fn abbreviation_from_identifiers(json: &str) -> Result<Option<String>> {
    let r: IaSearch = serde_json::from_str(json).map_err(|e| net_err("archive.org answer", e))?;
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    for d in r.response.docs {
        if let Some((n, _)) = crate::naming::parse(&d.identifier) {
            *counts.entry(n.abbr).or_default() += 1;
        }
    }
    Ok(counts.into_iter().max_by_key(|(_, c)| *c).map(|(a, _)| a))
}

/// What the Live Music Archive knows about a band.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LmaBand {
    /// Collection identifier (needed when uploading).
    pub collection: String,
    /// The collection's title (the band name as the archive writes it).
    pub title: String,
    /// The abbreviation most of its items start with.
    pub abbreviation: Option<String>,
    /// The band's permission and policy notes, from the collection's
    /// `rights` (the "Rights" section of its page): see
    /// [`crate::upload::policy`].
    pub rights: String,
}

/// Find a band in the Live Music Archive. `None` means the band has no LMA
/// collection, so its shows can't be uploaded there.
pub fn lookup_lma_band(band: &str) -> Result<Option<LmaBand>> {
    // The band name goes inside a quoted phrase of archive.org's search
    // language; quotes and backslashes are dropped so the name can't end the
    // phrase early and change the query.
    let phrase: String = band.chars().filter(|c| !matches!(c, '"' | '\\')).collect();
    let q = format!("mediatype:collection AND collection:etree AND title:(\"{phrase}\")");
    let found = parse_collections(&ia_search(&q, &["identifier", "title", "rights"], 10)?)?;
    let norm = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let Some((collection, title, rights)) =
        found.iter().find(|(_, t, _)| norm(t) == norm(band)).or(found.first()).cloned()
    else {
        return Ok(None);
    };
    // The identifier comes from archive.org's answer and goes unquoted into
    // the next query: only accept identifier characters.
    if collection.is_empty() || !collection.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err(Error::msg(format!("archive.org returned an odd collection identifier {collection:?}")));
    }
    let items = ia_search(&format!("collection:{collection} AND mediatype:etree"), &["identifier"], 50)?;
    // The notes as they are now: the search index can lag behind.
    let rights = collection_rights(&collection).unwrap_or(rights);
    Ok(Some(LmaBand { collection, title, abbreviation: abbreviation_from_identifiers(&items)?, rights }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_links_encode_each_field() {
        assert_eq!(
            ia_search_url("collection:x AND y", &["identifier", "title"], 10),
            "https://archive.org/advancedsearch.php?q=collection%3Ax%20AND%20y&fl[]=identifier&fl[]=title&rows=10\
             &output=json"
        );
        assert!(ia_search_url("q", &["a&b c[]"], 1).contains("&fl[]=a%26b%20c%5B%5D&rows=1"));
    }

    const FM: &str = r#"{"type":"setlists","itemsPerPage":20,"page":1,"total":1,"setlist":[{
      "id":"1","eventDate":"08-05-1977","url":"https://www.setlist.fm/setlist/grateful-dead/1977/barton-hall.html",
      "artist":{"mbid":"x","name":"Grateful Dead"},
      "venue":{"id":"v","name":"Barton Hall, Cornell University","city":{"id":"c","name":"Ithaca","state":"New York","stateCode":"NY","country":{"code":"US","name":"United States"}}},
      "tour":{"name":"Spring 1977"},
      "sets":{"set":[
        {"song":[{"name":"Tuning","tape":true},{"name":"New Minglewood Blues"},{"name":"Scarlet Begonias","info":"> "},{"name":"Fire on the Mountain"}]},
        {"song":[{"name":"Estimated Prophet"},{"name":"Not Fade Away","cover":{"name":"Buddy Holly"}}]},
        {"encore":1,"song":[{"name":"One More Saturday Night"}]}
      ]}}]}"#;

    #[test]
    fn parses_setlist_fm() {
        let v = parse_setlists(FM).unwrap();
        assert_eq!(v.len(), 1);
        let s = &v[0];
        assert_eq!(s.date.long(), "1977-05-08");
        assert_eq!(s.city.as_deref(), Some("Ithaca, NY"));
        assert_eq!(s.venue.as_deref(), Some("Barton Hall, Cornell University"));
        assert_eq!(s.sets.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Set 1", "Set 2", "Encore"]);
        assert_eq!(s.song_count(), 6, "the tape entry is dropped");
        assert!(s.sets[0].songs[1].segue);
        assert_eq!(s.sets[1].songs[1].cover_of.as_deref(), Some("Buddy Holly"));
        assert!(parse_setlists(r#"{"code":404,"status":"Not Found"}"#).unwrap().is_empty());
    }

    #[test]
    fn setlists_lose_terminal_escapes() {
        let json = FM
            .replace("Fire on the Mountain", "Fire\\u001b]52;c;ZXZpbA==\\u0007 on the\\u009b Mountain")
            .replace("Spring 1977", "Spring\\u001b[2J 1977");
        let s = parse_setlists(&json).unwrap().remove(0);
        assert!(s.sets[0].songs[2].name.contains('\u{1b}'), "the test has escapes to remove");
        let s = s.without_controls();
        assert_eq!(s.sets[0].songs[2].name, "Fire]52;c;ZXZpbA== on the Mountain");
        assert_eq!(s.tour.as_deref(), Some("Spring[2J 1977"));
        assert_eq!(without_controls("line one\nline\ttwo\r"), "line one\nline\ttwo");
    }

    #[test]
    fn reads_live_policy_notes_and_recordings() {
        let r =
            rights_from_metadata(r#"{"result":{"identifier":"HollowPines","rights":"Limited Flag: NoSBD\u001b[2J"}}"#);
        assert_eq!(r.unwrap(), "Limited Flag: NoSBD[2J");
        let r = rights_from_metadata(r#"{"result":{"rights":["one","two"]}}"#).unwrap();
        assert_eq!(r, "one\ntwo");
        assert!(rights_from_metadata(r#"{"error":"no such item"}"#).is_err());
        assert!(same_rights("NoSBD  please\n", "NoSBD please"));
        assert!(!same_rights("NoSBD", "NoSBD / LimShows"));
        let recs = parse_recordings(
            r#"{"response":{"docs":[
                {"identifier":"hp2024-09-20.aud.rivers.flac16","source":"Schoeps > F6","taper":"Ann Rivers"},
                {"identifier":"hp2024-09-20.sbd.flac16","source":["SBD","DAT"]},
                {"identifier":"bad id"}]}}"#,
        )
        .unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].taper, "Ann Rivers");
        assert_eq!(recs[1].source, "SBD; DAT");
        assert_eq!(recs[1].taper, "");
    }

    #[test]
    fn abbreviation_from_lma_items() {
        let json = r#"{"responseHeader":{},"response":{"numFound":4,"start":0,"docs":[
            {"identifier":"gd1977-05-08.sbd.hicks.4982.sbeok.shnf"},
            {"identifier":"gd77-05-09.aud.unknown.88888.flac16"},
            {"identifier":"gratefuldead_vault"},
            {"identifier":"gd1972-08-27.sbd.miller.flac24"}]}}"#;
        assert_eq!(abbreviation_from_identifiers(json).unwrap().as_deref(), Some("gd"));
        let cols = parse_collections(
            r#"{"response":{"docs":[{"identifier":"GratefulDead","title":"Grateful Dead","rights":"NoSBD\u001b[2J ok"},{"identifier":"x","title":["A","B"],"rights":["one","two"]}]}}"#,
        )
        .unwrap();
        assert_eq!(
            cols,
            [
                ("GratefulDead".into(), "Grateful Dead".into(), "NoSBD[2J ok".into()),
                ("x".into(), "A".into(), "one\ntwo".into())
            ]
        );
    }

    #[test]
    fn encodes_queries() {
        assert_eq!(percent_encode("Gov't Mule & Friends"), "Gov%27t%20Mule%20%26%20Friends");
    }
}
