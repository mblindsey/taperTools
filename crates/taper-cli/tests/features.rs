//! End-to-end feature tests: whole taper workflows run through the real
//! `taper` program on recordings generated on the fly (see `support`).
//! CI runs them on Linux, macOS and Windows. Each checks that audio comes
//! out bit for bit as it went in, wherever the feature promises that.

mod support;

use std::fs;

use support::*;

/// A field recording (24-bit/48 kHz Broadcast WAV) becomes a FLAC release:
/// split into songs, encoded with checksums, tested, verified, tagged, and
/// put back together again without a sample changed.
#[test]
fn field_recording_to_flac_release() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let shape = Shape::new(48000, 2, 24);
    let pcm = recording(
        &d.join("STAPE01.WAV"),
        shape,
        &[Part::Music(48000 * 3), Part::Crowd(48000), Part::Music(48000 * 2), Part::Silence(4800)],
        1,
        true,
    );

    // What the recorder wrote is read back.
    let out = ok(&["info", "STAPE01.WAV"], d);
    assert!(out.contains("TAPERTOOLS-TEST") && out.contains("2024-05-04"), "{out}");

    // Split at a sample-exact point and a time.
    fs::create_dir(d.join("songs")).unwrap();
    let out = ok(&["split", "STAPE01.WAV", "--at", "0:03.500", "0:05.250", "-d", "songs", "-f", "wav"], d);
    let parts = files_with_ext(&d.join("songs"), "wav");
    assert_eq!(parts.len(), 3, "{out}");
    let joined: Vec<u8> = parts.iter().flat_map(|p| wav_pcm(p)).collect();
    assert!(joined == pcm, "the split tracks don't add up to the recording");
    // 3.5 s at 48 kHz, 24-bit stereo.
    assert_eq!(wav_pcm(&parts[0]).len(), 168_000 * shape.block_align());

    ok(&["encode", "-d", "flac", "--ffp", "--md5", "songs"], d);
    let out = ok(&["test", "flac"], d);
    assert!(out.contains("All files passed"), "{out}");
    let out = ok(&["checksum", "verify", "flac/flac.ffp", "flac/flac.md5"], d);
    assert!(out.contains("3 OK, 0 problem(s)"), "{out}");

    // Tag them, which must not touch the audio (the .ffp still verifies).
    fs::write(d.join("titles.txt"), "Opener\nJam >\nCloser\n").unwrap();
    let flacs: Vec<String> =
        files_with_ext(&d.join("flac"), "flac").iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let mut args = vec!["tags", "set"];
    args.extend(flacs.iter().map(String::as_str));
    args.extend(["--artist", "Test Band", "--date", "2024-05-04", "--titles", "titles.txt", "--number"]);
    ok(&args, d);
    let out = ok(&["tags", "show", &flacs[1]], d);
    assert!(out.contains("Jam") && out.contains("Test Band") && out.contains("2/3"), "{out}");
    let out = ok(&["checksum", "verify", "flac/flac.ffp"], d);
    assert!(out.contains("3 OK"), "{out}");

    // Joined again, the FLACs are the original recording, sample for sample.
    let mut args = vec!["join", "-o", "whole.wav", "-f", "wav"];
    args.extend(flacs.iter().map(String::as_str));
    ok(&args, d);
    assert!(wav_pcm(&d.join("whole.wav")) == pcm, "joined FLACs differ from the recording");
    let out = ok(&["cmp", "whole.wav", "STAPE01.WAV"], d);
    assert!(out.to_lowercase().contains("identical") || out.to_lowercase().contains("match"), "{out}");
}

