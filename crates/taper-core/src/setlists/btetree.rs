//! The etree BitTorrent tracker, [bt.etree.org](https://bt.etree.org):
//! links to its search, opened in the user's browser.
//!
//! TaperTools never reads the tracker itself. Its `robots.txt` asks every
//! program to stay off the whole site (`User-agent: *` / `Disallow: /`) and
//! it sits behind a Cloudflare bot check, so [`super::fetch`] refuses its
//! host outright. What TaperTools can do is build the search a taper would
//! type: the show's date, the band's category and "include torrents with no
//! seeders". The taper opens it, picks the torrent, copies its description
//! and pastes it into the songs box, where [`super::pasted`] reads it.
//!
//! How the search works, as seen from its pages (December 2026; the site
//! documents none of it): `index.php?searchzzzz=<words>` matches torrents
//! with any of the words anywhere in them (quotes change nothing), `cat=<n>`
//! keeps one band (the numbers below, from the band list on its search
//! page; `0` is every band), `incldead=1` keeps torrents nobody seeds, and
//! results come 50 to a page (`page=0`, `page=50` ...).

use crate::naming::ShowDate;

/// The tracker's address.
pub const SITE: &str = "https://bt.etree.org";

/// The tracker's band list: (band, category number), from the band menu
/// on its search page as it was in December 2026. A band that isn't here
/// is searched for under every band.
pub const BANDS: &[(&str, u16)] = &[
    ("311", 217),
    ("Addison Groove Project", 196),
    ("Adienne Young and Little Sadie", 296),
    ("Agents of Good Roots", 14),
    ("ALO", 336),
    ("American Babies", 337),
    ("Amfibian", 18),
    ("Amy Helm", 338),
    ("Ancient Harmony", 19),
    ("Anders Osborne", 20),
    ("Aquarium Rescue Unit", 213),
    ("Avalon Allstars", 301),
    ("Beanland", 25),
    ("Bela Fleck & The Flecktones", 26),
    ("Bela Fleck & Tony Trischka", 27),
    ("Ben Folds", 267),
    ("Benevento Russo Duo", 248),
    ("Bernie Worrell and the WOO War", 30),
    ("Big Frog", 298),
    ("Big Head Todd and the Monsters", 32),
    ("Big In Japan", 33),
    ("Billy And The Kids", 339),
    ("Billy Strings", 387),
    ("Black Crowes", 215),
    ("Blackberry Smoke", 392),
    ("Blind Melon", 36),
    ("Bloodkin", 334),
    ("Blue Floyd", 255),
    ("Blues Traveler", 38),
    ("Bob Weir", 389),
    ("Bockman's Euphio", 39),
    ("Bonerama", 286),
    ("Brothers Past", 40),
    ("Bruce Hornsby", 41),
    ("Buckethead", 221),
    ("Built to Spill", 277),
    ("Cabinet", 340),
    ("Camper Van Beethoven", 341),
    ("Captain Soular Cat", 211),
    ("Carbon Leaf", 43),
    ("Charlie Hunter", 44),
    ("Chris Duarte", 284),
    ("Chris Robinson", 45),
    ("Club d'Elf", 46),
    ("Col. Bruce Hampton", 342),
    ("Commander Cody", 343),
    ("Cornmeal", 237),
    ("Counting Crows", 47),
    ("Cowboy Junkies", 48),
    ("Crack Sabbath", 251),
    ("Cracker", 344),
    ("Crazy Fingers", 314),
    ("Critters Buggin", 49),
    ("Cubensis", 345),
    ("Damien Rice", 311),
    ("Dan Bern", 50),
    ("Danny Barnes", 278),
    ("Dark Star Orchestra", 51),
    ("Dave Matthews Band", 252),
    ("Dave Matthews Solo", 253),
    ("David Bromberg", 208),
    ("David Gans", 55),
    ("David Gray", 56),
    ("David Grisman", 245),
    ("David Nelson Band", 226),
    ("Day by the River", 57),
    ("Dead & Company", 328),
    ("Dead Floyd", 346),
    ("Deep Banana Blackout", 59),
    ("Derek Trucks Band", 60),
    ("Dirty Dozen Brass Band", 62),
    ("Disco Biscuits", 63),
    ("Dispatch", 64),
    ("Donna Hopkins", 347),
    ("Donna the Buffalo", 65),
    ("Dopapod", 348),
    ("Dr. Didg", 66),
    ("Drive-By Truckers", 67),
    ("Driving Wheel", 349),
    ("Dub Apocalypse", 393),
    ("Dumpstaphunk", 395),
    ("Ed Palermo Big Band", 399),
    ("Edie Brickell", 68),
    ("Ekoostik Hookah", 69),
    ("Elephant Revival", 332),
    ("EN2", 235),
    ("Family Groove Company", 70),
    ("Fare Thee Well", 327),
    ("Funky Meters", 220),
    ("Furthur", 318),
    ("Galactic", 72),
    ("Garage a Trois", 2),
    ("Garaj Mahal", 73),
    ("Garcia", 74),
    ("Gary Clark Jr.", 402),
    ("Gent Treadly", 350),
    ("George Porter Jr. & Runnin' P", 75),
    ("George Wesley", 271),
    ("Giant Panda Guerilla Dub Squad", 397),
    ("Golden Gate Wingmen", 326),
    ("Gomez", 260),
    ("Goose", 403),
    ("Govt Mule", 12),
    ("Grace Potter and the Nocturnals", 287),
    ("Grampas Grass", 351),
    ("Grand Theft Bus", 77),
    ("Grateful Dead", 8),
    ("Great American Taxi", 295),
    ("Greensky Bluegrass", 322),
    ("GreyBoy AllStars", 78),
    ("GrooveSession", 352),
    ("Guster", 79),
    ("GWAR", 224),
    ("Hackensaw Boys", 293),
    ("Hairy Apes BMX", 244),
    ("Half Step", 353),
    ("Hard Working Americans", 354),
    ("Hexbelt", 242),
    ("Hill Country Revue", 319),
    ("Holly Bowling", 400),
    ("Hot Buttered Rum String Band", 272),
    ("Hotrize", 304),
    ("Howie Day", 81),
    ("Indigo Girls", 261),
    ("Infamous Stringdusters", 307),
    ("Jack Johnson", 83),
    ("Jackie Greene", 292),
    ("Jacob Fred Jazz Odyssey", 84),
    ("Jason Isbell", 355),
    ("Jason Mraz", 85),
    ("Jazz Mandolin Project", 86),
    ("Jeff Austin Band", 325),
    ("Jeff Mosier", 37),
    ("Jeff Sipe", 259),
    ("Jeff Tweedy", 87),
    ("Jemimah Puddleduck", 239),
    ("Jennifer O'Connor", 315),
    ("Jerry Joseph", 254),
    ("Jimmy Herring", 313),
    ("JJ Grey & Mofro", 232),
    ("Joan Osborne", 356),
    ("Joe Craven", 357),
    ("Joe Russo's Almost Dead", 358),
    ("John Brown's Body", 359),
    ("John Butler Trio", 89),
    ("John Cowan Band", 90),
    ("John Hartford", 91),
    ("John Mayer", 92),
    ("Karl Denson and Chris Wood", 97),
    ("Karl Denson's Tiny Universe", 98),
    ("Keller Williams", 99),
    ("Kevn Kinney", 268),
    ("Kimock", 101),
    ("Kudzu Kings", 102),
    ("Kung Fu", 329),
    ("KVHW", 103),
    ("Lake Trout", 104),
    ("Larry Campbell", 360),
    ("Larry Keel", 275),
    ("Leftover Salmon", 105),
    ("Leo Kottke & Mike Gordon", 106),
    ("Les Claypool's Fearless Flying Frog Brigade", 107),
    ("Lettuce", 331),
    ("Levon Helm", 305),
    ("Little Feat", 108),
    ("Living Daylights", 109),
    ("Lo Faber Band", 110),
    ("Los Lobos", 111),
    ("Lucero", 361),
    ("Marc Ford", 113),
    ("Marco Benevento", 362),
    ("Marcus Eaton and the Lobby", 114),
    ("Marcus King Band", 391),
    ("Mason Jennings", 115),
    ("Matisyahu", 236),
    ("Matt Nathanson", 116),
    ("Max Creek", 206),
    ("Medeski, Martin & Wood", 1),
    ("Melvin Seals and JGB", 398),
    ("Mike Clark's Prescription Renewal", 118),
    ("Mike Gordon", 204),
    ("Mike Mizwinski", 320),
    ("Modest Mouse", 266),
    ("moe.", 119),
    ("moe. side projects", 120),
    ("Mondo Gecko", 317),
    ("Moonalice", 363),
    ("Moonshine Still", 216),
    ("Mother Hips", 364),
    ("My Morning Jacket", 212),
    ("Nashville Bluegrass Band", 306),
    ("nero", 123),
    ("New Monsoon", 125),
    ("New Orleans Suspects", 365),
    ("New Riders of the Purple Sage", 126),
    ("Nicki Bluhm", 366),
    ("North Mississippi Allstars", 127),
    ("O.A.R. (Of A Revolution)", 128),
    ("Offering", 129),
    ("OM Trio", 130),
    ("On the One", 279),
    ("Oteil & the Peacemakers", 238),
    ("Other", 6),
    ("Outformation", 299),
    ("Over The Rhine", 243),
    ("Oysterhead", 132),
    ("Ozric Tentacles", 223),
    ("Papa Mali", 262),
    ("Papadosio", 367),
    ("Particle", 133),
    ("Pat McGee Band", 134),
    ("Pat Metheny", 135),
    ("Patterson Hood and Friends", 136),
    ("Pearl Jam", 137),
    ("Percy Hill", 138),
    ("Perpetual Groove", 265),
    ("Phil Lesh & Friends", 139),
    ("Phish", 5),
    ("Pigeons Playing Ping Pong", 388),
    ("Pink Talking Fish", 368),
    ("Planet Of The Abts", 369),
    ("Polyphonic Spree", 201),
    ("Porter Batiste Stoltz (PBS)", 285),
    ("Primus", 207),
    ("Project Object", 316),
    ("Punch Brothers", 370),
    ("Queens of the Stone Age", 250),
    ("Radiators", 142),
    ("Radiohead", 222),
    ("Railroad Earth", 143),
    ("Ralph Roddenbery", 371),
    ("Randall Bramblett", 372),
    ("Raq", 144),
    ("Ratdog", 145),
    ("Reid Genauer", 147),
    ("REM", 310),
    ("Robert Hunter", 148),
    ("Robert Randolph", 149),
    ("Robert Walter's 20th Congress", 150),
    ("Royal Southern Brotherhood", 373),
    ("Rusted Root", 151),
    ("Ryan Adams", 270),
    ("Sam Bush", 263),
    ("Sam Holt Band", 333),
    ("Sam Kininger Band", 303),
    ("Sawgrass", 300),
    ("Scarecrow Collection", 209),
    ("Schleigho", 153),
    ("Scott Amendola Band", 154),
    ("Scott Sharrard", 374),
    ("Seth Yacovone Band", 155),
    ("Sex Mob", 156),
    ("Signal Path", 264),
    ("Sister Sparrow and the Dirty Birds", 375),
    ("Smokin' Boomers", 234),
    ("Solar Circus", 280),
    ("Soulhat", 225),
    ("Soulive", 159),
    ("Sound Tribe Sector 9", 160),
    ("Spafford", 394),
    ("Spearhead", 161),
    ("Spin Doctors", 162),
    ("Stanton Moore", 164),
    ("Stephen Kellogg", 165),
    ("Stephen Malkmus", 274),
    ("Steve Kimock & Friends", 166),
    ("Steve Kimock Band", 167),
    ("Stockholm Syndrome", 219),
    ("Strangefolk", 168),
    ("String Cheese Incident", 169),
    ("TAUK", 376),
    ("Tea Leaf Green", 240),
    ("Tedeschi Trucks Band", 324),
    ("Tenacious D", 171),
    ("The Avalon Allstars", 258),
    ("The Big Wu", 35),
    ("The Bitteroots", 377),
    ("The Black Keys", 288),
    ("The Breakfast", 141),
    ("The Brothers Comatose", 378),
    ("The Code Talkers", 200),
    ("The Dead", 11),
    ("The Heavy Pets", 294),
    ("The Higgs", 379),
    ("The Magpie Salute", 396),
    ("The Mood Cultivation Project", 121),
    ("The Motet", 122),
    ("The New Deal", 124),
    ("The New Mastersounds", 401),
    ("The Other Ones", 131),
    ("The Recipe", 146),
    ("The Revivalists", 380),
    ("The Roots", 290),
    ("The Slip", 158),
    ("The Smashing Pumpkins", 283),
    ("The Steepwater Band", 381),
    ("The Tragically Hip", 195),
    ("The Waybacks", 282),
    ("The Werks", 382),
    ("The Word", 190),
    ("Tim Palmieri", 233),
    ("Tim Reynolds", 172),
    ("Tinsley Ellis", 383),
    ("Tishamingo", 203),
    ("Todd Snider", 308),
    ("Tommy Castro", 289),
    ("Topaz", 173),
    ("Tortoise", 174),
    ("TR3", 175),
    ("Trey Anastasio", 176),
    ("Trombone Shorty", 335),
    ("Truett Lollis", 384),
    ("Truth and Salvage Co", 323),
    ("Twiddle", 385),
    ("U-Melt", 276),
    ("Ulu", 177),
    ("Umphrey's McGee", 178),
    ("Uncle Earl", 291),
    ("Vida Blue", 180),
    ("Vinyl", 256),
    ("Violent Femmes", 297),
    ("Warren Haynes", 182),
    ("Ween", 183),
    ("Widespread Panic", 13),
    ("Wilco", 184),
    ("Will Bernard & Motherbug", 185),
    ("Will Bernard Projects", 187),
    ("Willy Porter Band", 189),
    ("Wood Brothers", 309),
    ("WTFB", 386),
    ("Xavier Rudd", 269),
    ("Yarn Music", 321),
    ("Yo La Tengo", 214),
    ("Yonder Mountain String Band", 191),
    ("Zac Brown Band", 390),
    ("Zen Tricksters", 197),
    ("Zero", 192),
    ("Zony Mash", 193),
];

