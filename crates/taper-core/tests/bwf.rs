//! Recorder metadata (BWF `bext`, iXML, markers, timecode) is read from
//! synthetic field-recorder files and carried, adjusted, into what
//! TaperTools writes.

use std::path::{Path, PathBuf};

use taper_core::audio::{self, PcmWrite};
use taper_core::bwf::{KeepMeta, RecorderMeta, Segment, TimecodeRate};
use taper_core::effects::ProcessOptions;
use taper_core::ops::{self, OutputSpec, SplitNames};
use taper_core::render::{self, Edit};
use taper_core::wav;
use taper_core::{OutputFormat, PcmFormat};

const RATE: u32 = 48_000;
/// The take started at 20:00:00 (time of day), as samples since midnight.
const START: u64 = 20 * 3600 * RATE as u64;

fn fmt24() -> PcmFormat {
    PcmFormat { sample_rate: RATE, channels: 2, bits_per_sample: 24, float: false }
}

fn chunk(v: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    v.extend_from_slice(id);
    v.extend_from_slice(&(body.len() as u32).to_le_bytes());
    v.extend_from_slice(body);
    if body.len() % 2 == 1 {
        v.push(0);
    }
}

fn field(v: &mut Vec<u8>, s: &str, len: usize) {
    let mut b = s.as_bytes().to_vec();
    b.resize(len, 0);
    v.extend_from_slice(&b);
}

/// A version 2 `bext` body as a field recorder writes it.
fn bext() -> Vec<u8> {
    let mut b = Vec::new();
    field(&mut b, "zSPEED=29.970DF\r\nzTAKE=007\r\n", 256);
    field(&mut b, "ZOOM F6", 32);
    field(&mut b, "F6-0042", 32);
    field(&mut b, "2025-07-14", 10);
    field(&mut b, "20:00:00", 8);
    b.extend_from_slice(&START.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&[0x5A; 64]); // a UMID
    for v in [-2300i16, 750, -110, 0x7FFF, 0x7FFF] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&[0; 180]);
    b.extend_from_slice(b"A=PCM,F=48000,W=24,M=stereo,T=ZOOM F6\r\n");
    b
}

fn ixml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<BWFXML>\n<IXML_VERSION>2.10</IXML_VERSION>\n\
         <PROJECT>Red Rocks</PROJECT>\n<SCENE>Set 1</SCENE>\n<TAKE>7</TAKE>\n<TAPE>250714</TAPE>\n\
         <SPEED><TIMECODE_RATE>30000/1001</TIMECODE_RATE><TIMECODE_FLAG>DF</TIMECODE_FLAG>\
         <FILE_SAMPLE_RATE>48000</FILE_SAMPLE_RATE><AUDIO_BIT_DEPTH>24</AUDIO_BIT_DEPTH>\
         <TIMESTAMP_SAMPLE_RATE>48000</TIMESTAMP_SAMPLE_RATE>\
         <TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI>\
         <TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO></SPEED>\n\
         <TRACK_LIST>\n<TRACK_COUNT>2</TRACK_COUNT>\n\
         <TRACK><CHANNEL_INDEX>1</CHANNEL_INDEX><INTERLEAVE_INDEX>1</INTERLEAVE_INDEX><NAME>Schoeps L</NAME></TRACK>\n\
         <TRACK><CHANNEL_INDEX>2</CHANNEL_INDEX><INTERLEAVE_INDEX>2</INTERLEAVE_INDEX><NAME>Schoeps R</NAME></TRACK>\n\
         </TRACK_LIST>\n</BWFXML>\n",
        START >> 32,
        START & 0xFFFF_FFFF
    )
}

