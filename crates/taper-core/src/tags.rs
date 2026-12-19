//! Reading and writing metadata tags (via the `lofty` crate): Vorbis comments
//! in FLAC/Ogg, ID3v2 in MP3/AIFF/WAV, MP4 atoms in M4A (ALAC, or AAC from
//! elsewhere), APEv2 in APE and WavPack. Shorten and TTA files carry no tags
//! TaperBench can edit.
//!
//! Each format has its own tag system, and the same field has different names
//! in each (the title is `TITLE` in Vorbis comments, `TIT2` in ID3v2, `©nam` in
//! MP4). [`TagSet`] is the common set TaperBench edits; [`read`] and [`write`]
//! translate it to and from each format through lofty's generic `Tag`, plus a
//! format's native tag for the free-form fields tapers use (`VENUE`, `SOURCE`,
//! `TAPER`, ...) that the generic tag can't carry.
//!
//! Tags are written into the file in place; the audio itself is never
//! touched, so `.ffp` and `.st5` checksums stay valid after tagging (a plain
//! `.md5` of the whole file does not).

use std::path::Path;

use lofty::ape::{ApeFile, ApeItem, ApeTag};
use lofty::config::{ParseOptions, WriteOptions};
use lofty::flac::FlacFile;
use lofty::id3::v2::Frame;
use lofty::id3::v2::Id3v2Tag;
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OpusFile, VorbisFile};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, ItemValue, Tag, TagType};
use lofty::wavpack::WavPackFile;

use crate::error::{Error, Result};

/// The tag fields TaperBench edits. `None` means "leave as is" when merging.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagSet {
    /// Track title.
    pub title: Option<String>,
    /// Performer of the track (the band).
    pub artist: Option<String>,
    /// Performer of the whole show, when tracks differ (guests, splits).
    pub album_artist: Option<String>,
    /// Album, for live recordings usually the date and venue.
    pub album: Option<String>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
    pub date: Option<String>,
    /// Track number.
    pub track: Option<u32>,
    /// Tracks in the set.
    pub track_total: Option<u32>,
    /// Disc (or set) number.
    pub disc: Option<u32>,
    /// Discs in the set.
    pub disc_total: Option<u32>,
    /// Genre.
    pub genre: Option<String>,
    /// Free-text comment.
    pub comment: Option<String>,
    /// Marks a compilation (iTunes groups such tracks under one album).
    pub compilation: Option<bool>,
    /// ReplayGain, as stored: gains like "-6.48 dB", peaks like "0.988525".
    pub rg_track_gain: Option<String>,
    /// ReplayGain track peak (linear, 1.0 = full scale).
    pub rg_track_peak: Option<String>,
    /// ReplayGain album gain.
    pub rg_album_gain: Option<String>,
    /// ReplayGain album peak.
    pub rg_album_peak: Option<String>,
    /// Venue, location and other free-form fields used by tapers.
    pub extra: Vec<(String, String)>,
    /// Front cover image.
    pub cover: Option<Cover>,
}

impl TagSet {
    /// Every text field in plain ASCII, for old players (see
    /// [`ascii_text`](crate::infofile::ascii_text)).
    pub fn ascii_only(&mut self) {
        use crate::infofile::ascii_text;
        for f in [
            &mut self.title,
            &mut self.artist,
            &mut self.album_artist,
            &mut self.album,
            &mut self.genre,
            &mut self.comment,
        ] {
            if let Some(v) = f.as_mut() {
                *v = ascii_text(v);
            }
        }
        for (_, v) in &mut self.extra {
            *v = ascii_text(v);
        }
    }
}

/// Album art: an image and its type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    /// `image/jpeg`, `image/png` or `image/gif`.
    pub mime: String,
    /// The image file's bytes.
    pub data: Vec<u8>,
}

impl Cover {
    /// Load an image file as album art, recognizing the type from its first
    /// bytes (not the extension).
    pub fn from_file(path: &Path) -> Result<Cover> {
        let data = crate::util::read_capped(path, 64 << 20)?;
        let mime = if data.starts_with(&[0x89, b'P', b'N', b'G']) {
            "image/png"
        } else if data.starts_with(&[0xFF, 0xD8]) {
            "image/jpeg"
        } else if data.starts_with(b"GIF8") {
            "image/gif"
        } else {
            return Err(Error::format(path, "album art must be a JPEG, PNG or GIF image"));
        };
        Ok(Cover { mime: mime.into(), data })
    }
}

