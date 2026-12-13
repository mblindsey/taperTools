//! AAC output through the system's encoder (Mac and Windows), and its
//! refusal elsewhere. The files are read back with TaperBench's own AAC
//! decoder (Symphonia), which trims the encoder delay from the `.m4a`'s
//! edit list, and compared with the source.

#[cfg(any(target_os = "macos", windows))]
use taper_core::audio::PcmRead;
use taper_core::audio::PcmWrite;
use taper_core::ops::{self, OutputSpec};
use taper_core::wav::WavWriter;
use taper_core::{OutputFormat, PcmFormat};

/// A sweep at -8 dBFS, from 200 Hz up to 2 kHz (left) or 3 kHz (right)
/// over `secs`: it never repeats, so it lines up with a copy at one lag only.
fn tone(fmt: PcmFormat, secs: f64) -> Vec<f64> {
    let frames = (fmt.sample_rate as f64 * secs) as usize;
    let mut out = Vec::new();
    for i in 0..frames {
        for c in 0..fmt.channels {
            let t = i as f64 / fmt.sample_rate as f64;
            let (f0, f1) = (200.0, 2000.0 + 1000.0 * c as f64);
            let phase = 2.0 * std::f64::consts::PI * (f0 * t + (f1 - f0) * t * t / (2.0 * secs));
            out.push(phase.sin() * 0.4);
        }
    }
    out
}

fn write_wav(path: &std::path::Path, fmt: PcmFormat, samples: &[f64]) {
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(path, fmt).unwrap());
    let mut bytes = Vec::new();
    for &v in samples {
        bytes.extend_from_slice(&((v * 32767.0).round() as i16).to_le_bytes());
    }
    for chunk in bytes.chunks(10_007) {
        w.write(chunk).unwrap();
    }
    w.finish().unwrap();
}

#[cfg(any(target_os = "macos", windows))]
fn read_floats(r: &mut dyn PcmRead) -> Vec<f64> {
    let f = r.format();
    assert!(f.float && f.bits_per_sample == 32, "lossy files decode to 32-bit float");
    let mut bytes = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64).collect()
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn aac_follows_the_source() {
    let dir = tempfile::tempdir().unwrap();
    // 44.1 kHz stereo is encoded as is; 96 kHz mono is resampled to 48 kHz
    // first and compared with the same tone at 48 kHz.
    for (rate, ch, enc_rate) in [(44_100u32, 2u16, 44_100u32), (96_000, 1, 48_000)] {
        let fmt = PcmFormat::int(rate, ch, 16);
        let src = dir.path().join(format!("t{rate}.wav"));
        write_wav(&src, fmt, &tone(fmt, 2.0));
        let out = dir.path().join(format!("t{rate}.m4a"));
        let mut spec = OutputSpec { format: OutputFormat::Aac, ..Default::default() };
        spec.write.lossy.aac_kbps = 192;
        ops::convert(&src, &out, &spec).unwrap();
        assert_eq!(taper_core::lossyread::detect(&out), Some(taper_core::lossyread::LossyKind::Aac));
        let mut r = taper_core::lossyread::open(&out).unwrap();
        assert_eq!(r.format().sample_rate, enc_rate);
        assert_eq!(r.format().channels, ch);
        let got = read_floats(r.as_mut());
        let want = tone(PcmFormat::int(enc_rate, ch, 16), 2.0);
        let ch = ch as usize;
        let (got_frames, want_frames) = (got.len() / ch, want.len() / ch);
        // Find the alignment that fits best (0 when the encoder delay was
        // recorded in the file and trimmed).
        let window = |lag: i64, frames: std::ops::Range<usize>| {
            let (mut err, mut sig) = (0.0, 0.0);
            for i in frames {
                let j = i as i64 + lag;
                if j < 0 || j as usize >= got_frames {
                    continue;
                }
                for c in 0..ch {
                    let w = want[i * ch + c];
                    let e = got[j as usize * ch + c] - w;
                    err += e * e;
                    sig += w * w;
                }
            }
            10.0 * (sig / err.max(1e-30)).log10()
        };
        // The lag is found on a short stretch, then the SNR is measured over
        // the whole tone away from its ends.
        let lag = (-3000i64..=3000)
            .map(|l| (l, window(l, 20_000..24_096)))
            .fold((0, f64::MIN), |a, b| if b.1 > a.1 { b } else { a })
            .0;
        let snr = window(lag, 4096..want_frames.min(got_frames) - 4096);
        eprintln!("AAC {rate} Hz: {got_frames} frames (source {want_frames}), best lag {lag}, SNR {snr:.1} dB");
        assert!(snr > 25.0, "AAC {rate} Hz: SNR {snr:.1} dB at lag {lag}");
        assert!(lag.abs() <= 2112, "AAC {rate} Hz: off by {lag} frames");
        assert!(
            (got_frames as i64 - want_frames as i64).abs() <= 2112 + 1024,
            "AAC {rate} Hz: {got_frames} frames, source {want_frames}"
        );
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn aac_is_refused_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat::int(44_100, 2, 16);
    let src = dir.path().join("t.wav");
    write_wav(&src, fmt, &tone(fmt, 0.1));
    let out = dir.path().join("t.m4a");
    let e = ops::convert(&src, &out, &OutputSpec { format: OutputFormat::Aac, ..Default::default() }).unwrap_err();
    assert!(e.to_string().contains("Mac and Windows"), "{e}");
    assert!(!out.exists());
    assert!(OutputFormat::Aac.unavailable().is_some());
}

#[test]
fn aac_takes_mono_and_stereo_only() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat::int(48_000, 6, 16);
    let src = dir.path().join("surround.wav");
    write_wav(&src, fmt, &vec![0.0; 6 * 4800]);
    let out = dir.path().join("s.m4a");
    assert!(ops::convert(&src, &out, &OutputSpec { format: OutputFormat::Aac, ..Default::default() }).is_err());
    assert!(!out.exists(), "partial output left behind");
}