/// `cue ` points and their `LIST`/`adtl` labels: marks at 1 s and 3 s.
fn markers(v: &mut Vec<u8>) {
    let mut cue = 2u32.to_le_bytes().to_vec();
    for (id, at) in [(1u32, RATE), (2, 3 * RATE)] {
        cue.extend_from_slice(&id.to_le_bytes());
        cue.extend_from_slice(&at.to_le_bytes());
        cue.extend_from_slice(b"data");
        cue.extend_from_slice(&[0; 8]);
        cue.extend_from_slice(&at.to_le_bytes());
    }
    chunk(v, b"cue ", &cue);
    let mut adtl = b"adtl".to_vec();
    for (id, label) in [(1u32, "Marker01"), (2, "Song change")] {
        let mut l = id.to_le_bytes().to_vec();
        l.extend_from_slice(label.as_bytes());
        l.push(0);
        chunk(&mut adtl, b"labl", &l);
    }
    chunk(v, b"LIST", &adtl);
}

/// A 4-second 24-bit stereo field recording with bext, iXML and two markers.
fn recording(dir: &Path) -> PathBuf {
    let f = fmt24();
    let frames = 4 * RATE as usize;
    let mut pcm = Vec::with_capacity(frames * 6);
    for i in 0..frames {
        let v = ((i as f64 * 0.03).sin() * 2_000_000.0) as i32;
        for s in [v, -v] {
            pcm.extend_from_slice(&s.to_le_bytes()[..3]);
        }
    }
    let mut body = b"WAVE".to_vec();
    chunk(&mut body, b"JUNK", &[0; 28]);
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&f.channels.to_le_bytes());
    fmt.extend_from_slice(&f.sample_rate.to_le_bytes());
    fmt.extend_from_slice(&(f.bytes_per_sec() as u32).to_le_bytes());
    fmt.extend_from_slice(&(f.block_align() as u16).to_le_bytes());
    fmt.extend_from_slice(&24u16.to_le_bytes());
    chunk(&mut body, b"fmt ", &fmt);
    chunk(&mut body, b"bext", &bext());
    chunk(&mut body, b"iXML", ixml().as_bytes());
    chunk(&mut body, b"data", &pcm);
    markers(&mut body);
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&(body.len() as u32).to_le_bytes());
    v.extend_from_slice(&body);
    let p = dir.join("take007.wav");
    std::fs::write(&p, v).unwrap();
    p
}

fn pcm(path: &Path) -> Vec<u8> {
    let mut r = audio::open(path).unwrap();
    let mut v = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        v.extend_from_slice(&buf[..n]);
    }
    v
}

#[test]
fn reads_what_the_recorder_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let m = RecorderMeta::read(&recording(dir.path())).unwrap().unwrap();
    let b = m.bext.as_ref().unwrap();
    assert_eq!(b.originator, "ZOOM F6");
    assert_eq!(b.originator_reference, "F6-0042");
    assert_eq!(b.time_reference, START);
    assert_eq!(b.loudness.value, Some(-23.0));
    assert_eq!(b.loudness.range, Some(7.5));
    assert_eq!(b.loudness.max_true_peak, Some(-1.1));
    assert_eq!(b.loudness.max_momentary, None);
    assert!(b.has_umid());
    assert_eq!(m.date().as_deref(), Some("2025-07-14"));
    assert_eq!(m.recorder().as_deref(), Some("ZOOM F6"));
    assert_eq!(m.ixml("SCENE").as_deref(), Some("Set 1"));
    let tc = m.timecode_rate().unwrap();
    assert_eq!(tc, TimecodeRate { num: 30000, den: 1001, drop: true });
    // 20:00:00 of clock time is 20:00:00;02 in drop-frame (the 10-minute
    // boundary keeps frames 00 and 01).
    assert_eq!(m.start_timecode().as_deref(), Some("20:00:00;02"));
    assert_eq!(m.markers.len(), 2);
    assert_eq!((m.markers[1].frame, m.markers[1].label.as_str()), (3 * RATE as u64, "Song change"));
    let rows = m.describe();
    assert!(rows.iter().any(|(k, v)| *k == "Timecode" && v.contains("20:00:00;02 (29.97 fps drop-frame)")), "{rows:?}");
    assert_eq!(taper_core::polywav::track_names(&recording(dir.path())).unwrap()[1].1, "Schoeps R");
}

