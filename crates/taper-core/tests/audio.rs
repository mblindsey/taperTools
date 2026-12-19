use std::path::{Path, PathBuf};

use taper_core::audio::{self, PcmWrite};
use taper_core::checksum::{self, ChecksumKind, Status};
use taper_core::ops::{self, BreakShift, CmpResult, FixOptions, OutputSpec, SplitNames};
use taper_core::wav::WavWriter;
use taper_core::{OutputFormat, PcmFormat, SECTOR_BYTES};

/// Deterministic pseudo-random but non-silent PCM.
fn pcm(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2654435761).wrapping_add(1);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

fn write_wav(path: &Path, fmt: PcmFormat, data: &[u8]) {
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(path, fmt).unwrap());
    w.write(data).unwrap();
    w.finish().unwrap();
}

fn read_all(path: &Path) -> Vec<u8> {
    let mut r = audio::open(path).unwrap();
    let mut out = vec![0u8; r.data_len() as usize];
    let n = audio::read_full(r.as_mut(), &mut out).unwrap();
    out.truncate(n);
    let mut extra = [0u8; 16];
    assert_eq!(r.read(&mut extra).unwrap(), 0, "source produced more than data_len");
    out
}

fn spec(dir: &Path, format: OutputFormat) -> OutputSpec {
    OutputSpec { format, dir: Some(dir.to_path_buf()), ..Default::default() }
}

#[test]
fn convert_roundtrips_all_formats_and_depths() {
    let dir = tempfile::tempdir().unwrap();
    for (rate, ch, bits) in [(44100, 2, 16), (96000, 2, 24), (48000, 1, 8), (48000, 6, 24), (44100, 2, 32)] {
        let fmt = PcmFormat { sample_rate: rate, channels: ch, bits_per_sample: bits, float: false };
        let data = pcm(fmt.block_align() as usize * 12345, rate + ch as u32);
        let src = dir.path().join(format!("src-{rate}-{ch}-{bits}.wav"));
        write_wav(&src, fmt, &data);
        for of in [
            OutputFormat::Flac,
            OutputFormat::Aiff,
            OutputFormat::Wav,
            OutputFormat::WavPack,
            OutputFormat::Ape,
            OutputFormat::Shn,
            OutputFormat::Tta,
            OutputFormat::Alac,
        ] {
            let supported = match of {
                OutputFormat::Ape => bits <= 24 && ch <= 2,
                OutputFormat::Shn => bits <= 16,
                OutputFormat::Tta => bits == 16 || bits == 24,
                OutputFormat::Alac => bits >= 16,
                _ => true,
            };
            if !supported {
                continue;
            }
            let out = dir.path().join(format!("out-{rate}-{ch}-{bits}.{}", of.extension()));
            ops::convert(&src, &out, &OutputSpec { format: of, overwrite: true, ..Default::default() }).unwrap();
            let info = audio::info(&out).unwrap();
            assert_eq!(info.format, fmt, "{of}");
            assert_eq!(info.data_len, data.len() as u64, "{of}");
            assert_eq!(read_all(&out), data, "{of} {fmt}");
        }
    }
}

#[test]
fn flac_test_and_ffp_match_pcm_md5() {
    let dir = tempfile::tempdir().unwrap();
    let data = pcm(SECTOR_BYTES as usize * 300, 7);
    let src = dir.path().join("a.wav");
    write_wav(&src, PcmFormat::CD, &data);
    let fl = dir.path().join("a.flac");
    ops::convert(&src, &fl, &spec(dir.path(), OutputFormat::Flac)).unwrap();
    assert_eq!(taper_core::flac::test_file(&fl).unwrap(), taper_core::flac::VerifyOutcome::Ok);
    // For 16-bit audio the FLAC fingerprint is the MD5 of the WAV data.
    let ffp = checksum::compute(ChecksumKind::Ffp, &fl).unwrap();
    let st5_flac = checksum::compute(ChecksumKind::St5, &fl).unwrap();
    let st5_wav = checksum::compute(ChecksumKind::St5, &src).unwrap();
    assert_eq!(ffp, st5_flac);
    assert_eq!(st5_flac, st5_wav);

    // Corrupt a byte in the middle: test must fail.
    let mut bytes = std::fs::read(&fl).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0x55;
    std::fs::write(&fl, bytes).unwrap();
    let r = taper_core::flac::test_file(&fl);
    assert!(!matches!(r, Ok(taper_core::flac::VerifyOutcome::Ok)), "{r:?}");
}

