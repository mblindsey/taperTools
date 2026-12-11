//! Same bytes on every platform: the outputs of taper's encoders and audio
//! processing, from the same generated recordings, must be identical byte
//! for byte on Linux, macOS and Windows (and on Intel and ARM). Their MD5s
//! are saved in `tests/golden/outputs.md5`; CI runs this test on each
//! platform against that one file.
//!
//! A failure means an output changed. If the change is intended (a new
//! encoder version, a fix to a filter), write the new checksums with
//!
//! ```sh
//! TAPERTOOLS_BLESS=1 cargo test -p taper-cli --test golden
//! ```
//!
//! and say why in the PR. If only one platform fails, the outputs depend on
//! the platform (floating point that differs between compilers or CPUs),
//! which is a bug: a show rendered on a Mac must be the show rendered on
//! Windows.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use support::*;

const GOLDEN: &str = "tests/golden/outputs.md5";

/// What is made, as `(name, taper arguments)`, run in order in one folder.
/// Names are the files whose checksums are compared.
fn steps() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        // Lossless encoders, at their defaults and at another level.
        ("flac/cd.flac", vec!["convert", "-f", "flac", "-d", "flac", "cd.wav"]),
        ("flac/hires.flac", vec!["convert", "-f", "flac", "-d", "flac", "hires.wav"]),
        ("flac/mono.flac", vec!["convert", "-f", "flac", "-d", "flac", "mono.wav"]),
        ("flac5/cd.flac", vec!["convert", "-f", "flac", "-l", "5", "-d", "flac5", "cd.wav"]),
        ("flac-bwf/field.flac", vec!["convert", "-f", "flac", "-d", "flac-bwf", "--keep-meta", "flac", "field.wav"]),
        ("wv/cd.wv", vec!["convert", "-f", "wv", "-d", "wv", "cd.wav"]),
        ("wv/hires.wv", vec!["convert", "-f", "wv", "-d", "wv", "hires.wav"]),
        ("wvf/cd.wv", vec!["convert", "-f", "wv", "--wv-mode", "fast", "-d", "wvf", "cd.wav"]),
        ("ape/cd.ape", vec!["convert", "-f", "ape", "-d", "ape", "cd.wav"]),
        ("ape/hires.ape", vec!["convert", "-f", "ape", "-d", "ape", "hires.wav"]),
        ("ape4/cd.ape", vec!["convert", "-f", "ape", "--ape-level", "4", "-d", "ape4", "cd.wav"]),
        ("shn/cd.shn", vec!["convert", "-f", "shn", "-d", "shn", "cd.wav"]),
        ("shn/mono.shn", vec!["convert", "-f", "shn", "-d", "shn", "mono.wav"]),
        ("tta/cd.tta", vec!["convert", "-f", "tta", "-d", "tta", "cd.wav"]),
        ("tta/hires.tta", vec!["convert", "-f", "tta", "-d", "tta", "hires.wav"]),
        ("alac/cd.m4a", vec!["convert", "-f", "alac", "-d", "alac", "cd.wav"]),
        ("alac/hires.m4a", vec!["convert", "-f", "alac", "-d", "alac", "hires.wav"]),
        ("aiff/hires.aiff", vec!["convert", "-f", "aiff", "-d", "aiff", "hires.wav"]),
        ("w64/hires.w64", vec!["convert", "-f", "w64", "-d", "w64", "hires.wav"]),
        ("au/hires.au", vec!["convert", "-f", "au", "-d", "au", "hires.wav"]),
        ("caf/hires.caf", vec!["convert", "-f", "caf", "-d", "caf", "hires.wav"]),
        // DSD to PCM, at both rates (the filters work in floating point).
        ("dsd/show.wav", vec!["convert", "-f", "wav", "-d", "dsd", "show.dsf"]),
        ("dsd176/show.wav", vec!["convert", "-f", "wav", "--dsd-rate", "176.4", "-d", "dsd176", "show.dsf"]),
        // Checksum files.
        ("flac/flac.ffp", vec!["checksum", "create", "-t", "ffp", "flac"]),
        ("shn/shn.st5", vec!["checksum", "create", "-t", "st5", "shn"]),
        // Sample-rate and bit-depth changes, with each dither.
        ("cd16/hires-resampled.wav", vec!["resample", "-r", "44100", "-b", "16", "-d", "cd16", "hires.wav"]),
        (
            "cd16none/hires-resampled.wav",
            vec!["resample", "-r", "44100", "-b", "16", "--dither", "none", "-d", "cd16none", "hires.wav"],
        ),
        (
            "cd16shaped/hires-resampled.wav",
            vec!["resample", "-r", "44100", "-b", "16", "--dither", "shaped", "-d", "cd16shaped", "hires.wav"],
        ),
        ("r48/cd-resampled.wav", vec!["resample", "-r", "48000", "-b", "24", "-d", "r48", "cd.wav"]),
        ("cd-deemph.wav", vec!["deemph", "cd.wav"]),
        ("hires-dc.wav", vec!["dc", "hires.wav"]),
        ("cd-repaired.wav", vec!["repair", "cd.wav", "--at", "0:00.400+13.3,0:01.000+0.5"]),
        // Processing: fades, EQ, loudness, width, recentering.
        (
            "proc/hires-processed.wav",
            vec![
                "process",
                "--fade-in",
                "0.3",
                "--fade-out",
                "0.4",
                "--eq",
                "highpass:40",
                "--eq",
                "peak:2.5k:-3:1.4",
                "--normalize",
                "lufs:-18",
                "--true-peak",
                "-1",
                "-d",
                "proc",
                "hires.wav",
            ],
        ),
        ("wide/cd-processed.wav", vec!["process", "--width", "1.4", "--gain", "-2", "-d", "wide", "cd.wav"]),
        ("recenter/cd-processed.wav", vec!["process", "--recenter", "--recenter-bands", "-d", "recenter", "cd.wav"]),
        // CD work: SBE fixing, joining, padding, trimming, splitting.
        ("fixed/cd.wav", vec!["fix", "-d", "fixed", "--all", "cd.wav", "cd2.wav"]),
        ("fixed/cd2.wav", vec![]),
        ("joined.wav", vec!["join", "-o", "joined.wav", "cd.wav", "cd2.wav"]),
        ("cd-padded.wav", vec!["pad", "cd.wav"]),
        ("cd2-trimmed.wav", vec!["trim", "cd2.wav"]),
        (
            "split/split-01.wav",
            vec!["split", "joined.wav", "--at", "0:01.30", "-d", "split", "-n", "split-%n", "-f", "wav"],
        ),
        ("split/split-02.wav", vec![]),
        // A full render: tracks, tags, checksums. The FLACs keep the BWF
        // coding history, which names the TaperTools version, so a release's
        // version bump changes their checksums and re-blesses them.
        (
            "release/tb2024-05-04t01.flac",
            vec![
                "render",
                "field.wav",
                "--at",
                "0:01.500",
                "--titles",
                "titles.txt",
                "--artist",
                "Test Band",
                "--date",
                "2024-05-04",
                "--venue",
                "Made-up Hall",
                "-b",
                "16",
                "-r",
                "44100",
                "-d",
                "release",
                "--no-project",
            ],
        ),
        ("release/tb2024-05-04t02.flac", vec![]),
        ("release/release.ffp", vec![]),
    ]
}

