use lofty::prelude::*;
use taper_core::audio::PcmWrite;
use taper_core::ops::{self, OutputSpec};
use taper_core::wav::WavWriter;
use taper_core::{OutputFormat, PcmFormat};

fn tone(fmt: PcmFormat, secs: f64) -> Vec<u8> {
    let frames = (fmt.sample_rate as f64 * secs) as usize;
    let mut out = Vec::new();
    for i in 0..frames {
        for c in 0..fmt.channels {
            let v = (2.0 * std::f64::consts::PI * (440.0 + 220.0 * c as f64) * i as f64 / fmt.sample_rate as f64).sin()
                * 0.4;
            match fmt.bits_per_sample {
                16 => out.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes()),
                24 => out.extend_from_slice(&((v * 8_388_607.0) as i32).to_le_bytes()[..3]),
                _ => unreachable!(),
            }
        }
    }
    out
}

#[test]
fn lossy_outputs_have_the_right_length() {
    let dir = tempfile::tempdir().unwrap();
    for (rate, ch, bits) in [(44100, 2, 16), (96000, 1, 24), (48000, 2, 24)] {
        let fmt = PcmFormat { sample_rate: rate, channels: ch, bits_per_sample: bits, float: false };
        let src = dir.path().join(format!("t{rate}.wav"));
        let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(&src, fmt).unwrap());
        // Odd-sized writes exercise partial-sample buffering.
        for chunk in tone(fmt, 3.0).chunks(10_007) {
            w.write(chunk).unwrap();
        }
        w.finish().unwrap();
        for format in [OutputFormat::Mp3, OutputFormat::Ogg, OutputFormat::Opus] {
            let out = dir.path().join(format!("t{rate}.{}", format.extension()));
            ops::convert(&src, &out, &OutputSpec { format, ..Default::default() }).unwrap();
            let f = lofty::read_from_path(&out).unwrap_or_else(|e| panic!("{format} {rate}: {e}"));
            let ms = f.properties().duration().as_millis() as i64;
            assert!((ms - 3000).abs() <= 60, "{format} {rate}/{ch}/{bits}: {ms} ms");
        }
    }
}

#[test]
fn lossy_formats_reject_what_they_cannot_hold() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat { sample_rate: 48000, channels: 6, bits_per_sample: 16, float: false };
    let src = dir.path().join("surround.wav");
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(&src, fmt).unwrap());
    w.write(&vec![0u8; 12 * 4800]).unwrap();
    w.finish().unwrap();
    for format in [OutputFormat::Mp3, OutputFormat::Opus] {
        let out = dir.path().join(format!("s.{}", format.extension()));
        assert!(ops::convert(&src, &out, &OutputSpec { format, ..Default::default() }).is_err(), "{format}");
        assert!(!out.exists(), "{format}: partial output left behind");
    }
    // Vorbis handles surround.
    let out = dir.path().join("s.ogg");
    ops::convert(&src, &out, &OutputSpec { format: OutputFormat::Ogg, ..Default::default() }).unwrap();
}

/// Every CBR bitrate TaperTools accepts is the one in the MP3's frame
/// file (56 kbps used to be accepted and silently written at 320).
#[test]
fn mp3_cbr_bitrates_are_what_was_asked() {
    use taper_core::lossy::Mp3Mode;
    assert!("56".parse::<Mp3Mode>().is_err());
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
    let src = dir.path().join("t.wav");
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(&src, fmt).unwrap());
    w.write(&tone(fmt, 0.5)).unwrap();
    w.finish().unwrap();
    for k in [32u16, 40, 48, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320] {
        let mode: Mp3Mode = k.to_string().parse().unwrap();
        let mut spec = OutputSpec { format: OutputFormat::Mp3, overwrite: true, ..Default::default() };
        spec.write.lossy.mp3 = mode;
        let out = dir.path().join(format!("t{k}.mp3"));
        ops::convert(&src, &out, &spec).unwrap();
        let got = lofty::read_from_path(&out).unwrap().properties().audio_bitrate().unwrap();
        assert!((got as f64 / k as f64 - 1.0).abs() < 0.15, "asked for {k} kbps, got {got}");
    }
}
