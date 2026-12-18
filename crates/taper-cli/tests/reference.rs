//! Parity with the reference programs tapers have trusted for decades:
//! `flac`/`metaflac`, `shntool`, `wavpack`/`wvunpack` and `ffmpeg`.
//!
//! Files taper writes must decode to the same samples in the reference
//! decoders, files the reference encoders write must decode the same in
//! taper, and taper's shntool-style commands (`len`, `fix`, `join`, `pad`,
//! `trim`, `hash`) must give byte-identical results to shntool's.
//!
//! A test whose program isn't installed is skipped, with a note, unless
//! `TAPERBENCH_REQUIRE_REFERENCE_TOOLS=1` is set: then it fails. CI installs
//! the programs on Linux and macOS and sets it there.

mod support;

use std::fs;
use std::path::Path;

use support::*;

/// Whether `prog` can be used; otherwise skips (or fails, on CI).
fn tool(prog: &str, arg: &str) -> bool {
    if have(prog, arg) {
        return true;
    }
    assert!(!require_reference_tools(), "{prog} is not installed, and TAPERBENCH_REQUIRE_REFERENCE_TOOLS=1");
    eprintln!("skipped: {prog} is not installed");
    false
}

/// Recordings in the shapes tapers use, CD audio among them.
fn shapes() -> [(Shape, &'static str); 3] {
    [(Shape::CD, "cd"), (Shape::new(48000, 2, 24), "r48"), (Shape::new(96000, 2, 24), "r96")]
}

#[test]
fn flac_reference_tools_agree() {
    if !tool("flac", "--version") || !tool("metaflac", "--version") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for (shape, name) in shapes() {
        let pcm = recording(&d.join(format!("{name}.wav")), shape, &[Part::Music(shape.rate + 99)], 7, true);
        // taper's FLAC in the reference decoder.
        ok(&["encode", "-d", "t", "--ffp", &format!("{name}.wav")], d);
        let flac = format!("t/{name}.flac");
        run("flac", &["-t", "-s", &flac], d);
        run("flac", &["-d", "-s", "-f", "-o", &format!("t/{name}-ref.wav"), &flac], d);
        assert!(wav_pcm(&d.join(format!("t/{name}-ref.wav"))) == pcm, "flac decodes taper's {name} differently");
        // The MD5 in taper's .ffp is the one metaflac reads.
        let md5 = run("metaflac", &["--show-md5sum", &flac], d);
        let ffp = fs::read_to_string(d.join("t/t.ffp")).unwrap();
        assert!(ffp.contains(&format!("{name}.flac:{}", md5.trim())), "{ffp}\nmetaflac: {md5}");

        // The reference encoder's FLAC in taper.
        run("flac", &["-s", "-f", "-8", "-o", &format!("{name}-ref.flac"), &format!("{name}.wav")], d);
        ok(&["test", &format!("{name}-ref.flac")], d);
        ok(&["decode", "-d", "back", &format!("{name}-ref.flac")], d);
        assert!(wav_pcm(&d.join(format!("back/{name}-ref.wav"))) == pcm, "taper decodes flac's {name} differently");
    }
}

#[test]
fn wavpack_reference_tools_agree() {
    if !tool("wavpack", "--version") || !tool("wvunpack", "--version") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for (shape, name) in shapes() {
        let pcm = recording(&d.join(format!("{name}.wav")), shape, &[Part::Music(shape.rate / 2 + 11)], 8, false);
        ok(&["convert", "-f", "wv", "-d", "t", &format!("{name}.wav")], d);
        run("wvunpack", &["-q", "-y", "-v", &format!("t/{name}.wv")], d);
        run("wvunpack", &["-q", "-y", &format!("t/{name}.wv"), "-o", &format!("t/{name}-ref.wav")], d);
        assert!(wav_pcm(&d.join(format!("t/{name}-ref.wav"))) == pcm, "wvunpack decodes taper's {name} differently");

        run("wavpack", &["-q", "-y", "-hh", &format!("{name}.wav"), "-o", &format!("{name}-ref.wv")], d);
        ok(&["test", &format!("{name}-ref.wv")], d);
        ok(&["decode", "-d", "back", &format!("{name}-ref.wv")], d);
        assert!(wav_pcm(&d.join(format!("back/{name}-ref.wav"))) == pcm, "taper decodes wavpack's {name} differently");
    }
}

/// Decodes `src` with ffmpeg to a WAV of `bits` and returns its PCM.
fn ffmpeg_pcm(src: &Path, bits: u16, d: &Path) -> Vec<u8> {
    let out = src.with_extension("ffmpeg.wav");
    let codec = format!("pcm_s{bits}le");
    run("ffmpeg", &["-v", "error", "-y", "-i", &src.to_string_lossy(), "-c:a", &codec, &out.to_string_lossy()], d);
    wav_pcm(&out)
}

/// The formats no separate reference program is installed for (Monkey's
/// Audio, TTA, ALAC, Shorten, Wave64, AU, CAF) decode the same in ffmpeg, and the listening
/// copies are the right length.
#[test]
fn ffmpeg_decodes_what_taper_writes() {
    if !tool("ffmpeg", "-version") || !tool("ffprobe", "-version") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for (shape, name) in shapes() {
        let pcm = recording(&d.join(format!("{name}.wav")), shape, &[Part::Music(shape.rate / 2 + 5)], 9, false);
        for (f, ext) in [
            ("flac", "flac"),
            ("ape", "ape"),
            ("tta", "tta"),
            ("alac", "m4a"),
            ("shn", "shn"),
            ("wv", "wv"),
            ("w64", "w64"),
            ("au", "au"),
            ("caf", "caf"),
        ] {
            if f == "shn" && shape.bits != 16 {
                continue;
            }
            ok(&["convert", "-f", f, "-d", f, &format!("{name}.wav")], d);
            let decoded = ffmpeg_pcm(&d.join(format!("{f}/{name}.{ext}")), shape.bits, d);
            assert!(decoded == pcm, "ffmpeg decodes taper's {f} ({name}) differently");
        }
    }
    // Listening copies: 2 seconds in, 2 seconds out (give or take encoder
    // padding the format records).
    recording(&d.join("song.wav"), Shape::CD, &[Part::Music(88200)], 10, false);
    for f in ["mp3", "ogg", "opus"] {
        ok(&["convert", "-f", f, "-d", f, "song.wav"], d);
        let secs = run(
            "ffprobe",
            &["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", &format!("{f}/song.{f}")],
            d,
        );
        let secs: f64 = secs.trim().parse().unwrap_or_else(|_| panic!("{f}: ffprobe said {secs:?}"));
        assert!((secs - 2.0).abs() < 0.06, "{f} is {secs} s long, not 2 s");
    }
}

/// taper reads the Wave64, AU and CAF files ffmpeg writes (CAF both as
/// PCM, in either byte order, and as Apple Lossless) sample for sample.
#[test]
fn taper_reads_what_ffmpeg_writes() {
    if !tool("ffmpeg", "-version") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for (shape, name) in shapes() {
        // A whole number of 8-byte units: ffmpeg's Wave64 writer counts the
        // padding after the audio as audio (its own reader then returns an
        // extra frame of silence), so an uneven length can't be compared.
        let pcm = recording(&d.join(format!("{name}.wav")), shape, &[Part::Music(shape.rate / 2)], 12, false);
        let b = shape.bits;
        for (out, codec) in [
            ("w64", format!("pcm_s{b}le")),
            ("au", format!("pcm_s{b}be")),
            ("caf", format!("pcm_s{b}be")),
            ("le.caf", format!("pcm_s{b}le")),
            ("alac.caf", "alac".to_string()),
        ] {
            if out == "alac.caf" && b == 32 {
                continue;
            }
            let file = format!("{name}.ff.{out}");
            run("ffmpeg", &["-v", "error", "-y", "-i", &format!("{name}.wav"), "-c:a", &codec, &file], d);
            ok(&["test", &file], d);
            let back_dir = format!("back-{out}");
            ok(&["decode", "-d", &back_dir, &file], d);
            let back = d.join(back_dir).join(Path::new(&file).with_extension("wav"));
            assert!(wav_pcm(&back) == pcm, "taper reads ffmpeg's {out} ({name}) differently");
        }
    }
}

/// ffmpeg reads the DSF, DSDIFF and WSD files the tests make as taper does:
/// each channel carries its own triangle wave, so a wrong bit order,
/// channel order or block layout in the test files (which taper's reader
/// is written against) would show here.
#[test]
fn ffmpeg_reads_the_dsd_test_files_as_taper_does() {
    if !tool("ffmpeg", "-version") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let rate = 2_822_400;
    let samples = rate as u64 / 4;
    let chans = dsd_bits(rate, 2, samples);
    write_dsf(&d.join("a.dsf"), rate, samples, &chans);
    write_dff(&d.join("a.dff"), rate, &chans);
    write_wsd(&d.join("a.wsd"), rate, &chans);
    for ext in ["dsf", "dff", "wsd"] {
        let ours = d.join(format!("taper-{ext}"));
        ok(&["convert", "-f", "wav", "-d", &ours.to_string_lossy(), &format!("a.{ext}")], d);
        let theirs = format!("ffmpeg-{ext}.wav");
        run(
            "ffmpeg",
            &["-v", "error", "-y", "-i", &format!("a.{ext}"), "-ar", "88200", "-c:a", "pcm_s24le", &theirs],
            d,
        );
        let (a, b) = (wav_pcm(&ours.join("a.wav")), wav_pcm(&d.join(&theirs)));
        // Correlate each channel of ffmpeg's with each of taper's: a
        // channel must match its own far better than the other.
        let ch = |pcm: &[u8], c: usize| -> Vec<f64> {
            pcm.chunks_exact(6).map(|f| i32::from_le_bytes([0, f[c * 3], f[c * 3 + 1], f[c * 3 + 2]]) as f64).collect()
        };
        let corr = |x: &[f64], y: &[f64]| {
            let n = x.len().min(y.len()) - 500;
            let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
            for i in 500..n {
                xy += x[i] * y[i];
                xx += x[i] * x[i];
                yy += y[i] * y[i];
            }
            xy / (xx * yy).sqrt()
        };
        for c in 0..2 {
            let same = corr(&ch(&a, c), &ch(&b, c));
            let other = corr(&ch(&a, c), &ch(&b, 1 - c));
            assert!(same > 0.99 && other < 0.5, "{ext} channel {c}: {same} with itself, {other} with the other");
        }
    }
}

/// taper decodes AAC (in an M4A, and raw ADTS) and MP3 that ffmpeg makes
/// to the same audio ffmpeg's own decoders give, lined up the same.
#[test]
fn taper_decodes_ffmpegs_lossy_files_as_ffmpeg_does() {
    if !tool("ffmpeg", "-version") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    recording(&d.join("song.wav"), Shape::CD, &[Part::Music(44100 * 2)], 41, false);
    for (file, codec) in [("song.m4a", "aac"), ("song.aac", "aac"), ("song.mp3", "libmp3lame")] {
        run("ffmpeg", &["-v", "error", "-y", "-i", "song.wav", "-c:a", codec, "-b:a", "192k", file], d);
        let out = format!("t-{file}");
        ok(&["convert", "-f", "wav", "-d", &out, file], d);
        let tag = if codec == "aac" { "aac" } else { "mp3" };
        let stem = Path::new(file).file_stem().unwrap().to_string_lossy().to_string();
        let ours = wav_pcm(&d.join(&out).join(format!("{stem}.from-{tag}.wav")));
        let theirs_file = format!("ff-{file}.wav");
        run("ffmpeg", &["-v", "error", "-y", "-i", file, "-c:a", "pcm_s16le", &theirs_file], d);
        let theirs = wav_pcm(&d.join(&theirs_file));
        let n = ours.len().min(theirs.len()) / 2;
        assert!(n > 44100 * 2 * 3 / 2, "{file}: too short ({n} samples)");
        let (mut sig, mut err) = (0f64, 0f64);
        for i in 0..n {
            let a = i16::from_le_bytes([ours[2 * i], ours[2 * i + 1]]) as f64;
            let b = i16::from_le_bytes([theirs[2 * i], theirs[2 * i + 1]]) as f64;
            sig += b * b;
            err += (a - b) * (a - b);
        }
        let snr = 10.0 * (sig / err.max(1.0)).log10();
        // Both dither to 16 bits differently, so not bit for bit.
        assert!(snr > 50.0, "{file}: taper's decode is {snr:.1} dB from ffmpeg's");
    }
}

/// CD tracks with sector-boundary errors, as shntool sees them.
fn cd_tracks(d: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for (i, frames) in [44100 * 2 + 100, 44100 + 7, 44100 + 588 * 5, 30000].into_iter().enumerate() {
        let name = format!("t{:02}.wav", i + 1);
        let parts = if i == 3 {
            vec![Part::Silence(5000), Part::Music(frames), Part::Silence(4000)]
        } else {
            vec![Part::Music(frames)]
        };
        recording(&d.join(&name), Shape::CD, &parts, 20 + i as u32, false);
        names.push(name);
    }
    names
}

#[test]
fn shntool_len_is_matched_exactly() {
    if !tool("shntool", "-v") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut names = cd_tracks(d);
    recording(&d.join("hires.wav"), Shape::new(96000, 2, 24), &[Part::Music(96000 * 3)], 1, false);
    recording(&d.join("short.wav"), Shape::CD, &[Part::Music(300)], 2, false);
    names.extend(["hires.wav".into(), "short.wav".into()]);
    // The same report line for line, for the whole set and for each file
    // alone (shntool prints a totals line even for one file).
    let mut sets: Vec<Vec<String>> = vec![names.clone()];
    sets.extend(names.iter().map(|n| vec![n.clone()]));
    // Lengths that sit right at the rounding points of m:ss.ff and
    // m:ss.nnn, in every shape, alone and added up in mixed sets.
    let mut sweep = Vec::new();
    for (i, (rate, ch, bits)) in
        [(44100, 2, 16), (48000, 2, 24), (96000, 2, 24), (48000, 1, 16), (44100, 2, 24), (88200, 2, 16)]
            .into_iter()
            .enumerate()
    {
        let shape = Shape::new(rate, ch, bits);
        for (j, frames) in
            [rate / 2000, rate / 1000 * 61 + rate / 2000, rate * 59 + rate - 1, 588 * 75 + 294, 588 * 75 + 295, 1]
                .into_iter()
                .enumerate()
        {
            let name = format!("s{i}{j}.wav");
            recording(&d.join(&name), shape, &[Part::Music(frames)], (i * 10 + j) as u32, false);
            sweep.push(name);
        }
    }
    sets.push(sweep.clone());
    sets.extend(sweep.chunks(4).map(<[String]>::to_vec));
    sets.extend(sweep.iter().map(|n| vec![n.clone()]));
    // FLAC files too (shntool reads them through the flac program).
    if have("flac", "--version") {
        ok(&["encode", "-d", "flac", "t01.wav"], d);
        sets.push(vec!["flac/t01.flac".into(), "t02.wav".into()]);
    }
    for set in &sets {
        let mut a = vec!["len"];
        a.extend(set.iter().map(String::as_str));
        let theirs = run("shntool", &a, d);
        let ours = ok(&a, d);
        assert_eq!(ours.trim_end(), theirs.trim_end(), "taper len differs from shntool len for {set:?}");
    }
}

#[test]
fn shntool_fix_join_pad_trim_are_byte_identical() {
    if !tool("shntool", "-v") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let names = cd_tracks(d);
    let args: Vec<&str> = names.iter().map(String::as_str).collect();

    // fix, every way shntool can: names are NAME-fixed.wav there, and -k
    // writes the first files too even when unchanged (taper's --all).
    for (mode, s_flags, t_flags) in [
        ("backward", &["-k"][..], &["--all"][..]),
        ("forward", &["-k", "-f"], &["--all", "--forward"]),
        ("nearest", &["-k", "-u"], &["--all", "--nearest"]),
        ("no-pad", &["-k", "-n"], &["--all", "--no-pad"]),
        ("skip-unchanged", &[], &[]),
    ] {
        let s_dir = format!("s-{mode}");
        let t_dir = format!("t-{mode}");
        fs::create_dir(d.join(&s_dir)).unwrap();
        let mut s = vec!["fix", "-O", "always", "-d", &s_dir];
        s.extend(s_flags);
        s.extend(&args);
        run("shntool", &s, d);
        let mut t = vec!["fix", "-d", &t_dir];
        t.extend(t_flags);
        t.extend(&args);
        ok(&t, d);
        let theirs = files_with_ext(&d.join(&s_dir), "wav");
        let ours = files_with_ext(&d.join(&t_dir), "wav");
        assert_eq!(theirs.len(), ours.len(), "fix ({mode}) wrote {theirs:?} vs {ours:?}");
        assert!(!theirs.is_empty());
        for f in theirs {
            let name = f.file_name().unwrap().to_string_lossy().replace("-fixed", "");
            assert_eq!(md5_file(&f), md5_file(&d.join(&t_dir).join(&name)), "fix ({mode}) {name}");
        }
    }

    // join
    let mut s = vec!["join", "-O", "always"];
    s.extend(&args);
    run("shntool", &s, d);
    let mut t = vec!["join", "-o", "taper-joined.wav"];
    t.extend(&args);
    ok(&t, d);
    assert_eq!(md5_file(&d.join("joined.wav")), md5_file(&d.join("taper-joined.wav")), "join");

    // pad (end, then start)
    fs::create_dir(d.join("sp")).unwrap();
    run("shntool", &["pad", "-O", "always", "-d", "sp", "t01.wav"], d);
    ok(&["pad", "-d", "tp", "t01.wav"], d);
    assert_eq!(md5_file(&d.join("sp/t01-padded.wav")), md5_file(&d.join("tp/t01-padded.wav")), "pad");
    fs::create_dir(d.join("spb")).unwrap();
    run("shntool", &["pad", "-O", "always", "-b", "-d", "spb", "t01.wav"], d);
    ok(&["pad", "--begin", "-d", "tpb", "t01.wav"], d);
    assert_eq!(md5_file(&d.join("spb/t01-padded.wav")), md5_file(&d.join("tpb/t01-padded.wav")), "pad -b");

    // trim: both ends, then each end alone.
    for (mode, s_flag, t_flag) in
        [("both", None, None), ("begin", Some("-b"), Some("--begin-only")), ("end", Some("-e"), Some("--end-only"))]
    {
        let (sd, td) = (format!("st-{mode}"), format!("tt-{mode}"));
        fs::create_dir(d.join(&sd)).unwrap();
        let mut s = vec!["trim", "-O", "always", "-d", &sd];
        s.extend(s_flag);
        s.push("t04.wav");
        run("shntool", &s, d);
        let mut t = vec!["trim", "-d", &td];
        t.extend(t_flag);
        t.push("t04.wav");
        ok(&t, d);
        assert_eq!(
            md5_file(&d.join(&sd).join("t04-trimmed.wav")),
            md5_file(&d.join(&td).join("t04-trimmed.wav")),
            "trim ({mode})"
        );
    }
}

/// `shntool hash` is the MD5 of the audio data alone: what taper's `.st5`
/// files hold, and how tapers compared WAV and SHN copies of a show.
#[test]
fn shntool_hash_matches_st5() {
    if !tool("shntool", "-v") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let names = cd_tracks(d);
    ok(&["checksum", "create", "-t", "st5", "-o", "set.st5", "."], d);
    let st5 = fs::read_to_string(d.join("set.st5")).unwrap();
    for n in &names {
        let h = run("shntool", &["hash", "-m", n], d);
        let sum = h.split_whitespace().next().unwrap();
        assert!(st5.contains(sum), "shntool hash {n} = {sum}, not in:\n{st5}");
        assert_eq!(sum, md5_bytes(&wav_pcm(&d.join(n))));
    }
}

/// shntool's split by cue sheet and taper's give the same tracks, byte for byte.
#[test]
fn shntool_split_by_cue_is_byte_identical() {
    if !tool("shntool", "-v") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    recording(&d.join("show.wav"), Shape::CD, &[Part::Music(44100 * 9 + 123)], 31, false);
    fs::write(
        d.join("show.cue"),
        "FILE \"show.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 01 00:03:20\n  TRACK 03 AUDIO\n    INDEX 01 00:06:51\n",
    )
    .unwrap();
    fs::create_dir(d.join("s")).unwrap();
    run("shntool", &["split", "-O", "always", "-f", "show.cue", "-d", "s", "-n", "%02d", "-t", "%n", "show.wav"], d);
    ok(&["split", "show.wav", "--cue", "show.cue", "-d", "t", "-n", "%n", "-f", "wav"], d);
    let theirs = files_with_ext(&d.join("s"), "wav");
    let ours = files_with_ext(&d.join("t"), "wav");
    assert_eq!(theirs.len(), 3, "{theirs:?}");
    assert_eq!(ours.len(), 3, "{ours:?}");
    for (s, t) in theirs.iter().zip(&ours) {
        assert_eq!(md5_file(s), md5_file(t), "{} vs {}", s.display(), t.display());
    }
}

/// Which of `freqs` is strongest in `samples`.
fn strongest(samples: &[f64], rate: f64, freqs: &[f64]) -> usize {
    let energy = |f: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for (k, &x) in samples.iter().enumerate() {
            let w = std::f64::consts::TAU * f * k as f64 / rate;
            re += x * w.cos();
            im += x * w.sin();
        }
        re * re + im * im
    };
    (0..freqs.len()).max_by(|&a, &b| energy(freqs[a]).total_cmp(&energy(freqs[b]))).unwrap()
}

