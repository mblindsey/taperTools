use std::path::{Path, PathBuf};

use taper_core::audio::{self, PcmWrite};
use taper_core::ops::{self, OutputSpec};
use taper_core::tags::{self, TagSet, WriteMode};
use taper_core::wav::WavWriter;
use taper_core::{OutputFormat, PcmFormat};

fn sine_wav(path: &Path, fmt: PcmFormat, secs: f64, amp: f64) {
    let frames = (fmt.sample_rate as f64 * secs) as usize;
    let mut data = Vec::new();
    for i in 0..frames {
        let v = amp * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / fmt.sample_rate as f64).sin();
        for _ in 0..fmt.channels {
            match fmt.bits_per_sample {
                16 => data.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes()),
                24 => data.extend_from_slice(&((v * 8_388_607.0) as i32).to_le_bytes()[..3]),
                _ => unreachable!(),
            }
        }
    }
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(path, fmt).unwrap());
    w.write(&data).unwrap();
    w.finish().unwrap();
}

#[test]
fn resample_changes_rate_and_depth_with_exact_length() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("hi.wav");
    sine_wav(&src, PcmFormat { sample_rate: 96000, channels: 2, bits_per_sample: 24 }, 2.0, 0.5);
    let dest = dir.path().join("cd.flac");
    let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
    ops::resample(&src, &dest, Some(44100), Some(16), &spec).unwrap();
    let info = audio::info(&dest).unwrap();
    assert_eq!(info.format, PcmFormat::CD);
    assert_eq!(info.data_len, 88200 * 4);
    // Same loudness before and after.
    let a = taper_core::dsp::integrated([&ops::loudness(&src).unwrap()]).unwrap();
    let b = taper_core::dsp::integrated([&ops::loudness(&dest).unwrap()]).unwrap();
    assert!((a - b).abs() < 0.05, "{a} vs {b}");
}

#[test]
fn deemphasis_attenuates_highs_only() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("pre.wav");
    sine_wav(&src, PcmFormat::CD, 1.0, 0.5);
    let dest = dir.path().join("de.wav");
    ops::deemphasize(&src, &dest, &OutputSpec::default()).unwrap();
    assert_eq!(audio::info(&dest).unwrap().data_len, audio::info(&src).unwrap().data_len);
    let a = ops::loudness(&src).unwrap();
    let b = ops::loudness(&dest).unwrap();
    // 1 kHz drops by about 0.37 dB.
    let drop = 20.0 * (b.peak as f64 / a.peak as f64).log10();
    assert!((drop + 0.37).abs() < 0.1, "{drop}");
}

#[test]
fn replaygain_tags_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("t.wav");
    sine_wav(&wav, PcmFormat::CD, 1.0, 0.1);
    let f = dir.path().join("t.flac");
    ops::convert(&wav, &f, &OutputSpec { format: OutputFormat::Flac, ..Default::default() }).unwrap();
    tags::write(&f, &TagSet { artist: Some("X".into()), ..Default::default() }, WriteMode::Merge).unwrap();
    tags::write(&f, &tags::replaygain_tags(-3.456, 0.5, Some((-2.0, 0.75))), WriteMode::Merge).unwrap();
    let t = tags::read(&f).unwrap();
    assert_eq!(t.artist.as_deref(), Some("X"));
    assert_eq!(t.rg_track_gain.as_deref(), Some("-3.46 dB"));
    assert_eq!(t.rg_track_peak.as_deref(), Some("0.500000"));
    assert_eq!(t.rg_album_gain.as_deref(), Some("-2.00 dB"));
    assert_eq!(t.rg_album_peak.as_deref(), Some("0.750000"));
}

#[test]
fn rename_uses_tags_swaps_safely_and_refuses_collisions() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut files: Vec<PathBuf> = Vec::new();
    for (i, name) in ["b.wav", "a.wav"].into_iter().enumerate() {
        let p = d.join(name);
        sine_wav(&p, PcmFormat::CD, 0.1 + i as f64 * 0.05, 0.1);
        files.push(p);
    }
    // "%f" keeps names; an explicit swap goes through temporary names.
    let plan = ops::rename_plan(&files, "%f").unwrap();
    assert!(plan.iter().all(|(s, d)| s == d));
    let plan = vec![(files[0].clone(), files[1].clone()), (files[1].clone(), files[0].clone())];
    let before_b = std::fs::read(&files[0]).unwrap();
    ops::rename_apply(&plan).unwrap();
    assert_eq!(std::fs::read(&files[1]).unwrap(), before_b);

    let plan = ops::rename_plan(&files, "show d1t%i").unwrap();
    assert_eq!(plan[0].1.file_name().unwrap(), "show d1t01.wav");
    assert_eq!(plan[1].1.file_name().unwrap(), "show d1t02.wav");
    assert!(ops::rename_plan(&files, "same").is_err());
    assert!(ops::rename_plan(&files, "%t").is_err(), "untagged WAV has no title");
    std::fs::write(d.join("x d1t01.wav"), b"not ours").unwrap();
    assert!(ops::rename_plan(&files, "x d1t%i").is_err(), "would overwrite another file");
    // Illegal characters are replaced.
    let plan = ops::rename_plan(&files[..1], "a:b?%i").unwrap();
    assert_eq!(plan[0].1.file_name().unwrap(), "a_b_01.wav");
}
