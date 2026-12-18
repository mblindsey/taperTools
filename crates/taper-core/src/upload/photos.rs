//! Photos from the show (a taper's phone pictures of the stage, the
//! ticket, the rig) made ready to share with the recording, and put in the
//! show folder so an archive.org upload, a copy or a torrent carries them.
//!
//! What archive.org does with pictures in an audio item, from its help
//! pages (checked December 2026):
//!
//! * A picture uploaded with the audio is shown next to the player, and
//!   archive.org makes the item's tile (`__ia_thumb.jpg`, the thumbnail in
//!   search results) from it by itself: uploaders don't make one.
//!   ("Audio and Music Items – A Basic Guide", "Files, Formats, and
//!   Derivatives – File Definitions".)
//! * Pictures should be JPEG, PNG or GIF, at least 750 pixels wide
//!   ("Control the Playlist and Player in Audio Items").
//! * With several pictures, **the first by file name** is the one used
//!   (the Live Music Archive's help page: rename the one you want with a
//!   prefix such as `1_`). The item's owner can also pick another later on
//!   archive.org (its Format set to "Item Image").
//! * The LMA asks for pictures under about 500 kB, around 1000 pixels at
//!   most (800 is usually enough), and warns that a file named `.JPG` that
//!   isn't really a JPEG stops archive.org making the MP3s.
//! * File names should use only letters, digits, `.`, `-` and `_`: archive.org
//!   can't rename or delete a single file later.
//!
//! So [`add`] turns each photo into a JPEG (phones' HEIC photos included,
//! decoded here without any system library), PNG or GIF named after the
//! show (`gd1977-05-08.sbd.miller.flac16_photo01.jpg`), shrinks large ones
//! to [`MAX_SIDE`] pixels, and can remove the place a photo was taken
//! (its GPS position), which phones record and anyone could read once the
//! photo is online. The photo to show next to the player gets the name
//! ending `_cover`, which sorts before the `_photoNN` ones.

use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, ImageEncoder};

use crate::error::{Error, IoContext, Result};

/// Extensions of photos [`add`] takes.
pub const PHOTO_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "heic", "heif"];

/// Extensions of pictures archive.org shows next to the player.
pub const SHOWN_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif"];

/// Extensions of other pictures, which archive.org keeps but doesn't show.
pub const OTHER_PICTURE_EXTENSIONS: &[&str] = &["heic", "heif", "webp", "tif", "tiff", "bmp", "avif"];

/// The longest side of a shrunk photo, in pixels: the Live Music Archive's
/// advice ("around 1000 pixels at most"). A 4:3 photo comes out 1000 × 750,
/// as wide as archive.org asks the picture next to its player to be.
pub const MAX_SIDE: u32 = 1000;

/// The size above which the Live Music Archive asks for a picture to be
/// made smaller.
pub const LARGE_BYTES: u64 = 500 * 1000;

/// The largest photo read (a phone's photos are a few MB).
const MAX_READ: u64 = 128 << 20;

/// The longest side of a photo decoded (to shrink it or turn HEIC into
/// JPEG). A 200-megapixel phone photo is 16,320 pixels wide.
const MAX_DECODE_SIDE: u32 = 1 << 14;

/// The most pixels decoded: 268 million, about 800 MB as RGB. A damaged
/// header can claim 65,535 × 65,535 pixels, which would ask for gigabytes
/// before any of the picture is read.
const MAX_DECODE_PIXELS: u64 = (MAX_DECODE_SIDE as u64) * (MAX_DECODE_SIDE as u64);

/// Refuse to decode a picture claiming more than [`MAX_DECODE_PIXELS`].
pub(crate) fn check_decode_size(path: &Path, w: u32, h: u32) -> Result<()> {
    if w as u64 * h as u64 > MAX_DECODE_PIXELS {
        return Err(Error::format(path, format!("can't read this photo: {w} × {h} pixels is too large to shrink")));
    }
    Ok(())
}

/// JPEG quality of the photos written.
const QUALITY: u8 = 88;

/// How [`add`] prepares the photos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Remove where each photo was taken (its GPS position).
    pub remove_location: bool,
    /// Shrink photos larger than [`MAX_SIDE`] pixels.
    pub shrink: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { remove_location: true, shrink: true }
    }
}

/// What a picture file holds, from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Gif,
    /// HEIC / HEIF, as iPhones and many Android phones save photos.
    Heif,
    Other,
}

