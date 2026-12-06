//! Readers for fan sites that have no API, only show pages: each knows its
//! site's layout, so what it reads is the site's own setlist (not a guess
//! like the [generic reader](super::generic)).
//!
//! - jerrybase.com: Grateful Dead, Jerry Garcia Band and Jerry's other bands
//! - davematthewsband.com: the band's own setlist archive (1991 on)
//! - cure-concerts.de: The Cure
//! - livefootsteps.org: Pearl Jam and Eddie Vedder
//! - deadandcodb.com: Dead & Company
//! - setlists.net: Grateful Dead (an older archive, used after jerrybase)
//! - billybase.net: Billy Strings (by link only: the site can't be searched
//!   by date)
//!
//! Every page is read politely: the site's `robots.txt` first, one page at
//! a time, and only when the user asks. A link that no longer answers is
//! looked for in the Wayback Machine, as for any other link.

use serde_json::Value;

use super::generic::{decode_entities, html_to_text, set_heading};
use super::{date_in_text, fetch, Set, Setlist, Song, Source};
use crate::error::{Error, Result};
use crate::naming::ShowDate;

/// Look a show up on a page-reading site, without the cache.
pub fn find(src: &Source, date: ShowDate) -> Result<Vec<Setlist>> {
    let d = date;
    let v = match src.id {
        "jerrybase" => {
            let mut out = Vec::new();
            // A day's events are numbered -01, -02 ...
            for n in 1..=6 {
                let url = format!("{}/events/{:04}{:02}{:02}-{n:02}", src.site, d.year, d.month, d.day);
                let Some(html) = fetch::site_page(&url, src.name)? else { break };
                out.extend(jerrybase(&html, &url));
            }
            out
        }
        "dmb" => match fetch::site_page(&format!("{}/setlists/?year={}", src.site, d.year), src.name)? {
            Some(html) => dmb_year(&html, d.year).into_iter().filter(|s| s.date == d).collect(),
            None => Vec::new(),
        },
        "cure" => {
            let Some(year) = fetch::site_page(&format!("{}/main/{}.php", src.site, d.year), src.name)? else {
                return Ok(Vec::new());
            };
            let mut out = Vec::new();
            for path in cure_links(&year, d).into_iter().take(4) {
                let url = format!("{}/concerts/{path}", src.site);
                if let Some(html) = fetch::site_page(&url, src.name)? {
                    out.extend(cure(&html, &url));
                }
            }
            out
        }
        "livefootsteps" => {
            let Some(list) = fetch::site_page(&format!("{}/shows/", src.site), src.name)? else {
                return Ok(Vec::new());
            };
            let mut out = Vec::new();
            for path in livefootsteps_links(&list, d).into_iter().take(4) {
                let url = format!("{}{path}", src.site);
                if let Some(html) = fetch::site_page(&url, src.name)? {
                    out.extend(livefootsteps(&html, &url));
                }
            }
            out
        }
        "deadandco" => {
            // Every show page lists every show in its menu.
            let first = format!("{}/ViewSetlist?show=1", src.site);
            let Some(menu) = fetch::site_page(&first, src.name)? else { return Ok(Vec::new()) };
            let mut out = Vec::new();
            for id in deadandco_ids(&menu, d).into_iter().take(4) {
                let url = format!("{}/ViewSetlist?show={id}", src.site);
                let html = if id == 1 { Some(menu.clone()) } else { fetch::site_page(&url, src.name)? };
                if let Some(html) = html {
                    out.extend(deadandco(&html, &url));
                }
            }
            out
        }
        "setlistsnet" => {
            if !(1965..=1995).contains(&d.year) {
                return Ok(Vec::new());
            }
            let url = format!("{}/?search=true&month={}&day={}&year={:02}", src.site, d.month, d.day, d.year % 100);
            match fetch::site_page(&url, src.name)? {
                Some(html) => setlistsnet(&html, &url).into_iter().filter(|s| s.date == d).collect(),
                None => Vec::new(),
            }
        }
        "billybase" => {
            return Err(Error::msg(format!(
                "{} can't be searched by date; paste the show's link from {}/past-shows/ instead",
                src.name, src.site
            )))
        }
        _ => return Err(Error::msg(format!("no reader for {}", src.name))),
    };
    Ok(v)
}

/// Read one of a page-reading site's show links, without the cache.
pub fn read_url(src: &Source, url: &str) -> Result<Vec<Setlist>> {
    // DMB's archive has one page a year; a show's link is that page plus
    // `#<show id>`, which the site never sees.
    let fetch_url = url.split('#').next().unwrap_or(url);
    let page = fetch::page(fetch_url)?;
    let html = &page.text;
    let v = match src.id {
        "jerrybase" => jerrybase(html, url).into_iter().collect(),
        "dmb" => {
            let year = date_in_text(html).map_or(0, |d| d.year);
            let year = query(url, "year").and_then(|y| y.parse().ok()).unwrap_or(year);
            let mut v = dmb_year(html, year);
            match url.split_once('#').map(|(_, id)| id) {
                Some(id) => v.retain(|s| s.url.ends_with(&format!("#{id}"))),
                None => {
                    return Err(Error::msg(
                        "that's a whole year of davematthewsband.com setlists; look the show up by date instead",
                    ))
                }
            }
            v
        }
        "cure" => cure(html, url).into_iter().collect(),
        "livefootsteps" => livefootsteps(html, url).into_iter().collect(),
        "deadandco" => deadandco(html, url).into_iter().collect(),
        "setlistsnet" => setlistsnet(html, url),
        "billybase" => billybase(html, url).into_iter().collect(),
        _ => return Err(Error::msg(format!("no reader for {}", src.name))),
    };
    if v.is_empty() {
        return Err(Error::msg(format!("no setlist on that {} page", src.name)));
    }
    Ok(v)
}

