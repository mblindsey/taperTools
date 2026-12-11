//! Songfish sites (elgoose.net, allthings.umphreys.com, kglw.net,
//! neighbortunes.net, stoopidheads.com ...) and phish.net, whose API they
//! grew out of. Both answer `setlists/showdate/<date>.json` with one row per
//! song; the rows are grouped back into shows and sets here.
//!
//! Songfish sites' API needs no key (`<site>/api/v2`); phish.net's
//! (`api.phish.net/v5`) needs the user's own.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::generic::html_to_text;
use super::{fetch, Keys, Kind, Set, Setlist, Song, Source};
use crate::error::{Error, Result};
use crate::naming::ShowDate;

/// Ask a source for every show on a date.
pub fn fetch_date(src: &Source, keys: &Keys, date: ShowDate) -> Result<Vec<Setlist>> {
    let d = date.long();
    let text = match src.kind {
        Kind::PhishNet => {
            let key = src.need_key(keys)?;
            fetch::api(
                &format!("https://api.phish.net/v5/setlists/showdate/{d}.json"),
                &[("X-API-KEY", key)],
                src.name,
            )?
        }
        _ => return fetch_site(src.name, src.site, src.artists.first().copied().unwrap_or(""), date, true),
    };
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    parse(&text, src)
}

/// Ask any Songfish site (`site` without a trailing `/`) for every show on a
/// date: for sources the user adds. `artist` is credited when a row names
/// none. The site's `robots.txt` is honored when `robots` is set: most
/// Songfish sites now ask programs not to use their API (`Disallow: /api/`).
pub fn fetch_site(name: &str, site: &str, artist: &str, date: ShowDate, robots: bool) -> Result<Vec<Setlist>> {
    let url = format!("{site}/api/v2/setlists/showdate/{}.json", date.long());
    let text = fetch::api_robots(&url, &[], name, robots)?;
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    parse_site(&text, name, site, artist)
}

/// A text field, trying each name in turn (the two APIs name some columns
/// differently). Numbers are given as text.
fn text(row: &Map<String, Value>, names: &[&str]) -> Option<String> {
    names.iter().find_map(|n| match row.get(*n)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(x) => Some(x.to_string()),
        _ => None,
    })
}

fn flag(row: &Map<String, Value>, names: &[&str]) -> Option<bool> {
    names.iter().find_map(|n| match row.get(*n)? {
        Value::Bool(b) => Some(*b),
        Value::Number(x) => Some(x.as_i64() != Some(0)),
        Value::String(s) => s.trim().parse::<i64>().ok().map(|v| v != 0),
        _ => None,
    })
}

/// "1" -> (1, "Set 1"); "e" -> (101, "Encore"); "e2" -> (102, "Encore 2").
fn set_name(set: &str, settype: Option<&str>) -> (u32, String) {
    let s = set.trim().to_ascii_lowercase();
    if let Ok(n) = s.parse::<u32>() {
        return (n, format!("Set {n}"));
    }
    if let Some(rest) = s.strip_prefix('e') {
        return match rest.parse::<u32>() {
            Ok(n) if n > 1 => (100 + n, format!("Encore {n}")),
            _ => (101, "Encore".into()),
        };
    }
    let name = settype.filter(|t| !t.is_empty()).map_or_else(|| format!("Set {set}"), str::to_string);
    (200, name)
}

/// Read a `setlists/showdate` answer.
pub fn parse(json: &str, src: &Source) -> Result<Vec<Setlist>> {
    parse_site(json, src.name, src.site, src.artists.first().copied().unwrap_or(""))
}