impl TagSet {
    /// True when no field is set.
    pub fn is_empty(&self) -> bool {
        *self == TagSet::default()
    }
}

/// A lofty error naming the file.
fn lofty_err(path: &Path, e: impl std::fmt::Display) -> Error {
    Error::format(path, format!("tags: {e}"))
}

/// Whether TaperBench can read and write tags in this file.
pub fn supported(path: &Path) -> bool {
    matches!(
        crate::audio::detect(path),
        Ok(crate::audio::AudioKind::Flac
            | crate::audio::AudioKind::Wav
            | crate::audio::AudioKind::Aiff
            | crate::audio::AudioKind::Ape
            | crate::audio::AudioKind::WavPack
            | crate::audio::AudioKind::Alac)
    ) || crate::util::has_ext(path, &["mp3", "m4a", "mp4", "ogg", "opus"])
}

/// Read the tags of the file at `path`: the format's main tag, plus
/// free-form fields from its native tag.
pub fn read(path: &Path) -> Result<TagSet> {
    // Only the tags are needed, not the audio properties: skipping them
    // also keeps lofty's length arithmetic away from a damaged file's
    // header fields (a DSF claiming an absurd length overflowed it).
    let file = lofty::probe::Probe::open(path)
        .and_then(|p| p.options(ParseOptions::new().read_properties(false)).read())
        .map_err(|e| lofty_err(path, e))?;
    let empty = Tag::new(file.primary_tag_type());
    let tag = file.primary_tag().or_else(|| file.first_tag()).unwrap_or(&empty);
    let s = |k: ItemKey| tag.get_string(k).map(str::to_string);
    let mut t = TagSet {
        title: tag.title().map(|c| c.into_owned()),
        artist: tag.artist().map(|c| c.into_owned()),
        album_artist: s(ItemKey::AlbumArtist),
        album: tag.album().map(|c| c.into_owned()),
        date: s(ItemKey::RecordingDate).or_else(|| s(ItemKey::Year)),
        track: tag.track(),
        track_total: tag.track_total(),
        disc: tag.disk(),
        disc_total: tag.disk_total(),
        genre: tag.genre().map(|c| c.into_owned()),
        comment: tag.comment().map(|c| c.into_owned()),
        compilation: s(ItemKey::FlagCompilation).map(|v| v == "1" || v.eq_ignore_ascii_case("true")),
        rg_track_gain: s(ItemKey::ReplayGainTrackGain),
        rg_track_peak: s(ItemKey::ReplayGainTrackPeak),
        rg_album_gain: s(ItemKey::ReplayGainAlbumGain),
        rg_album_peak: s(ItemKey::ReplayGainAlbumPeak),
        extra: Vec::new(),
        cover: None,
    };
    if let Ok(native) = Native::read(path) {
        t.extra = native.extras();
        if t.cover.is_none() {
            t.cover = native.ape_cover();
        }
    }
    if let Some(p) = tag.pictures().iter().find(|p| p.pic_type() == PictureType::CoverFront).or(tag.pictures().first())
    {
        t.cover = Some(Cover {
            mime: p.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| "image/jpeg".into()),
            data: p.data().to_vec(),
        });
    }
    Ok(t)
}

/// How `write` treats fields that are `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteMode {
    /// Keep existing values for fields that are `None`.
    /// Fields set in the new tags replace the file's; the others are kept.
    Merge,
    /// Remove fields that are `None` (xACT's "write empty tags").
    /// The file ends up with exactly the new tags; fields not set are removed.
    Replace,
}

