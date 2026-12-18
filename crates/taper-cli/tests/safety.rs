//! Regression tests for the independent code review of 0.1.28: each test
//! names the review's finding (TB-nn) it covers. They run the real `taper`
//! on generated recordings, and check what happens to the user's files,
//! not just the exit code.

mod support;

use std::path::Path;
use support::*;

/// Six seconds of CD audio.
fn six_seconds(path: &Path, seed: u32) -> Vec<u8> {
    recording(path, Shape::CD, &[Part::Music(6 * 44100)], seed, false)
}

/// TB-01: Split never writes over the file it splits, nor two tracks to
/// one file, even with --force; and nothing is written when it refuses.
#[test]
fn split_never_replaces_its_input_or_merges_tracks() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let src = d.join("01.wav");
    six_seconds(&src, 1);
    let before = md5_file(&src);
    let (good, out) = taper(&["split", "01.wav", "--at", "0:02", "0:04", "-n", "%n", "--force"], d);
    assert!(!good, "{out}");
    assert_eq!(md5_file(&src), before, "the master changed");
    assert!(!d.join("02.wav").exists() && !d.join("03.wav").exists(), "tracks were written: {out}");

    let (good, out) = taper(&["split", "01.wav", "--at", "0:02", "0:04", "-n", "Jam", "--force", "-d", "out"], d);
    assert!(!good, "{out}");
    assert!(!d.join("out").join("Jam.wav").exists(), "{out}");

    // Distinct names still split.
    ok(&["split", "01.wav", "--at", "0:02", "0:04", "-n", "t%n", "-d", "out"], d);
    assert_eq!(files_with_ext(&d.join("out"), "wav").len(), 3);
    assert_eq!(md5_file(&src), before);
}

/// TB-04: --delete-source keeps a source that isn't complete, and any
/// source while a checksum file asked for can't be written.
#[test]
fn delete_source_keeps_incomplete_sources_and_waits_for_checksums() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    // Cut to four seconds, the header still saying six.
    let cut = d.join("cut.wav");
    six_seconds(&cut, 2);
    let len = std::fs::metadata(&cut).unwrap().len();
    std::fs::OpenOptions::new().write(true).open(&cut).unwrap().set_len(len - 2 * 44100 * 4).unwrap();
    let (_, out) = taper(&["encode", "cut.wav", "--delete-source"], d);
    assert!(cut.exists(), "the truncated source was deleted: {out}");
    assert!(out.contains("kept"), "{out}");

    // A folder where the .ffp goes: the checksum fails, the source stays.
    std::fs::create_dir(d.join("in")).unwrap();
    let src = d.join("in").join("whole.wav");
    six_seconds(&src, 3);
    std::fs::create_dir(d.join("in").join("in.ffp")).unwrap();
    let (good, out) = taper(&["encode", "in/whole.wav", "--delete-source", "--ffp"], d);
    assert!(!good, "{out}");
    assert!(src.exists(), "deleted before the checksum file was written: {out}");

    // A complete transfer is deleted.
    let src = d.join("good.wav");
    six_seconds(&src, 4);
    let out = ok(&["encode", "good.wav", "--delete-source", "--ffp"], d);
    assert!(!src.exists(), "{out}");
    assert!(d.join("good.flac").exists());
}

/// TB-09: a second encode into a folder adds to its checksum files
/// instead of dropping the first batch.
#[test]
fn checksum_lists_keep_earlier_batches() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    six_seconds(&d.join("a.wav"), 5);
    six_seconds(&d.join("b.wav"), 6);
    ok(&["encode", "a.wav", "-d", "series", "--ffp", "--md5"], d);
    ok(&["encode", "b.wav", "-d", "series", "--ffp", "--md5"], d);
    for ext in ["ffp", "md5"] {
        let list = std::fs::read_to_string(d.join("series").join(format!("series.{ext}"))).unwrap();
        assert!(list.contains("a.flac") && list.contains("b.flac"), "{ext}: {list}");
    }
    ok(&["checksum", "verify", "series/series.md5"], d);
}