/// Names tapers use for bands the tracker lists under another name.
const ALIASES: &[(&str, &str)] = &[
    ("Gov't Mule", "Govt Mule"),
    ("The Black Crowes", "Black Crowes"),
    ("The Disco Biscuits", "Disco Biscuits"),
    ("The String Cheese Incident", "String Cheese Incident"),
    ("STS9", "Sound Tribe Sector 9"),
    ("Medeski Martin and Wood", "Medeski, Martin & Wood"),
    ("MMW", "Medeski, Martin & Wood"),
    ("Jerry Garcia Band", "Garcia"),
    ("JGB", "Garcia"),
    ("Jerry Garcia", "Garcia"),
    ("Trey Anastasio Band", "Trey Anastasio"),
    ("TAB", "Trey Anastasio"),
    ("O.A.R.", "O.A.R. (Of A Revolution)"),
    ("OAR", "O.A.R. (Of A Revolution)"),
    ("R.E.M.", "REM"),
    ("Phil Lesh and Friends", "Phil Lesh & Friends"),
    ("Bob Weir & RatDog", "Ratdog"),
    ("Dead and Company", "Dead & Company"),
    ("Dead & Co", "Dead & Company"),
    ("Joe Russo's Almost Dead", "Joe Russo's Almost Dead"),
    ("JRAD", "Joe Russo's Almost Dead"),
    ("Steve Kimock", "Kimock"),
    ("Tedeschi Trucks", "Tedeschi Trucks Band"),
    ("Umphreys McGee", "Umphrey's McGee"),
    ("Dave Matthews & Tim Reynolds", "Dave Matthews Solo"),
    ("Dave Matthews", "Dave Matthews Solo"),
];

