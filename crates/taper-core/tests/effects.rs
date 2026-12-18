//! Fades, EQ, normalization, true peak, dither and polywav ISO tracks.

use std::path::{Path, PathBuf};

use taper_core::audio::{self, PcmWrite};
use taper_core::dsp::{Dither, Quantizer, TruePeakMeter};
use taper_core::effects::{self, EqBand, FadeCurve, Normalize, ProcessOptions};
use taper_core::ops::{OutputSpec, SampleFormat};
use taper_core::polywav;
use taper_core::wav::WavWriter;
use taper_core::PcmFormat;

fn write_float(path: &Path, rate: u32, ch: usize, frames: usize, f: impl Fn(usize, usize) -> f32) {
    let fmt = PcmFormat::float(rate, ch as u16, 32);
    let mut data = Vec::with_capacity(frames * ch * 4);
    for i in 0..frames {
        for c in 0..ch {
            data.extend_from_slice(&f(i, c).to_le_bytes());
        }
    }
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(path, fmt).unwrap());
    w.write(&data).unwrap();
    w.finish().unwrap();
}

fn read_float(path: &Path) -> (PcmFormat, Vec<f32>) {
    let mut r = audio::open(path).unwrap();
    let fmt = r.format();
    let mut out = vec![0u8; r.data_len() as usize];
    let n = audio::read_full(r.as_mut(), &mut out).unwrap();
    out.truncate(n);
    let mut v = Vec::new();
    taper_core::resample::pcm_to_f32(&fmt, &out, &mut v);
    (fmt, v)
}

fn sine(freq: f64, rate: u32, amp: f64) -> impl Fn(usize, usize) -> f32 {
    move |i, _| (amp * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin()) as f32
}

fn run(files: &[PathBuf], opts: &ProcessOptions, dir: &Path) -> Vec<effects::ProcessResult> {
    let spec = OutputSpec { dir: Some(dir.join("out")), overwrite: true, ..Default::default() };
    effects::process(files, opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(())).unwrap()
}

#[test]
fn fades_touch_only_first_and_last_files() {
    let dir = tempfile::tempdir().unwrap();
    let rate = 48_000;
    let files: Vec<PathBuf> = (0..3).map(|i| dir.path().join(format!("t{i}.wav"))).collect();
    for f in &files {
        write_float(f, rate, 2, rate as usize * 2, |_, _| 0.5);
    }
    let opts = ProcessOptions { fade_in: 0.5, fade_out: 1.0, fade_curve: FadeCurve::Linear, ..Default::default() };
    let res = run(&files, &opts, dir.path());
    assert!(res[0].faded_in && !res[0].faded_out);
    assert!(!res[1].faded_in && !res[1].faded_out);
    assert!(!res[2].faded_in && res[2].faded_out);

    let (_, a) = read_float(&res[0].output);
    assert_eq!(a[0], 0.0);
    let quarter = rate as usize / 4 * 2; // 0.25 s in, halfway through the fade
    assert!((a[quarter] - 0.25).abs() < 1e-3, "{}", a[quarter]);
    assert_eq!(a[rate as usize * 2], 0.5); // 1 s in: done fading
    assert_eq!(*a.last().unwrap(), 0.5);

    let (_, b) = read_float(&res[1].output);
    assert!(b.iter().all(|&v| v == 0.5));

    let (_, c) = read_float(&res[2].output);
    assert_eq!(c.len(), rate as usize * 4);
    assert_eq!(c[0], 0.5);
    assert_eq!(*c.last().unwrap(), 0.0);
    let half = c.len() - rate as usize; // 0.5 s before the end
    assert!((c[half] - 0.25).abs() < 1e-3, "{}", c[half]);
}

