//! Printable inserts for a show's cases: the front insert and tray card of
//! a CD jewel case, the wrap of a DVD case, and J-cards for cassettes and
//! DATs. Each carries the show's band, date and venue, its setlist and up
//! to two pictures (Show info's cover, another photo from the show).
//!
//! The inserts are laid out at their real sizes on plain Letter or A4
//! paper, to print at home at 100 % and cut out: a thin solid outline is
//! the cut line, dashed lines are folds, and crop marks sit outside the
//! corners where the page has room. The layout ([`layout`]) is a list of
//! drawing steps ([`Op`]) in millimetres; [`pdf::write`] turns it into a
//! PDF, and the desktop app draws the same steps as its preview.
//!
//! Text is set in Helvetica, which every PDF reader has, so nothing is
//! embedded but the pictures. The setlist is shrunk, and spread over up to
//! three columns, until it fits its panel; a show too long even for the
//! smallest size ends with "…".
//!
//! Sizes (millimetres, width × height):
//! - CD front insert 120 × 120; tray card 151 × 118 (two 6.5 mm spines);
//! - DVD wrap 273 × 183 (14 mm spine; back on the left, front on the right);
//! - cassette J-card 101.6 × 101.6 (front 65, spine 12.7, flap 23.9);
//! - DAT J-card 75 × 98 (front 55, spine 13, flap 30).
//!
//! Cases vary by a millimetre or two between makers; the fold lines can
//! be moved a little when folding.

mod metrics;
pub mod pdf;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};
use crate::infofile::{self, ShowInfo};
use crate::project::{self, Show};

pub use metrics::{encode, width};

/// Millimetres in a point.
pub const PT: f32 = 25.4 / 72.0;

/// What to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// The square booklet or card in the lid of a CD jewel case.
    CdFront,
    /// The card behind the CD tray, with a spine at each side.
    CdTray,
    /// The wrap-around cover of a standard (14 mm) DVD case.
    Dvd,
    /// The folded card of a cassette case.
    Cassette,
    /// The folded card of a DAT case.
    Dat,
}

impl Kind {
    /// Every kind, in the order they are printed.
    pub const ALL: [Kind; 5] = [Kind::CdFront, Kind::CdTray, Kind::Dvd, Kind::Cassette, Kind::Dat];

    /// The name the command line uses.
    pub fn id(self) -> &'static str {
        match self {
            Kind::CdFront => "cd-front",
            Kind::CdTray => "cd-tray",
            Kind::Dvd => "dvd",
            Kind::Cassette => "cassette",
            Kind::Dat => "dat",
        }
    }

    /// The name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Kind::CdFront => "CD front insert",
            Kind::CdTray => "CD tray card",
            Kind::Dvd => "DVD case wrap",
            Kind::Cassette => "Cassette J-card",
            Kind::Dat => "DAT J-card",
        }
    }

    /// Read a command-line name; `cd` is the front insert and tray card.
    pub fn parse(s: &str) -> Option<Vec<Kind>> {
        let s = s.trim().to_ascii_lowercase();
        if s == "cd" {
            return Some(vec![Kind::CdFront, Kind::CdTray]);
        }
        Kind::ALL.into_iter().find(|k| k.id() == s).map(|k| vec![k])
    }

    /// Width and height in millimetres, laid flat.
    pub fn size(self) -> (f32, f32) {
        match self {
            Kind::CdFront => (120.0, 120.0),
            Kind::CdTray => (151.0, 118.0),
            Kind::Dvd => (273.0, 183.0),
            Kind::Cassette => (101.6, 101.6),
            Kind::Dat => (75.0, 98.0),
        }
    }
}

/// The paper the inserts are printed on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Paper {
    /// US Letter, 8.5 × 11 inches.
    #[default]
    Letter,
    /// A4, 210 × 297 mm.
    A4,
}

impl Paper {
    /// Width and height in millimetres, upright.
    pub fn size(self) -> (f32, f32) {
        match self {
            Paper::Letter => (215.9, 279.4),
            Paper::A4 => (210.0, 297.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Paper::Letter => "Letter (8.5 × 11 in)",
            Paper::A4 => "A4",
        }
    }
}

/// One line of the setlist.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// "Disc 2".
    Disc(String),
    /// "Set 1", "Encore".
    Set(String),
    /// A track: its number on the disc, title (" >" at the end for a
    /// segue) and length, when known.
    Track { number: u32, title: String, time: Option<String> },
}

/// What goes on the inserts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub artist: String,
    pub date: String,
    pub venue: String,
    pub city: String,
    pub entries: Vec<Entry>,
    /// Short lines for the back: "Source: ...", "Taper: ...".
    pub credits: Vec<String>,
}