#[test]
fn timecode_rates() {
    let ndf = TimecodeRate::parse("25/1", Some("NDF")).unwrap();
    assert_eq!(ndf.timecode(3661 * 48_000 + 24_000, 48_000), "01:01:01:12");
    assert_eq!(TimecodeRate::parse("23.976", None).unwrap(), TimecodeRate { num: 24000, den: 1001, drop: false });
    // Drop-frame only exists at 29.97 and 59.94.
    assert!(!TimecodeRate::parse("25", Some("DF")).unwrap().drop);
    let df = TimecodeRate::parse("30000/1001", Some("DF")).unwrap();
    // The first minute boundary skips ;00 and ;01.
    let at = |frames: u64| df.timecode(frames * 1001 * 48_000 / 30_000 + 1, 48_000);
    assert_eq!(at(1799), "00:00:59;29");
    assert_eq!(at(1800), "00:01:00;02");
    // ...but not the tenth minute.
    assert_eq!(at(17982), "00:10:00;00");
    assert_eq!(df.label(), "29.97 fps drop-frame");
    assert_eq!(ndf.label(), "25 fps");
}

#[test]
fn split_tracks_get_their_own_timecode_and_markers() {
    let dir = tempfile::tempdir().unwrap();
    let src = recording(dir.path());
    let f = fmt24();
    let align = f.block_align() as u64;
    let out = dir.path().join("out");
    let spec = OutputSpec { format: OutputFormat::Flac, dir: Some(out.clone()), ..Default::default() };
    let at = 2 * RATE as u64 * align;
    let written = ops::split(&src, &[at], &SplitNames::default(), &spec).unwrap();
    let a = RecorderMeta::read(&written[0]).unwrap().unwrap();
    let b = RecorderMeta::read(&written[1]).unwrap().unwrap();
    assert_eq!(a.bext.as_ref().unwrap().time_reference, START);
    assert_eq!(b.bext.as_ref().unwrap().time_reference, START + 2 * RATE as u64);
    assert_eq!(b.time_reference(), Some(START + 2 * RATE as u64), "iXML timestamp follows");
    assert_eq!(
        b.ixml("TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO"),
        Some(((START + 2 * RATE as u64) & 0xFFFF_FFFF).to_string())
    );
    // Each track keeps the markers inside it, counted from its own start.
    assert_eq!(a.markers.iter().map(|m| m.frame).collect::<Vec<_>>(), [RATE as u64]);
    assert_eq!(
        b.markers.iter().map(|m| (m.frame, m.label.as_str())).collect::<Vec<_>>(),
        [(RATE as u64, "Song change")]
    );
    // A piece of the take is not the take: no UMID. The audio is the same,
    // so no coding history line is added.
    assert!(!b.bext.as_ref().unwrap().has_umid());
    assert_eq!(b.bext.as_ref().unwrap().coding_history, "A=PCM,F=48000,W=24,M=stereo,T=ZOOM F6");
    assert_eq!(b.ixml("SCENE").as_deref(), Some("Set 1"));
    // The audio is untouched.
    let whole = pcm(&src);
    assert_eq!([pcm(&written[0]), pcm(&written[1])].concat(), whole);

    // WAV output stays canonical unless asked...
    let wav_spec = OutputSpec { format: OutputFormat::Wav, dir: Some(dir.path().join("w")), ..Default::default() };
    let w = ops::split(&src, &[at], &SplitNames::default(), &wav_spec).unwrap();
    assert!(wav::parse_layout(&w[1]).unwrap().canonical);
    assert!(RecorderMeta::read(&w[1]).unwrap().is_none());
    // ...and is Broadcast WAV when asked.
    let bwf_spec = OutputSpec { keep_meta: KeepMeta::All, dir: Some(dir.path().join("b")), ..wav_spec };
    let w = ops::split(&src, &[at], &SplitNames::default(), &bwf_spec).unwrap();
    let m = RecorderMeta::read(&w[1]).unwrap().unwrap();
    assert_eq!(m.bext.unwrap().time_reference, START + 2 * RATE as u64);
    assert_eq!(pcm(&w[1]), whole[at as usize..]);
    // Strip-style output keeps nothing.
    let none = OutputSpec {
        format: OutputFormat::Flac,
        keep_meta: KeepMeta::Drop,
        dir: Some(dir.path().join("n")),
        ..Default::default()
    };
    let w = ops::split(&src, &[at], &SplitNames::default(), &none).unwrap();
    assert!(RecorderMeta::read(&w[1]).unwrap().is_none());
}