#[test]
fn a_set_runs_through_one_chain_across_the_joins() {
    // One recording cut mid-note into two tracks comes out of `process` as
    // the whole recording would: EQ and resampler state carry across the
    // join (no click there) and the stretches add up to the whole.
    let dir = tempfile::tempdir().unwrap();
    let rate = 44_100;
    let tone = |i: usize, c: usize| {
        let t = i as f64 / rate as f64;
        (0.25 * (2.0 * std::f64::consts::PI * 60.0 * t).sin() + 0.1 * (2.0 * std::f64::consts::PI * 1000.0 * t).sin())
            as f32
            * if c == 0 { 1.0 } else { -0.5 }
    };
    let cut = 70_001;
    let whole = dir.path().join("whole.wav");
    write_float(&whole, rate, 2, 2 * rate as usize, tone);
    let parts = [dir.path().join("t1.wav"), dir.path().join("t2.wav")];
    write_float(&parts[0], rate, 2, cut, tone);
    write_float(&parts[1], rate, 2, 2 * rate as usize - cut, |i, c| tone(i + cut, c));
    for opts in [
        ProcessOptions { eq: vec!["highpass:40".parse().unwrap()], ..Default::default() },
        ProcessOptions { rate: Some(48_000), eq: vec!["peak:1000:+3".parse().unwrap()], ..Default::default() },
    ] {
        let (_, want) = read_float(&run(std::slice::from_ref(&whole), &opts, dir.path())[0].output);
        let res = run(&parts, &opts, dir.path());
        let mut got = read_float(&res[0].output).1;
        got.extend(read_float(&res[1].output).1);
        assert_eq!(got.len(), want.len());
        assert!(got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-6), "{opts:?}");
    }
    // Per track, each file still runs alone.
    let opts = ProcessOptions {
        eq: vec!["highpass:40".parse().unwrap()],
        per_track: true,
        normalize: Some(Normalize::Peak(-1.0)),
        ..Default::default()
    };
    assert_eq!(run(&parts, &opts, dir.path()).len(), 2);
}

#[test]
fn single_file_gets_both_fades() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("one.wav");
    write_float(&f, 44_100, 1, 44_100, |_, _| 1.0);
    let opts = ProcessOptions { fade_in: 0.1, fade_out: 0.1, ..Default::default() };
    let res = run(std::slice::from_ref(&f), &opts, dir.path());
    let (_, v) = read_float(&res[0].output);
    assert_eq!(v[0], 0.0);
    assert_eq!(*v.last().unwrap(), 0.0);
    assert_eq!(v[22_050], 1.0);
}

#[test]
fn lufs_normalization_hits_target_album_and_per_track() {
    let dir = tempfile::tempdir().unwrap();
    let rate = 48_000;
    let a = dir.path().join("a.wav");
    let b = dir.path().join("b.wav");
    write_float(&a, rate, 2, rate as usize * 5, sine(1000.0, rate, 0.1));
    write_float(&b, rate, 2, rate as usize * 5, sine(1000.0, rate, 0.2));
    let files = vec![a, b];
    let before = effects::measure(&files, None).unwrap();
    let diff = before.files[1].1.unwrap() - before.files[0].1.unwrap();
    assert!((diff - 6.02).abs() < 0.05, "{diff}");

    // Album: one gain, the set lands on the target, the 6 dB difference stays.
    let opts = ProcessOptions { normalize: Some(Normalize::Lufs(-16.0)), ..Default::default() };
    let res = run(&files, &opts, dir.path());
    assert_eq!(res[0].gain_db, res[1].gain_db);
    let outs: Vec<PathBuf> = res.iter().map(|r| r.output.clone()).collect();
    let after = effects::measure(&outs, None).unwrap();
    assert!((after.album_lufs.unwrap() + 16.0).abs() < 0.05, "{:?}", after.album_lufs);

    // Per track: each file on the target.
    let opts = ProcessOptions { per_track: true, ..opts };
    let res = run(&files, &opts, dir.path());
    let outs: Vec<PathBuf> = res.iter().map(|r| r.output.clone()).collect();
    for (_, l, _, _) in effects::measure(&outs, None).unwrap().files {
        assert!((l.unwrap() + 16.0).abs() < 0.05, "{l:?}");
    }
}

#[test]
fn true_peak_ceiling_limits_gain() {
    let dir = tempfile::tempdir().unwrap();
    let rate = 44_100;
    let f = dir.path().join("loud.wav");
    write_float(&f, rate, 2, rate as usize * 3, sine(997.0, rate, 0.5));
    // A -6 dBFS stereo sine measures about -6 LUFS: 0 LUFS would need +6 dB,
    // the -1 dBTP ceiling allows +5.
    let opts =
        ProcessOptions { normalize: Some(Normalize::Lufs(0.0)), true_peak_ceiling: Some(-1.0), ..Default::default() };
    let res = run(std::slice::from_ref(&f), &opts, dir.path());
    assert!((res[0].true_peak_after().unwrap() + 1.0).abs() < 0.01);
    let m = effects::measure(&[res[0].output.clone()], None).unwrap();
    assert!(m.album_true_peak <= -0.99, "{}", m.album_true_peak);

    // Peak normalization.
    let opts = ProcessOptions { normalize: Some(Normalize::Peak(-3.0)), ..Default::default() };
    let res = run(std::slice::from_ref(&f), &opts, dir.path());
    let m = effects::measure(&[res[0].output.clone()], None).unwrap();
    assert!((m.album_peak + 3.0).abs() < 0.01, "{}", m.album_peak);
}