/// Every lossless format round-trips through `convert` and back for the
/// sample formats tapers actually meet, and `test` passes on each.
#[test]
fn every_lossless_format_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // (shape, formats that can hold it)
    let all = ["flac", "wv", "ape", "shn", "tta", "alac", "aiff", "wav", "w64", "au", "caf"];
    let hires = ["flac", "wv", "ape", "tta", "alac", "aiff", "wav", "w64", "au", "caf"];
    let cases: [(Shape, &[&str]); 5] = [
        (Shape::CD, &all),
        (Shape::new(48000, 2, 24), &hires),
        (Shape::new(96000, 2, 24), &hires),
        (Shape::new(48000, 1, 16), &all),
        (Shape::new(192000, 2, 32), &["flac", "wv", "alac", "aiff", "wav", "w64", "au", "caf"]),
    ];
    for (shape, formats) in cases {
        let name = format!("src-{}-{}-{}", shape.rate, shape.channels, shape.bits);
        let src = d.join(format!("{name}.wav"));
        let pcm = recording(&src, shape, &[Part::Music(shape.rate / 2 + 37)], shape.rate, false);
        for f in formats {
            let out_dir = d.join(format!("{name}-{f}"));
            ok(&["convert", "-f", f, "-d", &out_dir.to_string_lossy(), &src.to_string_lossy()], d);
            let ext = if *f == "alac" { "m4a" } else { f };
            let encoded = out_dir.join(format!("{name}.{ext}"));
            let out = ok(&["test", &encoded.to_string_lossy()], d);
            assert!(out.contains("All files passed") || out.contains("OK"), "{f} {shape:?}: {out}");
            let back = d.join(format!("{name}-{f}-back"));
            ok(&["decode", "-d", &back.to_string_lossy(), &encoded.to_string_lossy()], d);
            let decoded = wav_pcm(&back.join(format!("{name}.wav")));
            assert!(decoded == pcm, "{f} {shape:?} did not round-trip");
        }
    }
}

/// CD-quality tracks that don't end on CD sector boundaries are found,
/// fixed, joined and split again by the cue sheet, and every sample is
/// still there.
#[test]
fn cd_sector_boundaries_fix_join_and_cue_split() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut all = Vec::new();
    // 588 frames are one CD sector; these lengths are not multiples of it.
    for (i, frames) in [44100 * 2 + 100, 44100 + 7, 44100 * 3 + 300].into_iter().enumerate() {
        all.extend(recording(
            &d.join(format!("t{:02}.wav", i + 1)),
            Shape::CD,
            &[Part::Music(frames)],
            i as u32,
            false,
        ));
    }
    let (good, out) = taper(&["len", "t01.wav", "t02.wav", "t03.wav"], d);
    assert!(good && out.contains("-bs"), "len should mark the SBEs:\n{out}");
    let (good, out) = taper(&["fix", "--check", "."], d);
    assert!(!good && out.contains("SBE"), "{out}");

    ok(&["fix", "-d", "fixed", "t01.wav", "t02.wav", "t03.wav"], d);
    let (good, out) = taper(&["fix", "--check", "fixed"], d);
    assert!(good, "fixed tracks still have SBEs:\n{out}");
    let fixed: Vec<u8> = files_with_ext(&d.join("fixed"), "wav").iter().flat_map(|p| wav_pcm(p)).collect();
    // Fixing moves the breaks; the audio is the same, padded at the very end.
    assert_eq!(&fixed[..all.len()], &all[..]);
    assert!(fixed[all.len()..].iter().all(|&b| b == 0));
    assert_eq!(fixed.len() % 2352, 0);

    // A cue sheet for the joined disc splits it back into the same tracks.
    ok(&["cue", "-o", "disc.cue", "--name", "disc.wav", "fixed/t01.wav", "fixed/t02.wav", "fixed/t03.wav"], d);
    ok(&["join", "-o", "disc.wav", "fixed/t01.wav", "fixed/t02.wav", "fixed/t03.wav"], d);
    fs::create_dir(d.join("again")).unwrap();
    ok(&["split", "disc.wav", "--cue", "disc.cue", "-d", "again", "-f", "wav"], d);
    let again = files_with_ext(&d.join("again"), "wav");
    let fixed_files = files_with_ext(&d.join("fixed"), "wav");
    assert_eq!(again.len(), fixed_files.len());
    for (a, f) in again.iter().zip(&fixed_files) {
        assert!(wav_pcm(a) == wav_pcm(f), "{} differs from {}", a.display(), f.display());
    }

    // Pad and trim: a sector-aligned trim of padded silence gives back the track.
    recording(
        &d.join("quiet.wav"),
        Shape::CD,
        &[Part::Silence(588 * 3), Part::Music(588 * 10), Part::Silence(588 * 2)],
        9,
        false,
    );
    ok(&["trim", "--sector-aligned", "quiet.wav"], d);
    assert_eq!(wav_pcm(&d.join("quiet-trimmed.wav")).len(), 588 * 10 * 4);
}

