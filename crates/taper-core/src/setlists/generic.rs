//! The generic reader: a best guess at the setlist on any web page, for fan
//! sites TaperBench has no reader for. Every site lays its pages out
//! differently, so the result is marked [`Setlist::guessed`] for the user to
//! check.
//!
//! It looks, in order, for:
//! 1. set headings ("Set 1", "Set II", "Second Set", "Encore", "E:") with the
//!    songs after them, either on the same line (`Set 1: A > B, C`) or one per
//!    line below;
//! 2. failing that, the page's biggest numbered (or plain) list;
//!
//! and takes the show date from the link, the page title or the text, and
//! notes from a "Notes" / "Show Notes" / "Comments" section.

use super::{date_in_text, Set, Setlist, Song};

/// Decode HTML character references (`&amp;`, `&#39;`, `&#x2192;`, ...).
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(|j| j + 1);
        let decoded = end.filter(|&e| rest[e..].starts_with(';')).and_then(|e| {
            let name = &rest[1..e];
            let c = if let Some(n) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(n, 16).ok().and_then(char::from_u32)
            } else if let Some(n) = name.strip_prefix('#') {
                n.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                Some(match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" | "rsquo" | "lsquo" => '\'',
                    "ldquo" | "rdquo" => '"',
                    "nbsp" => ' ',
                    "ndash" => '–',
                    "mdash" => '—',
                    "hellip" => '…',
                    "rarr" => '→',
                    "eacute" => 'é',
                    "egrave" => 'è',
                    "uuml" => 'ü',
                    "ouml" => 'ö',
                    "auml" => 'ä',
                    "szlig" => 'ß',
                    "aacute" => 'á',
                    "agrave" => 'à',
                    "acirc" => 'â',
                    "atilde" => 'ã',
                    "aring" => 'å',
                    "ccedil" => 'ç',
                    "ecirc" => 'ê',
                    "iacute" => 'í',
                    "ntilde" => 'ñ',
                    "oacute" => 'ó',
                    "otilde" => 'õ',
                    "oslash" => 'ø',
                    "uacute" => 'ú',
                    "Auml" => 'Ä',
                    "Ouml" => 'Ö',
                    "Uuml" => 'Ü',
                    "thinsp" | "ensp" | "emsp" | "puncsp" => ' ',
                    _ => return None,
                })
            };
            c.map(|c| (c, e + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A line of page text and where it sat.
#[derive(Clone, Debug, Default)]
struct Line {
    text: String,
    /// The list (`<ol>` / `<ul>`) item it came from: (list number, ordered).
    list: Option<(usize, bool)>,
}

const BLOCK: &[&str] = &[
    "br",
    "p",
    "div",
    "li",
    "tr",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "table",
    "section",
    "article",
    "dt",
    "dd",
    "dl",
    "blockquote",
    "pre",
    "hr",
    "tbody",
    "thead",
    "main",
];
/// Content in these isn't page text, or is site furniture (menus).
const SKIP: &[&str] =
    &["script", "style", "noscript", "nav", "header", "footer", "select", "head", "svg", "form", "aside", "button"];

/// The page as lines of text, with markup removed.
fn lines(html: &str) -> (Vec<Line>, Option<String>) {
    let mut out: Vec<Line> = Vec::new();
    let mut cur = String::new();
    let mut title = None;
    let mut skip: Vec<String> = Vec::new();
    let mut lists: Vec<(usize, bool)> = Vec::new();
    let mut list_count = 0;
    let mut in_li = false;
    let mut rest = html;
    let flush = |cur: &mut String, out: &mut Vec<Line>, list: Option<(usize, bool)>| {
        let t = decode_entities(cur).split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            out.push(Line { text: t, list });
        }
        cur.clear();
    };
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if skip.is_empty() {
                cur.push_str(rest);
            }
            break;
        };
        if skip.is_empty() {
            cur.push_str(&rest[..lt]);
        }
        rest = &rest[lt..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if name == "title" && !closing && title.is_none() {
            let end = rest.to_ascii_lowercase().find("</title").unwrap_or(rest.len());
            title = Some(decode_entities(&rest[..end]).split_whitespace().collect::<Vec<_>>().join(" "));
            rest = &rest[end..];
            continue;
        }
        if SKIP.contains(&name.as_str()) {
            if closing {
                if let Some(i) = skip.iter().rposition(|s| *s == name) {
                    skip.truncate(i);
                }
            } else if !tag.ends_with('/') {
                skip.push(name.clone());
            }
            continue;
        }
        if !skip.is_empty() {
            continue;
        }
        if BLOCK.contains(&name.as_str()) {
            flush(&mut cur, &mut out, if in_li { lists.last().copied() } else { None });
            match (name.as_str(), closing) {
                ("ol" | "ul", false) => {
                    list_count += 1;
                    lists.push((list_count, name == "ol"));
                }
                ("ol" | "ul", true) => {
                    lists.pop();
                }
                ("li", c) => in_li = !c && !lists.is_empty(),
                _ => {}
            }
        } else if name == "td" || name == "th" {
            cur.push(' ');
        }
    }
    flush(&mut cur, &mut out, if in_li { lists.last().copied() } else { None });
    (out, title)
}

