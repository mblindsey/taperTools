//! Text parsers against random text: names, dates, times, cue sheets,
//! checksum lists and setlist pages often come from someone else, and
//! none of them may panic (a slice through a multibyte character, an
//! overflow) on anything.

use taper_core::checksum::{self, ChecksumKind};
use taper_core::setlists::{generic, pages};
use taper_core::{cue, naming, online, polywav, timefmt};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

// Pieces the parsers look for, multibyte characters next to them, and
// numbers at the edges of what fits.
const PIECES: &[&str] = &[
    "gd",
    "ph",
    "1977",
    "77",
    "-",
    ".",
    "/",
    "05",
    "08",
    "d1",
    "t03",
    "sbd",
    "flac16",
    " ",
    "\n",
    "\r\n",
    "\t",
    ":",
    ";",
    "&",
    "&amp;",
    "&#",
    "&#x",
    "#",
    "<",
    ">",
    "</",
    "<div class=\"stacked-field\">",
    "<br>",
    "<li>",
    "<title>",
    "</title>",
    "Set 1",
    "Encore",
    "TRACK",
    "01",
    "AUDIO",
    "INDEX",
    "00:00:00",
    "FILE",
    "\"",
    "WAVE",
    "TITLE",
    "PERFORMER",
    "REM",
    "é",
    "ü",
    "ß",
    "—",
    "’",
    "日本",
    "🎸",
    "\u{200b}",
    "\u{0301}",
    "Ä",
    "ǅ",
    "İ",
    "99999999999999999999",
    "18446744073709551615",
    "4294967296",
    "-1",
    "0",
    "+",
    "e",
    "x",
    "#fff",
    "a",
    "Z",
    "Jan",
    "Feb",
    "May",
    "Mär",
    "Décembre",
    "1:2:3",
    "12:34.567",
    "75",
    "*",
    "=",
    "md5",
    ".flac",
    ".wav",
    "  ",
    "{",
    "}",
    "[",
    "]",
    ",",
    "\"sets\":",
    "null",
    "\\",
    "\\u00e9",
    "\\ud83c",
];

fn text(rng: &mut Rng) -> String {
    (0..rng.below(40)).map(|_| PIECES[rng.below(PIECES.len())]).collect()
}

#[test]
fn text_parsers_never_panic() {
    let cases: usize = std::env::var("TAPER_FUZZ_CASES").ok().and_then(|s| s.parse().ok()).unwrap_or(150) * 20;
    let mut rng = Rng(0x7e47_5eed);
    let date = naming::ShowDate::parse("1977-05-08").unwrap();
    for case in 0..cases {
        let s = text(&mut rng);
        let r = std::panic::catch_unwind(|| {
            let _ = naming::parse(&s);
            let _ = naming::ShowDate::parse(&s);
            let _ = naming::sanitize(&s);
            let _ = naming::check_identifier(&s);
            let _ = timefmt::parse_cue_time(&s);
            let _ = cue::parse(&s);
            for kind in [ChecksumKind::Md5, ChecksumKind::Ffp, ChecksumKind::St5] {
                let _ = checksum::parse(kind, &s);
            }
            let _ = polywav::parse_channel_list(&s);
            let _ = taper_core::effects::parse_pan(&s);
            let _ = taper_core::ops::sanitize_file_name(&s);
            let _ = taper_core::util::natural_cmp(&s, "track 10");
            let _ = taper_core::bands::initials(&s);
            let _ = taper_core::setlists::date_in_text(&s);
            let _ = online::parse_setlists(&s);
            let _ = online::setlistfm_id(&s);
            let _ = online::parse_collections(&s);
            let _ = online::abbreviation_from_identifiers(&s);
            let _ = generic::decode_entities(&s);
            let _ = generic::html_to_text(&s);
            let _ = generic::parse(&s, "https://example.com/show");
            let _ = taper_core::setlists::fetch::host(&s);
            let _ = taper_core::setlists::fetch::robots_allows(&s, "/a/b");
            let _ = taper_core::setlists::fetch::parse_wayback(&s);
            let url = "https://example.com/x";
            let _ = pages::jerrybase(&s, url);
            let _ = pages::dmb_year(&s, 1997);
            let _ = pages::cure_links(&s, date);
            let _ = pages::cure(&s, url);
            let _ = pages::livefootsteps_links(&s, date);
            let _ = pages::livefootsteps(&s, url);
            let _ = pages::deadandco_ids(&s, date);
            let _ = pages::deadandco(&s, url);
            let _ = pages::setlistsnet(&s, url);
            let _ = pages::billybase(&s, url);
            let _ = taper_core::upload::lma::suggest_identifier(&s, Some(date), &[&s]);
        });
        assert!(r.is_ok(), "case {case}: panicked on {s:?}");
    }
}