/// Shorten files, the original trading format, with and without seek
/// tables, converted on to FLAC.
#[test]
fn shorten_with_seek_tables_to_flac() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let pcm = recording(&d.join("gd1977-05-08d1t01.wav"), Shape::CD, &[Part::Music(44100 * 4)], 77, false);
    ok(&["convert", "-f", "shn", "gd1977-05-08d1t01.wav", "-d", "shn"], d);
    ok(&["checksum", "create", "-t", "st5", "shn"], d);
    let out = ok(&["skt", "check", "shn/gd1977-05-08d1t01.shn"], d);
    assert!(!out.to_lowercase().contains("mismatch"), "{out}");
    // Old shows often have a separate .skt file instead.
    ok(&["skt", "remove", "shn/gd1977-05-08d1t01.shn"], d);
    ok(&["skt", "add", "--skt", "shn/gd1977-05-08d1t01.shn"], d);
    assert!(d.join("shn/gd1977-05-08d1t01.skt").exists() || d.join("shn/gd1977-05-08d1t01.shn.skt").exists());
    ok(&["skt", "check", "shn/gd1977-05-08d1t01.shn"], d);
    let out = ok(&["checksum", "verify", "shn"], d);
    assert!(out.contains("1 OK"), "{out}");

    ok(&["convert", "-f", "flac", "-d", "flac", "--ffp", "shn/gd1977-05-08d1t01.shn"], d);
    ok(&["decode", "-d", "back", "flac/gd1977-05-08d1t01.flac"], d);
    assert!(wav_pcm(&d.join("back/gd1977-05-08d1t01.wav")) == pcm);
}

/// Ripping a live CD-R, bit for bit, with the demo drive standing in for a
/// real one (a folder of WAV files played as a disc).
#[test]
fn rip_a_cdr_bit_for_bit() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let disc = d.join("disc");
    fs::create_dir(&disc).unwrap();
    let mut tracks = Vec::new();
    for (i, sectors) in [150u32, 220, 97].into_iter().enumerate() {
        tracks.push(recording(
            &disc.join(format!("{:02}.wav", i + 1)),
            Shape::CD,
            &[Part::Music(sectors * 588)],
            100 + i as u32,
            false,
        ));
    }
    fs::write(disc.join("disc.cue"), "PERFORMER \"Test Band\"\nTITLE \"Made-up Hall 2024\"\nMEDIUM CD-R\n").unwrap();
    let env = [("TAPERTOOLS_DEMO_DRIVE", disc.as_path())];

    let (good, out) = taper_with(&["rip", "--list"], d, &env);
    assert!(good && out.contains("demo"), "{out}");
    let (good, out) = taper_with(&["rip", "--drive", "demo:", "-d", "wav", "-f", "wav"], d, &env);
    assert!(good && out.contains("without problems"), "{out}");
    let ripped = files_with_ext(&only_subdir(&d.join("wav")), "wav");
    assert_eq!(ripped.len(), 3, "{out}");
    for (r, t) in ripped.iter().zip(&tracks) {
        assert!(wav_pcm(r) == *t, "{} differs from the disc", r.display());
    }

    // The FLAC rip comes with a log, a cue sheet and an .ffp that verifies.
    let (good, out) = taper_with(&["rip", "--drive", "demo:", "-d", "flac"], d, &env);
    assert!(good, "{out}");
    let folder = only_subdir(&d.join("flac"));
    assert_eq!(files_with_ext(&folder, "flac").len(), 3);
    assert_eq!(files_with_ext(&folder, "log").len(), 1);
    assert_eq!(files_with_ext(&folder, "cue").len(), 1);
    let ffp = files_with_ext(&folder, "ffp");
    let out = ok(&["checksum", "verify", &ffp[0].to_string_lossy()], d);
    assert!(out.contains("3 OK"), "{out}");
    let log = fs::read_to_string(&files_with_ext(&folder, "log")[0]).unwrap();
    assert!(log.contains("Test Band") || log.contains("Made-up Hall"), "CD-Text is missing from the log:\n{log}");
    assert!(log.contains("Peak level:") && log.contains("Track quality:    100.0 %"), "{log}");

    // As a disc image: one file holding the whole disc, and a cue sheet
    // that splits it back into the same tracks.
    let (good, out) = taper_with(&["rip", "--drive", "demo:", "--image", "-d", "image", "-f", "wav"], d, &env);
    assert!(good, "{out}");
    let folder = only_subdir(&d.join("image"));
    let image = files_with_ext(&folder, "wav");
    assert_eq!(image.len(), 1, "{out}");
    assert!(wav_pcm(&image[0]) == tracks.concat(), "the image differs from the disc");
    let cue = &files_with_ext(&folder, "cue")[0];
    ok(&["split", &image[0].to_string_lossy(), "--cue", &cue.to_string_lossy(), "-d", "split", "-f", "wav"], d);
    let split = files_with_ext(&d.join("split"), "wav");
    assert_eq!(split.len(), 3);
    for (r, t) in split.iter().zip(&tracks) {
        assert!(wav_pcm(r) == *t, "{} differs from the disc", r.display());
    }
}

