//! The Live Music Archive at archive.org: a show's setlist read from the
//! track titles of its most-downloaded recording in the band's collection.
//!
//! archive.org's search and metadata APIs are documented and have been
//! stable for many years, so this is the one general reader built in
//! alongside the band sites. The titles are the taper's, so they're worth a
//! look: "Tuning" and "Crowd" tracks come along, and set breaks aren't
//! marked.

use serde_json::Value;

use super::{fetch, Set, Setlist, Song};
use crate::error::{Error, Result};
use crate::naming::ShowDate;
use crate::online::percent_encode;

/// The name shown and credited.
pub const NAME: &str = "Live Music Archive";

/// Audio formats an item's original files come in.
const AUDIO: &[&str] =
    &["flac", "24bit flac", "shorten", "wave", "aiff", "monkey's audio", "wavpack", "vbr mp3", "mp3", "ogg vorbis"];

/// Look a show up: the band's collection, its recordings of that date, and
/// the most-downloaded one's tracks.
pub fn find(artist: &str, date: ShowDate) -> Result<Vec<Setlist>> {
    let Some(collection) = collection(artist)? else { return Ok(Vec::new()) };
    let q = format!("collection:{collection} AND mediatype:etree AND date:{}", date.long());
    let url = format!(
        "https://archive.org/advancedsearch.php?q={}&fl[]=identifier&sort[]=downloads+desc&rows=5&output=json",
        percent_encode(&q)
    );
    let ids = identifiers(&fetch::api(&url, &[], NAME)?)?;
    for id in ids.iter().take(3) {
        if let Some(s) = item(id, Some(artist))? {
            return Ok(vec![s]);
        }
    }
    Ok(Vec::new())
}

/// Read a recording's page (`archive.org/details/<identifier>`).
pub fn read_url(url: &str) -> Result<Vec<Setlist>> {
    let id = identifier_in(url).ok_or_else(|| Error::msg("that archive.org link isn't a recording's page"))?;
    item(&id, None)?.map(|s| vec![s]).ok_or_else(|| Error::msg("no track titles on that archive.org recording"))
}

/// The identifier in an `archive.org/details/<identifier>` link.
pub fn identifier_in(url: &str) -> Option<String> {
    let rest = url.split_once("/details/")?.1;
    let id = rest.split(['/', '?', '#']).next()?;
    ok_identifier(id).then(|| id.to_string())
}

/// The band abbreviation a Live Music Archive recording's link starts
/// with (`gd` for `archive.org/details/gd1977-05-08.sbd...`), the etree
/// way tapers name files and folders.
pub fn abbreviation_in(url: &str) -> Option<String> {
    let id = identifier_in(url)?;
    let (show, _) = crate::naming::parse(&id)?;
    let a = show.abbr.trim().to_lowercase();
    (!a.is_empty() && a.len() <= 12 && a.chars().all(|c| c.is_ascii_alphanumeric())).then_some(a)
}