/// Page HTML (or a notes field holding a little HTML) as plain text: one
/// line per paragraph or line break.
pub fn html_to_text(html: &str) -> String {
    if !html.contains('<') {
        return decode_entities(html).split_whitespace().collect::<Vec<_>>().join(" ");
    }
    lines(html).0.into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n")
}

/// "Set 1", "Set II", "Second Set", "Encore", "E:" ... as a set name, and
/// what follows it on the line.
pub(crate) fn set_heading(line: &str) -> Option<(String, String)> {
    let (head, rest) = match line.find(':') {
        Some(i) => (&line[..i], line[i + 1..].trim()),
        None => (line, ""),
    };
    let h = head.trim().to_lowercase();
    let h = h.trim_end_matches(['.', ':', '-']).trim();
    let num = |w: &str| -> Option<u32> {
        Some(match w {
            "1" | "i" | "one" | "1st" | "first" => 1,
            "2" | "ii" | "two" | "2nd" | "second" => 2,
            "3" | "iii" | "three" | "3rd" | "third" => 3,
            "4" | "iv" | "four" | "4th" | "fourth" => 4,
            _ => return None,
        })
    };
    let words: Vec<&str> = h.split_whitespace().collect();
    let name = match words.as_slice() {
        [k @ ("acoustic" | "electric"), "set"] => format!("{}{} Set", k[..1].to_uppercase(), &k[1..]),
        ["set", n] | [n, "set"] => format!("Set {}", num(n)?),
        ["encore"] | ["e"] | ["e1"] => "Encore".into(),
        ["encore", n] | [n, "encore"] => match num(n)? {
            1 => "Encore".into(),
            n => format!("Encore {n}"),
        },
        ["e2"] => "Encore 2".into(),
        ["soundcheck"] => "Soundcheck".into(),
        _ => return None,
    };
    Some((name, rest.to_string()))
}

pub(crate) fn is_notes_heading(line: &str) -> Option<String> {
    let (head, rest) = line.split_once(':').unwrap_or((line, ""));
    let h = head.trim().to_lowercase();
    matches!(h.as_str(), "notes" | "show notes" | "setlist notes" | "comments" | "footnotes" | "note" | "info")
        .then(|| rest.trim().to_string())
}

/// A song from a line or a piece of one: drop numbering, times and marks;
/// a trailing `>`, `->` or `→` is a segue.
pub(crate) fn song(raw: &str) -> Option<Song> {
    let mut s = raw.trim();
    let mut segue = false;
    for m in ["->", ">", "→", "»"] {
        if let Some(r) = s.strip_suffix(m) {
            s = r.trim_end();
            segue = true;
        }
    }
    // Leading "1.", "01)", "12 -", "d1t01", "t03". Found in `lower` and cut
    // from `s` at the same byte: sound because ASCII lowercasing changes no
    // byte's length or place, and only ASCII bytes are stepped over, so the
    // cut is always on a character boundary of `s` too.
    let lower = s.to_ascii_lowercase();
    let after_num = {
        let b = lower.as_bytes();
        let mut i = 0;
        if b.first() == Some(&b'd') && b.get(1).is_some_and(u8::is_ascii_digit) {
            i = 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if b.get(i) == Some(&b't') {
                i += 1;
            }
        } else if b.first() == Some(&b't') && b.get(1).is_some_and(u8::is_ascii_digit) {
            i = 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i > start && i - start <= 3 && (i == b.len() || matches!(b[i], b'.' | b')' | b'-' | b' ' | b':')) {
            while i < b.len() && matches!(b[i], b'.' | b')' | b'-' | b' ' | b':') {
                i += 1;
            }
            i
        } else {
            0
        }
    };
    s = s[after_num..].trim();
    // Trailing time "5:32" / "(12:01)".
    if let Some((head, tail)) = s.rsplit_once(' ') {
        let t = tail.trim_matches(['(', ')', '[', ']']);
        if t.contains(':') && t.chars().all(|c| c.is_ascii_digit() || c == ':') {
            s = head.trim_end();
        }
    }
    let s = s.trim_end_matches(['*', '+', '^', '#', '~', '%', '$', '@']).trim();
    let alpha = s.chars().filter(|c| c.is_alphabetic()).count();
    if alpha == 0 || s.chars().count() > 90 {
        return None;
    }
    Some(Song { name: s.to_string(), segue, cover_of: None, guest: None, info: None })
}

/// Songs written on one line: `A > B, C -> D`.
fn inline_songs(text: &str) -> Vec<Song> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut chars = text.chars().peekable();
    let push = |buf: &mut String, segue: bool, out: &mut Vec<Song>| {
        if let Some(mut s) = song(buf) {
            s.segue |= segue;
            out.push(s);
        }
        buf.clear();
    };
    while let Some(c) = chars.next() {
        match c {
            ',' => push(&mut buf, false, &mut out),
            '>' | '→' | '»' => push(&mut buf, true, &mut out),
            '-' if chars.peek() == Some(&'>') => {
                chars.next();
                push(&mut buf, true, &mut out);
            }
            _ => buf.push(c),
        }
    }
    push(&mut buf, false, &mut out);
    out
}