/// Burning a show from its cue sheet, with hidden audio before track 1 and
/// a gap, through the demo burner (which writes the disc as a folder the
/// demo drive reads): the burn verifies, a wrong write offset is caught and
/// the right one suggested, and ripping the disc gives back the audio.
#[test]
fn burn_a_cue_sheet_and_verify() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // a.wav: 2 s hidden audio, track 1, then track 2's 2 s gap; b.wav: track 2.
    let a = recording(&d.join("a.wav"), Shape::CD, &[Part::Music(588 * 75 * 10)], 41, false);
    let b = recording(&d.join("b.wav"), Shape::CD, &[Part::Music(588 * 75 * 5)], 42, false);
    fs::write(
        d.join("show.cue"),
        "PERFORMER \"Test Band\"\nTITLE \"Made-up Hall 2024\"\nFILE \"a.wav\" WAVE\n  TRACK 01 AUDIO\n    \
         TITLE \"One\"\n    INDEX 00 00:00:00\n    INDEX 01 00:02:00\n  TRACK 02 AUDIO\n    TITLE \"Two\"\n    \
         INDEX 00 00:08:00\nFILE \"b.wav\" WAVE\n    INDEX 01 00:00:00\n",
    )
    .unwrap();
    let disc = d.join("disc");
    fs::create_dir(&disc).unwrap();
    let env = [("TAPERTOOLS_DEMO_BURNER", disc.as_path()), ("TAPERTOOLS_DEMO_DRIVE", disc.as_path())];

    let (good, out) = taper_with(&["burn", "--dry-run", "show.cue"], d, &env);
    assert!(good && out.contains("hidden") && out.contains("0:02.00"), "{out}");
    let (good, out) = taper_with(&["burn", "--list"], d, &env);
    assert!(good && out.contains("demo-burner:"), "{out}");

    // A write offset the burner doesn't have shows up as a shift, but with
    // no read offset set for the reading drive it could be that, so no
    // write offset is suggested.
    let (good, out) = taper_with(&["burn", "--drive", "demo-burner:", "show.cue", "--write-offset", "12"], d, &env);
    assert!(!good && out.contains("read offset isn't set") && !out.contains("--write-offset 0"), "{out}");

    let (good, out) = taper_with(
        &["burn", "--drive", "demo-burner:", "show.cue", "--write-offset", "0", "--log", "burn.log"],
        d,
        &env,
    );
    assert!(good && out.contains("Burn finished without problems"), "{out}");
    assert!(out.contains("Test Band - Made-up Hall 2024"), "CD-Text is missing:\n{out}");
    assert!(fs::read_to_string(d.join("burn.log")).unwrap().contains("Log checksum"));
    let cue = fs::read_to_string(disc.join("disc.cue")).unwrap();
    assert!(cue.contains("TITLE \"Two\""), "{cue}");

    // What a ripper reads off the disc is the show: hidden audio, track 1
    // and the gap, then track 2.
    let (good, out) = taper_with(&["rip", "--drive", "demo:", "--offset", "0", "-d", "wav", "-f", "wav"], d, &env);
    assert!(good, "{out}");
    let mut ripped = Vec::new();
    for f in files_with_ext(&only_subdir(&d.join("wav")), "wav") {
        ripped.extend(wav_pcm(&f));
    }
    let mut show = a.clone();
    show.extend(&b);
    assert!(ripped == show, "the ripped disc differs from the show");

    // With the read offset set, the shift is the burner's, and the check
    // suggests the write offset that undoes it. A real burner reads back as
    // the same drive the rip above saved the offset for; the demo burner
    // reads back under its own name, so save its offset as a rip would.
    let store = d.join(".taper-config").join("profiles.toml");
    let text = fs::read_to_string(&store).unwrap();
    assert!(text.contains("[drive_offsets]\n"), "{text}");
    let text = text.replace("[drive_offsets]\n", "[drive_offsets]\n\"TaperTools demo burner\" = 0\n");
    fs::write(&store, text).unwrap();
    let (good, out) = taper_with(&["burn", "--drive", "demo-burner:", "show.cue", "--write-offset", "12"], d, &env);
    assert!(!good && out.contains("--write-offset 0"), "{out}");
}