#[test]
fn checksum_files_create_and_verify() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = vec![];
    for i in 0..3 {
        let w = dir.path().join(format!("t{i:02}.wav"));
        write_wav(&w, PcmFormat::CD, &pcm(SECTOR_BYTES as usize * 100, i));
        let f = dir.path().join(format!("t{i:02}.flac"));
        ops::convert(&w, &f, &spec(dir.path(), OutputFormat::Flac)).unwrap();
        files.push(f);
    }
    for kind in [ChecksumKind::Md5, ChecksumKind::Ffp, ChecksumKind::St5, ChecksumKind::Sfv] {
        let out = dir.path().join(format!("show.{}", kind.extension()));
        let text = checksum::create(kind, &files, &out, |_| {}).unwrap();
        std::fs::write(&out, text).unwrap();
        let res = checksum::verify(&out, |_| {}).unwrap();
        assert_eq!(res.len(), 3);
        assert!(res.iter().all(|l| l.status == Status::Ok), "{kind:?}: {res:?}");
    }
    // A changed file fails md5 and sfv; a missing one is reported.
    std::fs::remove_file(&files[2]).unwrap();
    let res = checksum::verify(&dir.path().join("show.md5"), |_| {}).unwrap();
    assert_eq!(res[2].status, Status::Missing);
}

/// Tracks whose names start with `#` or `;` are checked like any other,
/// not skipped as comments; a `.sfv`, where `;` always starts a comment,
/// refuses to list one.
#[test]
fn checksum_files_check_names_that_look_like_comments() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = vec![];
    for (i, name) in ["#1 a.flac", ";b.flac"].iter().enumerate() {
        let w = dir.path().join(format!("t{i}.wav"));
        write_wav(&w, PcmFormat::CD, &pcm(SECTOR_BYTES as usize * 20, i as u32));
        let f = dir.path().join(name);
        ops::convert(&w, &f, &spec(dir.path(), OutputFormat::Flac)).unwrap();
        std::fs::remove_file(&w).unwrap();
        files.push(f);
    }
    for kind in [ChecksumKind::Md5, ChecksumKind::Ffp, ChecksumKind::St5] {
        let out = dir.path().join(format!("show.{}", kind.extension()));
        std::fs::write(&out, checksum::create(kind, &files, &out, |_| {}).unwrap()).unwrap();
        let res = checksum::verify(&out, |_| {}).unwrap();
        assert_eq!(res.len(), 2, "{kind:?}: {res:?}");
        assert!(res.iter().all(|l| l.status == Status::Ok), "{kind:?}: {res:?}");
        // A second batch keeps both entries.
        let merged = checksum::merge_existing(kind, &out, &checksum::create(kind, &files[..1], &out, |_| {}).unwrap());
        assert_eq!(checksum::parse(kind, &merged).len(), 2, "{kind:?}: {merged}");
    }
    let sfv = dir.path().join("show.sfv");
    let text = checksum::create(ChecksumKind::Sfv, &files[..1], &sfv, |_| {}).unwrap();
    std::fs::write(&sfv, text).unwrap();
    let res = checksum::verify(&sfv, |_| {}).unwrap();
    assert!(res.len() == 1 && res[0].status == Status::Ok, "{res:?}");
    let e = checksum::create(ChecksumKind::Sfv, &files, &sfv, |_| {}).unwrap_err();
    assert!(e.to_string().contains(";b.flac"), "{e}");
    // A damaged track is caught.
    let mut bytes = std::fs::read(&files[0]).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&files[0], bytes).unwrap();
    let res = checksum::verify(&dir.path().join("show.md5"), |_| {}).unwrap();
    assert!(matches!(res[0].status, Status::Mismatch { .. }), "{res:?}");
}