// ----- small HTML helpers ---------------------------------------------------

/// The text after the first `start`.
fn after<'a>(s: &'a str, start: &str) -> Option<&'a str> {
    s.find(start).map(|i| &s[i + start.len()..])
}

/// The text between the first `start` and the `end` after it.
fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let rest = after(s, start)?;
    Some(&rest[..rest.find(end)?])
}

/// Markup as one line of plain text.
fn text(html: &str) -> String {
    html_to_text(html).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A query parameter of a link.
fn query(url: &str, name: &str) -> Option<String> {
    let q = url.split('#').next()?.split_once('?')?.1;
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}

/// "City, ST" in the US and Canada, "City, Country" elsewhere.
fn place(city: &str, region: &str, country: &str) -> Option<String> {
    let (city, region, country) = (city.trim(), region.trim(), country.trim());
    if city.is_empty() {
        return None;
    }
    let home = country.is_empty() || matches!(country, "US" | "USA" | "United States" | "CA" | "Canada");
    Some(match (region.is_empty(), home) {
        (false, true) => format!("{city}, {region}"),
        (_, false) => format!("{city}, {country}"),
        (true, true) => city.to_string(),
    })
}

fn song(name: &str) -> Song {
    Song { name: name.to_string(), segue: false, cover_of: None, guest: None, info: None }
}

/// Song notes, sorted into the guest (a note "With Branford Marsalis on
/// saxophone" or "Guest: Billy Strings") and the rest.
fn add_note(s: &mut Song, note: &str) {
    let note = note.trim();
    if note.is_empty() {
        return;
    }
    let guest = ["Guest:", "Guests:", "With ", "with "].iter().find_map(|p| note.strip_prefix(p));
    match guest {
        Some(g) if s.guest.is_none() && !g.trim().is_empty() => s.guest = Some(g.trim().to_string()),
        _ => {
            s.info = Some(match s.info.take() {
                Some(i) => format!("{i}; {note}"),
                None => note.to_string(),
            })
        }
    }
}

fn push_song(sets: &mut Vec<Set>, set: &str, s: Song) {
    match sets.last_mut() {
        Some(x) if x.name == set => x.songs.push(s),
        _ => sets.push(Set { name: set.to_string(), songs: vec![s] }),
    }
}

fn setlist(src: &str, artist: &str, date: ShowDate, url: &str) -> Setlist {
    Setlist {
        source: src.to_string(),
        artist: artist.to_string(),
        date,
        venue: None,
        city: None,
        tour: None,
        sets: Vec::new(),
        info: None,
        url: url.to_string(),
        guessed: false,
    }
}

fn some(s: String) -> Option<String> {
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

// ----- jerrybase.com --------------------------------------------------------

/// A jerrybase event page: the show from its schema.org data, the sets and
/// song notes from the page.
pub fn jerrybase(html: &str, url: &str) -> Option<Setlist> {
    let ld = between(html, "<script type=\"application/ld+json\">", "</script>")?;
    let ld: Value = serde_json::from_str(ld.trim()).ok()?;
    let items = ld.as_array().cloned().unwrap_or_else(|| vec![ld.clone()]);
    let ev = items.iter().find(|v| v["@type"] == "MusicEvent")?;
    let date = ShowDate::parse(ev["startDate"].as_str()?)?;
    let performers = ev["performer"].as_array().cloned().unwrap_or_default();
    let artist = performers
        .iter()
        .find(|p| p["@type"] == "MusicGroup")
        .or_else(|| performers.first())
        .and_then(|p| p["name"].as_str())
        .unwrap_or("Grateful Dead");
    let link = ev["url"].as_str().unwrap_or(url);
    let mut s = setlist("JerryBase", artist, date, link);
    let loc = &ev["location"];
    s.venue = loc["name"].as_str().map(str::to_string);
    let a = &loc["address"];
    s.city = place(
        a["addressLocality"].as_str().unwrap_or(""),
        a["addressRegion"].as_str().unwrap_or(""),
        a["addressCountry"].as_str().unwrap_or(""),
    );
    s.tour = ev["superEvent"]["name"].as_str().map(str::to_string);

    let section = after(html, "<h2 class=\"section-heading\">Setlist</h2>")?;
    // Footnotes: <span id="note-2">[2] With Branford Marsalis on saxophone</span>
    let mut notes: Vec<(String, String)> = Vec::new();
    let mut rest = section;
    while let Some(r) = after(rest, "<span id=\"note-") {
        let id = r.split('"').next().unwrap_or("").to_string();
        let body = r.split_once('>').map_or("", |x| x.1);
        let body = &body[..body.find("</span><br").or_else(|| body.find("</span>\n")).unwrap_or(body.len())];
        let t = text(body);
        let t = t.trim_start_matches(&format!("[{id}]")).trim().to_string();
        notes.push((id, t));
        rest = r;
    }
    let setlist_end = section.find("<div class=\"mt-2\">").unwrap_or(section.len());
    for block in section[..setlist_end].split("<div class=\"stacked-field\">").skip(1) {
        let name = text(between(block, "<strong>", "</strong>").unwrap_or(""));
        let name = set_heading(&name).map_or(name, |(n, _)| n);
        for item in block.split("<span class=\"text-nowrap\">").skip(1) {
            let Some(a) = after(item, "<a") else { continue };
            let Some((_, a)) = a.split_once('>') else { continue };
            let Some((title, tail)) = a.split_once("</a>") else { continue };
            let mut so = song(&text(title));
            let tail = tail.split("</span>").next().unwrap_or("");
            so.segue = decode_entities(tail).contains('>');
            let mut t = tail;
            while let Some(r) = after(t, "[") {
                let id = r.split(']').next().unwrap_or("");
                if let Some((_, n)) = notes.iter().find(|(i, _)| i == id) {
                    add_note(&mut so, n);
                }
                t = r;
            }
            if !so.name.is_empty() {
                push_song(&mut s.sets, &name, so);
            }
        }
    }
    (s.song_count() > 0).then_some(s)
}

// ----- davematthewsband.com -------------------------------------------------

/// Every show with a setlist on one of davematthewsband.com's year pages.
pub fn dmb_year(html: &str, year: u16) -> Vec<Setlist> {
    let mut out = Vec::new();
    for item in html.split("<div class=\"tour-date-item").skip(1) {
        let Some(id) = between(item, "data-event-id=\"", "\"") else { continue };
        let Some(content) = after(item, "<div class=\"setlist-content") else { continue };
        let date = text(between(content, "<div class=\"date\">", "</div>").unwrap_or(""));
        let parts: Vec<u16> = date.split('.').filter_map(|p| p.trim().parse().ok()).collect();
        let [m, d, y] = parts[..] else { continue };
        if y != year && year != 0 {
            continue;
        }
        let date = ShowDate { year: y, month: m as u8, day: d as u8 };
        let url = format!("https://davematthewsband.com/setlists/?year={y}#{id}");
        let mut s = setlist("davematthewsband.com", "Dave Matthews Band", date, &url);
        s.venue = some(text(between(content, "<h4>", "</h4>").unwrap_or("")));
        s.city = some(text(between(content, "<div class=\"loc\">", "</div>").unwrap_or("")));
        // Legend: <font ...>*</font>&nbsp;Jake Simpson<br>
        let mut legend: Vec<(String, String)> = Vec::new();
        let mut show_notes = Vec::new();
        if let Some(notes) = between(content, "<div class=\"notes\">", "</div>") {
            for line in notes.split("<br") {
                let line = line.trim_start_matches(['>', '/']).trim_start_matches("/>");
                let (mark, rest) = match between(line, "<font", "</font>") {
                    Some(f) => (text(f.split_once('>').map_or("", |x| x.1)), after(line, "</font>").unwrap_or("")),
                    None => (String::new(), line),
                };
                let t = text(rest);
                if t.is_empty() {
                    continue;
                }
                if mark.is_empty() {
                    show_notes.push(t);
                } else {
                    legend.push((mark, t));
                }
            }
        }
        let main_end = content.find("<div class=\"encore-text\">").unwrap_or(content.len());
        let lists = [("Set 1", &content[..main_end]), ("Encore", &content[main_end..])];
        for (set, part) in lists {
            let part = part.split("<h3>").next().unwrap_or(part);
            for li in part.split("<li>").skip(1) {
                let raw = text(li.split("</li>").next().unwrap_or(""));
                let mut words: Vec<&str> = raw.split_whitespace().collect();
                let mut so = song("");
                let mut marks = Vec::new();
                // Trailing "→" and footnote marks ("*", "+", "~") follow the name.
                while let Some(w) = words.last() {
                    if *w == "→" || *w == "->" || *w == ">" {
                        so.segue = true;
                    } else if w.chars().all(|c| !c.is_alphanumeric()) {
                        marks.push(w.to_string());
                    } else {
                        break;
                    }
                    words.pop();
                }
                so.name = words.join(" ");
                if so.name.is_empty() {
                    continue;
                }
                for m in marks.iter().rev() {
                    for (mk, note) in &legend {
                        if mk == m {
                            add_note(&mut so, note);
                        }
                    }
                }
                push_song(&mut s.sets, set, so);
            }
        }
        if s.sets.iter().map(|x| x.songs.len()).sum::<usize>() == 0 {
            continue;
        }
        if s.sets.len() == 1 && s.sets[0].name == "Set 1" {
            s.sets[0].name = "Set".into();
        }
        s.info = (!show_notes.is_empty()).then(|| show_notes.join("\n"));
        out.push(s);
    }
    out
}

// ----- cure-concerts.de -----------------------------------------------------

/// The concert pages for a date on a cure-concerts.de year page:
/// `1985-12-05.php`, or `1979-03-31_1.php` and `_2` for two shows a day.
pub fn cure_links(year_page: &str, d: ShowDate) -> Vec<String> {
    let want = format!("concerts/{}", d.long());
    let mut out: Vec<String> = Vec::new();
    for part in year_page.split("href=\"").skip(1) {
        let href = part.split('"').next().unwrap_or("");
        let Some(i) = href.find(&want) else { continue };
        let file = &href[i + "concerts/".len()..];
        let tail = &file[10..];
        if (tail == ".php" || (tail.starts_with('_') && tail.ends_with(".php"))) && !out.iter().any(|x| x == file) {
            out.push(file.to_string());
        }
    }
    out
}

/// A cure-concerts.de concert page.
pub fn cure(html: &str, url: &str) -> Option<Setlist> {
    // "1985-12-05 Ludwigshafen - Friedrich-Ebert-Halle (Germany)"
    let head = text(between(html, "<div id=\"box-concert\"><h1>", "<div")?);
    let date = ShowDate::parse(head.get(..10)?)?;
    let mut s = setlist("cure-concerts.de", "The Cure", date, url);
    let rest = head[10..].trim();
    let (place_part, country) = match rest.rsplit_once(" (") {
        Some((p, c)) => (p, c.trim_end_matches(')')),
        None => (rest, ""),
    };
    if let Some((city, venue)) = place_part.split_once(" - ") {
        s.venue = some(venue.to_string());
        // "USA/LA" -> "New Orleans, LA"; "Germany" -> "Ludwigshafen, Germany".
        s.city = match country.split_once('/') {
            Some((_, st)) => place(city, st, "USA"),
            None => place(city, "", country),
        };
    }
    let list = between(html, "<div class=\"setlist-wrapper\">", "<span class=\"credit\">")
        .or_else(|| between(html, "<div class=\"setlist-wrapper\">", "<!--- #101"))?;
    for part in list.split("<div class=\"concertpart\">").skip(1) {
        let Some((name, songs)) = part.split_once("</div>") else { continue };
        let name = text(name).trim_end_matches(':').trim().to_string();
        let name = match name.to_lowercase().as_str() {
            "mainset" | "main set" => "Set 1".to_string(),
            "encore 1" | "encore" => "Encore".to_string(),
            _ => set_heading(&name).map_or(name, |(n, _)| n),
        };
        let songs = songs.split("</div>").next().unwrap_or(songs);
        for line in songs.split("<br") {
            let line = line.trim_start_matches(['>', '/']).trim_start_matches("/>");
            let t = text(line);
            if t.is_empty() {
                continue;
            }
            let mut so = song(t.trim_end_matches(['>', ' ']).trim());
            so.segue = t.ends_with('>');
            push_song(&mut s.sets, &name, so);
        }
    }
    if let Some(trivia) = between(html, "<div id=\"box-trivia\"", "<!--- #125") {
        if let Some(t) = between(trivia, "Tour:</span>", "<br") {
            s.tour = some(text(t).trim_matches(['\'', '"', ' ']).to_string());
        }
        let notes: Vec<String> = trivia
            .split("<li>")
            .skip(1)
            .map(|li| text(li.split("</li>").next().unwrap_or("")))
            .filter(|t| !t.is_empty())
            .collect();
        s.info = (!notes.is_empty()).then(|| notes.join("\n"));
    }
    (s.song_count() > 0).then_some(s)
}

// ----- livefootsteps.org ----------------------------------------------------

/// The show pages for a date in livefootsteps.org's list of every show.
pub fn livefootsteps_links(list: &str, d: ShowDate) -> Vec<String> {
    let mut out = Vec::new();
    let mut year = 0u16;
    let mut rest = list;
    loop {
        let label = rest.find("<label for='ac-");
        let show = rest.find("class='show_date'><a href='");
        let (at, is_label) = match (label, show) {
            (Some(l), Some(s)) if l < s => (l, true),
            (Some(l), None) => (l, true),
            (_, Some(s)) => (s, false),
            (None, None) => break,
        };
        rest = &rest[at..];
        if is_label {
            let r = &rest["<label for='ac-".len()..];
            year = r.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
            rest = r;
            continue;
        }
        let r = &rest["class='show_date'><a href='".len()..];
        let href = r.split('\'').next().unwrap_or("");
        let shown = r.split_once('>').map_or("", |x| x.1).split('<').next().unwrap_or("");
        // "Sept 27", "Dec 5"
        let mut w = shown.split_whitespace();
        let month = w.next().and_then(|m| {
            let m = m.to_lowercase();
            super::MONTHS.iter().position(|x| m.get(..3).is_some_and(|m| x.starts_with(m)))
        });
        let day = w.next().and_then(|x| x.parse::<u8>().ok());
        if let (Some(m), Some(day)) = (month, day) {
            if year == d.year && m as u8 + 1 == d.month && day == d.day && !out.iter().any(|x| x == href) {
                out.push(href.to_string());
            }
        }
        rest = r;
    }
    out
}

/// A livefootsteps.org setlist page (Pearl Jam, or Eddie Vedder under
/// `/setlist/EV/`).
pub fn livefootsteps(html: &str, url: &str) -> Option<Setlist> {
    let block = between(html, "<div id='title-block'>", "</h4>")?;
    let date_text = block.rsplit_once("</div>").map_or(block, |x| x.1);
    let date = date_in_text(&text(date_text.split("<h4>").next().unwrap_or("")))?;
    let artist = if url.contains("/EV/") { "Eddie Vedder" } else { "Pearl Jam" };
    let mut s = setlist("LiveFootsteps", artist, date, url);
    let links: Vec<String> = after(block, "<h4>")
        .unwrap_or("")
        .split("<a ")
        .skip(1)
        .map(|a| text(a.split_once('>').map_or("", |x| x.1).split("</a>").next().unwrap_or("")))
        .collect();
    s.venue = links.first().cloned().and_then(some);
    s.city = links.get(1).cloned().and_then(some);
    let table = between(html, "<table class='showset'>", "</table>")?;
    for row in table.split("<tr>").skip(1) {
        let Some(order) = after(row, "class='song_order ") else { continue };
        let class = order.split([' ', '\'']).next().unwrap_or("");
        let num = text(order.split_once('>').map_or("", |x| x.1).split("</td>").next().unwrap_or(""));
        let Some(name) = between(row, "class='song_name", "</td>") else { continue };
        let name = text(name.split_once('>').map_or("", |x| x.1));
        if name.is_empty() {
            continue;
        }
        let note = between(row, "class='songnotes", "</td>").map(|n| text(n.split_once('>').map_or("", |x| x.1)));
        // "▲" rows are tags: a bit of another song played inside the last.
        if num == "▲" {
            if let Some(last) = s.sets.last_mut().and_then(|x| x.songs.last_mut()) {
                add_note(last, &format!("tag: {name}"));
            }
            continue;
        }
        let set = match class {
            "mainset" => "Set 1".to_string(),
            "encore1" => "Encore".to_string(),
            "preset" => "Pre-show".to_string(),
            c => match c.strip_prefix("encore").and_then(|n| n.parse::<u32>().ok()) {
                Some(n) => format!("Encore {n}"),
                None => "Set 1".to_string(),
            },
        };
        let mut so = song(&name);
        if let Some(n) = note {
            add_note(&mut so, &n);
        }
        push_song(&mut s.sets, &set, so);
    }
    if let Some(notes) = between(html, "<h3 class='innerfont'>Show notes</h3>", "</div>") {
        s.info = some(html_to_text(notes));
    }
    (s.song_count() > 0).then_some(s)
}

// ----- deadandcodb.com ------------------------------------------------------

/// The show numbers for a date in a deadandcodb.com page's show menu
/// ("10/29/15 - Times Union Center - Albany, NY").
pub fn deadandco_ids(html: &str, d: ShowDate) -> Vec<u32> {
    let want = format!("{:02}/{:02}/{:02}", d.month, d.day, d.year % 100);
    let menu = between(html, "ddlSelectShow\"", "</select>").unwrap_or("");
    menu.split("<option")
        .filter_map(|o| {
            let id = between(o, "value=\"", "\"")?.parse::<u32>().ok()?;
            let label = o.split_once('>')?.1;
            (id > 0 && label.trim_start().starts_with(&want)).then_some(id)
        })
        .collect()
}

/// A deadandcodb.com setlist page.
pub fn deadandco(html: &str, url: &str) -> Option<Setlist> {
    let span = |id: &str| {
        between(html, &format!("id=\"ContentPlaceHolder1_{id}\""), "</")
            .map(|s| text(s.split_once('>').map_or("", |x| x.1)))
    };
    let date = date_in_text(&span("lblShowDate")?)?;
    let mut s = setlist("Dead & Company DB", "Dead & Company", date, url);
    s.venue = span("lblShowVenue").and_then(some);
    s.city = span("lblShowLocation").and_then(some);
    s.tour = span("hylTour").and_then(some);
    let table = between(html, "id=\"ContentPlaceHolder1_gvSetlist\"", "</table>")?;
    for row in table.split("<tr").skip(1) {
        let cells: Vec<String> = row
            .split("<td")
            .skip(1)
            .map(|c| text(c.split_once('>').map_or("", |x| x.1).split("</td>").next().unwrap_or("")))
            .collect();
        let [set, _, name, bust, ..] = &cells[..] else { continue };
        if name.is_empty() {
            continue;
        }
        let set = set_heading(set).map_or(set.clone(), |(n, _)| n);
        let mut so = song(name.trim_end_matches(['>', ' ']));
        so.segue = name.ends_with('>');
        // "D" marks a song's first Dead & Company performance ("T", a tour
        // debut, would mark most songs of a tour's first show).
        if bust == "D" {
            add_note(&mut so, "Dead & Company debut");
        }
        push_song(&mut s.sets, &set, so);
    }
    (s.song_count() > 0).then_some(s)
}

// ----- setlists.net ---------------------------------------------------------

/// Every show on a setlists.net results or show page. Fans' comments are
/// left out.
pub fn setlistsnet(html: &str, url: &str) -> Vec<Setlist> {
    let mut out = Vec::new();
    for block in html.split("<td><b>").skip(1) {
        let Some((date, rest)) = block.split_once("</b>") else { continue };
        let Some(date) = ShowDate::parse(date.trim()).filter(|d| d.day > 0) else { continue };
        let rest = rest.split("<p><b>Comments:</b>").next().unwrap_or(rest);
        let rest = rest.split("<p><a href").next().unwrap_or(rest);
        let mut s = setlist("setlists.net", "Grateful Dead", date, url);
        if let Some(v) = between(rest, "<b>", "</b>") {
            let v = text(v);
            match v.rsplit_once(" - ") {
                Some((venue, city)) => {
                    s.venue = some(venue.to_string());
                    s.city = some(city.to_string());
                }
                None => s.venue = some(v),
            }
        }
        for part in rest.split("<p><b>").skip(1) {
            let Some((name, songs)) = part.split_once("</b>") else { continue };
            let name = text(name).trim_end_matches(':').to_string();
            let name = set_heading(&name).map_or(name, |(n, _)| n);
            for line in songs.split("<br>") {
                let t = text(line);
                if t.is_empty() {
                    continue;
                }
                let mut so = song(t.trim_end_matches(['>', ' ']).trim());
                so.segue = t.ends_with('>');
                push_song(&mut s.sets, &name, so);
            }
        }
        if s.song_count() > 0 {
            out.push(s);
        }
    }
    out
}

// ----- billybase.net --------------------------------------------------------

/// A billybase.net show page.
pub fn billybase(html: &str, url: &str) -> Option<Setlist> {
    // Headings and the field after each: SHOW DATE, SHOW VENUE, TOUR ...
    // The value is the first line of text before the next heading.
    let field = |label: &str| -> Option<String> {
        let r = after(html, &format!(">{label}</h2>"))?;
        let r = &r[..r.find("post-small-title").unwrap_or_else(|| {
            // At most 4000 bytes, cut on a character boundary.
            let mut n = r.len().min(4000);
            while !r.is_char_boundary(n) {
                n -= 1;
            }
            n
        })];
        html_to_text(r).lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
    };
    let date = ShowDate::parse(&field("SHOW DATE")?)?;
    let canonical = between(html, "<link rel=\"canonical\" href=\"", "\"").unwrap_or(url);
    let mut s = setlist("BillyBase", "Billy Strings", date, canonical);
    s.venue = field("SHOW VENUE");
    s.tour = field("TOUR");
    s.city = place(&field("CITY").unwrap_or_default(), &field("STATE / COUNTRY").unwrap_or_default(), "");
    // Footnotes: <li class="item-notes-1">Full band around single mic</li>
    let notes_part = after(html, ">SETLIST NOTES</h2>").unwrap_or("");
    let notes: Vec<(String, String)> = notes_part
        .split("<li class=\"item-notes-")
        .skip(1)
        .filter_map(|li| {
            let (id, body) = li.split_once("\">")?;
            Some((id.to_string(), text(body.split("</li>").next().unwrap_or(""))))
        })
        .collect();
    let list = after(html, ">SETLIST</h2>")?;
    let list = &list[..list.find(">SETLIST NOTES</h2>").unwrap_or(list.len())];
    let mut set = "Set 1".to_string();
    for part in list.split("<p>").skip(1) {
        let (name, body) = part.split_once("</p>").unwrap_or(("", part));
        let name = text(name);
        if !name.is_empty() {
            set = set_heading(&name).map_or(name, |(n, _)| n);
        }
        let body = body.split("</ol>").next().unwrap_or(body);
        for li in body.split("<li>").skip(1) {
            let Some(title) = between(li, "<a", "</a>") else { continue };
            let mut so = song(&text(title.split_once('>').map_or("", |x| x.1)));
            so.segue = li.contains("greater-than");
            let marks = between(li, "<sup class=\"item-notes tooltip\">", "</sup>").unwrap_or("");
            for id in marks.split(',').map(str::trim).filter(|x| !x.is_empty()) {
                if let Some((_, n)) = notes.iter().find(|(i, _)| i == id) {
                    // "Last Time Played ... show gap" is a statistic, not a note.
                    if !n.starts_with("Last Time Played") {
                        add_note(&mut so, n);
                    }
                }
            }
            if !so.name.is_empty() {
                push_song(&mut s.sets, &set, so);
            }
        }
    }
    if let Some(n) =
        after(html, ">SHOW NOTES</h2>").and_then(|r| between(r, "<div class=\"elementor-shortcode\">", "</div>"))
    {
        s.info = some(html_to_text(n));
    }
    (s.song_count() > 0).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(name: &str) -> String {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/setlist_pages").join(name);
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    fn names(s: &Setlist) -> Vec<(&str, Vec<&str>)> {
        s.sets.iter().map(|x| (x.name.as_str(), x.songs.iter().map(|y| y.name.as_str()).collect())).collect()
    }

    fn date(s: &str) -> ShowDate {
        ShowDate::parse(s).unwrap()
    }

    #[test]
    fn jerrybase_event() {
        let s = jerrybase(&page("jerrybase-19900329-01.html"), "x").unwrap();
        assert_eq!(s.artist, "Grateful Dead");
        assert_eq!(s.date.long(), "1990-03-29");
        assert_eq!(s.url, "https://jerrybase.com/events/19900329-01");
        assert_eq!(s.venue.as_deref(), Some("Nassau Veterans Memorial Coliseum"));
        assert_eq!(s.city.as_deref(), Some("Uniondale, NY"));
        assert_eq!(s.tour.as_deref(), Some("Grateful Dead Spring 1990"));
        let n = names(&s);
        assert_eq!(n.iter().map(|x| x.0).collect::<Vec<_>>(), ["Set 1", "Set 2", "Encore"]);
        assert_eq!(n[0].1.len(), 7);
        assert_eq!(n[2].1, ["Knockin' On Heaven's Door"]);
        let set1 = &s.sets[0].songs;
        assert!(set1[0].segue, "Jack Straw >");
        assert!(!set1[1].segue);
        let bird = &set1[5];
        assert_eq!(bird.name, "Bird Song");
        assert!(bird.segue);
        assert_eq!(bird.guest.as_deref(), Some("Branford Marsalis on saxophone"));
        assert_eq!(bird.info.as_deref(), Some("Released on So Many Roads (1965 - 1995)"));
        assert!(!s.sets[1].songs.last().unwrap().segue);
    }

    #[test]
    fn jerrybase_cornell() {
        let s = jerrybase(&page("jerrybase-19770508-01.html"), "x").unwrap();
        assert_eq!(s.song_count(), 20);
        assert_eq!(s.city.as_deref(), Some("Ithaca, NY"));
        let scarlet = &s.sets[1].songs[0];
        assert_eq!(scarlet.name, "Scarlet Begonias");
        assert!(scarlet.segue);
        assert_eq!(scarlet.info.as_deref(), Some("Released on Long Strange Trip; \"Take A Step Back\" before"));
        assert_eq!(s.sets[0].songs[11].name, "Dancin' In The Streets");
        assert!(jerrybase("<html>not found</html>", "x").is_none());
    }

    #[test]
    fn dmb_year_page() {
        let v = dmb_year(&page("dmb-2015.html"), 2015);
        assert_eq!(v.len(), 2);
        let s = &v[0];
        assert_eq!(s.date.long(), "2015-11-13");
        assert_eq!(s.venue.as_deref(), Some("3Arena"));
        assert_eq!(s.city.as_deref(), Some("Dublin, DUB"));
        assert_eq!(s.url, "https://davematthewsband.com/setlists/?year=2015#13411");
        assert_eq!(s.sets.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Set 1", "Encore"]);
        assert_eq!(s.sets[0].songs.len(), 16);
        assert_eq!(s.sets[0].songs[6].name, "#41", "a song named with '#' keeps it");
        let death = &s.sets[0].songs[4];
        assert_eq!(death.name, "Death On The High Seas");
        assert_eq!(death.info.as_deref(), Some("Carter, Dave, Rashawn, Stefan and Tim"));

        let v = dmb_year(&page("dmb-2026.html"), 2026);
        let s = &v[0];
        assert_eq!(s.date.long(), "2026-11-13");
        assert_eq!(s.venue.as_deref(), Some("Madison Square Garden"));
        let enc = &s.sets[1].songs;
        assert_eq!(
            enc.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["Paper Town", "Pantala Naga Pampa", "Pig"]
        );
        assert!(enc[1].segue);
        assert_eq!(enc[0].info.as_deref(), Some("Jake Simpson; Dave Matthews"));
        assert_eq!(enc[2].info.as_deref(), Some("Jake Simpson"));
        assert_eq!(s.sets[0].songs[0].info, None);
    }

    #[test]
    fn cure_concert_pages() {
        let s = cure(&page("cure-1985-12-05.html"), "https://www.cure-concerts.de/concerts/1985-12-05.php").unwrap();
        assert_eq!(s.date.long(), "1985-12-05");
        assert_eq!(s.venue.as_deref(), Some("Friedrich-Ebert-Halle"));
        assert_eq!(s.city.as_deref(), Some("Ludwigshafen, Germany"));
        assert_eq!(s.tour.as_deref(), Some("The Head Tour"));
        let n = names(&s);
        assert_eq!(n.iter().map(|x| x.0).collect::<Vec<_>>(), ["Intro", "Set 1", "Encore", "Encore 2", "Encore 3"]);
        assert_eq!(n[0].1, ["The Glove - Relax"]);
        assert_eq!(n[1].1.len(), 16);
        assert_eq!(n[4].1, ["Three Imaginary Boys", "10.15 Saturday Night", "Killing An Arab"]);
        assert_eq!(s.info, None);

        let s = cure(&page("cure-2023-05-10.html"), "u").unwrap();
        assert_eq!(s.city.as_deref(), Some("New Orleans, LA"));
        assert_eq!(s.venue.as_deref(), Some("Smoothie King Center"));
        assert_eq!(s.song_count(), 30);
        assert!(s.info.as_deref().unwrap().starts_with("'A Thousand Hours' was played for the first time since"));
        assert!(s.info.as_deref().unwrap().contains("São Paulo"));

        let year = r#"<a id="myanchor" name="1979-03-30" href="../concerts/1979-03-30.php" class="blind">
            <a name="1979-03-31_1" href="../concerts/1979-03-31_1.php"><a href="../concerts/1979-03-31_2.php">
            <a href="../concerts/1979-03-310.php">"#;
        assert_eq!(cure_links(year, date("1979-03-31")), ["1979-03-31_1.php", "1979-03-31_2.php"]);
        assert_eq!(cure_links(year, date("1979-03-30")), ["1979-03-30.php"]);
    }

    #[test]
    fn livefootsteps_pages() {
        let s =
            livefootsteps(&page("livefootsteps-1148.html"), "https://livefootsteps.org/setlist/?show_id=1148").unwrap();
        assert_eq!(s.artist, "Pearl Jam");
        assert_eq!(s.date.long(), "2026-09-27");
        assert_eq!(s.venue.as_deref(), Some("Doheny State Beach"));
        assert_eq!(s.city.as_deref(), Some("Dana Point, CA"));
        assert_eq!(s.song_count(), 18, "tags aren't songs of their own");
        let daughter = &s.sets[0].songs[2];
        assert_eq!(daughter.name, "Daughter");
        assert_eq!(daughter.info.as_deref(), Some("tag: Bad; tag: Down On Our Knees"));
        assert_eq!(s.sets[0].songs[8].guest.as_deref(), Some("Billy Strings"));
        assert_eq!(s.info.as_deref(), Some("Started show with a video tribute to Glen Hansard."));

        let s =
            livefootsteps(&page("livefootsteps-566.html"), "https://livefootsteps.org/setlist/?show_id=566").unwrap();
        assert_eq!(s.date.long(), "2002-12-05");
        assert_eq!(s.city.as_deref(), Some("Seattle, WA"));
        assert_eq!(s.sets.iter().map(|x| x.songs.len()).collect::<Vec<_>>(), [14, 5, 1]);
        assert_eq!(s.sets[2].name, "Encore 2");
        assert_eq!(s.info, None);

        let list = page("livefootsteps-shows.html");
        assert_eq!(livefootsteps_links(&list, date("2026-09-27")), ["/setlist/?show_id=1148"]);
        assert_eq!(livefootsteps_links(&list, date("2026-11-22")), ["/setlist/EV/?show_id=257"]);
        assert_eq!(livefootsteps_links(&list, date("2002-12-05")), ["/setlist/?show_id=566"]);
        assert!(livefootsteps_links(&list, date("2001-12-05")).is_empty());
    }

    #[test]
    fn deadandco_page() {
        let html = page("deadandco-1.html");
        let s = deadandco(&html, "http://www.deadandcodb.com/ViewSetlist?show=1").unwrap();
        assert_eq!(s.date.long(), "2015-10-29");
        assert_eq!(s.venue.as_deref(), Some("Times Union Center"));
        assert_eq!(s.city.as_deref(), Some("Albany, NY"));
        assert_eq!(s.tour.as_deref(), Some("Fall Tour 2015"));
        let n = names(&s);
        assert_eq!(n.iter().map(|x| x.0).collect::<Vec<_>>(), ["Set 1", "Set 2", "Encore"]);
        assert_eq!(n[0].1[0], "Playin in the Band");
        assert_eq!(n[2].1, ["Touch of Grey"]);
        assert_eq!(s.sets[0].songs[0].info.as_deref(), Some("Dead & Company debut"));
        assert_eq!(s.sets[1].songs[5].info, None, "Drums");
        assert_eq!(deadandco_ids(&html, date("2015-12-31")), [22]);
        assert_eq!(deadandco_ids(&html, date("2015-10-29")), [1]);
        assert!(deadandco_ids(&html, date("2015-10-30")).is_empty());
    }

    #[test]
    fn setlistsnet_results() {
        let v = setlistsnet(&page("setlistsnet-1977-05-08.html"), "https://www.setlists.net/?show_id=1009");
        assert_eq!(v.len(), 1);
        let s = &v[0];
        assert_eq!(s.date.long(), "1977-05-08");
        assert_eq!(s.venue.as_deref(), Some("Barton Hall (Cornell University)"));
        assert_eq!(s.city.as_deref(), Some("Ithaca, NY"));
        let n = names(s);
        assert_eq!(
            n.iter().map(|x| (x.0, x.1.len())).collect::<Vec<_>>(),
            [("Set 1", 12), ("Set 2", 7), ("Encore", 1)]
        );
        assert_eq!(s.info, None, "fans' comments aren't notes");
    }

    #[test]
    fn multibyte_text_never_splits_a_character() {
        // After the heading: "<p>" and 3996 x's, so "é" (2 bytes) spans
        // bytes 3999-4000 and a cut at 4000 would split it.
        let page = format!("<h2>SHOW DATE</h2><p>{}é</p><h2>SHOW VENUE</h2>", "x".repeat(3996));
        let _ = billybase(&page, "https://billybase.net/x");
    }

    #[test]
    fn billybase_show() {
        let s = billybase(&page("billybase-2025-12-13.html"), "x").unwrap();
        assert_eq!(s.date.long(), "2025-12-13");
        assert_eq!(s.url, "https://billybase.net/show/moody-center-austin-tx-4/");
        assert_eq!(s.venue.as_deref(), Some("Moody Center"));
        assert_eq!(s.tour.as_deref(), Some("Fall Tour 2025"));
        assert_eq!(s.city.as_deref(), Some("Austin, Texas"));
        let n = names(&s);
        assert_eq!(
            n.iter().map(|x| (x.0, x.1.len())).collect::<Vec<_>>(),
            [("Set 1", 13), ("Set 2", 12), ("Encore", 1)]
        );
        assert_eq!(n[0].1[9], "Don’t Be Calling Me (at 4 AM)");
        assert!(s.sets[0].songs[10].segue, "Dust In A Baggie >");
        assert!(!s.sets[0].songs[9].segue);
        let petty = &s.sets[1].songs[8];
        assert_eq!(petty.name, "Richard Petty");
        assert_eq!(petty.info.as_deref(), Some("Full band (minus Alex) around single mic"));
        assert_eq!(s.sets[1].songs[9].info.as_deref(), Some("Full band around single mic"));
        assert!(s.info.as_deref().unwrap().starts_with("Set 1: 8:04"));
    }

    #[test]
    fn helpers() {
        assert_eq!(query("https://davematthewsband.com/setlists/?year=2015#13411", "year").as_deref(), Some("2015"));
        assert_eq!(place("Ithaca", "NY", "US").as_deref(), Some("Ithaca, NY"));
        assert_eq!(place("Ludwigshafen", "", "Germany").as_deref(), Some("Ludwigshafen, Germany"));
        let mut s = song("x");
        add_note(&mut s, "With Branford Marsalis on saxophone");
        add_note(&mut s, "Guest: Someone Else");
        assert_eq!(s.guest.as_deref(), Some("Branford Marsalis on saxophone"));
        assert_eq!(s.info.as_deref(), Some("Guest: Someone Else"));
    }
}