/// Put the well-known fields of `t` into lofty's generic `tag`.
fn apply(tag: &mut Tag, t: &TagSet, mode: WriteMode) {
    macro_rules! text {
        ($val:expr, $set:expr, $key:expr) => {
            match $val {
                Some(v) if !v.is_empty() => $set(v.clone()),
                Some(_) => tag.remove_key($key),
                None if mode == WriteMode::Replace => tag.remove_key($key),
                None => {}
            }
        };
    }
    text!(&t.title, |v| tag.set_title(v), ItemKey::TrackTitle);
    text!(&t.artist, |v| tag.set_artist(v), ItemKey::TrackArtist);
    text!(&t.album, |v| tag.set_album(v), ItemKey::AlbumTitle);
    text!(&t.genre, |v| tag.set_genre(v), ItemKey::Genre);
    text!(&t.comment, |v| tag.set_comment(v), ItemKey::Comment);
    text!(
        &t.album_artist,
        |v| {
            tag.insert_text(ItemKey::AlbumArtist, v);
        },
        ItemKey::AlbumArtist
    );
    text!(
        &t.date,
        |v| {
            tag.insert_text(ItemKey::RecordingDate, v);
        },
        ItemKey::RecordingDate
    );
    for (val, key) in [
        (&t.rg_track_gain, ItemKey::ReplayGainTrackGain),
        (&t.rg_track_peak, ItemKey::ReplayGainTrackPeak),
        (&t.rg_album_gain, ItemKey::ReplayGainAlbumGain),
        (&t.rg_album_peak, ItemKey::ReplayGainAlbumPeak),
    ] {
        text!(
            val,
            |v| {
                tag.insert_text(key, v);
            },
            key
        );
    }
    macro_rules! num {
        ($val:expr, $set:ident, $remove:ident) => {
            match $val {
                Some(n) => tag.$set(n),
                None if mode == WriteMode::Replace => tag.$remove(),
                None => {}
            }
        };
    }
    num!(t.track, set_track, remove_track);
    num!(t.track_total, set_track_total, remove_track_total);
    num!(t.disc, set_disk, remove_disk);
    num!(t.disc_total, set_disk_total, remove_disk_total);
    match t.compilation {
        Some(true) => {
            tag.insert_text(ItemKey::FlagCompilation, "1".into());
        }
        Some(false) => tag.remove_key(ItemKey::FlagCompilation),
        None if mode == WriteMode::Replace => tag.remove_key(ItemKey::FlagCompilation),
        None => {}
    }
    match &t.cover {
        Some(c) => {
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(cover_picture(c));
        }
        None if mode == WriteMode::Replace => tag.remove_picture_type(PictureType::CoverFront),
        None => {}
    }
}

/// Write `t` into the file's main tag (creating one if needed).
pub fn write(path: &Path, t: &TagSet, mode: WriteMode) -> Result<()> {
    write_tags(path, t, mode, false)
}

/// Take the front cover out of the file, keeping every other tag.
pub fn remove_cover(path: &Path) -> Result<()> {
    write_tags(path, &TagSet::default(), WriteMode::Merge, true)
}