/// An audio CD image (BIN/CUE) stands in for a disc: its tracks come out
/// exactly as they are in the image.
#[test]
fn import_audio_cd_image() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let t1 = pcm(Shape::CD, &[Part::Music(588 * 75 * 2)], 5);
    let t2 = pcm(Shape::CD, &[Part::Music(588 * 75 * 3 + 588 * 10)], 6);
    let mut bin = t1.clone();
    bin.extend(&t2);
    fs::write(d.join("show.bin"), &bin).unwrap();
    fs::write(
        d.join("show.cue"),
        "FILE \"show.bin\" BINARY\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 01 00:02:00\n",
    )
    .unwrap();
    ok(&["import", "show.cue", "--to", "out", "-f", "wav"], d);
    let tracks = files_with_ext(&only_subdir(&d.join("out")), "wav");
    assert_eq!(tracks.len(), 2);
    assert!(wav_pcm(&tracks[0]) == t1 && wav_pcm(&tracks[1]) == t2, "image tracks differ");

    ok(&["import", "show.cue", "--to", "flac"], d);
    let flacs = files_with_ext(&only_subdir(&d.join("flac")), "flac");
    assert_eq!(flacs.len(), 2);
    ok(&["test", &flacs[0].to_string_lossy(), &flacs[1].to_string_lossy()], d);
}

/// Copying a show off a data disc: the disc is a folder laid out the way a
/// CD-R of FLACs reads back on a computer that shows its ISO 9660 names
/// (upper case, 8.3, `;1` version suffixes). The copy gets the names back
/// from the .ffp, verifies, and a damaged file is caught.
#[test]
fn import_show_from_data_disc() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // Make the show the way a trader did.
    let show = d.join("tb2024-05-04");
    fs::create_dir(&show).unwrap();
    for i in 1..=3 {
        recording(&show.join(format!("tb2024-05-04d1t0{i}.wav")), Shape::CD, &[Part::Music(44100 + i * 588)], i, false);
    }
    ok(&["encode", "--ffp", "--md5", "tb2024-05-04"], d);
    fs::write(show.join("tb2024-05-04.txt"), "Test Band\n2024-05-04\nMade-up Hall\n").unwrap();

    // Burn it: what the disc shows is 8.3 names.
    let disc = d.join("TB20240504");
    fs::create_dir(&disc).unwrap();
    for i in 1..=3 {
        fs::copy(show.join(format!("tb2024-05-04d1t0{i}.flac")), disc.join(format!("TB2024_{i}.FLA;1"))).unwrap();
    }
    fs::copy(show.join("tb2024-05-04.ffp"), disc.join("TB202405.FFP;1")).unwrap();
    fs::copy(show.join("tb2024-05-04.md5"), disc.join("TB202405.MD5;1")).unwrap();
    fs::copy(show.join("tb2024-05-04.txt"), disc.join("TB202405.TXT;1")).unwrap();
    fs::write(disc.join(".DS_Store"), b"clutter").unwrap();

    let out = ok(&["import", "TB20240504", "--list"], d);
    assert!(out.contains("TB20240504"), "{out}");
    let out = ok(&["import", "TB20240504", "--to", "copied"], d);
    let copy = only_subdir(&d.join("copied"));
    for i in 1..=3 {
        assert!(copy.join(format!("tb2024-05-04d1t0{i}.flac")).exists(), "names not restored:\n{out}");
    }
    assert!(!copy.join(".DS_Store").exists());
    let ffp = files_with_ext(&copy, "ffp");
    let out = ok(&["checksum", "verify", &ffp[0].to_string_lossy()], d);
    assert!(out.contains("3 OK"), "{out}");

    // A file that went bad on the disc is reported, and the import fails.
    let bad = disc.join("TB2024_2.FLA;1");
    let mut b = fs::read(&bad).unwrap();
    let n = b.len();
    b[n / 2] ^= 0xFF;
    fs::write(&bad, b).unwrap();
    let (good, out) = taper(&["import", "TB20240504", "--to", "again"], d);
    assert!(!good, "a damaged copy should fail the import:\n{out}");
    assert!(out.contains("MISMATCH") || out.to_lowercase().contains("mismatch"), "{out}");
}