#[test]
fn true_peak_sees_between_samples() {
    // A quarter-rate sine sampled 45 degrees off its peaks: every sample is
    // at 0.707 but the waveform reaches 1.0.
    let fmt = PcmFormat::float(48_000, 1, 32);
    let x: Vec<f32> = (0..4800)
        .map(|i| (std::f64::consts::FRAC_PI_2 * i as f64 + std::f64::consts::FRAC_PI_4).sin() as f32)
        .collect();
    let mut m = TruePeakMeter::new(fmt);
    m.process(&x);
    let db = taper_core::dsp::to_db(m.peak());
    assert!(db > -0.5 && db < 0.3, "{db}");
}

#[test]
fn eq_changes_the_right_frequencies() {
    let dir = tempfile::tempdir().unwrap();
    let rate = 48_000;
    let lo = dir.path().join("lo.wav");
    let hi = dir.path().join("hi.wav");
    write_float(&lo, rate, 1, rate as usize * 2, sine(60.0, rate, 0.25));
    write_float(&hi, rate, 1, rate as usize * 2, sine(5000.0, rate, 0.25));
    let opts = ProcessOptions { eq: vec!["low-shelf:150:+6".parse::<EqBand>().unwrap()], ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    for (f, want) in [(&lo, 6.0), (&hi, 0.0)] {
        let r = effects::process(
            std::slice::from_ref(f),
            &opts,
            |_| Ok(spec.clone()),
            |f, s| s.path_for(f, ""),
            |_| Ok(()),
        )
        .unwrap();
        let before = effects::measure(std::slice::from_ref(f), None).unwrap().album_peak;
        let after = effects::measure(&[r[0].output.clone()], None).unwrap().album_peak;
        assert!((after - before - want).abs() < 0.3, "{}: {}", f.display(), after - before);
    }
}

fn error_signal(dither: Dither) -> Vec<f64> {
    let fmt = PcmFormat::int(44_100, 1, 16);
    let x: Vec<f32> = (0..44_100).map(|i| (0.001 * (i as f64 * 0.05).sin()) as f32).collect();
    let mut q = Quantizer::with_dither(fmt, dither);
    let mut bytes = Vec::new();
    q.quantize(&x, &mut bytes);
    bytes.chunks_exact(2).zip(&x).map(|(b, &s)| i16::from_le_bytes([b[0], b[1]]) as f64 - s as f64 * 32768.0).collect()
}

fn var(v: &[f64]) -> f64 {
    let m = v.iter().sum::<f64>() / v.len() as f64;
    v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len() as f64
}

#[test]
fn dither_modes() {
    let none = error_signal(Dither::None);
    assert!(none.iter().all(|e| e.abs() <= 0.5 + 1e-9));
    // TPDF adds noise of 1/4 LSB² on top of the 1/12 from rounding.
    let tpdf = error_signal(Dither::Tpdf);
    assert!((var(&tpdf) - (1.0 / 12.0 + 1.0 / 6.0)).abs() < 0.03, "{}", var(&tpdf));
    let rpdf = error_signal(Dither::Rpdf);
    assert!(var(&rpdf) < var(&tpdf));
    // Shaped noise sits up high: its sample-to-sample difference is far
    // bigger than white noise's (which is 2x the variance).
    let shaped = error_signal(Dither::Shaped);
    let diff: Vec<f64> = shaped.windows(2).map(|w| w[1] - w[0]).collect();
    let ratio = var(&diff) / var(&shaped);
    assert!(ratio > 2.8, "{ratio}");
    let tdiff: Vec<f64> = tpdf.windows(2).map(|w| w[1] - w[0]).collect();
    assert!((var(&tdiff) / var(&tpdf) - 2.0).abs() < 0.2);
    assert_eq!("shaped".parse::<Dither>().unwrap(), Dither::Shaped);
}

#[test]
fn dither_and_bit_depth_in_process() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("hi.wav");
    write_float(&f, 48_000, 2, 48_000, sine(440.0, 48_000, 0.3));
    let opts = ProcessOptions {
        sample: Some(SampleFormat { bits: 16, float: false }),
        dither: Dither::Shaped,
        ..Default::default()
    };
    let res = run(std::slice::from_ref(&f), &opts, dir.path());
    let (fmt, v) = read_float(&res[0].output);
    assert_eq!(fmt, PcmFormat::int(48_000, 2, 16));
    assert_eq!(v.len(), 96_000);
}