/// Third review, RUN-5 and "awkward names": every checksum type either
/// checks a track with an unusual name or refuses to list it when made;
/// none skips it, or loses spaces at either end of its name.
#[test]
fn checksum_files_keep_awkward_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut names = vec![" lead.flac", "trail .flac", "[shntool] x.flac", "MD5 (x) = y.flac", "two  spaces.flac"];
    if !cfg!(windows) {
        names.extend(["name with: colon.flac", "*star.flac"]);
    }
    let mut files = vec![];
    for (i, name) in names.iter().enumerate() {
        let w = dir.path().join(format!("t{i}.wav"));
        write_wav(&w, PcmFormat::CD, &pcm(SECTOR_BYTES as usize * 10, i as u32));
        let f = dir.path().join(name);
        ops::convert(&w, &f, &spec(dir.path(), OutputFormat::Flac)).unwrap();
        std::fs::remove_file(&w).unwrap();
        files.push(f);
    }
    for kind in [ChecksumKind::Md5, ChecksumKind::Ffp, ChecksumKind::St5, ChecksumKind::Sfv] {
        let out = dir.path().join(format!("show.{}", kind.extension()));
        let text = match checksum::create(kind, &files, &out, |_| {}) {
            Ok(t) => t,
            Err(e) => panic!("{kind:?} refused: {e}"),
        };
        std::fs::write(&out, &text).unwrap();
        let res = checksum::verify(&out, |_| {}).unwrap();
        assert_eq!(res.len(), files.len(), "{kind:?}: {res:?}\n{text}");
        assert!(res.iter().all(|l| l.status == Status::Ok), "{kind:?}: {res:?}\n{text}");
        // A second batch keeps every entry.
        let merged = checksum::merge_existing(kind, &out, &checksum::create(kind, &files[..1], &out, |_| {}).unwrap());
        assert_eq!(checksum::parse(kind, &merged).len(), files.len(), "{kind:?}: {merged}");
    }
    // Lists from tools that pad the name column still find the files.
    let h = "0".repeat(32);
    let padded = dir.path().join("padded.ffp");
    std::fs::write(&padded, format!("  trail .flac :{h}\n")).unwrap();
    let res = checksum::verify(&padded, |_| {}).unwrap();
    assert!(matches!(res[0].status, Status::Mismatch { .. }), "found, and compared: {res:?}");
}