/// TB-19: a checksum file is never made where its names wouldn't lead
/// back to the files, and a damaged line is reported, not skipped.
#[test]
fn checksum_files_cover_every_line() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    std::fs::create_dir_all(d.join("show")).unwrap();
    std::fs::create_dir_all(d.join("lists")).unwrap();
    std::fs::write(d.join("show").join("t01.txt"), b"one").unwrap();
    std::fs::write(d.join("show").join("t02.txt"), b"two").unwrap();
    let (good, out) = taper(&["checksum", "create", "-t", "md5", "-o", "lists/x.md5", "show/t01.txt"], d);
    assert!(!good, "{out}");
    assert!(!d.join("lists").join("x.md5").exists());

    ok(&["checksum", "create", "-t", "md5", "-o", "show/show.md5", "show/t01.txt", "show/t02.txt"], d);
    let list = std::fs::read_to_string(d.join("show").join("show.md5")).unwrap();
    let mut lines: Vec<&str> = list.lines().collect();
    let cut = lines[1][..20].to_string();
    lines[1] = &cut;
    std::fs::write(d.join("show").join("show.md5"), lines.join("\n")).unwrap();
    let (good, out) = taper(&["checksum", "verify", "show/show.md5"], d);
    assert!(!good, "a damaged line passed: {out}");
    assert!(out.contains("line 2"), "{out}");
}

/// TB-02, TB-07, TB-10, TB-18: render and its project.
#[test]
fn render_asks_to_replace_each_time_and_keeps_to_its_own_files() {
    let tmp = tempfile::tempdir().unwrap();
    // One settings folder (so one install key) for every run: the same
    // computer's TaperBench throughout.
    let cfg = tmp.path().join("settings");
    let taper = |args: &[&str], cwd: &Path| taper_with(args, cwd, &[("TAPERBENCH_CONFIG_DIR", &cfg)]);
    let ok = |args: &[&str], cwd: &Path| {
        let (good, out) = taper(args, cwd);
        assert!(good, "taper {} failed:\n{out}", args.join(" "));
        out
    };
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(b.join("show")).unwrap();
    recording(&a.join("master.wav"), Shape::CD, &[Part::Music(3 * 44100)], 7, false);
    ok(&["render", "master.wav", "-d", "show", "-f", "wav", "-n", "xt{track}", "--force", "--no-info"], &a);
    let project = files_with_ext(&a.join("show"), "ttproj").pop().expect("a project");

    // TB-02: rendering that project again from elsewhere, without --force,
    // doesn't replace another show's file there (nor in its own folder).
    let other = b.join("show").join("xt01.wav");
    recording(&other, Shape::CD, &[Part::Music(44100)], 8, false);
    let before = md5_file(&other);
    let (good, out) = taper(&["render", project.to_str().unwrap(), "-d", "show"], &b);
    assert!(!good, "{out}");
    assert_eq!(md5_file(&other), before, "replaced without --force");
    let (good, out) = taper(&["render", project.to_str().unwrap()], &b);
    assert!(!good, "replaced its own tracks without --force: {out}");
    ok(&["render", project.to_str().unwrap(), "--force"], &b);

    // TB-18: a dry run refuses what the render would.
    let (good, out) = taper(&["render", project.to_str().unwrap(), "--tracks", "5", "--dry-run"], &b);
    assert!(!good, "{out}");

    // TB-07: another show's project of the same name is never replaced
    // without --force, and nothing is written.
    let c = tmp.path().join("c");
    std::fs::create_dir_all(c.join("out")).unwrap();
    recording(&c.join("master.wav"), Shape::CD, &[Part::Music(2 * 44100)], 9, false);
    let name = project.file_name().unwrap();
    std::fs::write(c.join("out").join(name), b"{\"files\":[\"/elsewhere/other.wav\"]}").unwrap();
    let (good, out) = taper(&["render", "master.wav", "-d", "out", "-f", "wav", "-n", "xt{track}", "--no-info"], &c);
    assert!(!good, "{out}");
    assert_eq!(std::fs::read(c.join("out").join(name)).unwrap(), b"{\"files\":[\"/elsewhere/other.wav\"]}");
    assert!(files_with_ext(&c.join("out"), "wav").is_empty(), "tracks written before refusing");

    // TB-10: a show folder copied with its project uses its own recording,
    // though the original is still at its old place.
    let copy = tmp.path().join("copy");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::copy(&project, copy.join(name)).unwrap();
    let mine = recording(&copy.join("master.wav"), Shape::CD, &[Part::Music(3 * 44100)], 10, false);
    ok(&["render", copy.join(name).to_str().unwrap(), "-d", "fresh", "-f", "wav", "-n", "t{track}"], &copy);
    let made = files_with_ext(&copy.join("fresh"), "wav");
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(wav_pcm(&made[0]), mine, "rendered the recording it was copied from");
}