impl Content {
    /// From the show's info, with the tracks Render will write: numbered
    /// per disc, with disc and set headings and lengths.
    pub fn from_info(info: &ShowInfo) -> Content {
        let st = &info.style;
        let mut c = Content {
            artist: info.artist.clone().unwrap_or_default(),
            date: info.date.map(|d| d.long()).unwrap_or_default(),
            venue: info.venue.clone().unwrap_or_default(),
            city: info.city.clone().unwrap_or_default(),
            ..Default::default()
        };
        for (label, v) in [("Source", &info.source), ("Lineage", &info.lineage), (st.taper_label.as_str(), &info.taper)]
        {
            if let Some(v) = v.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                c.credits.push(format!("{}: {v}", label.trim_end_matches(':')));
            }
        }
        let discs = info.discs();
        let mut seen: Vec<u32> = discs.iter().flatten().copied().collect();
        seen.dedup();
        let many = seen.len() > 1;
        let (mut disc, mut set, mut n) = (None, None::<String>, 0);
        for (t, d) in info.tracks.iter().zip(discs) {
            if many && d != disc {
                c.entries.push(Entry::Disc(format!("Disc {}", d.unwrap_or(1))));
                disc = d;
                set = None;
                n = 0;
            }
            let s = t.set.clone().filter(|s| !s.trim().is_empty());
            if s.is_some() && s != set {
                c.entries.push(Entry::Set(s.clone().unwrap_or_default()));
            }
            set = s;
            n += 1;
            let mut title = t.title.clone().unwrap_or_else(|| format!("Track {n}"));
            if t.segue {
                title.push_str(" >");
            }
            let time = (t.seconds > 0.0).then(|| infofile::length(t.seconds));
            c.entries.push(Entry::Track { number: n, title, time });
        }
        c
    }

    /// From Show info's details and setlist, when there are no tracks yet
    /// (nothing split in the Editor): the songs as typed, with their sets.
    pub fn from_show(show: &Show, info: &ShowInfo) -> Content {
        let mut c = Content::from_info(&ShowInfo { tracks: Vec::new(), ..info.clone() });
        let mut n = 0;
        for l in show.setlist.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(h) = project::set_heading(l) {
                c.entries.push(Entry::Set(h));
            } else {
                n += 1;
                c.entries.push(Entry::Track { number: n, title: l.to_string(), time: None });
            }
        }
        c
    }

    /// Read back from an info file: the first lines are the band, date,
    /// venue and city; the track lines (`01. Song [5:12]`) with the disc
    /// and set headings among them are the setlist; `Source:`, `Lineage:`
    /// and `Taper:` lines above them are the credits.
    pub fn from_info_file(text: &str) -> Content {
        let lines: Vec<&str> = text.lines().collect();
        let mut c = Content::default();
        let head: Vec<&str> = lines
            .iter()
            .map(|l| l.trim())
            .skip_while(|l| l.is_empty())
            .take_while(|l| !l.is_empty() && infofile::track_line_title(l).is_none())
            .take(4)
            .collect();
        for (field, v) in [&mut c.artist, &mut c.date, &mut c.venue, &mut c.city].into_iter().zip(&head) {
            *field = v.to_string();
        }
        let first = lines.iter().position(|l| infofile::track_line_title(l).is_some());
        let last = lines.iter().rposition(|l| infofile::track_line_title(l).is_some());
        let (Some(first), Some(last)) = (first, last) else { return c };
        for l in &lines[..first] {
            let t = l.trim();
            let lower = t.to_ascii_lowercase();
            let credit = ["source", "lineage", "taper", "recorded by", "transfer"]
                .iter()
                .any(|k| lower.starts_with(k) && lower[k.len()..].trim_start().starts_with(':'));
            if credit && c.credits.len() < 4 {
                c.credits.push(t.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }
        // Headings just above the first track belong to it.
        let mut start = first;
        while start > 0 && !lines[start - 1].trim().is_empty() && start > head.len() {
            start -= 1;
        }
        for l in &lines[start..=last] {
            let t = l.trim();
            if t.is_empty() {
                continue;
            }
            if let Some(title) = infofile::track_line_title(t) {
                let number = track_number(t).unwrap_or(0);
                c.entries.push(Entry::Track { number, title, time: trailing_time(t) });
                continue;
            }
            let h = strip_time(t).trim_end_matches(':').trim().to_string();
            if h.is_empty() || h.to_ascii_lowercase().starts_with("total") {
                continue;
            }
            let lower = h.to_ascii_lowercase();
            if lower.starts_with("disc") || lower.starts_with("cd") {
                c.entries.push(Entry::Disc(h));
            } else {
                c.entries.push(Entry::Set(h));
            }
        }
        c
    }

    /// "Venue, City".
    pub fn place(&self) -> String {
        join([self.venue.as_str(), self.city.as_str()], ", ")
    }

    /// The spine's line: "Band · 1987-11-20 · Venue, City".
    pub fn spine(&self) -> String {
        join([self.artist.as_str(), self.date.as_str(), &self.place()], " \u{b7} ")
    }

    /// The tracks, without headings.
    pub fn tracks(&self) -> usize {
        self.entries.iter().filter(|e| matches!(e, Entry::Track { .. })).count()
    }

    /// Nothing to print.
    pub fn is_empty(&self) -> bool {
        self.artist.trim().is_empty()
            && self.date.trim().is_empty()
            && self.place().is_empty()
            && self.entries.is_empty()
    }
}

fn join<'a>(parts: impl IntoIterator<Item = &'a str>, sep: &str) -> String {
    parts.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(sep)
}

/// The number on a track line: `01.`, `t01`, `d1t01`.
fn track_number(l: &str) -> Option<u32> {
    let lower = l.trim().to_ascii_lowercase();
    let mut s = lower.as_str();
    if let Some(rest) = s.strip_prefix('d') {
        if let Some(p) = rest.find('t') {
            if rest[..p].chars().all(|c| c.is_ascii_digit()) {
                s = &rest[p + 1..];
            }
        }
    }
    let s = s.strip_prefix('t').unwrap_or(s);
    let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The time at the end of a line: `[12:59]`, `(12:59)` or `12:59`.
fn trailing_time(l: &str) -> Option<String> {
    let last = l.split_whitespace().last()?;
    let t = last.trim_start_matches(['[', '(']).trim_end_matches([']', ')']);
    (infofile::is_time(t) && l.split_whitespace().count() > 1).then(|| t.to_string())
}

/// A heading without the time at its end ("Disc 1 [74:02]").
fn strip_time(l: &str) -> &str {
    match l.rsplit_once(char::is_whitespace) {
        Some((head, _)) if trailing_time(l).is_some() => head.trim_end(),
        _ => l,
    }
}

/// A picture ready for an insert: turned upright (phone photos say how in
/// their EXIF data), at most [`MAX_PIXELS`] on a side, as a JPEG for the
/// PDF and a small copy for previews.
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
    /// A copy at most 512 pixels on a side, as (width, height, RGBA).
    pub preview: (u32, u32, Vec<u8>),
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{}, {} bytes)", self.width, self.height, self.jpeg.len())
    }
}