/// Letters and digits only, lower case, `&` read as "and", without a
/// leading "The ": for matching band names typed different ways.
fn key(s: &str) -> String {
    let t = s.trim();
    let t = match t.get(..4) {
        Some(p) if p.eq_ignore_ascii_case("the ") => &t[4..],
        _ => t,
    };
    super::norm(t)
}

/// The tracker's category number for a band, or `None` when it has none
/// (search every band then). The name as the tracker spells it wins, then
/// the name without "The", then the names tapers use for it.
pub fn category(artist: &str) -> Option<u16> {
    let exact = super::norm(artist);
    if exact.is_empty() {
        return None;
    }
    let by = |f: &dyn Fn(&str) -> bool| BANDS.iter().find(|(b, _)| f(b)).map(|&(_, n)| n);
    let k = key(artist);
    by(&|b| super::norm(b) == exact)
        .or_else(|| by(&|b| key(b) == k))
        .or_else(|| ALIASES.iter().find(|(a, _)| key(a) == k).and_then(|(_, b)| by(&|x| x == *b)))
}

/// The date as tapers write it in torrent names, two-digit year:
/// `94-05-04`. Because the tracker matches words anywhere in a name, this
/// finds `1994-05-04`, `ph1994-05-04` and `gd94-05-04` alike.
pub fn date_words(date: ShowDate) -> String {
    format!("{:02}-{:02}-{:02}", date.year % 100, date.month, date.day)
}