/// Read a `setlists/showdate` answer from the site `name` at `site`;
/// `artist` is credited when a row names none.
pub fn parse_site(json: &str, name: &str, site: &str, artist: &str) -> Result<Vec<Setlist>> {
    let v: Value = serde_json::from_str(json).map_err(|e| Error::msg(format!("{name} answer: {e}")))?;
    if flag(v.as_object().unwrap_or(&Map::new()), &["error"]) == Some(true) {
        let msg = v["error_message"].as_str().unwrap_or("error");
        // "No results" is how some sites say nothing was found.
        if msg.to_lowercase().contains("no result") {
            return Ok(Vec::new());
        }
        return Err(Error::msg(format!("{name}: {msg}")));
    }
    let rows: Vec<&Map<String, Value>> = match &v["data"] {
        Value::Array(a) => a.iter().filter_map(Value::as_object).collect(),
        _ => Vec::new(),
    };
    // Group rows by show, keeping the order shows first appear in.
    let mut order: Vec<String> = Vec::new();
    let mut shows: BTreeMap<String, Vec<&Map<String, Value>>> = BTreeMap::new();
    for r in rows {
        let id = text(r, &["show_id", "showid"]).unwrap_or_else(|| {
            format!(
                "{}|{}",
                text(r, &["showdate"]).unwrap_or_default(),
                text(r, &["artist", "artist_name"]).unwrap_or_default()
            )
        });
        if !shows.contains_key(&id) {
            order.push(id.clone());
        }
        shows.entry(id).or_default().push(r);
    }
    let mut out = Vec::new();
    for id in order {
        let rows = &shows[&id];
        let first = rows[0];
        let Some(date) = text(first, &["showdate"]).and_then(|d| ShowDate::parse(&d)) else { continue };
        let mut songs: Vec<(u32, String, u32, Song)> = Vec::new();
        for r in rows {
            let Some(name) = text(r, &["songname", "song"]).map(|s| html_to_text(&s)) else { continue };
            let (order, set) = set_name(
                &text(r, &["setnumber", "set"]).unwrap_or_else(|| "1".into()),
                text(r, &["settype"]).as_deref(),
            );
            let pos = text(r, &["position"]).and_then(|p| p.parse().ok()).unwrap_or(u32::MAX);
            let segue = text(r, &["transition", "trans_mark"]).is_some_and(|t| t.contains('>'));
            let original = flag(r, &["isoriginal", "is_original"]).unwrap_or(true);
            let cover_of = if original { None } else { text(r, &["original_artist"]) };
            let info = text(r, &["footnote"]).map(|f| html_to_text(&f)).filter(|f| !f.is_empty());
            songs.push((order, set, pos, Song { name, segue, cover_of, guest: None, info }));
        }
        songs.sort_by_key(|(o, _, p, _)| (*o, *p));
        let mut sets: Vec<Set> = Vec::new();
        for (_, set, _, song) in songs {
            match sets.last_mut() {
                Some(s) if s.name == set => s.songs.push(song),
                _ => sets.push(Set { name: set, songs: vec![song] }),
            }
        }
        // A one-set show reads better as "Set 1" only when sets exist.
        let city = text(first, &["city"]).map(|c| {
            let state = text(first, &["state"]);
            let country = text(first, &["country"]);
            let us = country.as_deref().map_or(true, |c| matches!(c, "USA" | "US" | "United States" | "Canada"));
            match (state, country) {
                (Some(s), _) if us => format!("{c}, {s}"),
                (_, Some(n)) => format!("{c}, {n}"),
                (Some(s), None) => format!("{c}, {s}"),
                (None, None) => c,
            }
        });
        let url = text(first, &["permalink"])
            .map(|p| if p.starts_with("http") { p } else { format!("{site}/setlists/{}", p.trim_start_matches('/')) })
            .unwrap_or_else(|| site.to_string());
        let tour = text(first, &["tourname"]).filter(|t| {
            let t = t.to_lowercase();
            !t.contains("no tour") && !t.contains("not part of a tour")
        });
        let info = text(first, &["shownotes", "setlistnotes"]).map(|n| html_to_text(&n)).filter(|n| !n.is_empty());
        out.push(Setlist {
            source: name.to_string(),
            artist: text(first, &["artist", "artist_name"]).unwrap_or_else(|| artist.to_string()),
            date,
            venue: text(first, &["venuename", "venue"]).map(|v| html_to_text(&v)),
            city,
            tour,
            sets,
            info,
            url,
            guessed: false,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UM: &str = r#"{"error":false,"error_message":"","data":[
      {"show_id":1787105850,"showdate":"2026-10-10","artist":"Umphrey's McGee","songname":"Sweetness",
       "permalink":"umphreys-mcgee-october-10-2026-the-pabst-theater-milwaukee-wi-usa.html","settype":"Set","setnumber":"1",
       "position":2,"transition":", ","footnote":"Brendan on acoustic guitar","shownotes":"<p>Unplugged first set &amp; an 80&#39;s set.</p>",
       "tourname":"No Tour Name","isoriginal":1,"original_artist":"","venuename":"The Pabst Theater","city":"Milwaukee","state":"WI","country":"USA"},
      {"show_id":1787105850,"showdate":"2026-10-10","artist":"Umphrey's McGee","songname":"August",
       "permalink":"umphreys-mcgee-october-10-2026-the-pabst-theater-milwaukee-wi-usa.html","settype":"Set","setnumber":"1",
       "position":1,"transition":" > ","footnote":"Brendan on acoustic guitar","isoriginal":1,"venuename":"The Pabst Theater","city":"Milwaukee","state":"WI","country":"USA"},
      {"show_id":1787105850,"showdate":"2026-10-10","artist":"Umphrey's McGee","songname":"Ice Ice Baby",
       "permalink":"umphreys-mcgee-october-10-2026-the-pabst-theater-milwaukee-wi-usa.html","settype":"Encore","setnumber":"e",
       "position":1,"transition":"","isoriginal":0,"original_artist":"Vanilla Ice","venuename":"The Pabst Theater","city":"Milwaukee","state":"WI","country":"USA"},
      {"show_id":1787105850,"showdate":"2026-10-10","artist":"Umphrey's McGee","songname":"Hurt Bird Bath",
       "permalink":"umphreys-mcgee-october-10-2026-the-pabst-theater-milwaukee-wi-usa.html","settype":"Set","setnumber":"2",
       "position":1,"transition":", ","isoriginal":"1","venuename":"The Pabst Theater","city":"Milwaukee","state":"WI","country":"USA"}
    ]}"#;

    #[test]
    fn parses_songfish_rows() {
        let src = super::super::source("umphreys").unwrap();
        let v = parse(UM, src).unwrap();
        assert_eq!(v.len(), 1);
        let s = &v[0];
        assert_eq!(s.source, "All Things Umphrey's");
        assert_eq!(s.date.long(), "2026-10-10");
        assert_eq!(s.city.as_deref(), Some("Milwaukee, WI"));
        assert_eq!(s.tour, None);
        assert_eq!(
            s.url,
            "https://allthings.umphreys.com/setlists/umphreys-mcgee-october-10-2026-the-pabst-theater-milwaukee-wi-usa.html"
        );
        assert_eq!(s.sets.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Set 1", "Set 2", "Encore"]);
        let names: Vec<&str> = s.songs().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["August", "Sweetness", "Hurt Bird Bath", "Ice Ice Baby"]);
        assert!(s.sets[0].songs[0].segue);
        assert_eq!(s.sets[0].songs[0].info.as_deref(), Some("Brendan on acoustic guitar"));
        assert_eq!(s.sets[2].songs[0].cover_of.as_deref(), Some("Vanilla Ice"));
        assert_eq!(s.info.as_deref(), Some("Unplugged first set & an 80's set."));
    }

    #[test]
    fn parses_phish_net_rows() {
        let json = r#"{"error":false,"error_message":"","data":[
          {"showid":1252698446,"showdate":"1997-11-22","permalink":"https://phish.net/setlists/phish-november-22-1997-hersheypark-arena-hershey-pa-usa.html",
           "set":"1","position":1,"song":"Halley's Comet","trans_mark":" -> ","footnote":"","setlistnotes":"Tweezer was unfinished.",
           "venue":"Hersheypark Arena","city":"Hershey","state":"PA","country":"USA","artist_name":"Phish","tourname":"1997 Fall Tour"},
          {"showid":1252698446,"showdate":"1997-11-22","permalink":"https://phish.net/setlists/phish-november-22-1997-hersheypark-arena-hershey-pa-usa.html",
           "set":"e","position":2,"song":"Tweezer Reprise","trans_mark":"","venue":"Hersheypark Arena","city":"Hershey","state":"PA","country":"USA","artist_name":"Phish"}
        ]}"#;
        let v = parse(json, super::super::source("phishnet").unwrap()).unwrap();
        assert_eq!(v[0].artist, "Phish");
        assert_eq!(v[0].tour.as_deref(), Some("1997 Fall Tour"));
        assert!(v[0].sets[0].songs[0].segue);
        assert!(v[0].url.starts_with("https://phish.net/setlists/phish-november-22-1997"));
        assert_eq!(v[0].info.as_deref(), Some("Tweezer was unfinished."));
    }

    #[test]
    fn empty_and_error_answers() {
        let src = super::super::source("elgoose").unwrap();
        assert!(parse(r#"{"error":false,"error_message":"","data":[]}"#, src).unwrap().is_empty());
        assert!(parse(r#"{"error":true,"error_message":"No results found.","data":{}}"#, src).unwrap().is_empty());
        assert!(parse(r#"{"error":1,"error_message":"Bad method","data":""}"#, src).is_err());
        assert!(parse("<html>", src).is_err());
        assert_eq!(set_name("e2", None).1, "Encore 2");
        assert_eq!(set_name("s", Some("Soundcheck")).1, "Soundcheck");
    }
}