impl Kind {
    /// The kind of picture `data` is.
    pub fn of(data: &[u8]) -> Kind {
        if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Kind::Jpeg
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            Kind::Png
        } else if data.starts_with(b"GIF8") {
            Kind::Gif
        } else if data.len() >= 12 && &data[4..8] == b"ftyp" && is_heif_brand(&data[8..12]) {
            Kind::Heif
        } else {
            Kind::Other
        }
    }

    /// The kind of picture in the file at `path` (from its first bytes).
    pub fn of_file(path: &Path) -> Result<Kind> {
        use std::io::Read;
        let mut head = [0u8; 12];
        let mut f = std::fs::File::open(path).at(path)?;
        let mut n = 0;
        while n < head.len() {
            match f.read(&mut head[n..]).at(path)? {
                0 => break,
                k => n += k,
            }
        }
        Ok(Kind::of(&head[..n]))
    }

    /// The name people know it by.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Jpeg => "JPEG",
            Kind::Png => "PNG",
            Kind::Gif => "GIF",
            Kind::Heif => "HEIC",
            Kind::Other => "not a picture TaperBench knows",
        }
    }

    /// Whether a file with extension `ext` should hold this kind.
    pub fn matches_ext(self, ext: &str) -> bool {
        let ext = ext.to_ascii_lowercase();
        match self {
            Kind::Jpeg => ext == "jpg" || ext == "jpeg",
            Kind::Png => ext == "png",
            Kind::Gif => ext == "gif",
            Kind::Heif => ext == "heic" || ext == "heif",
            Kind::Other => false,
        }
    }
}

/// HEIF brands of still pictures (ISO/IEC 23008-12).
fn is_heif_brand(b: &[u8]) -> bool {
    matches!(b, b"heic" | b"heix" | b"heim" | b"heis" | b"mif1" | b"msf1" | b"hevc" | b"hevx")
}

/// One photo [`add`] wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    /// The photo it came from.
    pub from: PathBuf,
    /// Its name in the show folder.
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// The photo held where it was taken, and it was removed.
    pub location_removed: bool,
    /// The photo holds where it was taken, and still does.
    pub location_kept: bool,
}

/// Make `name` safe as the start of a file name on archive.org: letters,
/// digits, `.`, `-` and `_` only.
pub fn safe_base(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let s = s.trim_matches(|c| c == '.' || c == '_').to_string();
    if s.is_empty() {
        "show".into()
    } else {
        s
    }
}

/// The photos [`add`] put in `folder` before, named after `base`: the
/// cover's name (if any) and the highest photo number.
fn existing(folder: &Path, base: &str) -> Result<(Option<String>, u32)> {
    let mut cover = None;
    let mut highest = 0;
    let cover_stem = format!("{base}_cover");
    let photo_stem = format!("{base}_photo");
    for e in std::fs::read_dir(folder).at(folder)? {
        let name = e.at(folder)?.file_name().to_string_lossy().to_string();
        let Some((stem, ext)) = name.rsplit_once('.') else { continue };
        if !SHOWN_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
            continue;
        }
        if stem == cover_stem {
            cover = Some(name.clone());
        } else if let Some(n) = stem.strip_prefix(&photo_stem).and_then(|n| n.parse::<u32>().ok()) {
            highest = highest.max(n);
        }
    }
    Ok((cover, highest))
}

/// Put `photos` in the show `folder`, named after `base` (the archive.org
/// identifier, or the folder's name; see [`safe_base`]). The photo at
/// `cover` becomes `<base>_cover.jpg`, the one archive.org shows next to the
/// player (a cover added before becomes the next numbered photo); the others
/// `<base>_photo01.jpg` and on, after any already there. HEIC photos become
/// JPEGs. `progress(done, total)` counts photos; returning `false` from
/// `keep_going` stops between photos (those written stay).
pub fn add(
    folder: &Path,
    base: &str,
    photos: &[PathBuf],
    cover: Option<usize>,
    options: Options,
    mut progress: impl FnMut(usize, usize),
    keep_going: impl Fn() -> bool,
) -> Result<Vec<Added>> {
    let base = safe_base(base);
    let (old_cover, mut number) = existing(folder, &base)?;
    let mut out = Vec::new();
    // Read and convert everything first, so a photo TaperBench can't read
    // leaves the folder as it was.
    let mut ready = Vec::new();
    for (i, p) in photos.iter().enumerate() {
        if !keep_going() {
            return Err(Error::msg("stopped"));
        }
        progress(i, photos.len());
        ready.push(prepare(p, options)?);
    }
    if cover.is_some() {
        if let Some(old) = old_cover {
            number += 1;
            let ext = old.rsplit_once('.').map(|(_, e)| e).unwrap_or("jpg");
            let to = folder.join(format!("{base}_photo{number:02}.{ext}"));
            if to.exists() {
                return Err(Error::msg(format!("{} is already in the show folder", to.display())));
            }
            std::fs::rename(folder.join(&old), &to).at(&folder.join(&old))?;
        }
    }
    for (i, (p, photo)) in photos.iter().zip(ready).enumerate() {
        let stem = if cover == Some(i) {
            format!("{base}_cover")
        } else {
            number += 1;
            format!("{base}_photo{number:02}")
        };
        let name = format!("{stem}.{}", photo.ext);
        // Never write over another file; the cover's name is free by now
        // unless the earlier cover was another kind (`.png` and `.jpg`).
        crate::util::write_file_new_or_replacing(&folder.join(&name), false, &photo.data)?;
        out.push(Added {
            from: p.clone(),
            name,
            width: photo.width,
            height: photo.height,
            bytes: photo.data.len() as u64,
            location_removed: photo.location_removed,
            location_kept: photo.location_kept,
        });
    }
    progress(photos.len(), photos.len());
    Ok(out)
}