/// TB-08: a show photo is never written over its original.
#[test]
fn render_never_resizes_the_original_photo() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    recording(&d.join("master.wav"), Shape::CD, &[Part::Music(2 * 44100)], 11, false);
    std::fs::create_dir_all(d.join("photo")).unwrap();
    let cover = d.join("photo").join("photo_cover.png");
    // A picture over 1000 pixels, which Render would shrink.
    let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images/upload-lma.png");
    std::fs::copy(guide, &cover).unwrap();
    let before = md5_file(&cover);
    let (good, out) = taper(
        &[
            "render",
            "master.wav",
            "-d",
            "photo",
            "-f",
            "wav",
            "--cover",
            "photo/photo_cover.png",
            "--force",
            "--no-tags",
            "--no-project",
            "--extra",
            "",
        ],
        d,
    );
    if !good {
        assert!(out.contains("original"), "{out}");
    }
    assert_eq!(md5_file(&cover), before, "the original photo changed: {out}");
}

/// Three CD tracks with sector boundary errors, as `taper fix` gets them.
fn tracks_with_sbes(d: &Path) -> Vec<(String, String)> {
    ["a.wav", "b.wav", "c.wav"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let p = d.join(name);
            recording(&p, Shape::CD, &[Part::Music(44100 + 100 * (i as u32 + 1))], i as u32 + 7, false);
            (name.to_string(), md5_file(&p))
        })
        .collect()
}

/// Third review, RUN-1: `taper fix` never writes over the files it fixes,
/// however the output folder is spelled and even with --force. Beside the
/// originals the fixed files get shntool's `-fixed` names.
#[test]
fn fix_never_replaces_the_originals() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let originals = tracks_with_sbes(d);
    std::fs::create_dir(d.join("sub")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(d, d.join("here")).unwrap();
    #[cfg_attr(not(unix), allow(unused_mut))] // links are added on Unix only
    let mut spellings: Vec<Vec<&str>> =
        vec![vec!["--suffix", ""], vec!["-d", "."], vec!["-d", "sub/.."], vec!["-d", d.to_str().unwrap()]];
    #[cfg(unix)]
    spellings.push(vec!["-d", "here"]);
    for extra in &spellings {
        for force in [false, true] {
            let mut args = vec!["fix", "a.wav", "b.wav", "c.wav"];
            args.extend(extra);
            if force {
                args.push("--force");
            }
            let (good, out) = taper(&args, d);
            assert!(!good, "{args:?} fixed in place: {out}");
            assert!(out.contains("also being read"), "{args:?}: {out}");
            for (name, md5) in &originals {
                assert_eq!(&md5_file(&d.join(name)), md5, "{args:?} changed {name}");
            }
        }
    }
    // With no options, the fixed files go beside the originals.
    ok(&["fix", "a.wav", "b.wav", "c.wav"], d);
    assert!(d.join("a-fixed.wav").exists() && d.join("c-fixed.wav").exists());
    for (name, md5) in &originals {
        assert_eq!(&md5_file(&d.join(name)), md5, "{name} changed");
    }
    let (good, out) = taper(&["fix", "--check", "a-fixed.wav", "b-fixed.wav", "c-fixed.wav"], d);
    assert!(good, "{out}");
    // And they are replaced only with --force.
    let (good, out) = taper(&["fix", "a.wav", "b.wav", "c.wav"], d);
    assert!(!good && out.contains("--force"), "{out}");
    ok(&["fix", "a.wav", "b.wav", "c.wav", "--force"], d);
}

/// Third review, RUN-2: `taper join` never writes over one of the files it
/// joins, even with --force; an unrelated file is still replaced with it.
#[test]
fn join_never_replaces_an_input() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let a = six_seconds(&d.join("a.wav"), 1);
    let b = six_seconds(&d.join("b.wav"), 2);
    let (ma_file, mb_file) = (md5_file(&d.join("a.wav")), md5_file(&d.join("b.wav")));
    std::fs::create_dir(d.join("sub")).unwrap();
    #[cfg_attr(not(unix), allow(unused_mut))] // links are added on Unix only
    let mut outs = vec!["a.wav", "./b.wav", "sub/../a.wav"];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.join("a.wav"), d.join("link.wav")).unwrap();
        outs.push("link.wav");
    }
    for o in outs {
        let (good, out) = taper(&["join", "a.wav", "b.wav", "-o", o, "--force"], d);
        assert!(!good, "-o {o}: {out}");
        assert_eq!(md5_file(&d.join("a.wav")), ma_file, "-o {o} changed a.wav");
        assert_eq!(md5_file(&d.join("b.wav")), mb_file, "-o {o} changed b.wav");
    }
    std::fs::write(d.join("old.wav"), b"old").unwrap();
    ok(&["join", "a.wav", "b.wav", "-o", "old.wav", "--force"], d);
    assert_eq!(wav_pcm(&d.join("old.wav")), [a, b].concat());
}
