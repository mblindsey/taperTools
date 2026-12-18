//! Show photos (`taper_core::upload::photos`): HEIC to JPEG, shrinking,
//! removing where a photo was taken, names in the show folder, and the
//! Upload tab's checks of pictures (`upload::lma::files`).
//!
//! `data/photos/rotated-gps.heic` is a made-up 64 × 48 picture (a red square
//! in its top-left corner on a gradient), encoded with the `heifer` crate
//! with the EXIF from [`exif`] (big-endian) and then turned 90° to the left
//! with a HEIF rotation (`irot`), as phones store photos taken sideways. It
//! is the only picture kept in the repository; the others are made here.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{ImageDecoder, ImageEncoder};
use taper_core::upload::lma::{self, Destination};
use taper_core::upload::photos::{self, Kind, Options};

const HEIC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/photos/rotated-gps.heic");

/// EXIF (TIFF layout) with a camera make, an orientation, and a GPS
/// position: 42°21'30" N, 71°3'45" W.
fn exif(le: bool, orientation: u16) -> Vec<u8> {
    let u16b = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let u32b = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let entry = |out: &mut Vec<u8>, tag: u16, ty: u16, count: u32, value: [u8; 4]| {
        out.extend(u16b(tag));
        out.extend(u16b(ty));
        out.extend(u32b(count));
        out.extend(value);
    };
    let make = b"TaperBench test\0";
    let mut d: Vec<u8> = if le { b"II".to_vec() } else { b"MM".to_vec() };
    d.extend(u16b(42));
    d.extend(u32b(8));
    // IFD0 at 8: three entries, then its values at 50, then the GPS IFD.
    let gps = 50 + make.len() as u32;
    d.extend(u16b(3));
    entry(&mut d, 0x010F, 2, make.len() as u32, u32b(50));
    let mut o = [0u8; 4];
    o[..2].copy_from_slice(&u16b(orientation));
    entry(&mut d, 0x0112, 3, 1, o);
    entry(&mut d, 0x8825, 4, 1, u32b(gps));
    d.extend(u32b(0));
    d.extend(make);
    assert_eq!(d.len() as u32, gps);
    // The GPS IFD: four entries, then the two positions (three rationals each).
    let values = gps + 2 + 4 * 12 + 4;
    d.extend(u16b(4));
    entry(&mut d, 1, 2, 2, *b"N\0\0\0");
    entry(&mut d, 2, 5, 3, u32b(values));
    entry(&mut d, 3, 2, 2, *b"W\0\0\0");
    entry(&mut d, 4, 5, 3, u32b(values + 24));
    d.extend(u32b(0));
    for (a, b) in [(42, 1), (21, 1), (3000, 100), (71, 1), (3, 1), (4500, 100)] {
        d.extend(u32b(a));
        d.extend(u32b(b));
    }
    d
}