/// [`write`], also removing the front cover when `drop_cover` is set.
fn write_tags(path: &Path, t: &TagSet, mode: WriteMode, drop_cover: bool) -> Result<()> {
    if !supported(path) {
        return Err(Error::format(path, "this format has no tags TaperBench can write"));
    }
    // Saving the generic tag rewrites the native one and drops what it can't
    // hold, so note those fields first and put them back afterwards.
    let prior = Native::read(path)?;
    let mut t = t.clone();
    if mode == WriteMode::Merge {
        // A field given in the new tags replaces all of the file's values
        // for it; the file's other fields are kept, repeated ones included.
        let new: Vec<(String, String)> =
            std::mem::take(&mut t.extra).into_iter().map(|(k, v)| (k.to_ascii_uppercase(), v)).collect();
        let mut extra = prior.extras();
        extra.retain(|(ek, _)| !new.iter().any(|(k, _)| k == ek));
        extra.extend(new);
        t.extra = extra;
        if t.cover.is_none() && !drop_cover {
            t.cover = prior.ape_cover();
        }
    }
    let t = &t;
    let mut file = lofty::read_from_path(path).map_err(|e| lofty_err(path, e))?;
    let tag_type = file.primary_tag_type();
    if file.tag(tag_type).is_none() {
        file.insert_tag(Tag::new(tag_type));
    }
    let tag = file.tag_mut(tag_type).expect("tag inserted above");
    apply(tag, t, mode);
    if drop_cover {
        tag.remove_picture_type(PictureType::CoverFront);
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(|e| lofty_err(path, e))?;
    write_native(path, t, mode)?;
    if drop_cover {
        let mut native = Native::read(path)?;
        if matches!(native, Native::Ape(_)) {
            native.set_ape_cover(None);
            native.save(path)?;
        }
    }
    Ok(())
}

/// Free-form fields (and APE cover art) go into the format's native tag; the
/// generic `Tag` only carries well-known keys.
fn write_native(path: &Path, t: &TagSet, mode: WriteMode) -> Result<()> {
    let mut native = Native::read(path)?;
    let is_ape = matches!(native, Native::Ape(_));
    if t.extra.is_empty() && mode == WriteMode::Merge && !(is_ape && t.cover.is_some()) {
        return Ok(());
    }
    if mode == WriteMode::Replace {
        for (k, _) in native.extras() {
            native.set(&k, None);
        }
    }
    // Clear each field once, then add every value, so a field that appears
    // more than once (two SOURCE lines, say) keeps all of them. An empty
    // value just removes the field.
    for (k, _) in &t.extra {
        native.set(&k.to_ascii_uppercase(), None);
    }
    for (k, v) in &t.extra {
        if !v.is_empty() {
            native.add(&k.to_ascii_uppercase(), v);
        }
    }
    if is_ape && (t.cover.is_some() || mode == WriteMode::Replace) {
        native.set_ape_cover(t.cover.as_ref());
    }
    native.save(path)
}

/// A file's native tag, for what the generic `Tag` cannot hold: free-form
/// fields (VENUE, SOURCE, ...) and APE cover art. FLAC keeps the whole file
/// so its picture blocks survive saving.
enum Native {
    Flac(Box<FlacFile>),
    Vorbis(VorbisComments),
    Ape(ApeTag),
    Id3(Id3v2Tag),
    Mp4(Ilst),
}

// Free-form MP4 atoms live under iTunes' reverse-DNS namespace.
const MP4_MEAN: &str = "com.apple.iTunes";
// The APEv2 item name players read front covers from.
const APE_COVER_KEY: &str = "Cover Art (Front)";

/// The MP4 free-form atom for a field named `key`.
fn mp4_ident(key: &str) -> AtomIdent<'static> {
    AtomIdent::Freeform { mean: MP4_MEAN.into(), name: key.to_string().into() }
}

/// Vorbis comment fields with no well-known meaning (VENUE, SOURCE, ...).
fn vorbis_extras(t: &VorbisComments) -> Vec<(String, String)> {
    t.items()
        .filter(|(k, _)| ItemKey::from_key(TagType::VorbisComments, k).is_none())
        .map(|(k, v)| (k.to_ascii_uppercase(), v.to_string()))
        .collect()
}

/// Set (or with `None`, remove) one Vorbis comment field.
fn vorbis_set(t: &mut VorbisComments, key: &str, value: Option<&str>) {
    match value {
        Some(v) => t.insert(key.to_string(), v.to_string()),
        None => drop(t.remove(key)),
    }
}

impl Native {
    fn read(path: &Path) -> Result<Native> {
        use lofty::file::FileType;
        let io = |e: std::io::Error| Error::Io { path: path.into(), source: e };
        let ft = lofty::probe::Probe::open(path)
            .map_err(|e| lofty_err(path, e))?
            .guess_file_type()
            .map_err(io)?
            .file_type()
            .ok_or_else(|| Error::format(path, "unknown file type"))?;
        let mut f = std::fs::File::open(path).map_err(io)?;
        let opts = ParseOptions::new();
        let e = |e| lofty_err(path, e);
        Ok(match ft {
            FileType::Flac => Native::Flac(Box::new(FlacFile::read_from(&mut f, opts).map_err(e)?)),
            FileType::Vorbis => {
                Native::Vorbis(VorbisFile::read_from(&mut f, opts).map_err(e)?.vorbis_comments().clone())
            }
            FileType::Opus => Native::Vorbis(OpusFile::read_from(&mut f, opts).map_err(e)?.vorbis_comments().clone()),
            FileType::Ape => {
                Native::Ape(ApeFile::read_from(&mut f, opts).map_err(e)?.ape().cloned().unwrap_or_default())
            }
            FileType::WavPack => {
                Native::Ape(WavPackFile::read_from(&mut f, opts).map_err(e)?.ape().cloned().unwrap_or_default())
            }
            FileType::Mpeg => {
                Native::Id3(MpegFile::read_from(&mut f, opts).map_err(e)?.id3v2().cloned().unwrap_or_default())
            }
            FileType::Wav => {
                Native::Id3(WavFile::read_from(&mut f, opts).map_err(e)?.id3v2().cloned().unwrap_or_default())
            }
            FileType::Aiff => {
                Native::Id3(AiffFile::read_from(&mut f, opts).map_err(e)?.id3v2().cloned().unwrap_or_default())
            }
            FileType::Mp4 => {
                Native::Mp4(Mp4File::read_from(&mut f, opts).map_err(e)?.ilst().cloned().unwrap_or_default())
            }
            _ => return Err(Error::format(path, "this format has no tags TaperBench can write")),
        })
    }

