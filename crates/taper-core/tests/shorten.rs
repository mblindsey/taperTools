//! Shorten decoding and seek tables (`taper_core::shorten`), against the
//! audio they were made from, FFmpeg, and files made by `shorten` 3.6.1.

use std::path::Path;

use taper_core::audio::{self, PcmWrite};
use taper_core::shorten;
use taper_core::wav::WavWriter;
use taper_core::{OutputFormat, PcmFormat};

/// A tone with a little noise: something a predictor has to work at.
fn pcm16(frames: usize, channels: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2654435761).wrapping_add(1);
    let mut out = Vec::with_capacity(frames * channels * 2);
    for i in 0..frames {
        for c in 0..channels {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let t = i as f64 / 44100.0;
            let s = (t * (440.0 + 110.0 * c as f64) * std::f64::consts::TAU).sin() * 9000.0
                + ((x >> 20) as f64 - 2048.0) / 8.0;
            out.extend_from_slice(&(s as i16).to_le_bytes());
        }
    }
    out
}

fn encode(dir: &Path, name: &str, fmt: PcmFormat, data: &[u8]) -> std::path::PathBuf {
    let wav = dir.join(format!("{name}.wav"));
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(&wav, fmt).unwrap());
    w.write(data).unwrap();
    w.finish().unwrap();
    let shn = dir.join(format!("{name}.shn"));
    let mut w = audio::create(&shn, OutputFormat::Shn, fmt, None, &Default::default()).unwrap();
    w.write(data).unwrap();
    w.finish().unwrap();
    shn
}

#[test]
fn decoder_matches_the_source() {
    let dir = tempfile::tempdir().unwrap();
    for ch in [1u16, 2] {
        let fmt = PcmFormat { sample_rate: 44100, channels: ch, bits_per_sample: 16, float: false };
        let frames = 70_000;
        let data = pcm16(frames, ch as usize, ch as u32);
        let shn = encode(dir.path(), &format!("c{ch}"), fmt, &data);
        let bytes = std::fs::read(&shn).unwrap();
        let (info, d) = shorten::decode(&bytes).unwrap();
        assert_eq!(info.channels, ch as u32);
        assert_eq!(d.channels.len(), ch as usize);
        for (c, samples) in d.channels.iter().enumerate() {
            assert_eq!(samples.len(), frames, "channel {c}");
            for (i, &v) in samples.iter().enumerate() {
                let at = (i * ch as usize + c) * 2;
                let want = i16::from_le_bytes([data[at], data[at + 1]]) as i32;
                assert_eq!(v, want, "channel {c} sample {i}");
            }
        }
        // One entry per 100 blocks, starting at the first.
        let blocks = frames.div_ceil(info.blocksize as usize) as u64;
        assert_eq!(d.entries.len() as u64, blocks.div_ceil(shorten::BLOCKS_PER_ENTRY));
        // The stream ends where the table we appended starts.
        let (at, _) = shorten::appended(&bytes).unwrap();
        assert_eq!(d.stream_len, at as u64);
    }
}

/// Reference files made with `shorten` 3.6.1 from synthetic signals:
/// `X.shn` (default: table appended), `X-plain.shn` (`-v 2`: no table) and
/// `X-plain.skt` (`shorten -s X-plain.shn`). `tone` is a 1.6 s stereo tone,
/// `noise` 3 s of quiet stereo noise and `mono` a 3 s mono sweep;
/// `noise-b1024.shn` uses 1024-frame blocks (`-b 1024`).
fn data(name: &str) -> Vec<u8> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/shorten").join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn tables_match_shorten_byte_for_byte() {
    for x in ["tone", "noise", "mono"] {
        let plain = data(&format!("{x}-plain.shn"));
        let skt = data(&format!("{x}-plain.skt"));
        let made = shorten::build_table(&plain).unwrap();
        assert_eq!(made.to_bytes(), skt, "{x}-plain.skt");

        // shorten's default output is the same stream with the same table
        // appended.
        let with = data(&format!("{x}.shn"));
        let (at, table) = shorten::appended(&with).expect("appended table");
        assert_eq!(&with[..at], &plain[..], "{x}.shn stream");
        assert_eq!(table, made, "{x}.shn table");
        assert_eq!(made.to_appended_bytes(), &with[at..], "{x}.shn table bytes");
    }
    // Other block sizes: the table still matches the one shorten appended.
    let b1024 = data("noise-b1024.shn");
    let (at, table) = shorten::appended(&b1024).unwrap();
    assert_eq!(shorten::build_table(&b1024[..at]).unwrap(), table);
}