/// A JPEG of a gradient with a red square at its top left, with this EXIF
/// and an XMP packet that repeats the position.
fn jpeg(w: u32, h: u32, exif: Option<Vec<u8>>) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        if x < w / 4 && y < h / 4 {
            image::Rgb([230, 20, 20])
        } else {
            image::Rgb([(x * 255 / w) as u8, 120, (y * 255 / h) as u8])
        }
    });
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    if let Some(e) = exif {
        enc.set_exif_metadata(e).unwrap();
    }
    enc.write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8).unwrap();
    // An XMP segment right after the start of the file.
    let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta><rdf:Description exif:GPSLatitude=\"42,21.5N\"/></x:xmpmeta>";
    let mut seg = vec![0xFF, 0xE1];
    seg.extend(((xmp.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(xmp);
    out.splice(2..2, seg);
    out
}

fn decode(data: &[u8]) -> image::DynamicImage {
    image::load_from_memory(data).unwrap()
}

fn exif_of(data: &[u8]) -> Option<Vec<u8>> {
    image::codecs::jpeg::JpegDecoder::new(Cursor::new(data)).unwrap().exif_metadata().unwrap()
}

fn orientation_of(data: &[u8]) -> image::metadata::Orientation {
    image::codecs::jpeg::JpegDecoder::new(Cursor::new(data)).unwrap().orientation().unwrap()
}

/// Whether the GPS rationals (42/1 and 71/1, in either byte order) are anywhere in `data`.
fn holds_position(data: &[u8]) -> bool {
    let pats: [[u8; 8]; 4] =
        [[0, 0, 0, 42, 0, 0, 0, 1], [42, 0, 0, 0, 1, 0, 0, 0], [0, 0, 0, 71, 0, 0, 0, 1], [71, 0, 0, 0, 1, 0, 0, 0]];
    pats.iter().any(|p| data.windows(8).any(|w| w == p)) || data.windows(11).any(|w| w == b"GPSLatitude")
}

fn red(p: image::Rgba<u8>) -> bool {
    p[0] > 180 && p[1] < 80 && p[2] < 80
}

#[test]
fn heic_becomes_an_upright_jpeg_without_its_location() {
    assert_eq!(Kind::of_file(Path::new(HEIC)).unwrap(), Kind::Heif);
    let p = photos::prepare(Path::new(HEIC), Options::default()).unwrap();
    assert_eq!((p.ext, p.width, p.height), ("jpg", 48, 64));
    assert!(p.location_removed && !p.location_kept);
    assert_eq!(Kind::of(&p.data), Kind::Jpeg);
    let img = decode(&p.data);
    assert_eq!((img.width(), img.height()), (48, 64));
    // Turned 90° to the left: the red corner is now at the bottom left.
    use image::GenericImageView;
    assert!(red(img.get_pixel(3, 60)), "{:?}", img.get_pixel(3, 60));
    assert!(!red(img.get_pixel(3, 3)));
    // The EXIF stays (the camera), upright, without the position.
    let e = exif_of(&p.data).unwrap();
    // (The test photo was made when the app was called TaperTools.)
    assert!(e.windows(15).any(|w| w == b"TaperTools test"));
    assert!(!photos::exif_has_location(&e));
    assert!(!holds_position(&p.data));
    assert_eq!(orientation_of(&p.data), image::metadata::Orientation::NoTransforms);

    let kept = photos::prepare(Path::new(HEIC), Options { remove_location: false, shrink: true }).unwrap();
    assert!(kept.location_kept && !kept.location_removed);
    assert!(photos::exif_has_location(&exif_of(&kept.data).unwrap()));
}

#[test]
fn a_jpegs_location_comes_out_and_nothing_else_changes() {
    for le in [true, false] {
        let original = jpeg(40, 30, Some(exif(le, 6)));
        assert!(holds_position(&original));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("IMG_0001.JPG");
        std::fs::write(&path, &original).unwrap();
        assert!(photos::file_has_location(&path));

        let p = photos::prepare(&path, Options::default()).unwrap();
        assert!(p.location_removed);
        // Small enough to keep as it is: only the metadata changes.
        assert_eq!(decode(&p.data).to_rgb8(), decode(&original).to_rgb8());
        assert!(!holds_position(&p.data), "le {le}");
        // Shown turned (orientation 6), as the camera recorded.
        assert_eq!((p.width, p.height), (30, 40));
        assert_eq!(orientation_of(&p.data), image::metadata::Orientation::Rotate90);
        let e = exif_of(&p.data).unwrap();
        assert!(e.windows(15).any(|w| w == b"TaperBench test"));
        assert!(!photos::exif_has_location(&e));

        // Kept: byte for byte.
        let k = photos::prepare(&path, Options { remove_location: false, shrink: true }).unwrap();
        assert_eq!(k.data, original);
        assert!(k.location_kept);
    }
}

#[test]
fn large_photos_shrink_upright() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.jpg");
    std::fs::write(&path, jpeg(1600, 1200, Some(exif(false, 6)))).unwrap();
    let p = photos::prepare(&path, Options::default()).unwrap();
    // Orientation 6 turns it upright: 1200 × 1600, shrunk to 750 × 1000.
    assert_eq!((p.width, p.height), (750, 1000));
    let img = decode(&p.data);
    assert_eq!((img.width(), img.height()), (750, 1000));
    use image::GenericImageView;
    // Turned 90° to the right: the red corner is at the top right.
    assert!(red(img.get_pixel(740, 10)));
    assert_eq!(orientation_of(&p.data), image::metadata::Orientation::NoTransforms);
    assert!(!holds_position(&p.data));

    // Full size when asked.
    let full = photos::prepare(&path, Options { remove_location: true, shrink: false }).unwrap();
    assert_eq!((full.width, full.height), (1200, 1600));

    // A large PNG shrinks as PNG.
    let png = dir.path().join("ticket.png");
    image::RgbImage::from_pixel(2000, 500, image::Rgb([1, 2, 3])).save(&png).unwrap();
    let p = photos::prepare(&png, Options::default()).unwrap();
    assert_eq!((p.ext, p.width, p.height), ("png", 1000, 250));
}

#[test]
fn a_pngs_exif_and_xmp_come_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.png");
    let mut enc_out = Vec::new();
    let mut enc = image::codecs::png::PngEncoder::new(&mut enc_out);
    enc.set_exif_metadata(exif(true, 1)).unwrap();
    enc.write_image(&[9u8; 4 * 4 * 3], 4, 4, image::ExtendedColorType::Rgb8).unwrap();
    std::fs::write(&path, &enc_out).unwrap();
    assert!(photos::file_has_location(&path));
    let p = photos::prepare(&path, Options::default()).unwrap();
    assert!(p.location_removed);
    assert!(!holds_position(&p.data));
    assert_eq!(decode(&p.data).to_rgb8(), decode(&enc_out).to_rgb8());
}