    /// Free-form text fields that have no standard meaning.
    fn extras(&self) -> Vec<(String, String)> {
        match self {
            Native::Flac(f) => f.vorbis_comments().map(vorbis_extras).unwrap_or_default(),
            Native::Vorbis(t) => vorbis_extras(t),
            Native::Ape(t) => t
                .into_iter()
                .filter(|i| ItemKey::from_key(TagType::Ape, i.key()).is_none())
                .filter_map(|i| match i.value() {
                    ItemValue::Text(v) => Some((i.key().to_ascii_uppercase(), v.clone())),
                    _ => None,
                })
                .collect(),
            // lofty's generic tag keeps some fields (ReplayGain, say) in
            // TXXX frames too: those aren't free-form, or a merge would put
            // the old values back over the new ones.
            Native::Id3(t) => t
                .iter()
                .filter_map(|fr| match fr {
                    Frame::UserText(x) if ItemKey::from_key(TagType::Id3v2, &x.description).is_none() => {
                        Some((x.description.to_ascii_uppercase(), x.content.to_string()))
                    }
                    _ => None,
                })
                .collect(),
            Native::Mp4(t) => t
                .into_iter()
                .filter_map(|a| match a.ident() {
                    AtomIdent::Freeform { mean, name } if mean == MP4_MEAN => {
                        let full = format!("----:{mean}:{name}");
                        if ItemKey::from_key(TagType::Mp4Ilst, &full).is_some() {
                            return None;
                        }
                        a.data().find_map(|d| match d {
                            AtomData::UTF8(v) => Some((name.to_ascii_uppercase(), v.clone())),
                            _ => None,
                        })
                    }
                    _ => None,
                })
                .collect(),
        }
    }

    fn set(&mut self, key: &str, value: Option<&str>) {
        match self {
            Native::Flac(f) => {
                if f.vorbis_comments().is_none() {
                    f.set_vorbis_comments(VorbisComments::default());
                }
                vorbis_set(f.vorbis_comments_mut().expect("set above"), key, value);
            }
            Native::Vorbis(t) => vorbis_set(t, key, value),
            Native::Ape(t) => match value.and_then(|v| ApeItem::new(key.to_string(), ItemValue::Text(v.into())).ok()) {
                Some(item) => t.insert(item),
                None => t.remove(key),
            },
            Native::Id3(t) => {
                match value {
                    Some(v) => t.insert_user_text(key.to_string(), v.to_string()),
                    None => t.remove_user_text(key),
                };
            }
            Native::Mp4(t) => {
                drop(t.remove(&mp4_ident(key)));
                if let Some(v) = value {
                    t.insert(Atom::new(mp4_ident(key), AtomData::UTF8(v.to_string())));
                }
            }
        }
    }

