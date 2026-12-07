//! Import from disc with real audio: FLAC shows checked by `.ffp`, Shorten
//! shows by `.st5`, and unlisted audio checked by decoding. All test data
//! is made here.

use std::fs;
use std::path::{Path, PathBuf};

use taper_core::audio::{self, WriteOptions};
use taper_core::checksum::{self, ChecksumKind};
use taper_core::discimport::{import, ImportOptions, RealDisc};
use taper_core::{OutputFormat, PcmFormat};

fn track(dir: &Path, name: &str, of: OutputFormat, seed: u32) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
    let path = dir.join(name);
    let mut w = audio::create(&path, of, fmt, None, &WriteOptions::default()).unwrap();
    let data: Vec<u8> = (0..4 * 8820u32).map(|i| ((i + seed).wrapping_mul(2654435761) >> 13) as u8).collect();
    w.write(&data).unwrap();
    w.finish().unwrap();
    path
}

fn list(kind: ChecksumKind, files: &[PathBuf], out: &Path) {
    let text = checksum::create(kind, files, out, |_| {}).unwrap();
    fs::write(out, text).unwrap();
}

#[test]
fn flac_and_shn_shows_are_checked_by_ffp_and_st5() {
    let t = tempfile::tempdir().unwrap();
    let disc = t.path().join("TRADES_2003");
    let flac_show = disc.join("gd77-05-08.flac16");
    let f1 = track(&flac_show, "gd77-05-08d1t01.flac", OutputFormat::Flac, 1);
    let f2 = track(&flac_show, "gd77-05-08d1t02.flac", OutputFormat::Flac, 2);
    list(ChecksumKind::Ffp, &[f1, f2.clone()], &flac_show.join("gd77-05-08.ffp"));
    // The list was made on Windows, in upper case.
    let ffp = fs::read_to_string(flac_show.join("gd77-05-08.ffp")).unwrap();
    fs::write(flac_show.join("gd77-05-08.ffp"), ffp.replace("gd77-05-08d1t02.flac", "GD77-05-08D1T02.FLAC")).unwrap();
    // A bonus track no list names, damaged inside its audio.
    let bonus = track(&flac_show, "bonus.flac", OutputFormat::Flac, 3);
    let mut b = fs::read(&bonus).unwrap();
    let n = b.len();
    b[n - 200] ^= 0x55;
    fs::write(&bonus, b).unwrap();

    let shn_show = disc.join("ph95-12-31.shn");
    let s1 = track(&shn_show, "ph95-12-31d1t01.shn", OutputFormat::Shn, 4);
    list(ChecksumKind::St5, std::slice::from_ref(&s1), &shn_show.join("ph95-12-31.st5"));
    list(ChecksumKind::Md5, &[s1], &shn_show.join("ph95-12-31.md5"));

    let dest = t.path().join("archive");
    let opts = ImportOptions { dest: dest.clone(), ..Default::default() };
    let r = import(&RealDisc, &disc, &opts, &mut |_| {}, &|| false).unwrap();
    let text = r.text();
    assert!(text.contains("OK         gd77-05-08d1t01.flac\n"), "{text}");
    assert!(text.contains("OK         GD77-05-08D1T02.FLAC\n"), "{text}");
    assert!(text.contains("OK         ph95-12-31d1t01.shn\n"), "{text}");
    assert!(text.contains("Checking ph95-12-31.st5"), "{text}");
    assert!(text.contains("Checking ph95-12-31.md5"), "{text}");
    assert!(text.contains("FAILED     bonus.flac (not listed)"), "{text}");
    assert!(!r.ok());
    assert_eq!(fs::read(dest.join("gd77-05-08.flac16/gd77-05-08d1t02.flac")).unwrap(), fs::read(&f2).unwrap());
}
