use std::path::Path;

use taper_core::audio::PcmWrite;
use taper_core::ops::{self, OutputSpec};
use taper_core::tags::{self, Cover, TagSet, WriteMode};
use taper_core::wav::WavWriter;
use taper_core::{OutputFormat, PcmFormat};

// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn make(dir: &Path, name: &str, format: OutputFormat) -> std::path::PathBuf {
    let wav = dir.join(format!("{name}.wav"));
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(&wav, PcmFormat::CD).unwrap());
    w.write(&(0..2352 * 20).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
    w.finish().unwrap();
    if format == OutputFormat::Wav {
        return wav;
    }
    let out = dir.join(format!("{name}.{}", format.extension()));
    ops::convert(&wav, &out, &OutputSpec { format, ..Default::default() }).unwrap();
    out
}

fn sample() -> TagSet {
    TagSet {
        title: Some("Tweezer".into()),
        artist: Some("Phish".into()),
        album: Some("1997-11-22 Hampton Coliseum".into()),
        date: Some("1997-11-22".into()),
        track: Some(3),
        track_total: Some(12),
        disc: Some(1),
        disc_total: Some(3),
        genre: Some("Rock".into()),
        comment: Some("SBD".into()),
        extra: vec![("VENUE".into(), "Hampton Coliseum".into()), ("SOURCE".into(), "SBD > DAT".into())],
        cover: Some(Cover { mime: "image/png".into(), data: PNG.to_vec() }),
        ..Default::default()
    }
}

#[test]
fn tags_roundtrip_in_lossless_formats() {
    let dir = tempfile::tempdir().unwrap();
    for format in [OutputFormat::Flac, OutputFormat::WavPack, OutputFormat::Ape] {
        let f = make(dir.path(), "t", format);
        let want = sample();
        tags::write(&f, &want, WriteMode::Merge).unwrap();
        let got = tags::read(&f).unwrap();
        assert_eq!(got.title, want.title, "{format}");
        assert_eq!(got.artist, want.artist, "{format}");
        assert_eq!(got.album, want.album, "{format}");
        assert_eq!(got.date, want.date, "{format}");
        assert_eq!((got.track, got.track_total), (Some(3), Some(12)), "{format}");
        assert_eq!((got.disc, got.disc_total), (Some(1), Some(3)), "{format}");
        assert_eq!(got.comment, want.comment, "{format}");
        assert_eq!(got.extra, want.extra, "{format}");
        assert_eq!(got.cover.as_ref().map(|c| c.data.as_slice()), Some(PNG), "{format}");

        // Merge keeps what isn't given; Replace drops it.
        tags::write(&f, &TagSet { title: Some("Ghost".into()), ..Default::default() }, WriteMode::Merge).unwrap();
        let got = tags::read(&f).unwrap();
        assert_eq!((got.title.as_deref(), got.artist.as_deref()), (Some("Ghost"), Some("Phish")), "{format}");
        assert_eq!(got.extra.len(), 2, "{format}");
        tags::write(&f, &TagSet { title: Some("Ghost".into()), ..Default::default() }, WriteMode::Replace).unwrap();
        let got = tags::read(&f).unwrap();
        assert_eq!(got, TagSet { title: Some("Ghost".into()), ..Default::default() }, "{format}");

        // Tags never touch the audio.
        assert_eq!(taper_core::audio::test_file(&f).unwrap(), taper_core::flac::VerifyOutcome::Ok, "{format}");
        tags::remove(&f).unwrap();
        assert!(tags::read(&f).unwrap().is_empty(), "{format}");
    }
}

#[test]
fn tags_copy_between_formats() {
    let dir = tempfile::tempdir().unwrap();
    let src = make(dir.path(), "src", OutputFormat::WavPack);
    tags::write(&src, &sample(), WriteMode::Merge).unwrap();
    for format in [OutputFormat::Flac, OutputFormat::Ape] {
        let dst = make(dir.path(), "dst", format);
        tags::copy(&src, &dst).unwrap();
        let mut got = tags::read(&dst).unwrap();
        let mut want = sample();
        got.cover = None;
        want.cover = None;
        assert_eq!(got, want, "{format}");
        assert!(tags::read(&dst).unwrap().cover.is_some(), "{format}");
    }
}