    /// Add a value to a field, after any it already has. Vorbis comments
    /// repeat the field; APEv2 keeps a list in one item. ID3v2 user text and
    /// MP4 free-form atoms hold one value a field here, so the last wins.
    fn add(&mut self, key: &str, value: &str) {
        match self {
            Native::Flac(f) => {
                if f.vorbis_comments().is_none() {
                    f.set_vorbis_comments(VorbisComments::default());
                }
                f.vorbis_comments_mut().expect("set above").push(key.to_string(), value.to_string());
            }
            Native::Vorbis(t) => t.push(key.to_string(), value.to_string()),
            Native::Ape(t) => {
                if let Ok(item) = ApeItem::new(key.to_string(), ItemValue::Text(value.into())) {
                    t.push(item);
                }
            }
            Native::Id3(_) | Native::Mp4(_) => self.set(key, Some(value)),
        }
    }

    fn ape_cover(&self) -> Option<Cover> {
        let Native::Ape(t) = self else { return None };
        let ItemValue::Binary(b) = t.get(APE_COVER_KEY)?.value() else { return None };
        let p = Picture::from_ape_bytes(APE_COVER_KEY, b).ok()?;
        Some(Cover {
            mime: p.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| "image/jpeg".into()),
            data: p.data().to_vec(),
        })
    }

    fn set_ape_cover(&mut self, cover: Option<&Cover>) {
        let Native::Ape(t) = self else { return };
        t.remove(APE_COVER_KEY);
        if let Some(c) = cover {
            let pic = cover_picture(c);
            if let Ok(item) = ApeItem::new(APE_COVER_KEY.into(), ItemValue::Binary(pic.as_ape_bytes())) {
                t.insert(item);
            }
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        let opts = WriteOptions::default();
        match self {
            Native::Flac(f) => f.save_to_path(path, opts),
            Native::Vorbis(t) => t.save_to_path(path, opts),
            Native::Ape(t) => t.save_to_path(path, opts),
            Native::Id3(t) => t.save_to_path(path, opts),
            Native::Mp4(t) => t.save_to_path(path, opts),
        }
        .map_err(|e| lofty_err(path, e))
    }
}

/// `c` as a front-cover picture.
fn cover_picture(c: &Cover) -> Picture {
    Picture::unchecked(c.data.clone()).pic_type(PictureType::CoverFront).mime_type(MimeType::from_str(&c.mime)).build()
}

/// Copy all recognised tags and pictures from `src` to `dst` (e.g. after a
/// conversion). Does nothing when either side cannot hold tags.
pub fn copy(src: &Path, dst: &Path) -> Result<()> {
    match Saved::read(src)? {
        Some(saved) => saved.write(dst),
        None => Ok(()),
    }
}

/// A file's tags held in memory, to put on another file later: for a file
/// that replaces its source (`taper fix --force`), whose tags are gone by
/// the time the new file is in place.
pub struct Saved {
    tag: Option<Tag>,
    set: TagSet,
}

impl Saved {
    /// `src`'s tags, or `None` when its format holds none TaperBench reads.
    pub fn read(src: &Path) -> Result<Option<Saved>> {
        if !supported(src) {
            return Ok(None);
        }
        let set = read(src)?;
        let from = lofty::read_from_path(src).map_err(|e| lofty_err(src, e))?;
        let tag = from.primary_tag().or_else(|| from.first_tag()).cloned();
        Ok(Some(Saved { tag, set }))
    }

    /// Put the tags on `dst`. Does nothing when it cannot hold tags.
    pub fn write(&self, dst: &Path) -> Result<()> {
        if !supported(dst) {
            return Ok(());
        }
        if let Some(src_tag) = &self.tag {
            let mut to = lofty::read_from_path(dst).map_err(|e| lofty_err(dst, e))?;
            let mut tag = Tag::new(to.primary_tag_type());
            for item in src_tag.items() {
                // The new file was not made by the source's encoder.
                // Push, not insert: insert would keep only the last of a
                // repeated field (two ARTIST lines, say).
                if !matches!(item.key(), ItemKey::EncoderSoftware | ItemKey::EncoderSettings) {
                    tag.push(item.clone());
                }
            }
            for p in src_tag.pictures() {
                tag.push_picture(p.clone());
            }
            // APE cover art lives outside the generic tag.
            if tag.pictures().is_empty() {
                if let Some(c) = &self.set.cover {
                    tag.push_picture(cover_picture(c));
                }
            }
            if !tag.is_empty() {
                to.insert_tag(tag);
                to.save_to_path(dst, WriteOptions::default()).map_err(|e| lofty_err(dst, e))?;
            }
        }
        let native_part = TagSet { extra: self.set.extra.clone(), cover: self.set.cover.clone(), ..Default::default() };
        write_native(dst, &native_part, WriteMode::Merge)
    }
}