/// A HEIC / HEIF photo at `path`, decoded and upright (for the case
/// inserts, which print the cover).
pub(crate) fn read_heif(path: &Path) -> Result<DynamicImage> {
    let data = crate::util::read_capped(path, MAX_READ)?;
    decode_heif(&data).map(|(img, _, _)| img).map_err(|e| Error::format(path, format!("can't read this photo: {e}")))
}

/// The extension a photo gets once [`prepare`]d: HEIC becomes `jpg`.
pub fn prepared_ext(path: &Path) -> Result<&'static str> {
    match Kind::of_file(path)? {
        Kind::Jpeg | Kind::Heif => Ok("jpg"),
        Kind::Png => Ok("png"),
        Kind::Gif => Ok("gif"),
        Kind::Other => Err(Error::format(path, "not a JPEG, PNG, GIF or HEIC photo")),
    }
}

/// Where Render puts the show's photos in `folder`, named after `base`
/// (the info file's name, `wgb2026-12-09`; see [`safe_base`]): `cover`
/// as `<base>_cover.jpg`, `others` as `<base>_photo01.jpg` and on, in
/// order. Each entry is the photo, then where it goes or why it can't
/// (a missing file, or not a picture).
pub fn show_photo_plan(
    folder: &Path,
    base: &str,
    cover: Option<&Path>,
    others: &[PathBuf],
) -> Vec<(PathBuf, std::result::Result<PathBuf, String>)> {
    let base = safe_base(base);
    let mut out = Vec::new();
    let mut number = 0;
    let all = cover.map(|c| (c, true)).into_iter().chain(others.iter().map(|p| (p.as_path(), false)));
    for (p, is_cover) in all {
        let stem = if is_cover {
            format!("{base}_cover")
        } else {
            number += 1;
            format!("{base}_photo{number:02}")
        };
        let dest = prepared_ext(p).map(|ext| folder.join(format!("{stem}.{ext}"))).map_err(|e| e.to_string());
        out.push((p.to_path_buf(), dest));
    }
    out
}

/// Write the photos [`show_photo_plan`] placed (those it could), each
/// [`prepare`]d with `options`, replacing a file already there only when
/// `replace`. Returns what was written and, for each photo that wasn't,
/// the photo and why.
pub fn write_show_photos(
    plan: &[(PathBuf, std::result::Result<PathBuf, String>)],
    options: Options,
    replace: bool,
) -> (Vec<Added>, Vec<(PathBuf, String)>) {
    let mut done = Vec::new();
    let mut failed = Vec::new();
    for (from, dest) in plan {
        let dest = match dest {
            Ok(d) => d,
            Err(e) => {
                failed.push((from.clone(), e.clone()));
                continue;
            }
        };
        let photo = match prepare(from, options) {
            Ok(p) => p,
            Err(e) => {
                failed.push((from.clone(), e.to_string()));
                continue;
            }
        };
        match crate::util::write_file_new_or_replacing(dest, replace, &photo.data) {
            Ok(()) => done.push(Added {
                from: from.clone(),
                name: dest.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                width: photo.width,
                height: photo.height,
                bytes: photo.data.len() as u64,
                location_removed: photo.location_removed,
                location_kept: photo.location_kept,
            }),
            Err(e) => failed.push((from.clone(), e.to_string())),
        }
    }
    (done, failed)
}