/// The tracker's search for a show: the date (see [`date_words`]), the
/// band's category when it has one, torrents with no seeders included.
/// Opened in the user's browser; never fetched.
pub fn search_url(artist: &str, date: ShowDate) -> String {
    format!("{SITE}/index.php?searchzzzz={}&cat={}&incldead=1", date_words(date), category(artist).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_map_to_categories() {
        assert_eq!(category("Phish"), Some(5));
        assert_eq!(category("phish"), Some(5));
        assert_eq!(category("Grateful Dead"), Some(8));
        assert_eq!(category("Gov't Mule"), Some(12));
        assert_eq!(category("The Disco Biscuits"), Some(63));
        assert_eq!(category("Disco Biscuits"), Some(63));
        assert_eq!(category("Bela Fleck and the Flecktones"), Some(26));
        assert_eq!(category("Umphrey's McGee"), Some(178));
        assert_eq!(category("Jerry Garcia Band"), Some(74));
        assert_eq!(category("moe."), Some(119));
        // "The Dead" is its own band; "The" doesn't make it the Grateful Dead.
        assert_eq!(category("The Dead"), Some(11));
        assert_eq!(category("The Avalon Allstars"), Some(258));
        assert_eq!(category("Avalon Allstars"), Some(301));
        assert_eq!(category("Theory of a Deadman"), None);
        assert_eq!(category("The Fieldstone Ramblers"), None);
        assert_eq!(category(""), None);
    }

    #[test]
    fn every_category_is_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for (b, n) in BANDS {
            assert!(seen.insert(*n), "{b} repeats category {n}");
        }
        for (a, b) in ALIASES {
            assert!(category(b).is_some(), "alias {a} points at {b}, which isn't listed");
        }
    }

    #[test]
    fn search_links() {
        let d = ShowDate::parse("1994-05-04").unwrap();
        assert_eq!(search_url("Phish", d), "https://bt.etree.org/index.php?searchzzzz=94-05-04&cat=5&incldead=1");
        let d = ShowDate::parse("2003-11-01").unwrap();
        assert_eq!(
            search_url("The Fieldstone Ramblers", d),
            "https://bt.etree.org/index.php?searchzzzz=03-11-01&cat=0&incldead=1"
        );
    }
}