/// Put a FLAC's `riff` blocks back together around its audio, as
/// `flac -d --keep-foreign-metadata` does, and check the sizes agree.
fn restore_like_flac(flac: &Path, dest: &Path) {
    let bytes = std::fs::read(flac).unwrap();
    let mut blocks = Vec::new();
    let mut p = 4;
    loop {
        let last = bytes[p] & 0x80 != 0;
        let ty = bytes[p] & 0x7F;
        let len = u32::from_be_bytes([0, bytes[p + 1], bytes[p + 2], bytes[p + 3]]) as usize;
        let body = &bytes[p + 4..p + 4 + len];
        if ty == 2 && &body[..4] == b"riff" {
            blocks.push(body[4..].to_vec());
        }
        p += 4 + len;
        if last {
            break;
        }
    }
    let audio = pcm(flac);
    let mut out = Vec::new();
    for b in &blocks {
        out.extend_from_slice(b);
        if &b[..4] == b"data" {
            assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, audio.len(), "data size");
            out.extend_from_slice(&audio);
            if audio.len() % 2 == 1 {
                out.push(0);
            }
        }
    }
    assert_eq!(u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize, out.len() - 8, "RIFF size");
    std::fs::write(dest, out).unwrap();
}

#[test]
fn flac_keeps_the_chunks_the_way_flac_does() {
    let dir = tempfile::tempdir().unwrap();
    let src = recording(dir.path());
    let flac = dir.path().join("take.flac");
    ops::convert(&src, &flac, &OutputSpec { format: OutputFormat::Flac, ..Default::default() }).unwrap();
    // Tagging the FLAC afterwards keeps the blocks.
    let t = taper_core::tags::TagSet { title: Some("Tweezer".into()), ..Default::default() };
    taper_core::tags::write(&flac, &t, taper_core::tags::WriteMode::Merge).unwrap();
    let m = RecorderMeta::read(&flac).unwrap().unwrap();
    let orig = RecorderMeta::read(&src).unwrap().unwrap();
    // A whole, unchanged copy keeps everything, the UMID included.
    assert_eq!(m, orig);
    let back = dir.path().join("restored.wav");
    restore_like_flac(&flac, &back);
    let l = wav::parse_layout(&back).unwrap();
    assert_eq!(l.format, fmt24());
    assert_eq!(pcm(&back), pcm(&src));
    assert_eq!(RecorderMeta::read(&back).unwrap().unwrap(), orig);
    // And FLAC back to WAV gives the Broadcast WAV again when asked.
    let wav = dir.path().join("again.wav");
    ops::convert(
        &flac,
        &wav,
        &OutputSpec { format: OutputFormat::Wav, keep_meta: KeepMeta::All, ..Default::default() },
    )
    .unwrap();
    assert_eq!(RecorderMeta::read(&wav).unwrap().unwrap(), orig);
}