#[test]
fn join_split_cmp() {
    let dir = tempfile::tempdir().unwrap();
    let a = pcm(SECTOR_BYTES as usize * 100 + 1000, 1);
    let b = pcm(SECTOR_BYTES as usize * 50, 2);
    let pa = dir.path().join("a.wav");
    let pb = dir.path().join("b.wav");
    write_wav(&pa, PcmFormat::CD, &a);
    write_wav(&pb, PcmFormat::CD, &b);
    let joined = dir.path().join("joined.flac");
    ops::join(&[pa.clone(), pb.clone()], &joined, ops::JoinPad::None, &spec(dir.path(), OutputFormat::Flac)).unwrap();
    let all: Vec<u8> = a.iter().chain(&b).copied().collect();
    assert_eq!(read_all(&joined), all);

    let out = dir.path().join("split");
    let files = ops::split(&joined, &[a.len() as u64], &SplitNames::default(), &spec(&out, OutputFormat::Wav)).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].file_name().unwrap(), "split-track01.wav");
    assert_eq!(ops::cmp(&files[0], &pa).unwrap(), CmpResult::Identical);
    assert_eq!(ops::cmp(&files[1], &pb).unwrap(), CmpResult::Identical);
    match ops::cmp(&pa, &pb).unwrap() {
        CmpResult::Differ { .. } | CmpResult::LengthDiffers { .. } => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn split_tracks_get_their_titles_in_tags() {
    let dir = tempfile::tempdir().unwrap();
    let a = pcm(SECTOR_BYTES as usize * 30, 1);
    let src = dir.path().join("show.wav");
    write_wav(&src, PcmFormat::CD, &a);
    let third = SECTOR_BYTES * 10;
    let names = SplitNames {
        pattern: "%n %t".into(),
        titles: vec![Some("Crowd".into()), Some("Tweezer".into()), None],
        performers: vec![None, None, Some("Guest Band".into())],
        first: 1,
    };
    for format in [OutputFormat::Flac, OutputFormat::Wav] {
        let out = dir.path().join(format.extension());
        let files = ops::split(&src, &[third, third * 2], &names, &spec(&out, format)).unwrap();
        let show = ops::ShowTags {
            album: Some("1997-11-22 Hampton".into()),
            artist: Some("Phish".into()),
            date: Some("1997-11-22".into()),
        };
        assert!(ops::tag_split(&files, &names, &show).is_empty());
        let t: Vec<taper_core::tags::TagSet> = files.iter().map(|f| taper_core::tags::read(f).unwrap()).collect();
        assert_eq!(t[0].title.as_deref(), Some("Crowd"), "{format:?}");
        assert_eq!(t[1].title.as_deref(), Some("Tweezer"));
        assert_eq!(t[2].title, None);
        assert_eq!(t[1].track, Some(2));
        assert_eq!(t[2].track_total, Some(3));
        assert_eq!(t[0].artist.as_deref(), Some("Phish"));
        assert_eq!(t[2].artist.as_deref(), Some("Guest Band"));
        assert_eq!(t[1].album.as_deref(), Some("1997-11-22 Hampton"));
        assert_eq!(t[1].date.as_deref(), Some("1997-11-22"));
        // A cue sheet that starts at TRACK 00 numbers from 0.
        let zero = SplitNames { first: 0, ..names.clone() };
        assert!(ops::tag_split(&files, &zero, &show).is_empty());
        let last = taper_core::tags::read(&files[2]).unwrap();
        assert_eq!((last.track, last.track_total), (Some(2), Some(2)), "{format:?}");
        // Tags don't change the audio.
        assert_eq!(read_all(&files[0]), a[..third as usize]);
    }
}

#[test]
fn sbe_fix_moves_breaks_to_sector_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let lens = [SECTOR_BYTES * 400 + 1000, SECTOR_BYTES * 300 + 2000, SECTOR_BYTES * 200 + 600];
    let mut inputs: Vec<PathBuf> = vec![];
    let mut all = vec![];
    for (i, l) in lens.iter().enumerate() {
        let d = pcm(*l as usize, 10 + i as u32);
        all.extend_from_slice(&d);
        let p = dir.path().join(format!("d1t{:02}.wav", i + 1));
        write_wav(&p, PcmFormat::CD, &d);
        inputs.push(p);
    }
    let out = dir.path().join("fixed");
    let res = ops::fix(&inputs, &FixOptions::default(), &spec(&out, OutputFormat::Flac)).unwrap();
    let mut joined = vec![];
    for (plan, written) in &res {
        let w = written.as_ref().expect("every file needed fixing");
        let info = audio::info(w).unwrap();
        assert_eq!(info.data_len % SECTOR_BYTES, 0, "{}", w.display());
        assert_eq!(info.data_len, plan.end - plan.start + plan.padding);
        joined.extend(read_all(w));
    }
    // Same audio, in the same order, plus silence at the very end.
    assert_eq!(&joined[..all.len()], &all[..]);
    assert!(joined[all.len()..].iter().all(|&b| b == 0));
    // First output ends at the previous sector boundary (round down).
    assert_eq!(res[0].0.end, SECTOR_BYTES * 400);

    // Already-aligned files are left alone.
    let fixed: Vec<PathBuf> = res.iter().map(|(_, w)| w.clone().unwrap()).collect();
    let again = ops::plan_fix(&fixed, &FixOptions::default()).unwrap();
    assert!(again.iter().all(|p| !p.changed));
}