/// Longest side of a picture in the PDF: about 400 dpi across the DVD
/// front, plenty for an inkjet.
pub const MAX_PIXELS: u32 = 2000;

/// Read a JPEG, PNG, GIF or HEIC (a phone's photo, as Show info's cover
/// can be) for an insert.
pub fn load_picture(path: &Path) -> Result<Picture> {
    use crate::upload::photos::{read_heif, Kind};
    use image::{DynamicImage, ImageDecoder, ImageReader};
    let bad = |e: image::ImageError| Error::format(path, format!("not a picture TaperBench can print: {e}"));
    let mut img = if Kind::of_file(path)? == Kind::Heif {
        read_heif(path)?
    } else {
        let reader = ImageReader::open(path).at(path)?.with_guessed_format().at(path)?;
        let mut dec = reader.into_decoder().map_err(bad)?;
        let (w, h) = dec.dimensions();
        crate::upload::photos::check_decode_size(path, w, h)?;
        let orientation = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut img = DynamicImage::from_decoder(dec).map_err(bad)?;
        img.apply_orientation(orientation);
        img
    };
    if img.width().max(img.height()) > MAX_PIXELS {
        img = img.resize(MAX_PIXELS, MAX_PIXELS, image::imageops::FilterType::Triangle);
    }
    let rgb = img.to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&rgb).map_err(bad)?;
    let small = if img.width().max(img.height()) > 512 { img.thumbnail(512, 512) } else { img }.to_rgba8();
    Ok(Picture {
        width: rgb.width(),
        height: rgb.height(),
        jpeg,
        preview: (small.width(), small.height(), small.into_raw()),
    })
}

/// The typeface of a run of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Regular,
    Bold,
    Italic,
}

/// Which way a run of text reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Left to right.
    None,
    /// Bottom to top (a CD tray's left spine).
    Up,
    /// Top to bottom (a CD tray's right spine, a DVD spine).
    Down,
}

/// One drawing step. Positions are millimetres from the page's top left
/// corner; font sizes are points; gray is 0 (black) to 1 (white).
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Text starting at `(x, y)` on its baseline.
    Text { x: f32, y: f32, size: f32, font: Font, turn: Turn, gray: f32, text: String },
    /// Picture `slot` (0 the front picture, 1 the second) shown in the box
    /// `x, y, w, h`: the part of it from `uv` (left, top, right, bottom, as
    /// fractions of its width and height) is stretched over the box.
    Image { slot: usize, x: f32, y: f32, w: f32, h: f32, uv: [f32; 4] },
    /// A line, `width` points wide, dashed or solid.
    Line { x1: f32, y1: f32, x2: f32, y2: f32, width: f32, gray: f32, dash: bool },
}

/// A page of inserts.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Millimetres.
    pub width: f32,
    pub height: f32,
    pub ops: Vec<Op>,
}

/// Lay out `kinds` (each once, in [`Kind::ALL`]'s order) on `paper`.
/// `pictures` are the sizes in pixels of the front picture and the second
/// one, when there are any.
pub fn layout(kinds: &[Kind], content: &Content, pictures: [Option<(u32, u32)>; 2], paper: Paper) -> Vec<Page> {
    const MARGIN: f32 = 12.0;
    const LABEL: f32 = 5.0;
    const GAP: f32 = 7.0;
    let (pw, ph) = paper.size();
    let pics = Pics::new(pictures);
    let mut pages: Vec<Page> = Vec::new();
    // Where the next card goes on the last page: shelf top, next x, shelf height.
    let mut shelf: Option<(f32, f32, f32)> = None;
    for kind in Kind::ALL.into_iter().filter(|k| kinds.contains(k)) {
        let (w, h) = kind.size();
        if w > pw - 2.0 * MARGIN {
            // Too wide for the page upright (the DVD wrap): a page of its
            // own, turned, with the card in the middle.
            let mut page = Page { width: ph, height: pw, ops: Vec::new() };
            let (x, y) = ((ph - w) / 2.0, (pw - h) / 2.0);
            card(&mut page, kind, x, y, content, &pics);
            pages.push(page);
            shelf = None;
            continue;
        }
        let fits_beside = |s: &(f32, f32, f32)| s.1 + w <= pw - MARGIN && s.0 + LABEL + h <= ph - MARGIN;
        let (x, top) = match shelf {
            Some(s) if fits_beside(&s) => (s.1, s.0),
            Some(s) if s.0 + s.2 + GAP + LABEL + h <= ph - MARGIN => (MARGIN, s.0 + s.2 + GAP),
            _ => {
                pages.push(Page { width: pw, height: ph, ops: Vec::new() });
                (MARGIN, MARGIN)
            }
        };
        let page = pages.last_mut().expect("a page");
        card(page, kind, x, top + LABEL, content, &pics);
        let height = match shelf {
            Some(s) if s.0 == top => s.2.max(LABEL + h),
            _ => LABEL + h,
        };
        shelf = Some((top, x + w + GAP, height));
    }
    pages
}

/// Lay out `kinds` and write them as a PDF, in one step.
pub fn make_pdf(kinds: &[Kind], content: &Content, pictures: [Option<&Picture>; 2], paper: Paper) -> Vec<u8> {
    let sizes = pictures.map(|p| p.map(|p| (p.width, p.height)));
    pdf::write(&layout(kinds, content, sizes, paper), pictures)
}

/// The pictures' sizes, and which goes where: the front picture on fronts
/// (or the second when there is no front one), the second on backs when
/// it isn't already on the front.
struct Pics {
    sizes: [Option<(u32, u32)>; 2],
}

impl Pics {
    fn new(sizes: [Option<(u32, u32)>; 2]) -> Pics {
        Pics { sizes }
    }

    fn front(&self) -> Option<(usize, (u32, u32))> {
        self.sizes[0].map(|s| (0, s)).or(self.sizes[1].map(|s| (1, s)))
    }

    fn back(&self) -> Option<(usize, (u32, u32))> {
        self.sizes[0].and(self.sizes[1]).map(|s| (1, s))
    }
}