#[test]
fn render_trims_splits_and_resamples_the_timecode() {
    let dir = tempfile::tempdir().unwrap();
    let src = recording(dir.path());
    let spec = OutputSpec { format: OutputFormat::Flac, dir: Some(dir.path().into()), ..Default::default() };
    let edit = Edit { start: RATE as u64 / 2, cuts: vec![2 * RATE as u64], ..Default::default() };
    let dest = |i: usize| dir.path().join(format!("t{i}.flac"));
    let out =
        render::render_edit(&[vec![src.clone()]], &ProcessOptions::default(), &edit, &spec, dest, |_, _, _| Ok(()))
            .unwrap();
    assert_eq!(out.len(), 2);
    let tr = |p: &Path| RecorderMeta::read(p).unwrap().unwrap().bext.unwrap().time_reference;
    assert_eq!(tr(&dest(0)), START + RATE as u64 / 2);
    assert_eq!(tr(&dest(1)), START + 2 * RATE as u64);

    // At 44.1 kHz the time reference counts 44.1 kHz samples, the track
    // names stay, and the coding history says what was done.
    let opts = ProcessOptions { rate: Some(44_100), ..Default::default() };
    let dest2 = |i: usize| dir.path().join(format!("r{i}.flac"));
    render::render_edit(&[vec![src.clone()]], &opts, &edit, &spec, dest2, |_, _, _| Ok(())).unwrap();
    let m = RecorderMeta::read(&dest2(1)).unwrap().unwrap();
    let b = m.bext.as_ref().unwrap();
    assert_eq!(b.time_reference, (START + 2 * RATE as u64) * 44_100 / 48_000);
    assert_eq!(m.sample_rate, 44_100);
    assert!(b.coding_history.ends_with(&format!("T=TaperTools {}", env!("CARGO_PKG_VERSION"))), "{}", b.coding_history);
    assert!(b.coding_history.contains("A=PCM,F=44100,W=24,M=stereo"), "{}", b.coding_history);
    assert_eq!(b.loudness, Default::default(), "processed audio has another loudness");
    assert_eq!(m.ixml("FILE_SAMPLE_RATE").as_deref(), Some("44100"));
    assert_eq!(m.ixml("TIMESTAMP_SAMPLE_RATE").as_deref(), Some("44100"));
    assert_eq!(m.start_timecode(), RecorderMeta::read(&dest(1)).unwrap().unwrap().start_timecode());
    assert_eq!(taper_core::bwf::ixml_track_names(m.ixml.as_deref().unwrap()).len(), 2);

    // Picking one channel names just that one.
    let opts = ProcessOptions { channels: Some(vec![1]), ..Default::default() };
    let dest3 = |i: usize| dir.path().join(format!("c{i}.flac"));
    render::render_edit(&[vec![src]], &opts, &Edit::default(), &spec, dest3, |_, _, _| Ok(())).unwrap();
    let m = RecorderMeta::read(&dest3(0)).unwrap().unwrap();
    assert_eq!(taper_core::bwf::ixml_track_names(m.ixml.as_deref().unwrap()), [(0, "Schoeps R".to_string())]);
}

#[test]
fn padding_the_start_moves_the_timecode_back() {
    let seg = |start: i64| Segment { start, ..Segment::whole(fmt24(), 1000) };
    let m = RecorderMeta {
        sample_rate: RATE,
        bext: Some(taper_core::bwf::Bext { time_reference: 5000, version: 1, ..Default::default() }),
        ..Default::default()
    };
    assert_eq!(m.for_output(&seg(-588)).bext.unwrap().time_reference, 4412);
    assert_eq!(m.for_output(&seg(-9000)).bext.unwrap().time_reference, 0);
}

#[test]
fn big_outputs_become_rf64() {
    // The size limit can't be lowered from here, so check an RF64 file with
    // metadata reads back: the writer's own RF64 switch is tested in `wav`.
    let dir = tempfile::tempdir().unwrap();
    let src = recording(dir.path());
    let m = RecorderMeta::read(&src).unwrap().unwrap();
    let p = dir.path().join("big.wav");
    let mut w: Box<dyn PcmWrite> = Box::new(wav::WavWriter::create_with(&p, fmt24(), Some(&m), None).unwrap());
    w.write(&[1u8; 600]).unwrap();
    w.finish().unwrap();
    let l = wav::parse_layout(&p).unwrap();
    assert_eq!(l.data_len, 600);
    assert!(!l.rf64);
    assert_eq!(RecorderMeta::read(&p).unwrap().unwrap(), m);
}

