//! 32-bit float support: WAV, AIFF-C and WavPack keep float samples exactly;
//! lossy encoders take them; formats that can't hold float refuse clearly.

use std::path::Path;

use taper_core::audio::{self, PcmWrite};
use taper_core::ops::{self, OutputSpec};
use taper_core::wav::WavWriter;
use taper_core::{OutputFormat, PcmFormat};

fn float_wav(path: &Path, fmt: PcmFormat, frames: usize) -> Vec<u8> {
    let mut data = Vec::new();
    for i in 0..frames {
        for c in 0..fmt.channels {
            // Includes values beyond +/-1.0, which only float can hold.
            let v = (i as f32 * 0.001 + c as f32).sin() * 1.5;
            match fmt.bits_per_sample {
                32 => data.extend_from_slice(&v.to_le_bytes()),
                _ => data.extend_from_slice(&(v as f64).to_le_bytes()),
            }
        }
    }
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(path, fmt).unwrap());
    w.write(&data).unwrap();
    w.finish().unwrap();
    data
}

fn read_all(path: &Path) -> (PcmFormat, Vec<u8>) {
    let mut r = audio::open(path).unwrap();
    let mut out = vec![0u8; r.data_len() as usize];
    let n = audio::read_full(r.as_mut(), &mut out).unwrap();
    out.truncate(n);
    (r.format(), out)
}

#[test]
fn float_roundtrips_losslessly() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat::float(96000, 2, 32);
    let src = dir.path().join("f.wav");
    let data = float_wav(&src, fmt, 50_001);
    let (f, back) = read_all(&src);
    assert_eq!((f, &back), (fmt, &data));
    assert!(fmt.to_string().contains("float"));
    for of in [OutputFormat::WavPack, OutputFormat::Aiff, OutputFormat::Wav] {
        let out = dir.path().join(format!("o.{}", of.extension()));
        ops::convert(&src, &out, &OutputSpec { format: of, overwrite: true, ..Default::default() }).unwrap();
        let (f, back) = read_all(&out);
        assert_eq!(f, fmt, "{of}");
        assert!(back == data, "{of}: samples changed");
        if of == OutputFormat::WavPack {
            // The stored MD5 covers the float samples.
            assert_eq!(audio::test_file(&out).unwrap(), taper_core::flac::VerifyOutcome::Ok);
        }
    }
    // 64-bit float WAV reads and writes too.
    let f64fmt = PcmFormat::float(48000, 1, 64);
    let src64 = dir.path().join("d.wav");
    let d64 = float_wav(&src64, f64fmt, 1000);
    assert_eq!(read_all(&src64), (f64fmt, d64));
}

#[test]
fn float_refused_where_it_cannot_be_stored() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("f.wav");
    float_wav(&src, PcmFormat::float(44100, 2, 32), 4410);
    for of in [OutputFormat::Flac, OutputFormat::Ape, OutputFormat::Shn, OutputFormat::Tta, OutputFormat::Alac] {
        let out = dir.path().join(format!("o.{}", of.extension()));
        let e = ops::convert(&src, &out, &OutputSpec { format: of, ..Default::default() }).unwrap_err();
        assert!(e.to_string().contains("floating-point"), "{of}: {e}");
        assert!(!out.exists());
    }
}

#[test]
fn float_converts_to_integer_and_lossy() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("f.wav");
    float_wav(&src, PcmFormat::float(48000, 2, 32), 48000);
    // Down to 24-bit integer FLAC (clipped at full scale, dithered).
    let mid = dir.path().join("i.wav");
    ops::resample(&src, &mid, None, Some("24".parse().unwrap()), &OutputSpec::default()).unwrap();
    assert_eq!(audio::info(&mid).unwrap().format, PcmFormat::int(48000, 2, 24));
    let flac = dir.path().join("i.flac");
    ops::convert(&mid, &flac, &OutputSpec { format: OutputFormat::Flac, ..Default::default() }).unwrap();
    // Integer back up to float.
    let up = dir.path().join("up.wav");
    ops::resample(&flac, &up, Some(96000), Some("32f".parse().unwrap()), &OutputSpec::default()).unwrap();
    assert_eq!(audio::info(&up).unwrap().format, PcmFormat::float(96000, 2, 32));
    for of in [OutputFormat::Mp3, OutputFormat::Ogg, OutputFormat::Opus] {
        let out = dir.path().join(format!("l.{}", of.extension()));
        ops::convert(&src, &out, &OutputSpec { format: of, ..Default::default() }).unwrap();
        assert!(std::fs::metadata(&out).unwrap().len() > 1000, "{of}");
    }
    // Loudness and the spectrum check read float.
    assert!(taper_core::dsp::integrated([&ops::loudness(&src).unwrap()]).is_some());
    taper_core::spectrum::analyze(&src).unwrap();
}

/// Float files can hold NaN, infinity and absurd levels. LAME aborts the
/// whole process on those (its checks guard an out-of-bounds read), so MP3
/// output must never hand them over: this test would crash if it did.
#[test]
fn mp3_survives_nan_infinity_and_huge_float_samples() {
    let dir = tempfile::tempdir().unwrap();
    for (name, channels) in [("stereo", 2u16), ("mono", 1)] {
        let fmt = PcmFormat::float(44100, channels, 32);
        let src = dir.path().join(format!("{name}.wav"));
        let mut data = Vec::new();
        for i in 0..44100usize {
            let v = match (i / 4410) % 7 {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => f32::NEG_INFINITY,
                3 => (i as f32 * 0.05).sin() * 1e30,
                4 => (i as f32 * 0.05).sin() * 1e8,
                5 => {
                    if i % 2 == 0 {
                        16.0
                    } else {
                        -16.0
                    }
                }
                _ => (i as f32 * 0.05).sin() * 0.5,
            };
            for _ in 0..channels {
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(&src, fmt).unwrap());
        w.write(&data).unwrap();
        w.finish().unwrap();
        let out = dir.path().join(format!("{name}.mp3"));
        let spec = OutputSpec { format: OutputFormat::Mp3, overwrite: true, ..Default::default() };
        ops::convert(&src, &out, &spec).unwrap();
        assert!(std::fs::metadata(&out).unwrap().len() > 1000, "{name}");
    }
}