/// The cover made ready to embed as album art in every track: shrunk to
/// [`MAX_SIDE`] pixels if larger (every track carries its own copy) and
/// without where it was taken. HEIC photos become JPEG.
pub fn album_art(path: &Path) -> Result<crate::tags::Cover> {
    let p = prepare(path, Options { remove_location: true, shrink: true })?;
    let mime = match p.ext {
        "png" => "image/png",
        "gif" => "image/gif",
        _ => "image/jpeg",
    };
    Ok(crate::tags::Cover { mime: mime.into(), data: p.data })
}

/// A photo ready to write.
#[derive(Debug)]
pub struct Prepared {
    /// The file's bytes.
    pub data: Vec<u8>,
    /// Its extension: jpg, png or gif.
    pub ext: &'static str,
    pub width: u32,
    pub height: u32,
    pub location_removed: bool,
    pub location_kept: bool,
}

/// Make the photo at `path` ready to share: HEIC becomes JPEG, a large
/// JPEG or PNG is shrunk if `options.shrink` (turned upright as the
/// camera recorded), and its GPS position is removed if
/// `options.remove_location`. A JPEG, PNG or GIF that needs neither is
/// kept byte for byte, apart from the location. GIFs are never shrunk
/// (they may be animated).
pub fn prepare(path: &Path, options: Options) -> Result<Prepared> {
    let data = crate::util::read_capped(path, MAX_READ)?;
    let bad = |e: &dyn std::fmt::Display| Error::format(path, format!("can't read this photo: {e}"));
    match Kind::of(&data) {
        Kind::Heif => {
            let (img, exif, icc) = decode_heif(&data).map_err(|e| bad(&e))?;
            let had = exif.as_deref().is_some_and(exif_has_location);
            encode_jpeg(img, exif, icc, options).map(|(data, width, height)| Prepared {
                data,
                ext: "jpg",
                width,
                height,
                location_removed: had && options.remove_location,
                location_kept: had && !options.remove_location,
            })
        }
        Kind::Jpeg => {
            let mut dec = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&data)).map_err(|e| bad(&e))?;
            let (w, h) = dec.dimensions();
            let exif = dec.exif_metadata().ok().flatten();
            let had = exif.as_deref().is_some_and(exif_has_location);
            let orientation = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
            if options.shrink && w.max(h) > MAX_SIDE {
                check_decode_size(path, w, h)?;
                let icc = dec.icc_profile().ok().flatten();
                let mut img = DynamicImage::from_decoder(dec).map_err(|e| bad(&e))?;
                img.apply_orientation(orientation);
                let (data, width, height) = encode_jpeg(img, exif, icc, options)?;
                return Ok(Prepared {
                    data,
                    ext: "jpg",
                    width,
                    height,
                    location_removed: had && options.remove_location,
                    location_kept: had && !options.remove_location,
                });
            }
            let (width, height) = upright(w, h, orientation);
            let data = match options.remove_location {
                false => data,
                true => match jpeg_without_location(&data) {
                    Some(d) => d,
                    // Its metadata can't be read: made again from the
                    // picture alone (upright, at full size), without any.
                    None => {
                        check_decode_size(path, w, h)?;
                        let icc = dec.icc_profile().ok().flatten();
                        let mut img = DynamicImage::from_decoder(dec).map_err(|e| bad(&e))?;
                        img.apply_orientation(orientation);
                        let (data, width, height) = encode_jpeg(img, None, icc, Options { shrink: false, ..options })?;
                        return Ok(Prepared {
                            data,
                            ext: "jpg",
                            width,
                            height,
                            location_removed: had,
                            location_kept: false,
                        });
                    }
                },
            };
            Ok(Prepared {
                data,
                ext: "jpg",
                width,
                height,
                location_removed: had && options.remove_location,
                location_kept: had && !options.remove_location,
            })
        }
        Kind::Png => {
            let dec = image::codecs::png::PngDecoder::new(std::io::Cursor::new(&data)).map_err(|e| bad(&e))?;
            let (w, h) = dec.dimensions();
            if options.shrink && w.max(h) > MAX_SIDE {
                check_decode_size(path, w, h)?;
                let img = DynamicImage::from_decoder(dec).map_err(|e| bad(&e))?;
                let img = img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Lanczos3);
                let mut out = Vec::new();
                img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| bad(&e))?;
                return Ok(Prepared {
                    data: out,
                    ext: "png",
                    width: img.width(),
                    height: img.height(),
                    location_removed: false,
                    location_kept: false,
                });
            }
            let had = png_has_location(&data);
            let data = match options.remove_location {
                false => data,
                true => match png_without_metadata(&data) {
                    Some(d) => d,
                    // Its chunks can't be read: made again from the
                    // picture alone, without any metadata.
                    None => {
                        check_decode_size(path, w, h)?;
                        let img = DynamicImage::from_decoder(dec).map_err(|e| bad(&e))?;
                        let mut out = Vec::new();
                        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                            .map_err(|e| bad(&e))?;
                        out
                    }
                },
            };
            Ok(Prepared {
                data,
                ext: "png",
                width: w,
                height: h,
                location_removed: had && options.remove_location,
                location_kept: had && !options.remove_location,
            })
        }
        Kind::Gif => {
            let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&data)).map_err(|e| bad(&e))?;
            let (width, height) = dec.dimensions();
            Ok(Prepared { data, ext: "gif", width, height, location_removed: false, location_kept: false })
        }
        Kind::Other => Err(Error::format(path, "not a JPEG, PNG, GIF or HEIC photo")),
    }
}