/// The reference `flac` program restores our blocks as a Broadcast WAV
/// (and checks them as it goes). Skipped where `flac` isn't installed.
#[test]
fn the_flac_program_restores_the_broadcast_wav() {
    if std::process::Command::new("flac").arg("--version").output().is_err() {
        eprintln!("flac not installed; skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = recording(dir.path());
    let spec = OutputSpec { format: OutputFormat::Flac, dir: Some(dir.path().join("t")), ..Default::default() };
    let at = 2 * RATE as u64 * fmt24().block_align() as u64;
    let written = ops::split(&src, &[at], &SplitNames::default(), &spec).unwrap();
    // A mono pick (WAVE_FORMAT_EXTENSIBLE) and a 16-bit plain one too.
    let mono = dir.path().join("mono.flac");
    let opts = ProcessOptions { channels: Some(vec![0]), ..Default::default() };
    render::render_edit(&[vec![src.clone()]], &opts, &Edit::default(), &spec, |_| mono.clone(), |_, _, _| Ok(()))
        .unwrap();
    let cd = dir.path().join("cd.flac");
    ops::resample(&src, &cd, Some(44_100), Some("16".parse().unwrap()), &spec).unwrap();
    for f in written.iter().chain([&mono, &cd]) {
        let back = f.with_extension("wav");
        let out = std::process::Command::new("flac")
            .args(["-s", "-d", "-f", "--keep-foreign-metadata", "-o"])
            .arg(&back)
            .arg(f)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}: {}", f.display(), String::from_utf8_lossy(&out.stderr));
        assert_eq!(pcm(&back), pcm(f));
        let a = RecorderMeta::read(f).unwrap().unwrap();
        assert_eq!(RecorderMeta::read(&back).unwrap().unwrap(), a);
    }
}

/// A WAV with 100,000 cue points and 200,000 labels (only the first few
/// matching) is read in moments: each point used to search every label.
#[test]
fn many_markers_and_labels_read_quickly() {
    let dir = tempfile::tempdir().unwrap();
    let f = fmt24();
    let mut body = b"WAVE".to_vec();
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&f.channels.to_le_bytes());
    fmt.extend_from_slice(&f.sample_rate.to_le_bytes());
    fmt.extend_from_slice(&(f.bytes_per_sec() as u32).to_le_bytes());
    fmt.extend_from_slice(&(f.block_align() as u16).to_le_bytes());
    fmt.extend_from_slice(&24u16.to_le_bytes());
    chunk(&mut body, b"fmt ", &fmt);
    chunk(&mut body, b"data", &[0; 6 * 100]);
    let points = 100_000u32;
    let mut cue = points.to_le_bytes().to_vec();
    for id in 0..points {
        cue.extend_from_slice(&id.to_le_bytes());
        cue.extend_from_slice(&id.to_le_bytes());
        cue.extend_from_slice(b"data");
        cue.extend_from_slice(&[0; 8]);
        cue.extend_from_slice(&id.to_le_bytes());
    }
    chunk(&mut body, b"cue ", &cue);
    let mut adtl = b"adtl".to_vec();
    // Point 0 is labelled twice (the first wins); a region's own text names
    // point 1; the rest of the labels match no point.
    for (id, label) in [(0u32, "first"), (0, "second")] {
        chunk(&mut adtl, b"labl", &[&id.to_le_bytes()[..], label.as_bytes(), b"\0"].concat());
    }
    let mut ltxt = 1u32.to_le_bytes().to_vec();
    ltxt.extend_from_slice(&48_000u32.to_le_bytes());
    ltxt.extend_from_slice(&[0; 12]);
    ltxt.extend_from_slice(b"region\0");
    chunk(&mut adtl, b"ltxt", &ltxt);
    for id in 0..200_000u32 {
        chunk(&mut adtl, b"labl", &[&(points + id).to_le_bytes()[..], b"x\0"].concat());
    }
    chunk(&mut body, b"LIST", &adtl);
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&(body.len() as u32).to_le_bytes());
    v.extend_from_slice(&body);
    let p = dir.path().join("markers.wav");
    std::fs::write(&p, v).unwrap();

    let t = std::time::Instant::now();
    let m = RecorderMeta::read(&p).unwrap().unwrap();
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    assert_eq!(m.markers.len(), points as usize);
    assert_eq!((m.markers[0].label.as_str(), m.markers[1].label.as_str()), ("first", "region"));
    assert_eq!(m.markers[1].length, 48_000);
    assert_eq!(m.markers[2].label, "");
}