/// A box, in millimetres.
#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w: w.max(0.0), h: h.max(0.0) }
    }

    fn inset(self, m: f32) -> Rect {
        Rect::new(self.x + m, self.y + m, self.w - 2.0 * m, self.h - 2.0 * m)
    }
}

/// Draws one card at `(x, y)`: its outline, folds, crop marks and label,
/// then its panels.
fn card(page: &mut Page, kind: Kind, x: f32, y: f32, c: &Content, pics: &Pics) {
    let (w, h) = kind.size();
    let (pw, ph) = (page.width, page.height);
    let ops = &mut page.ops;
    // The label above the card, when there is room.
    if y >= 5.0 {
        let text = format!(
            "{}, {} \u{d7} {} mm: cut on the solid line, fold on the dashed lines",
            kind.label(),
            trim_num(w),
            trim_num(h)
        );
        let text = if matches!(kind, Kind::CdFront) {
            format!("{}, {} \u{d7} {} mm: cut on the solid line", kind.label(), trim_num(w), trim_num(h))
        } else {
            text
        };
        // Clear of the crop marks at the corners.
        fit_line(ops, &text, Font::Regular, Rect::new(x + 7.0, y - 4.5, w - 14.0, 3.0), 6.0, 4.0, Align::Left, 0.45);
    }
    // Outline: the cut line.
    for (x1, y1, x2, y2) in [(x, y, x + w, y), (x + w, y, x + w, y + h), (x + w, y + h, x, y + h), (x, y + h, x, y)] {
        ops.push(Op::Line { x1, y1, x2, y2, width: 0.3, gray: 0.55, dash: false });
    }
    // Crop marks outside the corners, where the page has room.
    let mark = |ops: &mut Vec<Op>, x1: f32, y1: f32, x2: f32, y2: f32| {
        let inside = |v: f32, max: f32| (1.0..=max - 1.0).contains(&v);
        if inside(x1, pw) && inside(x2, pw) && inside(y1, ph) && inside(y2, ph) {
            ops.push(Op::Line { x1, y1, x2, y2, width: 0.25, gray: 0.0, dash: false });
        }
    };
    for (cx, dx) in [(x, -1.0), (x + w, 1.0)] {
        for (cy, dy) in [(y, -1.0), (y + h, 1.0)] {
            mark(ops, cx + dx * 1.5, cy, cx + dx * 5.0, cy);
            mark(ops, cx, cy + dy * 1.5, cx, cy + dy * 5.0);
        }
    }
    let r = Rect::new(x, y, w, h);
    let fold = |ops: &mut Vec<Op>, vertical: bool, at: f32| {
        if vertical {
            ops.push(Op::Line { x1: x + at, y1: y, x2: x + at, y2: y + h, width: 0.3, gray: 0.6, dash: true });
            mark(ops, x + at, y - 1.5, x + at, y - 5.0);
            mark(ops, x + at, y + h + 1.5, x + at, y + h + 5.0);
        } else {
            ops.push(Op::Line { x1: x, y1: y + at, x2: x + w, y2: y + at, width: 0.3, gray: 0.6, dash: true });
            mark(ops, x - 1.5, y + at, x - 5.0, y + at);
            mark(ops, x + w + 1.5, y + at, x + w + 5.0, y + at);
        }
    };
    match kind {
        Kind::CdFront => front_panel(ops, r, c, pics.front(), 22.0),
        Kind::CdTray => {
            let spine = 6.5;
            fold(ops, true, spine);
            fold(ops, true, w - spine);
            spine_text(ops, Rect::new(x, y, spine, h), c, Turn::Up);
            back_panel(ops, Rect::new(x + spine, y, w - 2.0 * spine, h), c, pics.back(), 9.0);
            spine_text(ops, Rect::new(x + w - spine, y, spine, h), c, Turn::Down);
        }
        Kind::Dvd => {
            let (spine, back) = (14.0, (273.0 - 14.0) / 2.0);
            fold(ops, true, back);
            fold(ops, true, back + spine);
            back_panel(ops, Rect::new(x, y, back, h), c, pics.back(), 10.0);
            spine_text(ops, Rect::new(x + back, y, spine, h), c, Turn::Down);
            front_panel(ops, Rect::new(x + back + spine, y, w - back - spine, h), c, pics.front(), 26.0);
        }
        Kind::Cassette | Kind::Dat => {
            let (front, spine) = if kind == Kind::Cassette { (65.0, 12.7) } else { (55.0, 13.0) };
            fold(ops, false, front);
            fold(ops, false, front + spine);
            tape_front(ops, Rect::new(x, y, w, front), c, pics.front());
            spine_text(ops, Rect::new(x, y + front, w, spine), c, Turn::None);
            flap(ops, Rect::new(x, y + front + spine, w, h - front - spine), c, pics.back());
        }
    }
}

/// "120", "101.6".
fn trim_num(v: f32) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Center,
}

/// The size between `min` and `max` at which `s` fits `width`.
fn fit_size(font: Font, s: &str, width: f32, max: f32, min: f32) -> f32 {
    let w = metrics::width(font, max, s) * PT;
    if w <= width || w == 0.0 {
        max
    } else {
        (max * width / w).max(min)
    }
}

/// `s` cut to `width` with "…" at the end.
fn ellipsize(font: Font, size: f32, s: &str, width: f32) -> String {
    if metrics::width(font, size, s) * PT <= width {
        return s.to_string();
    }
    let mut chars: Vec<char> = s.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let t: String = chars.iter().collect::<String>().trim_end().to_string() + "\u{2026}";
        if metrics::width(font, size, &t) * PT <= width {
            return t;
        }
    }
    String::new()
}