/// A picture's size as it is shown, after the turn its EXIF orientation asks for.
fn upright(w: u32, h: u32, o: image::metadata::Orientation) -> (u32, u32) {
    use image::metadata::Orientation::*;
    match o {
        Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH => (h, w),
        _ => (w, h),
    }
}

/// Whether every item extent a HEIF file's `iloc` box lists fits in the
/// file. zune-heic 0.5.1 allocates an EXIF item's stated length before
/// reading it, so a damaged length asks for gigabytes (found by the fuzz
/// tests). Written from the box layout in ISO/IEC 14496-12 (`meta` and
/// `iloc`). A file this can't follow is left to the decoder to judge.
fn heif_extents_fit(data: &[u8]) -> bool {
    /// The boxes in `d`: (type, body).
    fn boxes(mut d: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut out = Vec::new();
        while d.len() >= 8 {
            let size = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as u64;
            let kind = [d[4], d[5], d[6], d[7]];
            let (head, size) = match size {
                0 => (8, d.len() as u64),
                1 if d.len() >= 16 => (16, u64::from_be_bytes(d[8..16].try_into().unwrap())),
                1 => break,
                n => (8, n),
            };
            if size < head || size > d.len() as u64 {
                break;
            }
            out.push((kind, &d[head as usize..size as usize]));
            d = &d[size as usize..];
        }
        out
    }
    fn int(d: &mut &[u8], n: usize) -> Option<u64> {
        if n > 8 || d.len() < n {
            return None;
        }
        let v = d[..n].iter().fold(0u64, |a, &b| a << 8 | b as u64);
        *d = &d[n..];
        Some(v)
    }
    fn fits(mut d: &[u8], file_len: u64) -> Option<bool> {
        let version = int(&mut d, 4)? >> 24;
        let sizes = int(&mut d, 2)?;
        let (offset_size, length_size) = ((sizes >> 12) as usize, (sizes >> 8 & 15) as usize);
        let (base_size, index_size) = ((sizes >> 4 & 15) as usize, (sizes & 15) as usize);
        let count = int(&mut d, if version < 2 { 2 } else { 4 })?;
        for _ in 0..count {
            int(&mut d, if version < 2 { 2 } else { 4 })?; // item ID
            if version >= 1 {
                int(&mut d, 2)?; // construction method
            }
            int(&mut d, 2)?; // data reference index
            int(&mut d, base_size)?;
            for _ in 0..int(&mut d, 2)? {
                if version >= 1 {
                    int(&mut d, index_size)?;
                }
                int(&mut d, offset_size)?;
                if int(&mut d, length_size)? > file_len {
                    return Some(false);
                }
            }
        }
        Some(true)
    }
    let len = data.len() as u64;
    for (kind, body) in boxes(data) {
        if &kind == b"meta" && body.len() >= 4 {
            for (k, b) in boxes(&body[4..]) {
                if &k == b"iloc" {
                    return fits(b, len).unwrap_or(true);
                }
            }
        }
    }
    true
}

/// Decode a HEIC / HEIF photo, upright (its rotation and mirroring
/// applied), with its EXIF and colour profile.
type Decoded = (DynamicImage, Option<Vec<u8>>, Option<Vec<u8>>);