/// Words that mark the end of a setlist on a page.
fn ends_setlist(line: &str) -> bool {
    let l = line.to_lowercase();
    is_notes_heading(line).is_some()
        || l.starts_with("source")
        || l.starts_with("lineage")
        || l.starts_with("taper")
        || l.starts_with("recording")
        || l.starts_with("share")
        || l.starts_with("comments")
        || l.starts_with("reviews")
        || l.contains("copyright")
        || l.contains('©')
}

/// Make a best guess at the setlist on a page. `None` when the page shows no
/// date or fewer than two songs.
pub fn parse(html: &str, url: &str) -> Option<Setlist> {
    let (lines, title) = lines(html);
    let mut sets: Vec<Set> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some((name, rest)) = set_heading(&lines[i].text) else {
            i += 1;
            continue;
        };
        let mut songs = inline_songs(&rest);
        i += 1;
        if songs.is_empty() {
            while i < lines.len() && songs.len() < 60 {
                let t = &lines[i].text;
                if set_heading(t).is_some() || ends_setlist(t) {
                    break;
                }
                // A line holding several songs, or one song.
                if t.contains(" > ") || t.contains("->") || t.matches(", ").count() >= 2 {
                    songs.extend(inline_songs(t));
                } else if let Some(s) = song(t) {
                    songs.push(s);
                } else {
                    break;
                }
                i += 1;
            }
        }
        if !songs.is_empty() {
            match sets.iter_mut().find(|s| s.name == name) {
                // Sites sometimes repeat headings (a summary and a full list):
                // keep the fuller one.
                Some(s) if s.songs.len() < songs.len() => s.songs = songs,
                Some(_) => {}
                None => sets.push(Set { name, songs }),
            }
        }
    }
    if sets.iter().map(|s| s.songs.len()).sum::<usize>() < 2 {
        sets.clear();
        // No headings: the biggest list on the page, numbered lists first.
        let mut lists: std::collections::BTreeMap<(usize, bool), Vec<&str>> = Default::default();
        for l in &lines {
            if let Some(k) = l.list {
                lists.entry(k).or_default().push(&l.text);
            }
        }
        let best = lists
            .iter()
            .filter(|(_, items)| (3..=60).contains(&items.len()) && items.iter().all(|t| t.chars().count() <= 90))
            .max_by_key(|((_, ordered), items)| (*ordered, items.len()));
        if let Some((_, items)) = best {
            let songs: Vec<Song> = items.iter().filter_map(|t| song(t)).collect();
            if songs.len() >= 2 {
                sets.push(Set { name: "Set 1".into(), songs });
            }
        }
    }
    if sets.iter().map(|s| s.songs.len()).sum::<usize>() < 2 {
        return None;
    }
    let date = date_in_text(url)
        .or_else(|| title.as_deref().and_then(date_in_text))
        .or_else(|| lines.iter().take(400).find_map(|l| date_in_text(&l.text)))?;
    // Notes.
    let mut notes = Vec::new();
    let mut j = 0;
    while j < lines.len() {
        if let Some(inline) = is_notes_heading(&lines[j].text) {
            if !inline.is_empty() {
                notes.push(inline);
            }
            j += 1;
            while j < lines.len() && notes.len() < 20 {
                let t = &lines[j].text;
                if set_heading(t).is_some()
                    || is_notes_heading(t).is_some()
                    || (ends_setlist(t) && !t.to_lowercase().starts_with("comments"))
                {
                    break;
                }
                notes.push(t.clone());
                j += 1;
            }
            break;
        }
        j += 1;
    }
    Some(Setlist {
        source: super::fetch::host(url).unwrap_or_else(|| "web page".into()).trim_start_matches("www.").to_string(),
        artist: String::new(),
        date,
        venue: None,
        city: None,
        tour: None,
        sets,
        info: (!notes.is_empty()).then(|| notes.join("\n")),
        url: url.to_string(),
        guessed: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities() {
        assert_eq!(
            decode_entities("Tom &amp; Jerry&#39;s &#x2192; &rsquo;x&nbsp;y &bogus; & z"),
            "Tom & Jerry's → 'x y &bogus; & z"
        );
    }

    #[test]
    fn songs_from_lines() {
        let s = song("01. Scarlet Begonias ->").unwrap();
        assert_eq!((s.name.as_str(), s.segue), ("Scarlet Begonias", true));
        assert_eq!(song("d2t03 Fire on the Mountain 12:01").unwrap().name, "Fire on the Mountain");
        assert_eq!(song("7) Stella Blue*").unwrap().name, "Stella Blue");
        assert_eq!(song("1999").map(|s| s.name), None);
        assert_eq!(song("2112").map(|s| s.name), None, "numbers alone aren't songs");
        let v = inline_songs("Halley's Comet > Tweezer, Bowie -> Stash");
        assert_eq!(
            v.iter().map(|s| (s.name.as_str(), s.segue)).collect::<Vec<_>>(),
            [("Halley's Comet", true), ("Tweezer", false), ("Bowie", true), ("Stash", false)]
        );
    }

    #[test]
    fn page_with_set_headings() {
        let html = r#"<html><head><title>Grateful Dead - May 8, 1977 - Barton Hall</title><script>var x="Set 1";</script></head>
        <body><nav><ul><li>Home</li><li>Shows</li><li>Songs</li><li>About</li></ul></nav>
        <h2>Set 1</h2><ol><li>New Minglewood Blues</li><li>Loser</li><li>El Paso</li></ol>
        <h2>Set II</h2><p>Scarlet Begonias &gt;<br>Fire on the Mountain<br>Estimated Prophet</p>
        <p><b>Encore:</b> One More Saturday Night</p>
        <h3>Notes</h3><p>Soundboard by Betty Cantor-Jackson.</p><p>Tape flip after Loser.</p>
        <footer>Copyright fans</footer></body></html>"#;
        let s = parse(html, "https://example.org/show?id=1").unwrap();
        assert!(s.guessed);
        assert_eq!(s.source, "example.org");
        assert_eq!(s.date.long(), "1977-05-08");
        assert_eq!(s.sets.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Set 1", "Set 2", "Encore"]);
        assert_eq!(s.song_count(), 7);
        assert!(s.sets[1].songs[0].segue);
        assert_eq!(s.info.as_deref(), Some("Soundboard by Betty Cantor-Jackson.\nTape flip after Loser."));
    }

    #[test]
    fn page_with_only_a_list() {
        let html = "<h1>Pearl Jam 2026-09-27 Dana Point</h1><nav><ol><li>a</li><li>b</li><li>c</li></ol></nav>\
            <ul><li>Tickets</li><li>Merch</li></ul>\
            <ol><li>Release</li><li>Corduroy</li><li>Given To Fly</li><li>Alive</li></ol>";
        let s = parse(html, "https://livefootsteps.org/setlist/?show_id=1148").unwrap();
        assert_eq!(s.date.long(), "2026-09-27");
        assert_eq!(
            s.songs().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["Release", "Corduroy", "Given To Fly", "Alive"]
        );
    }

    #[test]
    fn no_setlist_or_no_date() {
        assert!(parse("<p>Hello</p>", "https://x.org/").is_none());
        assert!(parse("<h2>Set 1</h2><p>A</p><p>B</p>", "https://x.org/").is_none(), "no date anywhere");
        assert!(set_heading("Settle down").is_none());
        assert_eq!(set_heading("Second Set:").unwrap().0, "Set 2");
        assert_eq!(set_heading("E2:").unwrap().0, "Encore 2");
        assert_eq!(set_heading("Acoustic Set").unwrap().0, "Acoustic Set");
    }
}