/// Resampling, dither, de-emphasis and processing give outputs of the
/// right shape and length, from a 24/96 master down to CD.
#[test]
fn master_to_cd_quality() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    recording(&d.join("master.wav"), Shape::new(96000, 2, 24), &[Part::Music(96000 * 2)], 3, true);
    ok(&["resample", "-r", "44100", "-b", "16", "master.wav"], d);
    let cd = wav_pcm(&d.join("master-resampled.wav"));
    assert_eq!(cd.len(), 44100 * 2 * 4, "2 s at 44.1 kHz");
    let out = ok(&["len", "master-resampled.wav"], d);
    assert!(out.contains("0:02.00"), "{out}");

    let out = ok(&["process", "--fade-in", "0.5", "--fade-out", "0.5", "--normalize", "peak:-1", "master.wav"], d);
    assert!(out.contains("faded in"), "{out}");
    let p = wav_pcm(&d.join("master-processed.wav"));
    assert_eq!(p.len(), 96000 * 2 * 6);
    // The fade starts from silence.
    assert!(p[..6].iter().all(|&b| b == 0), "the fade in doesn't start at silence");

    ok(&["deemph", "master-resampled.wav"], d);
    assert_eq!(wav_pcm(&d.join("master-resampled-deemph.wav")).len(), cd.len());

    // Listening copies are written (taper only writes these; the
    // reference-tool tests decode them with ffmpeg to check their length).
    for (f, magic) in [("mp3", &b"ID3"[..]), ("ogg", b"OggS"), ("opus", b"OggS")] {
        ok(&["convert", "-f", f, "-d", f, "master-resampled.wav"], d);
        let b = fs::read(d.join(format!("{f}/master-resampled.{f}"))).unwrap();
        assert!(b.starts_with(magic) || (f == "mp3" && b[0] == 0xFF), "{f} doesn't look like {f}");
        assert!(b.len() > 4000, "{f} is too small: {} bytes", b.len());
    }
}

/// Render, the app's last step, from the command line: a recording split
/// into tagged, checksummed tracks with an info file, then verified.
#[test]
fn render_a_show() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let pcm = recording(
        &d.join("ZOOM0001.WAV"),
        Shape::new(48000, 2, 24),
        &[Part::Crowd(48000), Part::Music(48000 * 2), Part::Crowd(24000), Part::Music(48000 * 2), Part::Crowd(48000)],
        11,
        true,
    );
    fs::write(d.join("songs.txt"), "First Song\nSecond Song\n").unwrap();
    let out = ok(
        &[
            "render",
            "ZOOM0001.WAV",
            "--at",
            "0:03.250",
            "--titles",
            "songs.txt",
            "--artist",
            "Test Band",
            "--date",
            "2024-05-04",
            "--venue",
            "Made-up Hall",
            "-d",
            "release",
            "--md5",
        ],
        d,
    );
    let flacs = files_with_ext(&d.join("release"), "flac");
    assert_eq!(flacs.len(), 2, "{out}");
    let out = ok(&["tags", "show", &flacs[1].to_string_lossy()], d);
    assert!(out.contains("Second Song") && out.contains("Test Band"), "{out}");
    let ffp = files_with_ext(&d.join("release"), "ffp");
    let out = ok(&["checksum", "verify", &ffp[0].to_string_lossy()], d);
    assert!(out.contains("2 OK"), "{out}");
    assert_eq!(files_with_ext(&d.join("release"), "md5").len(), 1, "no .md5 with --md5");
    assert_eq!(files_with_ext(&d.join("release"), "ttproj").len(), 1, "no project file");

    // Nothing was trimmed, so the tracks together are the recording.
    let mut args = vec!["join".to_string(), "-o".into(), "all.wav".into(), "-f".into(), "wav".into()];
    args.extend(flacs.iter().map(|p| p.to_string_lossy().into_owned()));
    ok(&args.iter().map(String::as_str).collect::<Vec<_>>(), d);
    assert!(wav_pcm(&d.join("all.wav")) == pcm, "rendered tracks differ from the recording");
}