#[test]
fn album_art_in_every_tagged_format() {
    // The docs (tags.md#album-art) promise art in each of these; keep them in step.
    let dir = tempfile::tempdir().unwrap();
    let cover = Cover { mime: "image/png".into(), data: PNG.to_vec() };
    for format in [
        OutputFormat::Flac,
        OutputFormat::WavPack,
        OutputFormat::Ape,
        OutputFormat::Mp3,
        OutputFormat::Ogg,
        OutputFormat::Opus,
        OutputFormat::Aiff,
        OutputFormat::Wav,
    ] {
        let f = make(dir.path(), &format!("art-{format}"), format);
        let t = TagSet { title: Some("Tweezer".into()), cover: Some(cover.clone()), ..Default::default() };
        tags::write(&f, &t, WriteMode::Replace).unwrap();
        let got = tags::read(&f).unwrap();
        assert_eq!(got.cover.as_ref(), Some(&cover), "{format}");
        // Writing other fields keeps the art; Replace without art removes it.
        tags::write(&f, &TagSet { artist: Some("Phish".into()), ..Default::default() }, WriteMode::Merge).unwrap();
        assert_eq!(tags::read(&f).unwrap().cover.as_ref(), Some(&cover), "{format}");
        tags::write(&f, &TagSet { artist: Some("Phish".into()), ..Default::default() }, WriteMode::Replace).unwrap();
        assert_eq!(tags::read(&f).unwrap().cover, None, "{format}");
        // remove_cover takes only the art.
        let t = TagSet { extra: vec![("VENUE".into(), "Hampton".into())], cover: Some(cover.clone()), ..t };
        tags::write(&f, &t, WriteMode::Merge).unwrap();
        tags::remove_cover(&f).unwrap();
        let got = tags::read(&f).unwrap();
        assert_eq!(got.cover, None, "{format}");
        assert_eq!(got.artist.as_deref(), Some("Phish"), "{format}");
        assert_eq!(got.title.as_deref(), Some("Tweezer"), "{format}");
        assert_eq!(got.extra, vec![("VENUE".to_string(), "Hampton".to_string())], "{format}");
    }
}

#[test]
fn repeated_fields_survive_copy_and_tag_writes() {
    use lofty::file::TaggedFileExt;
    use lofty::prelude::{AudioFile, ItemKey};
    let dir = tempfile::tempdir().unwrap();
    let src = make(dir.path(), "rep", OutputFormat::Flac);
    // Two ARTIST lines (a band and a guest) and two SOURCE lines.
    let two = vec![("SOURCE".to_string(), "Schoeps".to_string()), ("SOURCE".to_string(), "SBD".to_string())];
    tags::write(&src, &TagSet { extra: two.clone(), ..Default::default() }, WriteMode::Replace).unwrap();
    let mut flac =
        lofty::flac::FlacFile::read_from(&mut std::fs::File::open(&src).unwrap(), lofty::config::ParseOptions::new())
            .unwrap();
    let vc = flac.vorbis_comments_mut().unwrap();
    vc.push("ARTIST".into(), "Phish".into());
    vc.push("ARTIST".into(), "Giant Country Horns".into());
    flac.save_to_path(&src, lofty::config::WriteOptions::default()).unwrap();
    assert_eq!(tags::read(&src).unwrap().extra, two);

    // Writing another field keeps both values of each repeated field.
    tags::write(&src, &TagSet { title: Some("Tweezer".into()), ..Default::default() }, WriteMode::Merge).unwrap();
    let artists = |f: &Path| -> Vec<String> {
        let file = lofty::read_from_path(f).unwrap();
        file.primary_tag().unwrap().get_strings(ItemKey::TrackArtist).map(str::to_string).collect()
    };
    assert_eq!(artists(&src), ["Phish", "Giant Country Horns"]);
    assert_eq!(tags::read(&src).unwrap().extra, two);

    // Giving a repeated field in the new tags replaces all its old values.
    let new = vec![("SOURCE".to_string(), "AUD".to_string()), ("SOURCE".to_string(), "MTX".to_string())];
    tags::write(&src, &TagSet { extra: new.clone(), ..Default::default() }, WriteMode::Merge).unwrap();
    assert_eq!(tags::read(&src).unwrap().extra, new);

    // Copying (as Convert does) keeps them too.
    let dst = make(dir.path(), "rep-dst", OutputFormat::Flac);
    tags::copy(&src, &dst).unwrap();
    assert_eq!(artists(&dst), ["Phish", "Giant Country Horns"]);
    assert_eq!(tags::read(&dst).unwrap().extra, new);
}

#[test]
fn track_only_replaygain_clears_old_album_gain() {
    let dir = tempfile::tempdir().unwrap();
    let f = make(dir.path(), "rg", OutputFormat::Flac);
    tags::write(&f, &tags::replaygain_tags(-3.0, 0.5, Some((-2.0, 0.75))), WriteMode::Merge).unwrap();
    assert_eq!(tags::read(&f).unwrap().rg_album_gain.as_deref(), Some("-2.00 dB"));
    // A later track-only run must not leave the old album gain behind.
    tags::write(&f, &tags::replaygain_tags(-4.0, 0.6, None), WriteMode::Merge).unwrap();
    let t = tags::read(&f).unwrap();
    assert_eq!(t.rg_track_gain.as_deref(), Some("-4.00 dB"));
    assert_eq!((t.rg_album_gain, t.rg_album_peak), (None, None));
}