/// One line of text in the box `r` (on its first baseline), shrunk to fit
/// its width and cut if it still doesn't. Returns the height it took.
#[allow(clippy::too_many_arguments)]
fn fit_line(ops: &mut Vec<Op>, s: &str, font: Font, r: Rect, max: f32, min: f32, align: Align, gray: f32) -> f32 {
    let s = s.trim();
    if s.is_empty() {
        return 0.0;
    }
    let size = fit_size(font, s, r.w, max, min);
    let text = ellipsize(font, size, s, r.w);
    let tw = metrics::width(font, size, &text) * PT;
    let x = if align == Align::Center { r.x + (r.w - tw) / 2.0 } else { r.x };
    let ascent = 0.75 * size * PT;
    ops.push(Op::Text { x, y: r.y + ascent, size, font, turn: Turn::None, gray, text });
    size * PT * 1.25
}

/// The band, date and place, from `r`'s top. Returns the height taken.
fn title_block(ops: &mut Vec<Op>, r: Rect, c: &Content, big: f32, align: Align) -> f32 {
    let mut y = r.y;
    let lines = [(c.artist.as_str(), Font::Bold, big), (c.date.as_str(), Font::Regular, big * 0.6)];
    for (s, font, size) in lines {
        y += fit_line(ops, s, font, Rect::new(r.x, y, r.w, 0.0), size, (size * 0.45).max(4.0), align, 0.0);
    }
    let place = c.place();
    y += fit_line(ops, &place, Font::Regular, Rect::new(r.x, y, r.w, 0.0), big * 0.55, 4.0, align, 0.0);
    y - r.y
}

/// The height [`title_block`] would take.
fn title_height(r: Rect, c: &Content, big: f32) -> f32 {
    title_block(&mut Vec::new(), r, c, big, Align::Left)
}

/// The part of a `pw` × `ph` picture that fills a `w` × `h` box, cut
/// evenly from both sides.
fn cover_uv((pw, ph): (u32, u32), w: f32, h: f32) -> [f32; 4] {
    let (pa, ba) = (pw as f32 / ph.max(1) as f32, w / h.max(0.01));
    if pa > ba {
        let keep = ba / pa;
        [(1.0 - keep) / 2.0, 0.0, (1.0 + keep) / 2.0, 1.0]
    } else {
        let keep = pa / ba;
        [0.0, (1.0 - keep) / 2.0, 1.0, (1.0 + keep) / 2.0]
    }
}

/// A whole picture fitted inside `r`, centred.
fn contain(ops: &mut Vec<Op>, slot: usize, (pw, ph): (u32, u32), r: Rect) {
    let a = pw as f32 / ph.max(1) as f32;
    let (w, h) = if r.w / r.h.max(0.01) > a { (r.h * a, r.h) } else { (r.w, r.w / a) };
    if w > 1.0 && h > 1.0 {
        let (x, y) = (r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0);
        ops.push(Op::Image { slot, x, y, w, h, uv: [0.0, 0.0, 1.0, 1.0] });
    }
}

/// A picture filling `r`, cut to its shape.
fn cover(ops: &mut Vec<Op>, slot: usize, size: (u32, u32), r: Rect) {
    if r.w > 1.0 && r.h > 1.0 {
        ops.push(Op::Image { slot, x: r.x, y: r.y, w: r.w, h: r.h, uv: cover_uv(size, r.w, r.h) });
    }
}

/// A CD or DVD front: the picture, with the band, date and place under
/// it; or, with no picture, those alone, larger, in the middle.
fn front_panel(ops: &mut Vec<Op>, r: Rect, c: &Content, pic: Option<(usize, (u32, u32))>, big: f32) {
    let inner = r.inset(5.0);
    match pic {
        Some((slot, size)) => {
            let th = title_height(inner, c, big * 0.7);
            let img = Rect::new(inner.x, inner.y, inner.w, inner.h - th - 3.0);
            cover(ops, slot, size, img);
            title_block(ops, Rect::new(inner.x, inner.y + inner.h - th, inner.w, th), c, big * 0.7, Align::Center);
        }
        None => {
            let th = title_height(inner, c, big);
            title_block(ops, Rect::new(inner.x, inner.y + (inner.h - th) / 2.0, inner.w, th), c, big, Align::Center);
        }
    }
}

/// A CD tray card's or DVD's back: band and show at the top, the setlist,
/// the second picture at the side and the credits at the bottom.
fn back_panel(ops: &mut Vec<Op>, r: Rect, c: &Content, pic: Option<(usize, (u32, u32))>, max: f32) {
    let inner = r.inset(5.0);
    let mut y = inner.y;
    y += fit_line(ops, &c.artist, Font::Bold, Rect::new(inner.x, y, inner.w, 0.0), max * 1.35, 6.0, Align::Left, 0.0);
    let show = join([c.date.as_str(), &c.place()], " \u{b7} ");
    y += fit_line(ops, &show, Font::Regular, Rect::new(inner.x, y, inner.w, 0.0), max, 5.0, Align::Left, 0.0);
    y += 2.0;
    let credits = credits_block(ops, inner, c, max * 0.7);
    let bottom = inner.y + inner.h - credits - if credits > 0.0 { 2.0 } else { 0.0 };
    let mut list = Rect::new(inner.x, y, inner.w, bottom - y);
    if let Some((slot, size)) = pic {
        let pw = (inner.w * 0.36).min(list.h);
        contain(ops, slot, size, Rect::new(inner.x + inner.w - pw, y, pw, list.h));
        list.w -= pw + 4.0;
    }
    setlist(ops, &c.entries, list, max, 4.5, 3, true);
}

/// The credits at the bottom of `r`, as many as fit in three lines.
/// Returns the height taken.
fn credits_block(ops: &mut Vec<Op>, r: Rect, c: &Content, size: f32) -> f32 {
    let lh = size * PT * 1.25;
    let lines: Vec<&String> = c.credits.iter().take(3).collect();
    let h = lh * lines.len() as f32;
    let mut y = r.y + r.h - h;
    for l in lines {
        y += fit_line(ops, l, Font::Regular, Rect::new(r.x, y, r.w, 0.0), size, 4.0, Align::Left, 0.25);
    }
    h
}

