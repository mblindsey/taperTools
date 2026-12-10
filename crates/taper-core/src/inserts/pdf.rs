//! A small PDF writer for the inserts' pages: text in the built-in
//! Helvetica faces, JPEG pictures and lines, nothing else.
//!
//! The file is the same bytes every time for the same pages and pictures
//! (no dates or random IDs), so tests can compare it.

use std::fmt::Write as _;

use super::{metrics, Font, Op, Page, Picture, Turn, PT};

/// The pages as a PDF. `pictures` are the front picture and the second
/// one that [`Op::Image`]'s slots name.
pub fn write(pages: &[Page], pictures: [Option<&Picture>; 2]) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = Vec::new();
    // 1 catalog, 2 page tree, 3-5 fonts, 6 info; pictures, then each page
    // and its content follow.
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.push(Vec::new()); // the page tree, once the pages are known
    for name in ["Helvetica", "Helvetica-Bold", "Helvetica-Oblique"] {
        objects.push(
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes(),
        );
    }
    objects
        .push(format!("<< /Producer (TaperTools {}) /Title (Case inserts) >>", env!("CARGO_PKG_VERSION")).into_bytes());
    let mut image_ids = [0usize; 2];
    for (slot, pic) in pictures.iter().enumerate() {
        if let Some(p) = pic {
            let mut obj = format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                p.width,
                p.height,
                p.jpeg.len()
            )
            .into_bytes();
            obj.extend_from_slice(&p.jpeg);
            obj.extend_from_slice(b"\nendstream");
            objects.push(obj);
            image_ids[slot] = objects.len();
        }
    }
    let mut kids = Vec::new();
    for page in pages {
        let content = content(page, image_ids);
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(&content);
        stream.extend_from_slice(b"\nendstream");
        objects.push(stream);
        let content_id = objects.len();
        let mut xobjects = String::new();
        for (slot, id) in image_ids.iter().enumerate() {
            if *id > 0 {
                let _ = write!(xobjects, " /Im{slot} {id} 0 R");
            }
        }
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {content_id} 0 R \
                 /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> /XObject <<{xobjects} >> >> >>",
                num(page.width / PT),
                num(page.height / PT)
            )
            .into_bytes(),
        );
        kids.push(format!("{} 0 R", objects.len()));
    }
    objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len()).into_bytes();

    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(obj);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1)
            .as_bytes(),
    );
    out
}

/// A number for the PDF: two decimals, no trailing zeros.
fn num(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// A PDF string: WinAnsi bytes, with `(`, `)`, `\` and bytes past ASCII
/// escaped.
fn string(s: &str) -> String {
    let mut out = String::from("(");
    for b in metrics::encode(s) {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
    out.push(')');
    out
}

/// The drawing steps of one page as PDF operators. PDF measures in points
/// from the bottom left, so positions are turned around.
fn content(page: &Page, images: [usize; 2]) -> Vec<u8> {
    let h = page.height / PT;
    let p = |v: f32| num(v / PT);
    let mut s = String::new();
    for op in &page.ops {
        match op {
            Op::Line { x1, y1, x2, y2, width, gray, dash } => {
                let dash = if *dash { "[3 2] 0 d " } else { "" };
                let _ = writeln!(
                    s,
                    "q {} G {} w {dash}{} {} m {} {} l S Q",
                    num(*gray),
                    num(*width),
                    p(*x1),
                    num(h - y1 / PT),
                    p(*x2),
                    num(h - y2 / PT)
                );
            }
            Op::Text { x, y, size, font, turn, gray, text } => {
                let f = match font {
                    Font::Regular => "F1",
                    Font::Bold => "F2",
                    Font::Italic => "F3",
                };
                let m = match turn {
                    Turn::None => "1 0 0 1",
                    Turn::Up => "0 1 -1 0",
                    Turn::Down => "0 -1 1 0",
                };
                let _ = writeln!(
                    s,
                    "q {} g BT /{f} {} Tf {m} {} {} Tm {} Tj ET Q",
                    num(*gray),
                    num(*size),
                    p(*x),
                    num(h - y / PT),
                    string(text)
                );
            }
            Op::Image { slot, x, y, w, h: bh, uv } => {
                if images.get(*slot).copied().unwrap_or(0) == 0 {
                    continue;
                }
                // The whole picture, placed so the `uv` part covers the
                // box, clipped to the box.
                let full_w = w / (uv[2] - uv[0]).max(1e-6);
                let full_h = bh / (uv[3] - uv[1]).max(1e-6);
                let full_x = x - uv[0] * full_w;
                let full_top = y - uv[1] * full_h;
                let _ = writeln!(
                    s,
                    "q {} {} {} {} re W n {} 0 0 {} {} {} cm /Im{slot} Do Q",
                    p(*x),
                    num(h - (y + bh) / PT),
                    p(*w),
                    p(*bh),
                    p(full_w),
                    p(full_h),
                    p(full_x),
                    num(h - (full_top + full_h) / PT)
                );
            }
        }
    }
    s.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::super::{layout, Content, Entry, Kind, Paper};
    use super::*;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(string("a (b) \\ é"), "(a \\(b\\) \\\\ \\351)");
        assert_eq!(num(12.0), "12");
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(-0.001), "0");
    }

    #[test]
    fn writes_a_pdf_whose_cross_reference_points_at_its_objects() {
        let c = Content {
            artist: "Band".into(),
            entries: vec![Entry::Track { number: 1, title: "Song".into(), time: None }],
            ..Default::default()
        };
        let pic = Picture { width: 1, height: 1, jpeg: vec![0xff, 0xd8, 0xff, 0xd9], preview: (1, 1, vec![0; 4]) };
        let pages = layout(&Kind::ALL, &c, [Some((1, 1)), None], Paper::Letter);
        let pdf = write(&pages, [Some(&pic), None]);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        // Read as Latin-1, so byte offsets stay character offsets.
        let text: String = pdf.iter().map(|&b| b as char).collect();
        let at = text.rfind("startxref\n").unwrap();
        let xref: usize = text[at + 10..].lines().next().unwrap().parse().unwrap();
        let chars: Vec<char> = text.chars().collect();
        let from = |i: usize| chars[i..].iter().collect::<String>();
        assert!(from(xref).starts_with("xref\n"));
        let entries: Vec<usize> =
            from(xref).lines().skip(3).take_while(|l| l.ends_with(" n ")).map(|l| l[..10].parse().unwrap()).collect();
        for (i, off) in entries.iter().enumerate() {
            assert!(from(*off).starts_with(&format!("{} 0 obj", i + 1)), "object {}", i + 1);
        }
        assert_eq!(text.matches("/Type /Page ").count(), pages.len());
        assert!(text.contains("(Band) Tj"));
        // The same pages make the same bytes.
        assert_eq!(pdf, write(&pages, [Some(&pic), None]));
    }
}