/// Cleaning up an old transfer: a DC offset is measured and removed
/// (nothing else in the audio changes), and a click is filled in from the
/// audio around it, leaving the rest bit for bit.
#[test]
fn remove_dc_offset_and_repair_a_click() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // 24-bit stereo with +1000 steps of DC on the left channel.
    let shape = Shape::new(48000, 2, 24);
    let clean = pcm(shape, &[Part::Music(48000 * 2)], 77);
    let shifted: Vec<u8> = clean
        .chunks_exact(6)
        .flat_map(|f| {
            let l = i32::from_le_bytes([0, f[0], f[1], f[2]]) >> 8;
            let mut out = (l + 1000).to_le_bytes()[..3].to_vec();
            out.extend_from_slice(&f[3..6]);
            out
        })
        .collect();
    write_wav(&d.join("transfer.wav"), shape, &shifted, false);
    write_wav(&d.join("clean.wav"), shape, &clean, false);
    let left = |f: &str| -> f64 {
        let out = ok(&["dc", "--measure", f], d);
        out.split(": ").nth(1).and_then(|v| v.split(" %").next()).unwrap().trim().parse().unwrap()
    };
    // 1000 steps of 24-bit audio is 0.012 % of full scale.
    assert!((left("transfer.wav") - left("clean.wav") - 0.012).abs() < 0.0015);
    let out = ok(&["dc", "transfer.wav"], d);
    assert!(out.contains("removed +0.3"), "{out}");
    let removed = d.join("transfer-dc.wav");
    // The triangle-wave "music" isn't quite centred either, so compare the
    // change: every sample of a channel moved by the same whole number of
    // steps.
    let back = wav_pcm(&removed);
    let s24 = |b: &[u8]| i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
    for ch in [0, 3] {
        let diffs: std::collections::BTreeSet<i32> = back
            .chunks_exact(6)
            .zip(shifted.chunks_exact(6))
            .map(|(a, b)| s24(&a[ch..ch + 3]) - s24(&b[ch..ch + 3]))
            .collect();
        assert_eq!(diffs.len(), 1, "channel {}: {diffs:?}", ch / 3);
    }
    assert!(left(&removed.to_string_lossy()).abs() < 0.0005);

    // A click: 40 samples at full scale, 0.5 s in.
    let shape = Shape::CD;
    let music = pcm(shape, &[Part::Music(44100)], 5);
    let mut clicked = music.clone();
    let at = 22050 * 4;
    for b in clicked[at..at + 40 * 4].chunks_exact_mut(2) {
        b.copy_from_slice(&32000i16.to_le_bytes());
    }
    write_wav(&d.join("click.wav"), shape, &clicked, false);
    let out = ok(&["repair", "click.wav", "--at", "0:00.500+1"], d);
    assert!(out.contains("repaired 0:00.500 (1 ms)"), "{out}");
    let fixed = wav_pcm(&d.join("click-repaired.wav"));
    assert_eq!(fixed[..at], music[..at]);
    assert_eq!(fixed[at + 44 * 4..], music[at + 44 * 4..]);
    let worst = fixed[at..at + 44 * 4]
        .chunks_exact(2)
        .zip(music[at..at + 44 * 4].chunks_exact(2))
        .map(|(a, b)| (i16::from_le_bytes([a[0], a[1]]) as i32 - i16::from_le_bytes([b[0], b[1]]) as i32).abs())
        .max()
        .unwrap();
    assert!(worst < 3000, "the click is still there: off by {worst}");
}