/// Files with 3 or more channels keep each channel in its place in ffmpeg
/// (and so in the players built on it), and 8-bit Shorten decodes the same
/// there. ALAC and Vorbis store channels in their own orders (centre first
/// for ALAC; L C R for Vorbis), WavPack needs speaker positions for ffmpeg
/// to open a file, and 8-bit Shorten's running mean starts at 0x80.
#[test]
fn ffmpeg_agrees_on_multichannel_and_8_bit() {
    if !tool("ffmpeg", "-version") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for ch in 3u16..=8 {
        let shape = Shape::new(44100, ch, 16);
        let name = format!("c{ch}");
        let pcm = recording(&d.join(format!("{name}.wav")), shape, &[Part::Music(9000)], 20 + ch as u32, false);
        // taper's ALAC (and WavPack) in ffmpeg.
        ok(&["convert", "-f", "alac", "-d", "alac", &format!("{name}.wav")], d);
        let decoded = ffmpeg_pcm(&d.join(format!("alac/{name}.m4a")), 16, d);
        assert!(decoded == pcm, "ffmpeg reads taper's {ch}-channel ALAC in another channel order");
        ok(&["convert", "-f", "wv", "-d", "wv", &format!("{name}.wav")], d);
        let decoded = ffmpeg_pcm(&d.join(format!("wv/{name}.wv")), 16, d);
        assert!(decoded == pcm, "ffmpeg reads taper's {ch}-channel WavPack differently");
        // ffmpeg's ALAC in taper: the same channels as ffmpeg reads from it
        // (ffmpeg mixes some layouts down when it writes them).
        let file = format!("{name}.ff.m4a");
        run("ffmpeg", &["-v", "error", "-y", "-i", &format!("{name}.wav"), "-c:a", "alac", &file], d);
        let theirs = ffmpeg_pcm(&d.join(&file), 16, d);
        ok(&["decode", "-d", "back", &file], d);
        let back = d.join("back").join(Path::new(&file).with_extension("wav"));
        assert!(wav_pcm(&back) == theirs, "taper reads ffmpeg's {ch}-channel ALAC in another channel order");
    }

    // Vorbis is lossy: give each channel its own tone and check that each
    // comes back on its own channel. (In 6 channels the fourth is the LFE,
    // which the encoder low-passes, so 6 is left out.)
    let freqs = [300.0, 500.0, 700.0, 900.0, 1100.0, 1300.0, 1700.0, 1900.0];
    for ch in [3usize, 5, 7, 8] {
        let mut pcm = Vec::new();
        for i in 0..44100 {
            for f in &freqs[..ch] {
                let v = (std::f64::consts::TAU * f * i as f64 / 44100.0).sin() * 8000.0;
                pcm.extend_from_slice(&(v as i16).to_le_bytes());
            }
        }
        let name = format!("v{ch}");
        write_wav(&d.join(format!("{name}.wav")), Shape::new(44100, ch as u16, 16), &pcm, false);
        ok(&["convert", "-f", "ogg", "-d", "ogg", &format!("{name}.wav")], d);
        let decoded = ffmpeg_pcm(&d.join(format!("ogg/{name}.ogg")), 16, d);
        for c in 0..ch {
            let x: Vec<f64> = (4000..8000)
                .map(|k| {
                    let at = (k * ch + c) * 2;
                    i16::from_le_bytes([decoded[at], decoded[at + 1]]) as f64
                })
                .collect();
            assert_eq!(strongest(&x, 44100.0, &freqs[..ch]), c, "Vorbis, {ch} channels: channel {c} moved");
        }
    }

    // 8-bit Shorten (unsigned samples, as in WAV).
    for ch in [1u16, 2] {
        let shape = Shape::new(44100, ch, 8);
        let name = format!("u{ch}");
        let pcm = recording(&d.join(format!("{name}.wav")), shape, &[Part::Music(6000)], 40 + ch as u32, false);
        ok(&["convert", "-f", "shn", "-d", "shn", &format!("{name}.wav")], d);
        let out = d.join(format!("shn/{name}.ffmpeg.wav"));
        let shn = d.join(format!("shn/{name}.shn"));
        run(
            "ffmpeg",
            &["-v", "error", "-y", "-i", &shn.to_string_lossy(), "-c:a", "pcm_u8", &out.to_string_lossy()],
            d,
        );
        assert!(wav_pcm(&out) == pcm, "ffmpeg decodes taper's {ch}-channel 8-bit Shorten differently");
        ok(&["decode", "-d", "back8", &shn.to_string_lossy()], d);
        assert!(
            wav_pcm(&d.join(format!("back8/{name}.wav"))) == pcm,
            "taper decodes its own 8-bit Shorten differently"
        );
    }
}