/// Fixing never replaces the originals, not even when asked to replace
/// files (second review, RUN-1): the result goes under other names.
#[test]
fn sbe_fix_never_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut inputs = vec![];
    let mut all = vec![];
    for (i, l) in [SECTOR_BYTES * 10 + 4, SECTOR_BYTES * 10 + 8].iter().enumerate() {
        let d = pcm(*l as usize, 30 + i as u32);
        all.extend_from_slice(&d);
        let p = dir.path().join(format!("t{i}.wav"));
        write_wav(&p, PcmFormat::CD, &d);
        inputs.push(p);
    }
    let fwd = FixOptions { shift: BreakShift::Forward, ..Default::default() };
    for overwrite in [false, true] {
        let s = OutputSpec { format: OutputFormat::Wav, dir: None, overwrite, ..Default::default() };
        let e = ops::fix(&inputs, &fwd, &s).unwrap_err();
        assert!(e.to_string().contains("also being read"), "{e}");
        assert_eq!(read_all(&inputs[0]).len() as u64, SECTOR_BYTES * 10 + 4, "untouched");
    }
    let s = OutputSpec { format: OutputFormat::Wav, dir: None, ..Default::default() };
    let done = ops::fix(&inputs, &FixOptions { suffix: "-fixed".into(), ..fwd }, &s).unwrap();
    let outs: Vec<PathBuf> = done.iter().filter_map(|(_, o)| o.clone()).collect();
    assert_eq!(outs, [dir.path().join("t0-fixed.wav"), dir.path().join("t1-fixed.wav")]);
    let a = read_all(&outs[0]);
    assert_eq!(a.len() as u64, SECTOR_BYTES * 11);
    let b = read_all(&outs[1]);
    let joined: Vec<u8> = a.iter().chain(&b).copied().collect();
    assert_eq!(&joined[..all.len()], &all[..]);
    assert_eq!(read_all(&inputs[0]).len() as u64, SECTOR_BYTES * 10 + 4, "untouched");
}

/// Fixed FLAC tracks keep their tags; two inputs of the same
/// name into one folder are refused instead of one replacing the other.
#[test]
fn sbe_fix_keeps_tags_and_refuses_name_clashes() {
    let dir = tempfile::tempdir().unwrap();
    let mut inputs = vec![];
    for (i, l) in [SECTOR_BYTES * 10 + 4, SECTOR_BYTES * 10 + 8].iter().enumerate() {
        let wav = dir.path().join(format!("w{i}.wav"));
        write_wav(&wav, PcmFormat::CD, &pcm(*l as usize, 40 + i as u32));
        let folder = dir.path().join(format!("d{}", i + 1));
        std::fs::create_dir(&folder).unwrap();
        let flac = folder.join("t01.flac");
        ops::convert(&wav, &flac, &OutputSpec { format: OutputFormat::Flac, ..Default::default() }).unwrap();
        let t = taper_core::tags::TagSet {
            title: Some(format!("Song {i}")),
            extra: vec![("VENUE".into(), "The Hall".into())],
            ..Default::default()
        };
        taper_core::tags::write(&flac, &t, taper_core::tags::WriteMode::Merge).unwrap();
        inputs.push(flac);
    }
    let out = dir.path().join("out");
    let e = ops::fix(&inputs, &FixOptions::default(), &spec(&out, OutputFormat::Flac)).unwrap_err();
    assert!(e.to_string().contains("both be written to"), "{e}");
    assert!(!out.join("t01.flac").exists());

    let opts = FixOptions { suffix: "-fixed".into(), ..Default::default() };
    let s = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
    let res = ops::fix(&inputs, &opts, &s).unwrap();
    let fixed: Vec<PathBuf> = res.iter().map(|(_, w)| w.clone().unwrap()).collect();
    for (i, f) in fixed.iter().enumerate() {
        assert_eq!(audio::info(f).unwrap().data_len % SECTOR_BYTES, 0);
        let t = taper_core::tags::read(f).unwrap();
        assert_eq!(t.title, Some(format!("Song {i}")));
        assert_eq!(t.extra, vec![("VENUE".to_string(), "The Hall".to_string())]);
    }
}