/// An 8-channel 32-bit float polywav with iXML track names.
fn polywav_file(path: &Path) {
    write_float(path, 48_000, 8, 4800, |i, c| (c as f32 + 1.0) / 10.0 * if i % 2 == 0 { 1.0 } else { -1.0 });
    let names = ["Kick", "Snare", "Gtr L", "Gtr R", "Bass", "Vox", "AUD L", "AUD R"];
    let mut xml = String::from("<?xml version=\"1.0\"?><BWFXML><TRACK_LIST><TRACK_COUNT>8</TRACK_COUNT>");
    for (i, n) in names.iter().enumerate() {
        xml += &format!(
            "<TRACK><CHANNEL_INDEX>{}</CHANNEL_INDEX><INTERLEAVE_INDEX>{}</INTERLEAVE_INDEX><NAME>{}</NAME></TRACK>",
            i + 1,
            i + 1,
            n
        );
    }
    xml += "</TRACK_LIST></BWFXML>";
    let mut bytes = std::fs::read(path).unwrap();
    let mut body = xml.into_bytes();
    if body.len() % 2 == 1 {
        body.push(0);
    }
    bytes.extend_from_slice(b"iXML");
    bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&body);
    let riff = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn polywav_names_levels_split_and_process() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("SD_0001.wav");
    polywav_file(&f);
    // A chunk that describes all eight channels (as ADM's axml does).
    let mut bytes = std::fs::read(&f).unwrap();
    let axml = b"<ebuCoreMain><audioTrackUID>8 tracks</audioTrackUID></ebuCoreMain>";
    bytes.extend_from_slice(b"axml");
    bytes.extend_from_slice(&(axml.len() as u32).to_le_bytes());
    bytes.extend_from_slice(axml);
    let riff = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    std::fs::write(&f, bytes).unwrap();
    let names = polywav::track_names(&f).unwrap();
    assert_eq!(names.len(), 8);
    assert_eq!(names[6], (6, "AUD L".to_string()));
    let levels = polywav::channel_levels(&f).unwrap();
    assert!((levels[0].peak_db - 20.0 * 0.1f64.log10()).abs() < 0.01);
    assert!((levels[7].peak_db - 20.0 * 0.8f64.log10()).abs() < 0.01);

    let spec = OutputSpec {
        dir: Some(dir.path().join("iso")),
        overwrite: true,
        keep_meta: taper_core::bwf::KeepMeta::All,
        ..Default::default()
    };
    let out = polywav::split(&f, &[vec![1], vec![6, 7]], &spec).unwrap();
    assert!(out[0].ends_with("SD_0001_2_Snare.wav"), "{}", out[0].display());
    assert!(out[1].ends_with("SD_0001_7-8_AUD_L+AUD_R.wav"), "{}", out[1].display());
    let (fmt, v) = read_float(&out[1]);
    assert_eq!(fmt, PcmFormat::float(48_000, 2, 32));
    assert_eq!(&v[..4], &[0.7, 0.8, -0.7, -0.8]);
    // The split files name their own channels, and leave off what
    // describes all eight.
    for o in &out {
        let m = taper_core::bwf::RecorderMeta::read(o).unwrap().unwrap();
        assert!(m.ixml.as_deref().unwrap().contains("<TRACK_COUNT>"), "{}", o.display());
        assert!(m.other.is_empty(), "{}: {:?}", o.display(), m.other.iter().map(|c| c.0).collect::<Vec<_>>());
    }
    let whole = taper_core::bwf::RecorderMeta::read(&f).unwrap().unwrap();
    assert_eq!(whole.other.len(), 1);

    // Process the audience pair: mixdown to 24-bit with a fade.
    let opts = ProcessOptions {
        channels: Some(polywav::parse_channel_list("7,8").unwrap()),
        sample: Some(SampleFormat { bits: 24, float: false }),
        fade_in: 0.01,
        ..Default::default()
    };
    let res = run(std::slice::from_ref(&f), &opts, dir.path());
    let (fmt, v) = read_float(&res[0].output);
    assert_eq!(fmt, PcmFormat::int(48_000, 2, 24));
    assert_eq!(v[0], 0.0);
    assert!((v[v.len() - 1].abs() - 0.8).abs() < 1e-3);

    assert!(polywav::open_channels(&f, Some(&[8])).is_err());
}