/// When TaperBench can't walk a picture's metadata (here, bytes after a
/// PNG's end that its own reader trips on, though the picture decodes),
/// the location still never gets through: the picture is made again
/// without any metadata, rather than passed on as it was.
#[test]
fn a_location_that_cant_be_found_never_gets_through() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.png");
    let mut png = Vec::new();
    let mut enc = image::codecs::png::PngEncoder::new(&mut png);
    enc.set_exif_metadata(exif(true, 1)).unwrap();
    enc.write_image(&[9u8; 4 * 4 * 3], 4, 4, image::ExtendedColorType::Rgb8).unwrap();
    png.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, b'j', b'u', b'n', b'k']);
    std::fs::write(&path, &png).unwrap();
    assert!(holds_position(&png));
    let p = photos::prepare(&path, Options::default()).unwrap();
    assert!(!holds_position(&p.data), "the position was passed on");
    assert_eq!(decode(&p.data).to_rgb8(), decode(&png).to_rgb8());
}

#[test]
fn broken_exif_never_panics() {
    let e = exif(true, 6);
    for n in 0..e.len() {
        let mut part = e[..n].to_vec();
        let _ = photos::exif_has_location(&part);
        let _ = photos::exif_remove_location(&mut part);
        // Pointers aimed past the end.
        let mut wild = e.clone();
        wild[n] = 0xFF;
        let _ = photos::exif_has_location(&wild);
        let _ = photos::exif_remove_location(&mut wild);
    }
    let j = jpeg(16, 16, Some(e));
    for n in 0..j.len().min(400) {
        let _ = photos::jpeg_without_location(&j[..n]);
    }
}

#[test]
fn not_a_photo_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.jpg");
    std::fs::write(&path, b"just text").unwrap();
    assert!(photos::prepare(&path, Options::default()).is_err());
}

fn names(folder: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    v.sort();
    v
}

#[test]
fn photos_are_named_after_the_show_and_the_cover_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("phone");
    let show = dir.path().join("show");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&show).unwrap();
    let a = src.join("IMG_0001.JPG");
    let b = src.join("IMG_0002.HEIC");
    std::fs::write(&a, jpeg(40, 30, Some(exif(true, 1)))).unwrap();
    std::fs::copy(HEIC, &b).unwrap();
    let base = "hp2024-09-20.aud.rivers.flac16";

    let added =
        photos::add(&show, base, &[a.clone(), b.clone()], Some(1), Options::default(), |_, _| {}, || true).unwrap();
    assert_eq!(added[0].name, format!("{base}_photo01.jpg"));
    assert_eq!(added[1].name, format!("{base}_cover.jpg"));
    assert!(added.iter().all(|a| a.location_removed));
    assert_eq!(names(&show), [format!("{base}_cover.jpg"), format!("{base}_photo01.jpg")]);

    // More later: numbered on; a new cover moves the old one along.
    photos::add(&show, base, &[a.clone(), b.clone()], Some(0), Options::default(), |_, _| {}, || true).unwrap();
    assert_eq!(
        names(&show),
        [
            format!("{base}_cover.jpg"),
            format!("{base}_photo01.jpg"),
            format!("{base}_photo02.jpg"),
            format!("{base}_photo03.jpg"),
        ]
    );
    // The new cover is photo a (40 × 30), the old one (b, 48 × 64) is photo02.
    let cover = decode(&std::fs::read(show.join(format!("{base}_cover.jpg"))).unwrap());
    assert_eq!((cover.width(), cover.height()), (40, 30));
    let old = decode(&std::fs::read(show.join(format!("{base}_photo02.jpg"))).unwrap());
    assert_eq!((old.width(), old.height()), (48, 64));

    // A photo TaperBench can't read leaves the folder as it was.
    let bad = src.join("bad.jpg");
    std::fs::write(&bad, b"nope").unwrap();
    assert!(photos::add(&show, base, &[a, bad], Some(0), Options::default(), |_, _| {}, || true).is_err());
    assert_eq!(names(&show).len(), 4);

    assert_eq!(photos::safe_base("My Show: 2024/09/20 "), "My_Show__2024_09_20");
    assert_eq!(photos::safe_base("  "), "show");
}