/// The band, date and place along a spine, as large as it allows.
fn spine_text(ops: &mut Vec<Op>, r: Rect, c: &Content, turn: Turn) {
    let text = c.spine();
    if text.is_empty() {
        return;
    }
    let (across, along) = if turn == Turn::None { (r.h, r.w) } else { (r.w, r.h) };
    let max = (across * 0.5 / PT).min(11.0);
    let size = fit_size(Font::Bold, &text, along - 6.0, max, 4.0);
    let text = ellipsize(Font::Bold, size, &text, along - 6.0);
    let len = metrics::width(Font::Bold, size, &text) * PT;
    // Half the height of a capital, to centre the line across the spine.
    let cap = 0.36 * size * PT;
    let (x, y) = match turn {
        Turn::None => (r.x + (r.w - len) / 2.0, r.y + r.h / 2.0 + cap),
        Turn::Up => (r.x + r.w / 2.0 + cap, r.y + (r.h + len) / 2.0),
        Turn::Down => (r.x + r.w / 2.0 - cap, r.y + (r.h - len) / 2.0),
    };
    ops.push(Op::Text { x, y, size, font: Font::Bold, turn, gray: 0.0, text });
}

/// A J-card's front: the picture at the left, the band, date, place and
/// setlist beside it.
fn tape_front(ops: &mut Vec<Op>, r: Rect, c: &Content, pic: Option<(usize, (u32, u32))>) {
    let inner = r.inset(3.5);
    let mut text = inner;
    if let Some((slot, size)) = pic {
        let pw = (inner.w * 0.4).min(inner.h);
        cover(ops, slot, size, Rect::new(inner.x, inner.y, pw, inner.h));
        text = Rect::new(inner.x + pw + 3.0, inner.y, inner.w - pw - 3.0, inner.h);
    }
    let big = if r.w > 90.0 { 11.0 } else { 9.0 };
    let th = title_block(ops, text, c, big, Align::Left) + 1.0;
    let cols = if pic.is_some() { 2 } else { 3 };
    setlist(ops, &c.entries, Rect::new(text.x, text.y + th, text.w, text.h - th), 7.0, 3.5, cols, false);
}

/// A J-card's flap: the credits, with the second picture at the right.
fn flap(ops: &mut Vec<Op>, r: Rect, c: &Content, pic: Option<(usize, (u32, u32))>) {
    let inner = r.inset(3.0);
    let mut text = inner;
    if let Some((slot, size)) = pic {
        let pw = (inner.w * 0.4).min(inner.h * 1.5);
        contain(ops, slot, size, Rect::new(inner.x + inner.w - pw, inner.y, pw, inner.h));
        text.w -= pw + 3.0;
    }
    let size = if r.h > 25.0 { 6.0 } else { 5.5 };
    let lh = size * PT * 1.25;
    let mut y = text.y;
    for l in &c.credits {
        if y + lh > text.y + text.h {
            break;
        }
        y += fit_line(ops, l, Font::Regular, Rect::new(text.x, y, text.w, 0.0), size, 4.0, Align::Left, 0.0);
    }
}

/// One line of the laid-out setlist.
struct Row {
    font: Font,
    /// "12." before the first line of a track.
    number: Option<String>,
    text: String,
    time: Option<String>,
    /// Starts a heading: some space above it, unless it tops a column.
    heading: bool,
    /// Keep in the same column as the next line (a heading, or a wrapped
    /// title's first lines).
    keep: bool,
}