#[test]
fn trim_and_pad() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 24, float: false };
    let mut d = vec![0u8; 600];
    d.extend(pcm(6000, 5).iter().map(|b| b | 1));
    d.extend(vec![0u8; 1200]);
    let p = dir.path().join("t.wav");
    write_wav(&p, fmt, &d);
    let out = dir.path().join("trimmed.wav");
    let (s, e) = ops::trim(&p, &out, true, true, false, &spec(dir.path(), OutputFormat::Wav)).unwrap();
    assert_eq!((s, e), (600, 6600));
    assert_eq!(read_all(&out).len(), 6000);

    let cd = dir.path().join("cd.wav");
    write_wav(&cd, PcmFormat::CD, &pcm(SECTOR_BYTES as usize * 3 + 100, 9));
    let padded = dir.path().join("cd-padded.wav");
    let added = ops::pad(&cd, &padded, false, &spec(dir.path(), OutputFormat::Wav)).unwrap();
    assert_eq!(added, SECTOR_BYTES - 100);
    assert_eq!(audio::info(&padded).unwrap().data_len, SECTOR_BYTES * 4);
}

#[test]
fn wav_layout_flags() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.wav");
    write_wav(&p, PcmFormat::CD, &pcm(SECTOR_BYTES as usize, 1));
    let i = audio::info(&p).unwrap();
    assert!(!i.non_canonical && !i.extra_chunks && !i.truncated && i.trailing_bytes == 0);

    // Add a LIST chunk after the data and some junk: both should be reported.
    let mut bytes = std::fs::read(&p).unwrap();
    bytes.extend_from_slice(b"LIST\x04\x00\x00\x00INFO");
    let riff = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    bytes.extend_from_slice(&[0xff, 0x00, 0x13]);
    std::fs::write(&p, &bytes).unwrap();
    let i = audio::info(&p).unwrap();
    assert!(i.extra_chunks && i.non_canonical);
    assert_eq!(i.trailing_bytes, 3);
    assert_eq!(i.data_len, SECTOR_BYTES);

    // Stripping gives a canonical file with the same audio.
    let s = dir.path().join("x-stripped.wav");
    ops::convert(&p, &s, &spec(dir.path(), OutputFormat::Wav)).unwrap();
    let i2 = audio::info(&s).unwrap();
    assert!(!i2.non_canonical && !i2.extra_chunks);
    assert_eq!(ops::cmp(&p, &s).unwrap(), CmpResult::Identical);
}

#[test]
fn integrity_tests_catch_damage() {
    use taper_core::flac::VerifyOutcome;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("s.wav");
    write_wav(&src, PcmFormat::CD, &pcm(SECTOR_BYTES as usize * 2000, 3));
    for of in [OutputFormat::Flac, OutputFormat::WavPack, OutputFormat::Ape] {
        let out = dir.path().join(format!("s.{}", of.extension()));
        ops::convert(&src, &out, &spec(dir.path(), of)).unwrap();
        assert_eq!(audio::test_file(&out).unwrap(), VerifyOutcome::Ok, "{of}");
        let mut b = std::fs::read(&out).unwrap();
        let i = b.len() * 2 / 3;
        b[i] ^= 0x5a;
        b[i + 1] ^= 0xa5;
        std::fs::write(&out, b).unwrap();
        assert!(!matches!(audio::test_file(&out), Ok(VerifyOutcome::Ok)), "{of} damage not detected");
    }
}

#[test]
fn flac_seeks_to_any_frame() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat::CD;
    let frames = 44100 * 3;
    let data = pcm(4 * frames, 7);
    let src = dir.path().join("s.wav");
    write_wav(&src, fmt, &data);
    let flac = dir.path().join("s.flac");
    ops::convert(&src, &flac, &spec(dir.path(), OutputFormat::Flac)).unwrap();
    let mut r = taper_core::flac::FlacReader::open(&flac).unwrap();
    // Forward, backward, and to an odd frame inside a block.
    for at in [100_000usize, 5, 77_777, 0, frames - 3] {
        r.seek_frame(at as u64).unwrap();
        let mut buf = vec![0u8; 4 * 1000];
        let n = audio::read_full(&mut r, &mut buf).unwrap();
        let want = (4 * (frames - at)).min(buf.len());
        assert_eq!(n, want, "at {at}");
        assert_eq!(&buf[..n], &data[4 * at..4 * at + n], "at {at}");
    }
}