// ---------------------------------------------------------------- mixer

use taper_core::effects::{Mixer, Track};

fn stereo_test_file(path: &Path) {
    // Left: 100 Hz at 0.3. Right: 3 kHz at 0.2.
    write_float(path, 48_000, 2, 48_000, |i, c| {
        let t = i as f64 / 48_000.0;
        if c == 0 {
            (0.3 * (2.0 * std::f64::consts::PI * 100.0 * t).sin()) as f32
        } else {
            (0.2 * (2.0 * std::f64::consts::PI * 3000.0 * t).sin()) as f32
        }
    });
}

fn peaks(v: &[f32]) -> (f32, f32) {
    v.chunks_exact(2).fold((0f32, 0f32), |(l, r), f| (l.max(f[0].abs()), r.max(f[1].abs())))
}

#[test]
fn split_stereo_mixes_back_to_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("st.wav");
    stereo_test_file(&f);
    let opts = ProcessOptions { mixer: Some(Mixer::split(2)), ..Default::default() };
    let res = run(std::slice::from_ref(&f), &opts, dir.path());
    let (_, a) = read_float(&f);
    let (fmt, b) = read_float(&res[0].output);
    assert_eq!(fmt.channels, 2);
    let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-6, "{worst}");
}

#[test]
fn eq_and_mute_solo_on_one_channel() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("st.wav");
    stereo_test_file(&f);
    // +6 dB low shelf on the left only: left grows, right doesn't.
    let mut m = Mixer::split(2);
    m.tracks[0].eq.push("low-shelf:300:+6".parse().unwrap());
    let opts = ProcessOptions { mixer: Some(m), ..Default::default() };
    let (_, v) = read_float(&run(std::slice::from_ref(&f), &opts, dir.path())[0].output);
    let (l, r) = peaks(&v[4800..]);
    assert!((l / 0.3 - 2.0).abs() < 0.05, "{l}");
    assert!((r - 0.2).abs() < 0.002, "{r}");

    // Mute the left.
    let mut m = Mixer::split(2);
    m.tracks[0].mute = true;
    let opts = ProcessOptions { mixer: Some(m), ..Default::default() };
    let (_, v) = read_float(&run(std::slice::from_ref(&f), &opts, dir.path())[0].output);
    let (l, r) = peaks(&v);
    assert_eq!(l, 0.0);
    assert!((r - 0.2).abs() < 0.002);

    // Solo the left (the right goes silent), centred: both sides at -3 dB.
    let mut m = Mixer::split(2);
    m.tracks[0].solo = true;
    m.tracks[0].pan = Some(0.0);
    let opts = ProcessOptions { mixer: Some(m), ..Default::default() };
    let (_, v) = read_float(&run(std::slice::from_ref(&f), &opts, dir.path())[0].output);
    let (l, r) = peaks(&v);
    assert!((l - 0.3 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.002, "{l}");
    assert!((l - r).abs() < 1e-6);
}

#[test]
fn combine_two_mono_files_panned() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("left mic.wav");
    let b = dir.path().join("right mic.wav");
    write_float(&a, 44_100, 1, 44_100, |_, _| 0.5);
    write_float(&b, 44_100, 1, 22_050, |_, _| -0.25); // shorter: padded with silence
    let item = vec![a.clone(), b.clone()];
    assert_eq!(effects::track_labels(&item).unwrap(), ["left mic", "right mic"]);
    let mut m = Mixer::split(2); // L hard left, R hard right by default
    m.tracks[1].pan = Some(0.5);
    let opts = ProcessOptions { mixer: Some(m), ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let res =
        effects::process_items(&[item], &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, "-mix"), |_| Ok(())).unwrap();
    let (fmt, v) = read_float(&res[0].output);
    assert_eq!((fmt.channels, v.len()), (2, 44_100 * 2));
    let theta = 1.5 * std::f64::consts::FRAC_PI_4;
    assert!((v[0] as f64 - (0.5 - 0.25 * theta.cos())).abs() < 1e-6, "{}", v[0]);
    assert!((v[1] as f64 + 0.25 * theta.sin()).abs() < 1e-6, "{}", v[1]);
    assert_eq!(&v[44_100..44_102], &[0.5, 0.0]); // after the right file ends
                                                 // Mismatched rates are refused.
    let c = dir.path().join("c.wav");
    write_float(&c, 48_000, 1, 100, |_, _| 0.0);
    let bad = vec![a, c];
    assert!(
        effects::process_items(&[bad], &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, "-mix"), |_| Ok(())).is_err()
    );
}