/// Words of `s` in lines no wider than `width`; a word too long on its
/// own is broken.
fn wrap(font: Font, size: f32, s: &str, width: f32) -> Vec<String> {
    let fits = |t: &str| metrics::width(font, size, t) * PT <= width;
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let tried = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if fits(&tried) {
            cur = tried;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if fits(word) {
            cur = word.to_string();
        } else {
            for ch in word.chars() {
                if !cur.is_empty() && !fits(&format!("{cur}{ch}")) {
                    lines.push(std::mem::take(&mut cur));
                }
                cur.push(ch);
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The rows of the setlist at `size`, in columns `cw` wide.
fn rows(entries: &[Entry], size: f32, cw: f32, times: bool) -> Vec<Row> {
    let widest = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Track { number, .. } => Some(metrics::width(Font::Regular, size, &format!("{number}.")) * PT),
            _ => None,
        })
        .fold(0.0, f32::max);
    let num_w = widest + size * PT * 0.4;
    let time_w = if times {
        entries
            .iter()
            .filter_map(|e| match e {
                Entry::Track { time: Some(t), .. } => Some(metrics::width(Font::Regular, size, t) * PT),
                _ => None,
            })
            .fold(0.0, f32::max)
            + size * PT * 0.8
    } else {
        0.0
    };
    let mut out = Vec::new();
    for e in entries {
        match e {
            Entry::Disc(h) | Entry::Set(h) => {
                let font = if matches!(e, Entry::Disc(_)) { Font::Bold } else { Font::Italic };
                let text = ellipsize(font, size, h, cw);
                out.push(Row { font, number: None, text, time: None, heading: true, keep: true });
            }
            Entry::Track { number, title, time } => {
                let lines = wrap(Font::Regular, size, title, (cw - num_w - time_w).max(cw * 0.3));
                let n = lines.len();
                for (i, l) in lines.into_iter().enumerate() {
                    let last = i + 1 == n;
                    out.push(Row {
                        font: Font::Regular,
                        number: (i == 0).then(|| format!("{number}.")),
                        text: l,
                        time: if last && times { time.clone() } else { None },
                        heading: false,
                        keep: !last,
                    });
                }
            }
        }
    }
    out
}

/// Where each row goes: (column, y from the top), for as many rows as fit
/// in `cols` columns `h` high.
fn place(rows: &[Row], lh: f32, h: f32, cols: usize) -> Vec<(usize, f32)> {
    let gap = lh * 0.4;
    let mut out = Vec::new();
    let (mut col, mut y) = (0, 0.0);
    let mut i = 0;
    while i < rows.len() {
        // A run that must stay together: headings and wrapped titles with
        // the line after them.
        let mut j = i;
        while j + 1 < rows.len() && rows[j].keep {
            j += 1;
        }
        let run = (j - i + 1) as f32 * lh;
        let above = if rows[i].heading && y > 0.0 { gap } else { 0.0 };
        if y > 0.0 && y + above + run > h {
            col += 1;
            y = 0.0;
        }
        if col >= cols {
            break;
        }
        let above = if rows[i].heading && y > 0.0 { gap } else { 0.0 };
        y += above;
        for _ in i..=j {
            if y + lh > h + 0.01 {
                return out;
            }
            out.push((col, y));
            y += lh;
        }
        i = j + 1;
    }
    out
}

/// The setlist in `r`: the largest size from `max` down to `min` at which
/// it fits, in as few of up to `cols` columns as it takes. Times are shown
/// when `times` and every track has one.
fn setlist(ops: &mut Vec<Op>, entries: &[Entry], r: Rect, max: f32, min: f32, cols: usize, times: bool) {
    if entries.is_empty() || r.w < 5.0 || r.h < 3.0 {
        return;
    }
    let times = times
        && entries.iter().all(|e| !matches!(e, Entry::Track { time: None, .. }))
        && entries.iter().any(|e| matches!(e, Entry::Track { .. }));
    const COL_GAP: f32 = 4.0;
    let mut size = max;
    loop {
        let lh = size * PT * 1.2;
        for n in 1..=cols {
            let cw = (r.w - COL_GAP * (n - 1) as f32) / n as f32;
            if cw < 12.0 && n > 1 {
                break;
            }
            let rows = rows(entries, size, cw, times);
            let at = place(&rows, lh, r.h, n);
            let last_try = size <= min && n == cols;
            if at.len() == rows.len() || last_try {
                draw_rows(ops, &rows, &at, r, cw, COL_GAP, size, rows.len() > at.len());
                return;
            }
        }
        if size <= min {
            // Columns too narrow for `cols`: one column, cut.
            let rows = rows(entries, size, r.w, times);
            let at = place(&rows, lh, r.h, 1);
            draw_rows(ops, &rows, &at, r, r.w, COL_GAP, size, rows.len() > at.len());
            return;
        }
        size = (size - 0.25).max(min);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rows(ops: &mut Vec<Op>, rows: &[Row], at: &[(usize, f32)], r: Rect, cw: f32, gap: f32, size: f32, cut: bool) {
    let ascent = 0.78 * size * PT;
    let num_w = rows
        .iter()
        .filter_map(|row| row.number.as_ref())
        .map(|n| metrics::width(Font::Regular, size, n) * PT)
        .fold(0.0, f32::max)
        + size * PT * 0.4;
    for (k, (row, &(col, y))) in rows.iter().zip(at).enumerate() {
        let x = r.x + col as f32 * (cw + gap);
        let y = r.y + y + ascent;
        if cut && k + 1 == at.len() {
            ops.push(Op::Text { x, y, size, font: Font::Italic, turn: Turn::None, gray: 0.0, text: "\u{2026}".into() });
            break;
        }
        let text = |x: f32, font: Font, text: String| Op::Text { x, y, size, font, turn: Turn::None, gray: 0.0, text };
        if row.heading {
            ops.push(text(x, row.font, row.text.clone()));
            continue;
        }
        if let Some(n) = &row.number {
            let nw = metrics::width(Font::Regular, size, n) * PT;
            // Numbers line up on their dots.
            ops.push(text(x + num_w - size * PT * 0.4 - nw, Font::Regular, n.clone()));
        }
        ops.push(text(x + num_w, row.font, row.text.clone()));
        if let Some(t) = &row.time {
            let tw = metrics::width(Font::Regular, size, t) * PT;
            ops.push(text(x + cw - tw, Font::Regular, t.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(songs: usize) -> Content {
        let mut entries = vec![Entry::Disc("Disc 1".into()), Entry::Set("Set 1".into())];
        for i in 0..songs {
            entries.push(Entry::Track {
                number: i as u32 + 1,
                title: format!("A Song With a Rather Long Name Number {i} >"),
                time: Some("12:34".into()),
            });
        }
        Content {
            artist: "The Example Band".into(),
            date: "1987-11-20".into(),
            venue: "The Old Hall".into(),
            city: "Lawrence, KS".into(),
            entries,
            credits: vec!["Source: Schoeps MK4 > Sound Devices MixPre-6".into()],
        }
    }

    fn texts(pages: &[Page]) -> Vec<String> {
        pages
            .iter()
            .flat_map(|p| &p.ops)
            .filter_map(|o| match o {
                Op::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Every drawing step stays on its page.
    fn on_page(pages: &[Page]) {
        for p in pages {
            for o in &p.ops {
                let (x, y) = match o {
                    Op::Text { x, y, .. } => (*x, *y),
                    Op::Image { x, y, w, h, .. } => {
                        assert!(x + w <= p.width && y + h <= p.height, "{o:?}");
                        (*x, *y)
                    }
                    Op::Line { x2, y2, .. } => (*x2, *y2),
                };
                assert!((0.0..=p.width).contains(&x) && (0.0..=p.height).contains(&y), "{o:?} off {p:?}");
            }
        }
    }

    #[test]
    fn cd_front_and_tray_share_a_letter_page() {
        let pages = layout(&[Kind::CdTray, Kind::CdFront], &show(12), [Some((1200, 800)), None], Paper::Letter);
        assert_eq!(pages.len(), 1);
        on_page(&pages);
        let t = texts(&pages);
        assert!(t.iter().any(|s| s == "The Example Band"));
        assert!(t.iter().any(|s| s.starts_with("A Song With")));
        assert!(t.iter().any(|s| s == "12:34"), "times on the tray card");
        assert!(!t.iter().any(|s| s == "\u{2026}"), "12 songs fit");
    }

    #[test]
    fn every_kind_fits_letter_and_a4() {
        for paper in [Paper::Letter, Paper::A4] {
            let pages = layout(&Kind::ALL, &show(20), [Some((800, 1200)), Some((1600, 900))], paper);
            on_page(&pages);
            // CD front + tray; DVD on its own turned page; cassette + DAT.
            assert_eq!(pages.len(), 3, "{paper:?}");
            assert!(pages[1].width > pages[1].height, "the DVD page is turned");
            let images = pages.iter().flat_map(|p| &p.ops).filter(|o| matches!(o, Op::Image { .. })).count();
            // Front picture on 4 fronts, the second on 4 backs.
            assert_eq!(images, 8);
        }
    }

    #[test]
    fn long_setlists_shrink_then_cut() {
        let small = layout(&[Kind::Cassette], &show(10), [None, None], Paper::Letter);
        let big = layout(&[Kind::Cassette], &show(200), [None, None], Paper::Letter);
        let size = |p: &[Page]| {
            p[0].ops
                .iter()
                .filter_map(|o| match o {
                    Op::Text { size, text, .. } if text.starts_with("A Song") => Some(*size),
                    _ => None,
                })
                .fold(f32::MAX, f32::min)
        };
        assert!(size(&big) < size(&small));
        assert!(texts(&big).iter().any(|s| s == "\u{2026}"), "200 songs don't fit a J-card");
        on_page(&big);
    }

    #[test]
    fn cover_crops_evenly() {
        let uv = cover_uv((2000, 1000), 100.0, 100.0);
        assert_eq!(uv, [0.25, 0.0, 0.75, 1.0]);
        let uv = cover_uv((1000, 2000), 100.0, 50.0);
        assert_eq!(uv, [0.0, 0.375, 1.0, 0.625]);
    }

    #[test]
    fn reads_an_info_file_back() {
        let text = "Goose\n2023-04-14\nCapitol Theatre\nPort Chester, NY\n\n\
                    Source: DPA 4060 > Zoom F6\nLineage: F6 > WAV > TaperBench\n\n\
                    Disc 1 [64:02]\nSet 1:\n01. Arrival > [3:10]\n02. Hot Tea [12:05]\n\n\
                    Disc 2\nEncore:\nd2t01 - Madhuvan (5:55)\n\nTotal time: 1:30:00\n";
        let c = Content::from_info_file(text);
        assert_eq!((c.artist.as_str(), c.date.as_str()), ("Goose", "2023-04-14"));
        assert_eq!(c.place(), "Capitol Theatre, Port Chester, NY");
        assert_eq!(c.credits.len(), 2);
        assert_eq!(
            c.entries,
            vec![
                Entry::Disc("Disc 1".into()),
                Entry::Set("Set 1".into()),
                Entry::Track { number: 1, title: "Arrival >".into(), time: Some("3:10".into()) },
                Entry::Track { number: 2, title: "Hot Tea".into(), time: Some("12:05".into()) },
                Entry::Disc("Disc 2".into()),
                Entry::Set("Encore".into()),
                Entry::Track { number: 1, title: "Madhuvan".into(), time: Some("5:55".into()) },
            ]
        );
    }

    #[test]
    fn numbers_restart_on_each_disc() {
        use crate::infofile::TrackInfo;
        let mut info = ShowInfo { artist: Some("Band".into()), ..Default::default() };
        info.style.discs = true;
        for (i, (set, new_disc)) in [("Set 1", false), ("Set 1", false), ("Set 2", true)].into_iter().enumerate() {
            info.tracks.push(TrackInfo {
                track: i as u32 + 1,
                title: Some(format!("Song {i}")),
                set: Some(set.into()),
                new_disc,
                seconds: 61.0,
                segue: i == 0,
                ..Default::default()
            });
        }
        let c = Content::from_info(&info);
        let numbers: Vec<u32> = c
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Track { number, .. } => Some(*number),
                _ => None,
            })
            .collect();
        assert_eq!(numbers, [1, 2, 1]);
        assert_eq!(c.entries[0], Entry::Disc("Disc 1".into()));
        assert_eq!(c.entries[2], Entry::Track { number: 1, title: "Song 0 >".into(), time: Some("1:01".into()) });
    }

    /// A phone photo taken upright is stored sideways with an EXIF note to
    /// turn it; the insert shows it upright.
    #[test]
    fn photos_are_turned_upright() {
        let dir = tempfile::tempdir().unwrap();
        let img = image::RgbImage::from_pixel(40, 20, image::Rgb([200, 30, 30]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&img).unwrap();
        // An APP1 Exif segment saying "turn 90 degrees clockwise" (6).
        let tiff: Vec<u8> = [
            &b"MM\0\x2a\0\0\0\x08"[..],
            &[0, 1],                                     // one entry
            &[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0], // Orientation, SHORT, 1, 6
            &[0, 0, 0, 0],                               // no next directory
        ]
        .concat();
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let len = (app1.len() + 2) as u16;
        let mut file = jpeg[..2].to_vec();
        file.extend([0xff, 0xe1]);
        file.extend(len.to_be_bytes());
        file.extend(app1);
        file.extend(&jpeg[2..]);
        let path = dir.path().join("phone.jpg");
        std::fs::write(&path, file).unwrap();
        let p = load_picture(&path).unwrap();
        assert_eq!((p.width, p.height), (20, 40));
        assert_eq!((p.preview.0, p.preview.1), (20, 40));
        let not = dir.path().join("notes.jpg");
        std::fs::write(&not, "not a picture").unwrap();
        assert!(load_picture(&not).is_err());
    }

    #[test]
    fn text_outside_win_ansi_is_folded() {
        assert_eq!(encode("Motörhead – Œ"), b"Mot\xf6rhead \x96 \x8c");
        assert_eq!(encode("Dvořák"), b"Dvor\xe1k");
        assert_eq!(encode("日本"), b"??");
    }
}