/// A FLAC whose STREAMINFO says 0 samples ("unknown", as an encoder
/// writing to a pipe leaves it) is measured by decoding: its length was
/// taken as 0, so Render refused it and converting it wrote an empty WAV
/// header.
#[test]
fn flac_of_unknown_length_is_measured() {
    let dir = tempfile::tempdir().unwrap();
    let fmt = PcmFormat::CD;
    let data = pcm(4 * 44100 * 2 + 4 * 17, 11);
    let src = dir.path().join("s.wav");
    write_wav(&src, fmt, &data);
    let flac = dir.path().join("s.flac");
    ops::convert(&src, &flac, &spec(dir.path(), OutputFormat::Flac)).unwrap();
    // STREAMINFO's 64 bits of rate, channels, bits and sample count start
    // 10 bytes into the block, after "fLaC" and the 4-byte block header;
    // the count is the low 36.
    let mut b = std::fs::read(&flac).unwrap();
    let at = 4 + 4 + 10;
    let packed = u64::from_be_bytes(b[at..at + 8].try_into().unwrap()) & !0xF_FFFF_FFFF;
    b[at..at + 8].copy_from_slice(&packed.to_be_bytes());
    std::fs::write(&flac, b).unwrap();
    assert_eq!(taper_core::flac::read_streaminfo(&flac).unwrap().total_samples, 0);

    assert_eq!(audio::open(&flac).unwrap().data_len(), data.len() as u64);
    assert_eq!(audio::info(&flac).unwrap().data_len, data.len() as u64);
    assert_eq!(read_all(&flac), data);
    let wav = dir.path().join("back.wav");
    ops::convert(&flac, &wav, &spec(dir.path(), OutputFormat::Wav)).unwrap();
    assert_eq!(read_all(&wav), data);
    assert_eq!(taper_core::flac::test_file(&flac).unwrap(), taper_core::flac::VerifyOutcome::Ok);
}

#[test]
fn split_reports_off_sector_points_to_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("in.wav");
    write_wav(&src, PcmFormat::CD, &pcm(SECTOR_BYTES as usize * 4, 3));
    let (on, off) = (SECTOR_BYTES, SECTOR_BYTES * 2 + 4);
    let r =
        ops::split_checked(&src, &[on, off], &SplitNames::default(), &spec(&dir.path().join("out"), OutputFormat::Wav))
            .unwrap();
    assert_eq!(r.written.len(), 3);
    assert_eq!(r.warnings, vec![format!("warning: split point {off} is not on a CD sector boundary")]);
    let r = ops::split_checked(&src, &[on], &SplitNames::default(), &spec(&dir.path().join("out2"), OutputFormat::Wav))
        .unwrap();
    assert!(r.warnings.is_empty());
}

/// Converting a file to the same format in its own folder, with "Replace
/// existing files", would replace the original with its copy and lose its
/// tags: refused, and the original is left as it was (review TB-03).
#[test]
fn convert_never_replaces_its_own_input() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("src.wav");
    write_wav(&wav, PcmFormat::CD, &pcm(2352 * 10, 3));
    let flac = dir.path().join("song.flac");
    ops::convert(&wav, &flac, &OutputSpec { format: OutputFormat::Flac, ..Default::default() }).unwrap();
    let tags = taper_core::tags::TagSet { title: Some("Keep title".into()), ..Default::default() };
    taper_core::tags::write(&flac, &tags, taper_core::tags::WriteMode::Merge).unwrap();
    let before = std::fs::read(&flac).unwrap();
    let spec = OutputSpec { format: OutputFormat::Flac, overwrite: true, ..Default::default() };
    let e = ops::convert(&flac, &dir.path().join("./song.flac"), &spec).unwrap_err();
    assert!(e.to_string().contains("replace this file itself"), "{e}");
    assert_eq!(std::fs::read(&flac).unwrap(), before);
}