#[test]
fn stereo_width() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("w.wav");
    write_float(&f, 48_000, 2, 1000, |_, c| if c == 0 { 0.6 } else { 0.2 });
    let go = |w: f64| {
        let opts = ProcessOptions { width: Some(w), ..Default::default() };
        let (_, v) = read_float(&run(std::slice::from_ref(&f), &opts, dir.path())[0].output);
        (v[0], v[1])
    };
    assert_eq!(go(0.0), (0.4, 0.4)); // mono
    let (l, r) = go(2.0); // mid 0.4, side 0.2 -> 0.4
    assert!((l - 0.8).abs() < 1e-6 && r.abs() < 1e-6, "{l} {r}");
    let mono = dir.path().join("m.wav");
    write_float(&mono, 48_000, 1, 10, |_, _| 0.1);
    let opts = ProcessOptions { width: Some(1.5), ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    assert!(effects::process(&[mono], &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(())).is_err());
}

#[test]
fn recenter_evens_out_a_lean() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("lean.wav");
    let rate = 48_000;
    // A 330 Hz tone 6 dB louder on the left, for 4 seconds.
    let tone = sine(330.0, rate, 0.4);
    write_float(&f, rate, 2, 4 * rate as usize, |i, c| tone(i, c) * if c == 0 { 1.0 } else { 0.5 });
    let opts = ProcessOptions {
        recenter: Some(taper_core::recenter::Recenter { response: 0.5, ..Default::default() }),
        ..Default::default()
    };
    assert!(!opts.is_noop());
    let (_, v) = read_float(&run(std::slice::from_ref(&f), &opts, dir.path())[0].output);
    let last = &v[v.len() - rate as usize * 2..];
    let rms = |c: usize| (last.iter().skip(c).step_by(2).map(|s| (*s as f64).powi(2)).sum::<f64>()).sqrt();
    let diff = 20.0 * (rms(0) / rms(1)).log10();
    assert!(diff.abs() < 0.5, "still leans {diff:.2} dB");

    // Needs stereo.
    let mono = dir.path().join("m.wav");
    write_float(&mono, rate, 1, 10, |_, _| 0.1);
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    assert!(effects::process(&[mono], &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(())).is_err());
}

#[test]
fn track_specs_parse() {
    let t: Track = "2,pan=L50,gain=-3,eq=hp:80,eq=peak:1k:-2,mute,invert,name=Vox".parse().unwrap();
    assert_eq!(t.channel, 1);
    assert_eq!(t.pan, Some(-0.5));
    assert_eq!(t.gain_db, -3.0);
    assert_eq!(t.eq.len(), 2);
    assert!(t.mute && t.invert && !t.solo);
    assert_eq!(t.name, "Vox");
    assert!("0".parse::<Track>().is_err());
    assert!("1,pan=2".parse::<Track>().is_err());
    assert!("1,wobble".parse::<Track>().is_err());

    // A stereo track, heard as mono.
    let t: Track = "3+4,mono".parse().unwrap();
    assert_eq!((t.channel, t.right, t.mono), (2, Some(3), true));
    assert_eq!(t.channel_text(), "3+4");
    assert!("3+3".parse::<Track>().is_err());
    assert!("0+1".parse::<Track>().is_err());
}