fn decode_heif(data: &[u8]) -> std::result::Result<Decoded, String> {
    if !heif_extents_fit(data) {
        return Err("an item is longer than the file".into());
    }
    use zune_heic::zune_core::bytestream::ZCursor;
    use zune_heic::zune_core::colorspace::ColorSpace;
    use zune_heic::zune_core::options::DecoderOptions;
    // The software decoder everywhere (not macOS's hardware one), so a
    // photo comes out the same on every computer.
    let options = DecoderOptions::default()
        .hvec_set_use_videotoolbox(false)
        .set_hevc_max_mdat_size(MAX_READ as usize)
        .set_max_width(MAX_DECODE_SIDE as usize)
        .set_max_height(MAX_DECODE_SIDE as usize);
    let mut dec = zune_heic::HeifDecoder::new_with_options(ZCursor::new(data), options);
    let pixels = dec.decode().map_err(|e| format!("{e:?}"))?;
    let (w, h) = (dec.width().ok_or("no width")? as u32, dec.height().ok_or("no height")? as u32);
    let size_err = || "the decoded picture has the wrong size".to_string();
    let img = match dec.colorspace().ok_or("no colour space")? {
        ColorSpace::RGB => DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, pixels).ok_or_else(size_err)?),
        ColorSpace::RGBA => DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, pixels).ok_or_else(size_err)?),
        ColorSpace::Luma => DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, pixels).ok_or_else(size_err)?),
        ColorSpace::LumaA => {
            DynamicImage::ImageLumaA8(image::GrayAlphaImage::from_raw(w, h, pixels).ok_or_else(size_err)?)
        }
        c => return Err(format!("unexpected colour space {c:?}")),
    };
    Ok((img, dec.exif_data().cloned(), dec.icc_data().cloned()))
}

/// Encode an upright picture as JPEG, shrunk if `options.shrink`, with its
/// EXIF (orientation set to upright, location removed if
/// `options.remove_location`) and colour profile. Returns the bytes and the
/// size.
fn encode_jpeg(
    img: DynamicImage,
    exif: Option<Vec<u8>>,
    icc: Option<Vec<u8>>,
    options: Options,
) -> Result<(Vec<u8>, u32, u32)> {
    let img = if options.shrink && img.width().max(img.height()) > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    // JPEG has no transparency.
    let img = match img {
        DynamicImage::ImageLuma8(_) | DynamicImage::ImageRgb8(_) => img,
        DynamicImage::ImageLumaA8(_) => DynamicImage::ImageLuma8(img.to_luma8()),
        _ => DynamicImage::ImageRgb8(img.to_rgb8()),
    };
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY);
    if let Some(mut exif) = exif {
        // The pixels are upright now.
        let _ = image::metadata::Orientation::remove_from_exif_chunk(&mut exif);
        // EXIF whose location can't be taken out for sure is left out.
        let exif = if options.remove_location { exif_without_location(exif) } else { Some(exif) };
        if let Some(exif) = exif {
            let _ = enc.set_exif_metadata(exif);
        }
    }
    if let Some(icc) = icc {
        let _ = enc.set_icc_profile(icc);
    }
    let (w, h) = (img.width(), img.height());
    enc.write_image(img.as_bytes(), w, h, img.color().into())
        .map_err(|e| Error::msg(format!("couldn't write the JPEG: {e}")))?;
    Ok((out, w, h))
}

// ------------------------------------------------------------ EXIF (TIFF)

/// A TIFF structure (EXIF's layout), read with bounds checks.
struct Tiff<'a> {
    d: &'a [u8],
    le: bool,
}

/// One IFD entry: where it is, its tag, type, count and value (or offset).
type Entry = (usize, u16, u16, u32, u32);

/// Tags of the GPS IFD that give the position.
const GPS_POSITION_TAGS: &[u16] = &[0x0002, 0x0004];
/// The IFD0 tag pointing at the GPS IFD.
const GPS_IFD_TAG: u16 = 0x8825;

impl<'a> Tiff<'a> {
    fn new(d: &'a [u8]) -> Option<Tiff<'a>> {
        let le = match d.get(..4)? {
            [b'I', b'I', 42, 0] => true,
            [b'M', b'M', 0, 42] => false,
            _ => return None,
        };
        Some(Tiff { d, le })
    }
    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.d.get(at..at + 2)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }
    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.d.get(at..at + 4)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }
    /// IFD0's offset.
    fn ifd0(&self) -> Option<usize> {
        self.u32(4).map(|o| o as usize)
    }
    /// The entries of the IFD at `at`: (entry offset, tag, type, count, value).
    fn entries(&self, at: usize) -> Option<Vec<Entry>> {
        let n = self.u16(at)? as usize;
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            let e = at + 2 + 12 * i;
            v.push((e, self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?, self.u32(e + 8)?));
        }
        // The next-IFD offset must be there too.
        self.u32(at + 2 + 12 * n)?;
        Some(v)
    }
    /// The GPS IFD's offset, and IFD0's entry pointing at it.
    fn gps(&self) -> Option<(usize, usize)> {
        let ifd0 = self.ifd0()?;
        let (entry, _, _, _, off) = self.entries(ifd0)?.into_iter().find(|e| e.1 == GPS_IFD_TAG)?;
        Some((off as usize, entry))
    }
}