/// Identifiers go into links and queries: letters, digits, `.`, `_`, `-`.
fn ok_identifier(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The band's collection, only when its title is the band's name: another
/// band's collection would give another band's show.
fn collection(artist: &str) -> Result<Option<String>> {
    let phrase: String = artist.chars().filter(|c| !matches!(c, '"' | '\\')).collect();
    let q = format!("mediatype:collection AND collection:etree AND title:(\"{phrase}\")");
    let url = format!(
        "https://archive.org/advancedsearch.php?q={}&fl[]=identifier&fl[]=title&rows=10&output=json",
        percent_encode(&q)
    );
    let found = crate::online::parse_collections(&fetch::api(&url, &[], NAME)?)?;
    let a = super::norm(artist);
    let a = a.strip_prefix("the").filter(|r| !r.is_empty()).unwrap_or(&a).to_string();
    Ok(found
        .into_iter()
        .find(|(id, t, _)| {
            let t = super::norm(t);
            ok_identifier(id) && (t == a || t.strip_prefix("the") == Some(a.as_str()))
        })
        .map(|(id, _, _)| id))
}

/// The identifiers in a search answer, in its order.
fn identifiers(json: &str) -> Result<Vec<String>> {
    let v: Value = serde_json::from_str(json).map_err(|e| Error::msg(format!("{NAME} answer: {e}")))?;
    Ok(v["response"]["docs"]
        .as_array()
        .map(|a| {
            a.iter().filter_map(|d| d["identifier"].as_str()).filter(|i| ok_identifier(i)).map(String::from).collect()
        })
        .unwrap_or_default())
}

fn item(id: &str, artist: Option<&str>) -> Result<Option<Setlist>> {
    let json = fetch::api(&format!("https://archive.org/metadata/{id}"), &[], NAME)?;
    if json.trim().is_empty() {
        return Ok(None);
    }
    parse_item(&json, artist)
}

/// A metadata field as text (archive.org gives some as lists).
fn field(meta: &Value, name: &str) -> Option<String> {
    let v = &meta[name];
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.first().and_then(Value::as_str)?.to_string(),
        _ => return None,
    };
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Read an item's metadata (`archive.org/metadata/<identifier>`): the
/// original audio files' titles in file order, with the venue and city.
/// `None` when there are fewer than two titled tracks.
pub fn parse_item(json: &str, artist: Option<&str>) -> Result<Option<Setlist>> {
    let v: Value = serde_json::from_str(json).map_err(|e| Error::msg(format!("{NAME} answer: {e}")))?;
    let meta = &v["metadata"];
    let Some(id) = field(meta, "identifier").filter(|i| ok_identifier(i)) else { return Ok(None) };
    let Some(date) = field(meta, "date").and_then(|d| ShowDate::parse(d.get(..10).unwrap_or(&d))) else {
        return Ok(None);
    };
    let files: Vec<&Value> = v["files"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let is_audio = |f: &Value| f["format"].as_str().is_some_and(|x| AUDIO.contains(&x.to_lowercase().as_str()));
    let titled = |f: &Value| is_audio(f) && f["title"].as_str().is_some_and(|t| !t.trim().is_empty());
    // The originals; when they carry no titles, the derivatives (which name
    // their original) in the originals' order.
    let mut tracks: Vec<(String, String)> = files
        .iter()
        .filter(|f| f["source"] == "original" && titled(f))
        .filter_map(|f| Some((f["name"].as_str()?.to_string(), f["title"].as_str()?.to_string())))
        .collect();
    if tracks.len() < 2 {
        let mut seen = std::collections::BTreeSet::new();
        tracks = files
            .iter()
            .filter(|f| f["source"] == "derivative" && titled(f))
            .filter_map(|f| {
                let key = f["original"].as_str().or(f["name"].as_str())?.to_string();
                seen.insert(key.clone()).then(|| (key, f["title"].as_str().unwrap_or_default().to_string()))
            })
            .collect();
    }
    // File order, as a file manager sorts them: `t2` before `t10`.
    tracks.sort_by(|a, b| crate::util::natural_cmp(&a.0, &b.0));
    let songs: Vec<Song> = tracks
        .into_iter()
        .map(|(_, t)| {
            let t = t.trim();
            let (name, segue) = match t.strip_suffix("->").or_else(|| t.strip_suffix('>')) {
                Some(n) => (n.trim_end().trim_end_matches('-').trim_end(), true),
                None => (t, false),
            };
            Song { name: name.to_string(), segue, cover_of: None, guest: None, info: None }
        })
        .filter(|s| !s.name.is_empty())
        .collect();
    if songs.len() < 2 {
        return Ok(None);
    }
    Ok(Some(Setlist {
        source: NAME.into(),
        artist: field(meta, "creator").or_else(|| artist.map(String::from)).unwrap_or_default(),
        date,
        venue: field(meta, "venue"),
        city: field(meta, "coverage"),
        tour: None,
        sets: vec![Set { name: String::new(), songs }],
        info: None,
        url: format!("https://archive.org/details/{id}"),
        guessed: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM: &str = r#"{"metadata":{"identifier":"gd1977-05-08.x.flac16","date":"1977-05-08",
      "creator":"Grateful Dead","venue":"Barton Hall, Cornell University","coverage":"Ithaca, NY"},
      "files":[
        {"name":"gd1977-05-08d01t02.flac","source":"original","format":"Flac","title":"Minglewood Blues","track":"02"},
        {"name":"gd1977-05-08d01t01.flac","source":"original","format":"Flac","title":"Tuning","track":"01"},
        {"name":"gd1977-05-08d01t01.mp3","source":"derivative","format":"VBR MP3","title":"Tuning","original":"gd1977-05-08d01t01.flac"},
        {"name":"gd1977-05-08d02t01.flac","source":"original","format":"Flac","title":"Scarlet Begonias ->"},
        {"name":"gd1977-05-08d02t02.flac","source":"original","format":"Flac","title":"Fire on the Mountain"},
        {"name":"gd1977-05-08.ffp","source":"original","format":"Flac FingerPrint"},
        {"name":"gd1977-05-08.txt","source":"original","format":"Text","title":"info"}
      ]}"#;

    #[test]
    fn reads_track_titles_in_file_order() {
        let s = parse_item(ITEM, None).unwrap().unwrap();
        assert_eq!(s.source, NAME);
        assert_eq!(s.artist, "Grateful Dead");
        assert_eq!(s.date.long(), "1977-05-08");
        assert_eq!(s.venue.as_deref(), Some("Barton Hall, Cornell University"));
        assert_eq!(s.city.as_deref(), Some("Ithaca, NY"));
        assert_eq!(s.url, "https://archive.org/details/gd1977-05-08.x.flac16");
        let names: Vec<&str> = s.sets[0].songs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Tuning", "Minglewood Blues", "Scarlet Begonias", "Fire on the Mountain"]);
        assert!(s.sets[0].songs[2].segue);
    }

    #[test]
    fn unpadded_track_numbers_keep_their_order() {
        let json = r#"{"metadata":{"identifier":"ph1997-11-22.shnf","date":"1997-11-22"},"files":[
          {"name":"ph97-11-22d1t10.shn","source":"original","format":"Shorten","title":"Ten"},
          {"name":"ph97-11-22d1t2.shn","source":"original","format":"Shorten","title":"Two"},
          {"name":"ph97-11-22d1t1.shn","source":"original","format":"Shorten","title":"One"},
          {"name":"ph97-11-22d2t1.shn","source":"original","format":"Shorten","title":"Disc two"}
        ]}"#;
        let s = parse_item(json, Some("Phish")).unwrap().unwrap();
        let names: Vec<&str> = s.sets[0].songs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["One", "Two", "Ten", "Disc two"]);
    }

    #[test]
    fn uses_derivatives_when_originals_have_no_titles() {
        let json = r#"{"metadata":{"identifier":"x.shnf","date":"1977-05-08"},"files":[
          {"name":"a-d1t01.shn","source":"original","format":"Shorten"},
          {"name":"a-d1t02.shn","source":"original","format":"Shorten"},
          {"name":"a-d1t02.mp3","source":"derivative","format":"VBR MP3","title":"Loser","original":"a-d1t02.shn"},
          {"name":"a-d1t01.mp3","source":"derivative","format":"VBR MP3","title":"Minglewood Blues","original":"a-d1t01.shn"},
          {"name":"a-d1t01.ogg","source":"derivative","format":"Ogg Vorbis","title":"Minglewood Blues","original":"a-d1t01.shn"}
        ]}"#;
        let s = parse_item(json, Some("Grateful Dead")).unwrap().unwrap();
        let names: Vec<&str> = s.sets[0].songs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Minglewood Blues", "Loser"]);
        assert_eq!(s.artist, "Grateful Dead");
    }

    #[test]
    fn identifiers_are_checked() {
        assert_eq!(
            identifier_in("https://archive.org/details/gd77-05-08.sbd.x?x=1").as_deref(),
            Some("gd77-05-08.sbd.x")
        );
        assert_eq!(identifier_in("https://archive.org/details/a b"), None);
        assert_eq!(identifier_in("https://archive.org/search"), None);
        let ids = identifiers(r#"{"response":{"docs":[{"identifier":"ok.1"},{"identifier":"bad id"}]}}"#).unwrap();
        assert_eq!(ids, ["ok.1"]);
        assert_eq!(
            abbreviation_in("https://archive.org/details/gd1977-05-08.shure57.stevenson.29303.flac16").as_deref(),
            Some("gd")
        );
        assert_eq!(abbreviation_in("https://archive.org/details/kglw2022-10-10.mk4").as_deref(), Some("kglw"));
        assert_eq!(abbreviation_in("https://setlist.fm/x"), None);
        assert!(parse_item(r#"{"metadata":{"identifier":"x y","date":"1977-05-08"},"files":[]}"#, None)
            .unwrap()
            .is_none());
    }
}