/// The recordings everything is made from.
fn fixtures(d: &Path) {
    recording(&d.join("cd.wav"), Shape::CD, &[Part::Music(44100 + 1234)], 1, false);
    recording(&d.join("cd2.wav"), Shape::CD, &[Part::Music(44100 / 2 + 77), Part::Silence(3000)], 2, false);
    recording(&d.join("mono.wav"), Shape::new(48000, 1, 16), &[Part::Music(30000)], 3, false);
    recording(&d.join("hires.wav"), Shape::new(96000, 2, 24), &[Part::Music(96000 + 555)], 4, false);
    recording(
        &d.join("field.wav"),
        Shape::new(48000, 2, 24),
        &[Part::Crowd(24000), Part::Music(60000), Part::Crowd(12000), Part::Music(50000)],
        5,
        true,
    );
    fs::write(d.join("titles.txt"), "One\nTwo\n").unwrap();
    let samples = 2_822_400 / 3;
    write_dsf(&d.join("show.dsf"), 2_822_400, samples, &dsd_bits(2_822_400, 2, samples));
}

/// A file's MD5, after two things that differ on purpose are evened out:
///
/// - taper's version, which files name where the recorder's history is
///   kept (a FLAC's BWF coding history says `T=TaperTools 0.1.8`), is
///   replaced by `#`s of the same length, so a release doesn't change the
///   checksums. (A version of a different length, 0.1.9 to 0.1.10, still
///   does: bless the file then.)
/// - Checksum files are text, written with the system's line endings (CRLF
///   on Windows, as traders there expect), so they are compared with LF.
fn digest(p: &Path) -> String {
    let mut b = fs::read(p).unwrap();
    let version = format!("TaperTools {}", env!("CARGO_PKG_VERSION")).into_bytes();
    let blank: Vec<u8> = version.iter().enumerate().map(|(i, &c)| if i < 11 { c } else { b'#' }).collect();
    let mut i = 0;
    while i + version.len() <= b.len() {
        if b[i..i + version.len()] == version[..] {
            b[i..i + version.len()].copy_from_slice(&blank);
            i += version.len();
        } else {
            i += 1;
        }
    }
    let text = p.extension().is_some_and(|e| ["ffp", "md5", "st5", "sfv"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    if !text {
        return md5_bytes(&b);
    }
    if cfg!(windows) {
        assert!(b.windows(2).any(|w| w == b"\r\n"), "{} should have Windows line endings", p.display());
    }
    let mut lf = Vec::with_capacity(b.len());
    for (i, &c) in b.iter().enumerate() {
        if !(c == b'\r' && b.get(i + 1) == Some(&b'\n')) {
            lf.push(c);
        }
    }
    md5_bytes(&lf)
}

#[test]
fn outputs_are_the_same_on_every_platform() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fixtures(d);
    let mut got: BTreeMap<String, String> = BTreeMap::new();
    for input in ["cd.wav", "cd2.wav", "mono.wav", "hires.wav", "field.wav", "show.dsf"] {
        got.insert(format!("input/{input}"), md5_file(&d.join(input)));
    }
    for (name, args) in steps() {
        if !args.is_empty() {
            ok(&args, d);
        }
        let p = d.join(name);
        assert!(p.exists(), "{name} was not made by the step before it");
        got.insert(name.to_string(), digest(&p));
    }
    let text: String = got.iter().map(|(n, s)| format!("{s}  {n}\n")).collect();

    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN);
    if std::env::var_os("TAPERTOOLS_BLESS").is_some() {
        fs::create_dir_all(golden.parent().unwrap()).unwrap();
        fs::write(&golden, &text).unwrap();
        return;
    }
    let want: BTreeMap<String, String> = fs::read_to_string(&golden)
        .unwrap_or_else(|e| panic!("{GOLDEN}: {e} (make it with TAPERTOOLS_BLESS=1)"))
        .lines()
        .filter_map(|l| l.split_once("  "))
        .map(|(s, n)| (n.to_string(), s.to_string()))
        .collect();
    let mut problems = Vec::new();
    for (n, s) in &got {
        match want.get(n) {
            Some(w) if w == s => {}
            Some(w) => problems.push(format!("CHANGED  {n}  (saved {w}, made {s})")),
            None => problems.push(format!("NEW      {n}  (not in {GOLDEN})")),
        }
    }
    for n in want.keys().filter(|n| !got.contains_key(*n)) {
        problems.push(format!("GONE     {n}"));
    }
    assert!(
        problems.is_empty(),
        "{} output(s) differ from {GOLDEN} on {} {}:\n{}\n\nIf the change is intended, run \
         TAPERTOOLS_BLESS=1 cargo test -p taper-cli --test golden and commit the file.",
        problems.len(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        problems.join("\n")
    );
}