/// DSD from each container converts to PCM that follows the signal the DSD
/// was made from, channel for channel and in time, and the DSD files can't
/// be opened for anything but conversion.
#[test]
fn dsd_converts_to_pcm_that_follows_the_signal() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let rate = 2_822_400;
    let samples = rate as u64 / 2 + 8 * 1001;
    let chans = dsd_bits(rate, 2, samples);
    write_dsf(&d.join("a.dsf"), rate, samples, &chans);
    write_dff(&d.join("a.dff"), rate, &chans);
    write_wsd(&d.join("a.wsd"), rate, &chans);
    for (ext, out_rate) in [("dsf", 88200u32), ("dff", 88200), ("wsd", 88200), ("dsf", 176400)] {
        let out = d.join(format!("{ext}{out_rate}"));
        let khz = if out_rate == 88200 { "88.2" } else { "176.4" };
        ok(&["convert", "-f", "wav", "--dsd-rate", khz, "-d", &out.to_string_lossy(), &format!("a.{ext}")], d);
        let wav = out.join("a.wav");
        let info = ok(&["info", &wav.to_string_lossy()], d);
        assert!(info.contains(&out_rate.to_string()) && info.contains("24"), "{info}");
        let pcm = wav_pcm(&wav);
        let per = (rate / out_rate) as u64;
        let frames = pcm.len() / 6;
        assert_eq!(frames as u64, samples / per, "{ext} at {out_rate}: length");
        let mut worst = 0f64;
        let mut sq = 0f64;
        let mut n = 0;
        // Away from the very ends, where the filters see the edge of the file.
        for f in 200..frames - 200 {
            for c in 0..2 {
                let b = &pcm[f * 6 + c * 3..f * 6 + c * 3 + 3];
                let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) as f64 / (1u64 << 31) as f64;
                let want = dsd_triangle(f as u64 * per, dsd_period(rate, c));
                let e = (v - want).abs();
                worst = worst.max(e);
                sq += e * e;
                n += 1;
            }
        }
        let rms_db = 10.0 * (sq / n as f64).log10();
        // The test's modulator is a simple second-order one, so its own
        // noise sets these limits (real recorders' are far quieter); more
        // of that noise is in the 60 kHz band at 176.4 kHz.
        let (max_worst, max_rms) = if out_rate == 88200 { (0.005, -63.0) } else { (0.03, -48.0) };
        assert!(worst < max_worst && rms_db < max_rms, "{ext} at {out_rate}: worst {worst}, rms {rms_db:.1} dB");
    }
    let (good, out) = taper(&["process", "--fade-in", "1", "-d", "p", "a.dsf"], d);
    assert!(!good && out.contains("convert it to PCM first"), "{out}");
    let len = ok(&["len", "a.dsf", "a.dff", "a.wsd"], d);
    assert!(len.contains("dsf") && len.contains("dff") && len.contains("wsd"), "{len}");
    ok(&["test", "a.dsf", "a.dff", "a.wsd"], d);
}

/// Lossy files are converted only to other lossy formats or to a WAV for
/// listening, which says what it came from in its name and inside, lines up
/// with the original, and is refused by everything but Convert (and by
/// Upload).
#[test]
fn lossy_files_convert_only_to_lossy_or_a_listening_wav() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let pcm = recording(&d.join("song.wav"), Shape::CD, &[Part::Music(44100 * 2 + 333)], 31, false);
    for f in ["mp3", "ogg", "opus"] {
        ok(&["convert", "-f", f, "song.wav"], d);
        // Never to FLAC or another lossless format.
        for to in ["flac", "aiff", "wv"] {
            let (good, out) = taper(&["convert", "-f", to, "-d", "no", &format!("song.{f}")], d);
            assert!(!good && out.contains("transcode"), "{f} to {to}: {out}");
        }
        // To another lossy format: fine.
        let other = if f == "mp3" { "opus" } else { "mp3" };
        ok(&["convert", "-f", other, "-d", &format!("from-{f}"), &format!("song.{f}")], d);
        // To a listening WAV, named for its source.
        ok(&["convert", "-f", "wav", &format!("song.{f}")], d);
        let wav = d.join(format!("song.from-{f}.wav"));
        assert!(wav.exists(), "no {}", wav.display());
        let back = wav_pcm(&wav);
        if f == "opus" {
            // Opus runs at 48 kHz.
            assert_eq!(back.len() / 4, ((44100 * 2 + 333) * 48000usize).div_ceil(44100), "opus: length");
        } else {
            // Same length, and lined up with the original: the decoded
            // copy is close to it sample for sample.
            assert_eq!(back.len(), pcm.len(), "{f}: length");
            let (mut sig, mut err) = (0f64, 0f64);
            for (a, b) in pcm.chunks_exact(2).zip(back.chunks_exact(2)) {
                let (a, b) = (i16::from_le_bytes([a[0], a[1]]) as f64, i16::from_le_bytes([b[0], b[1]]) as f64);
                sig += a * a;
                err += (a - b) * (a - b);
            }
            let snr = 10.0 * (sig / err).log10();
            assert!(snr > 20.0, "{f}: the listening copy is {snr:.1} dB from the original");
        }
        // Refused by everything else, and it stays lossy.
        let w = wav.to_string_lossy().to_string();
        let (good, out) = taper(&["process", "--gain", "1", "-d", "p", &w], d);
        assert!(!good && out.contains("listening only"), "{out}");
        let (good, out) = taper(&["convert", "-f", "flac", "-d", "no", &w], d);
        assert!(!good && out.contains("transcode"), "{out}");
        ok(&["convert", "-f", "mp3", "-d", &format!("again-{f}"), &w], d);
    }
}