#[test]
fn archive_org_shows_the_first_picture_by_name() {
    let files: Vec<PathBuf> =
        ["t01.flac", "show_photo01.jpg", "show_cover.png", "art/zz.gif", "a.txt"].iter().map(PathBuf::from).collect();
    assert_eq!(photos::player_picture(&files), Some(&PathBuf::from("art/zz.gif")));
    assert_eq!(photos::player_picture(&files[..3]), Some(&PathBuf::from("show_cover.png")));
    assert_eq!(photos::player_picture(&files[..1]), None);
}

#[test]
fn the_upload_checks_look_at_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let show = dir.path();
    // A tiny FLAC is enough for the checks.
    let spec = taper_core::ops::OutputSpec { format: taper_core::OutputFormat::Flac, ..Default::default() };
    taper_core::ops::write_audio(&show.join("hp2024-09-20t01.flac"), &spec, taper_core::PcmFormat::CD, None, |w| {
        w.write(&[0u8; 4 * 4410])
    })
    .unwrap();
    std::fs::write(show.join("hp2024-09-20.txt"), "The Hollow Pines\n").unwrap();
    std::fs::write(show.join("stage.jpg"), jpeg(40, 30, Some(exif(true, 1)))).unwrap();
    std::fs::copy(HEIC, show.join("crowd.heic")).unwrap();
    std::fs::copy(HEIC, show.join("ticket.JPG")).unwrap();
    let big: Vec<u8> = photos::jpeg_without_location(&jpeg(40, 30, None))
        .unwrap()
        .into_iter()
        .chain(std::iter::repeat_n(0u8, 600_000))
        .collect();
    std::fs::write(show.join("band.jpg"), big).unwrap();

    let f = lma::files(show, Destination::Lma).unwrap();
    assert!(f.problems.iter().any(|p| p.contains("ticket.JPG is named .jpg but is a HEIC")), "{:?}", f.problems);
    assert!(f.warnings.iter().any(|w| w.contains("not crowd.heic")), "{:?}", f.warnings);
    assert!(f.warnings.iter().any(|w| w.contains("500 kB: band.jpg is larger")), "{:?}", f.warnings);
    assert!(f.warnings.iter().any(|w| w.starts_with("stage.jpg holds where it was taken")), "{:?}", f.warnings);
    assert_eq!(f.player_picture, Some(PathBuf::from("band.jpg")));
}

/// A damaged JPEG header claiming 65,279 × 65,535 pixels is refused before
/// decoding, instead of asking for 12 GB (found by the fuzz tests).
#[test]
fn a_photo_claiming_billions_of_pixels_is_refused() {
    let img = image::RgbImage::from_fn(40, 30, |x, y| image::Rgb([(x * 6) as u8, (y * 8) as u8, 90]));
    let mut c = std::io::Cursor::new(Vec::new());
    img.write_to(&mut c, image::ImageFormat::Jpeg).unwrap();
    let mut v = c.into_inner();
    let sof = v.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    v[sof + 5..sof + 9].copy_from_slice(&[0xFE, 0xFF, 0xFF, 0xFF]);
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("huge.jpg");
    std::fs::write(&p, &v).unwrap();
    let opts = taper_core::upload::photos::Options { remove_location: true, shrink: true };
    let e = taper_core::upload::photos::prepare(&p, opts).unwrap_err().to_string();
    assert!(e.contains("too large"), "{e}");
    let e = taper_core::inserts::load_picture(&p).unwrap_err().to_string();
    assert!(e.contains("too large"), "{e}");
}

/// A damaged copy of `rotated-gps.heic` whose EXIF item claims to be about
/// 4 GB long: refused, instead of zune-heic allocating that much first
/// (found by the fuzz tests).
#[test]
fn a_heic_item_longer_than_the_file_is_refused() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/photos/damaged-item-length.heic");
    let opts = taper_core::upload::photos::Options { remove_location: true, shrink: true };
    let e = taper_core::upload::photos::prepare(&p, opts).unwrap_err().to_string();
    assert!(e.contains("longer than the file"), "{e}");
}