/// Tags for a numbered track from a cue sheet.
pub fn from_cue(sheet: &crate::cue::CueSheet, index: usize) -> TagSet {
    let tr = sheet.tracks.get(index);
    TagSet {
        title: tr.and_then(|t| t.title.clone()),
        artist: tr.and_then(|t| t.performer.clone()).or_else(|| sheet.performer.clone()),
        album: sheet.title.clone(),
        track: tr.map(|t| t.number),
        track_total: Some(sheet.tracks.len() as u32),
        ..Default::default()
    }
}

/// Render tags for display, one `Key: value` per line.
pub fn describe(t: &TagSet) -> String {
    let mut s = String::new();
    let mut line = |k: &str, v: Option<String>| {
        if let Some(v) = v {
            s.push_str(&format!("  {k:<13}{v}\n"));
        }
    };
    line("Title:", t.title.clone());
    line("Artist:", t.artist.clone());
    line("Album artist:", t.album_artist.clone());
    line("Album:", t.album.clone());
    line("Date:", t.date.clone());
    line(
        "Track:",
        t.track.map(|n| match t.track_total {
            Some(tt) => format!("{n}/{tt}"),
            None => n.to_string(),
        }),
    );
    line(
        "Disc:",
        t.disc.map(|n| match t.disc_total {
            Some(tt) => format!("{n}/{tt}"),
            None => n.to_string(),
        }),
    );
    line("Genre:", t.genre.clone());
    line("Comment:", t.comment.clone());
    line("Compilation:", t.compilation.map(|c| if c { "yes".into() } else { "no".into() }));
    let rg = |g: &Option<String>, p: &Option<String>| match (g, p) {
        (Some(g), Some(p)) => Some(format!("{g} (peak {p})")),
        (Some(g), None) => Some(g.clone()),
        _ => None,
    };
    line("Track gain:", rg(&t.rg_track_gain, &t.rg_track_peak));
    line("Album gain:", rg(&t.rg_album_gain, &t.rg_album_peak));
    for (k, v) in &t.extra {
        line(&format!("{}:", k.to_lowercase()), Some(v.clone()));
    }
    line("Album art:", t.cover.as_ref().map(|c| format!("{} ({} bytes)", c.mime, c.data.len())));
    s
}

/// Audio files whose tags TaperBench can edit (lossless plus common lossy).
pub const TAG_EXTENSIONS: &[&str] =
    &["flac", "wav", "aif", "aiff", "aifc", "ape", "wv", "mp3", "m4a", "mp4", "ogg", "oga", "opus"];

/// Remove every tag (and FLAC picture block) from the file.
pub fn remove(path: &Path) -> Result<()> {
    if !supported(path) {
        return Err(Error::format(path, "this format has no tags TaperBench can write"));
    }
    let file = lofty::read_from_path(path).map_err(|e| lofty_err(path, e))?;
    let types: Vec<_> = file.tags().iter().map(|t| t.tag_type()).collect();
    for tt in types {
        tt.remove_from_path(path, WriteOptions::default()).map_err(|e| lofty_err(path, e))?;
    }
    Ok(())
}

/// ReplayGain values in the conventional text form. Without `album` the
/// album fields are empty, so writing the set (even with
/// [`WriteMode::Merge`]) removes album gain left from an earlier run, which
/// would no longer match the new track gain.
pub fn replaygain_tags(track_gain_db: f64, track_peak: f32, album: Option<(f64, f32)>) -> TagSet {
    TagSet {
        rg_track_gain: Some(format!("{track_gain_db:+.2} dB")),
        rg_track_peak: Some(format!("{track_peak:.6}")),
        rg_album_gain: Some(album.map(|(g, _)| format!("{g:+.2} dB")).unwrap_or_default()),
        rg_album_peak: Some(album.map(|(_, p)| format!("{p:.6}")).unwrap_or_default()),
        ..Default::default()
    }
}