#[test]
fn a_stereo_track_is_the_pair_as_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("st.wav");
    stereo_test_file(&f);
    let (_, a) = read_float(&f);
    let mix = |t: Track| {
        let opts = ProcessOptions { mixer: Some(Mixer { tracks: vec![t], mono: false }), ..Default::default() };
        read_float(&run(std::slice::from_ref(&f), &opts, dir.path())[0].output).1
    };
    // Balanced in the centre (or not panned): left stays left, right right,
    // exactly as two hard-panned mono tracks would have it.
    assert_eq!(mix(Track::stereo(0, 1)), a);
    assert_eq!(mix(Track { pan: None, ..Track::stereo(0, 1) }), a);
    // Its EQ runs on both sides: +6 dB low shelf lifts the left's 100 Hz
    // and leaves the right's 3 kHz.
    let mut t = Track::stereo(0, 1);
    t.eq.push("low-shelf:300:+6".parse().unwrap());
    let (l, r) = peaks(&mix(t)[4800..]);
    assert!((l / 0.3 - 2.0).abs() < 0.05, "{l}");
    assert!((r - 0.2).abs() < 0.002, "{r}");
    // The pan is a balance: halfway right halves the left, keeps the right.
    let (l, r) = peaks(&mix(Track { pan: Some(0.5), ..Track::stereo(0, 1) }));
    assert!((l - 0.15).abs() < 0.002 && (r - 0.2).abs() < 0.002, "{l} {r}");
    // Swapped channels swap the sides.
    let b = mix(Track::stereo(1, 0));
    assert!(a.chunks_exact(2).zip(b.chunks_exact(2)).all(|(x, y)| x[0] == y[1] && x[1] == y[0]));
}

#[test]
fn a_stereo_track_heard_as_mono_is_the_average_in_the_centre() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("lr.wav");
    write_float(&f, 48_000, 2, 100, |_, c| if c == 0 { 0.6 } else { 0.2 });
    let mix = |tracks: Vec<Track>| {
        let opts = ProcessOptions { mixer: Some(Mixer { tracks, mono: false }), ..Default::default() };
        read_float(&run(std::slice::from_ref(&f), &opts, dir.path())[0].output).1
    };
    let v = mix(vec![Track { mono: true, pan: None, ..Track::stereo(0, 1) }]);
    // (0.6 + 0.2) / 2 = 0.4, centred at -3 dB each side.
    let want = 0.4 * std::f32::consts::FRAC_1_SQRT_2;
    assert!((v[0] - want).abs() < 1e-6 && (v[1] - want).abs() < 1e-6, "{} {}", v[0], v[1]);
    // Panned hard left, all of it on the left.
    let v = mix(vec![Track { mono: true, pan: Some(-1.0), ..Track::stereo(0, 1) }]);
    assert!((v[0] - 0.4).abs() < 1e-6 && v[1] == 0.0, "{} {}", v[0], v[1]);
    // Mono tracks made mono sit in the centre when not panned.
    let v = mix(vec![Track { mono: true, ..Track::new(0) }, Track { mono: true, ..Track::new(1) }]);
    assert!((v[0] - 0.8 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6 && (v[0] - v[1]).abs() < 1e-7);
}

#[test]
fn a_track_channel_past_the_input_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("st.wav");
    stereo_test_file(&f);
    let opts =
        ProcessOptions { mixer: Some(Mixer { tracks: vec![Track::stereo(0, 2)], mono: false }), ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let e = effects::process(&[f], &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(())).unwrap_err();
    assert!(e.to_string().contains("channel 3"), "{e}");
}

#[test]
fn grouped_tracks_take_the_groups_plugins() {
    let info = |id: &str| taper_core::plugins::PluginInfo {
        format: taper_core::plugins::Format::Clap,
        path: PathBuf::new(),
        id: id.into(),
        name: id.into(),
        vendor: String::new(),
        category: String::new(),
    };
    let slot = |id: &str| taper_core::plugins::PluginSlot::new(info(id));
    let groups = vec![effects::FxGroup { name: "Omnis".into(), plugins: vec![slot("comp")], fx_bypass: true }];
    let own = Track { plugins: vec![slot("eq")], ..Track::new(0) };
    let grouped = Track { group: Some(0), ..own.clone() };
    let lost = Track { group: Some(7), ..own.clone() };
    let out = effects::with_groups(&[own.clone(), grouped, lost], &groups);
    assert_eq!(out[0], own);
    assert_eq!(out[1].plugins[0].plugin.id, "comp");
    assert!(out[1].fx_bypass);
    // A group that doesn't exist leaves the track's own.
    assert_eq!(out[2].plugins[0].plugin.id, "eq");
}