/// The program reads Shorten with the decoder in `taper_core::shorten`.
/// Its PCM must be what FFmpeg decodes from the same files (the MD5s below
/// are FFmpeg's, `ffmpeg -i X.shn -f s16le - | md5sum`). `tone` and `mono`
/// hold residuals with very long Rice prefixes, which `oxideav-shorten`
/// refuses: these files are why the program no longer reads with it.
#[test]
fn decoder_matches_ffmpeg_on_shorten_files() {
    let dir = tempfile::tempdir().unwrap();
    for (x, md5) in [
        ("tone", "b3d8887f0debbdecc460614a28311c2e"),
        ("noise", "fd265d9eccdbfdab635a5ea995bde881"),
        ("mono", "31ab2d04a2ecf6df072b22cfcc515664"),
        ("noise-b1024", "fd265d9eccdbfdab635a5ea995bde881"),
        ("tone-plain", "b3d8887f0debbdecc460614a28311c2e"),
    ] {
        let path = dir.path().join(format!("{x}.shn"));
        std::fs::write(&path, data(&format!("{x}.shn"))).unwrap();
        let got = taper_core::util::hex(&taper_core::ops::pcm_md5(&path).unwrap());
        assert_eq!(got, md5, "{x}");
    }
}

#[test]
fn files_and_checks() {
    let dir = tempfile::tempdir().unwrap();
    let shn = dir.path().join("tone.shn");
    std::fs::write(&shn, data("tone-plain.shn")).unwrap();
    assert_eq!(shorten::check(&shn).unwrap(), shorten::Check::Missing);

    // A .skt beside the file, as `shorten -s` writes it.
    shorten::write_table(&shn, shorten::Placement::File).unwrap();
    assert_eq!(std::fs::read(shorten::skt_path(&shn)).unwrap(), data("tone-plain.skt"));
    assert!(matches!(shorten::check(&shn).unwrap(), shorten::Check::Ok(shorten::TableLocation::File(_))));

    // Appending removes nothing else; the appended table wins.
    shorten::write_table(&shn, shorten::Placement::Append).unwrap();
    assert_eq!(std::fs::read(&shn).unwrap(), data("tone.shn"));
    assert!(matches!(shorten::check(&shn).unwrap(), shorten::Check::Ok(shorten::TableLocation::Appended { .. })));

    // Writing a .skt strips the appended table, so there is one table only.
    shorten::write_table(&shn, shorten::Placement::File).unwrap();
    assert_eq!(std::fs::read(&shn).unwrap(), data("tone-plain.shn"));

    // A table made for other audio is caught.
    std::fs::write(shorten::skt_path(&shn), data("noise-plain.skt")).unwrap();
    assert!(matches!(shorten::check(&shn).unwrap(), shorten::Check::Mismatch(..)));

    assert!(shorten::remove_table(&shn).unwrap());
    assert!(!shorten::skt_path(&shn).exists());
    assert!(!shorten::remove_table(&shn).unwrap());
}

#[test]
fn our_shorten_files_get_tables() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
    let shn = encode(dir.path(), "ours", fmt, &pcm16(60_000, 2, 9));
    assert!(matches!(shorten::check(&shn).unwrap(), shorten::Check::Ok(shorten::TableLocation::Appended { .. })));

    // And without, when asked.
    let plain = dir.path().join("plain.shn");
    let opts = audio::WriteOptions {
        legacy: taper_core::legacy::LegacyOptions { shn_seek_table: false, ..Default::default() },
        ..Default::default()
    };
    let mut w = audio::create(&plain, OutputFormat::Shn, fmt, None, &opts).unwrap();
    w.write(&pcm16(60_000, 2, 9)).unwrap();
    w.finish().unwrap();
    assert_eq!(shorten::check(&plain).unwrap(), shorten::Check::Missing);
    let (at, _) = shorten::appended(&std::fs::read(&shn).unwrap()).unwrap();
    assert_eq!(std::fs::read(&shn).unwrap()[..at], std::fs::read(&plain).unwrap()[..]);
}