/// Bytes in one value of a TIFF field type.
fn type_size(t: u16) -> usize {
    match t {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

/// Whether EXIF data (TIFF structure, as `exif_metadata` returns it, or
/// with an `Exif\0\0` start) holds where the photo was taken.
pub fn exif_has_location(exif: &[u8]) -> bool {
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let Some(t) = Tiff::new(exif) else { return false };
    let Some((gps, _)) = t.gps() else { return false };
    t.entries(gps).is_some_and(|es| es.iter().any(|e| GPS_POSITION_TAGS.contains(&e.1)))
}

/// `exif` without its location, when that can be made sure of: its GPS
/// part removed, or EXIF TaperBench can read that has none. `None` when
/// it can't be read: then it may hold a position another program finds,
/// so it is left out entirely.
fn exif_without_location(mut exif: Vec<u8>) -> Option<Vec<u8>> {
    let start = if exif.starts_with(b"Exif\0\0") { 6 } else { 0 };
    let t = Tiff::new(&exif[start..])?;
    t.ifd0()?;
    if t.gps().is_none() {
        return Some(exif);
    }
    exif_remove_location(&mut exif).then_some(exif)
}

/// Remove the GPS part of EXIF data, in place (its length stays the same):
/// the GPS IFD and the values it points to are zeroed, and IFD0's pointer
/// to it is taken out. Returns `false` if the data isn't EXIF TaperBench
/// can read, or has no GPS part.
pub fn exif_remove_location(exif: &mut [u8]) -> bool {
    let start = if exif.starts_with(b"Exif\0\0") { 6 } else { 0 };
    let d = &mut exif[start..];
    let Some(t) = Tiff::new(d) else { return false };
    let (Some(ifd0), Some((gps, _))) = (t.ifd0(), t.gps()) else { return false };
    let (Some(ifd0_entries), Some(gps_entries)) = (t.entries(ifd0), t.entries(gps)) else { return false };
    // Values too long to sit in their entry live elsewhere: zero them.
    let mut zero: Vec<(usize, usize)> = Vec::new();
    for &(_, _, ty, count, value) in &gps_entries {
        let len = type_size(ty).saturating_mul(count as usize);
        if len > 4 {
            zero.push((value as usize, len));
        }
    }
    zero.push((gps, 2 + 12 * gps_entries.len() + 4));
    let le = t.le;
    for (at, len) in zero {
        if let Some(r) = d.get_mut(at..at.saturating_add(len)) {
            r.fill(0);
        }
    }
    // Take the pointer out of IFD0: move the later entries and the
    // next-IFD offset up one place, and zero the place freed.
    let n = ifd0_entries.len();
    let i = ifd0_entries.iter().position(|e| e.1 == GPS_IFD_TAG).unwrap_or(n);
    let first = ifd0 + 2;
    let end = first + 12 * n + 4;
    d.copy_within(first + 12 * (i + 1)..end, first + 12 * i);
    d[end - 12..end].fill(0);
    let count = (n - 1) as u16;
    d[ifd0..ifd0 + 2].copy_from_slice(&if le { count.to_le_bytes() } else { count.to_be_bytes() });
    true
}

// ------------------------------------------------------------------- JPEG

/// The start of an XMP packet's APP1 segment, and of extended XMP's.
const XMP_SIG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_EXT_SIG: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";

/// A JPEG's metadata segments (APPn and the like) before its image data,
/// as (marker, segment start, segment end). `None` if it isn't laid out as
/// a JPEG should be.
fn jpeg_segments(d: &[u8]) -> Option<Vec<(u8, usize, usize)>> {
    if !d.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut v = Vec::new();
    let mut at = 2;
    loop {
        // Fill bytes may come before a marker.
        while d.get(at) == Some(&0xFF) && d.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        if *d.get(at)? != 0xFF {
            return None;
        }
        let marker = *d.get(at + 1)?;
        if marker == 0xDA || marker == 0xD9 {
            // Start of the image data (or the end): no metadata after this.
            return Some(v);
        }
        let len = u16::from_be_bytes([*d.get(at + 2)?, *d.get(at + 3)?]) as usize;
        if len < 2 || at + 2 + len > d.len() {
            return None;
        }
        v.push((marker, at, at + 2 + len));
        at += 2 + len;
    }
}

/// A JPEG without where it was taken: the GPS part of its EXIF removed,
/// and its XMP (which can repeat the position) left out. The picture itself
/// is untouched. `None` if its metadata can't be read: then the location
/// can't be found to take out, and the caller makes the picture again
/// without any metadata.
pub fn jpeg_without_location(d: &[u8]) -> Option<Vec<u8>> {
    let segments = jpeg_segments(d)?;
    let mut out = Vec::with_capacity(d.len());
    out.extend_from_slice(&d[..2]);
    let mut last = 2;
    for (marker, start, end) in segments {
        let body = &d[start + 4..end];
        let keep: Option<Vec<u8>> = match marker {
            0xE1 if body.starts_with(b"Exif\0\0") => {
                // Can't take the location out alone, or can't read the
                // EXIF to know: leave out the EXIF.
                exif_without_location(body.to_vec()).map(|exif| {
                    let mut seg = d[start..start + 4].to_vec();
                    seg.extend_from_slice(&exif);
                    seg
                })
            }
            0xE1 if body.starts_with(XMP_SIG) || body.starts_with(XMP_EXT_SIG) => None,
            _ => Some(d[start..end].to_vec()),
        };
        out.extend_from_slice(&d[last..start]);
        if let Some(seg) = keep {
            out.extend_from_slice(&seg);
        }
        last = end;
    }
    out.extend_from_slice(&d[last..]);
    Some(out)
}

/// Whether the JPEG at `path` holds where it was taken.
pub fn jpeg_file_has_location(path: &Path) -> bool {
    let Ok(d) = crate::util::read_capped(path, MAX_READ) else { return false };
    jpeg_has_location(&d)
}

fn jpeg_has_location(d: &[u8]) -> bool {
    let Some(segments) = jpeg_segments(d) else { return false };
    segments.iter().any(|&(m, s, e)| {
        let body = &d[s + 4..e];
        m == 0xE1
            && ((body.starts_with(b"Exif\0\0") && exif_has_location(body))
                || (body.starts_with(XMP_SIG) && xmp_has_location(body)))
    })
}

fn xmp_has_location(xmp: &[u8]) -> bool {
    xmp.windows(11).any(|w| w == b"GPSLatitude")
}

// -------------------------------------------------------------------- PNG

/// The chunks of a PNG: (type, chunk start, chunk end).
fn png_chunks(d: &[u8]) -> Option<Vec<([u8; 4], usize, usize)>> {
    let mut v = Vec::new();
    let mut at = 8;
    while at < d.len() {
        let len = u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize;
        let ty: [u8; 4] = d.get(at + 4..at + 8)?.try_into().ok()?;
        let end = at.checked_add(12)?.checked_add(len)?;
        if end > d.len() {
            return None;
        }
        v.push((ty, at, end));
        at = end;
    }
    Some(v)
}

/// Whether a PNG's chunk is EXIF or XMP, where a position would be.
fn png_metadata_chunk(d: &[u8], ty: &[u8; 4], start: usize) -> bool {
    ty == b"eXIf" || (ty == b"iTXt" && d[start + 8..].starts_with(b"XML:com.adobe.xmp\0"))
}

fn png_has_location(d: &[u8]) -> bool {
    let Some(chunks) = png_chunks(d) else { return false };
    chunks.iter().any(|(ty, s, e)| match ty {
        b"eXIf" => exif_has_location(&d[s + 8..e - 4]),
        b"iTXt" if png_metadata_chunk(d, ty, *s) => xmp_has_location(&d[s + 8..e - 4]),
        _ => false,
    })
}

/// A PNG without its EXIF and XMP chunks; `None` if its chunks can't be
/// read (see [`jpeg_without_location`]).
fn png_without_metadata(d: &[u8]) -> Option<Vec<u8>> {
    let chunks = png_chunks(d)?;
    let mut out = d[..8].to_vec();
    for (ty, s, e) in chunks {
        if !png_metadata_chunk(d, &ty, s) {
            out.extend_from_slice(&d[s..e]);
        }
    }
    Some(out)
}

/// Whether the picture file at `path` holds where it was taken (JPEG and
/// PNG are looked at).
pub fn file_has_location(path: &Path) -> bool {
    match Kind::of_file(path) {
        Ok(Kind::Jpeg) => jpeg_file_has_location(path),
        Ok(Kind::Png) => crate::util::read_capped(path, MAX_READ).is_ok_and(|d| png_has_location(&d)),
        _ => false,
    }
}

/// The picture archive.org shows next to the player, of `files` (relative
/// to the show folder): the first JPEG, PNG or GIF by name.
pub fn player_picture(files: &[PathBuf]) -> Option<&PathBuf> {
    files
        .iter()
        .filter(|f| crate::util::has_ext(f, SHOWN_EXTENSIONS))
        .min_by(|a, b| a.to_string_lossy().replace('\\', "/").cmp(&b.to_string_lossy().replace('\\', "/")))
}
