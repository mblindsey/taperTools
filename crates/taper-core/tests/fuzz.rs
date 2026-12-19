//! Robustness against damaged and hostile input files.
//!
//! Live-music archives are full of truncated downloads, half-written files
//! and odd encoders, and a file can come from anyone. Whatever a file holds,
//! reading it must end in a result or an error: never a crash (panic), a
//! hang, or an attempt to allocate an absurd amount of memory.
//!
//! These tests write a small valid file in each format, then damage copies of
//! it (random bytes overwritten, cut short, header fields set to extremes)
//! and run every reader over each copy. Each case runs on its own thread
//! with a time limit, so a hang is reported instead of stalling the suite.
//!
//! `cargo test --release -p taper-core --test fuzz` runs the same cases with
//! release-build arithmetic (no overflow checks), which is how users run it.
//! Set `TAPER_FUZZ_CASES` to run more cases per format.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use taper_core::audio::{self, WriteOptions};
use taper_core::{OutputFormat, PcmFormat};

/// Small xorshift generator: deterministic, so a failure can be replayed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn cases() -> usize {
    std::env::var("TAPER_FUZZ_CASES").ok().and_then(|s| s.parse().ok()).unwrap_or(150)
}

/// Write a short valid file of `of`, with a ramp so it isn't silent.
fn sample_file(dir: &Path, of: OutputFormat) -> PathBuf {
    let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
    let path = dir.join(format!("sample.{}", of.extension()));
    let mut w = audio::create(&path, of, fmt, None, &WriteOptions::default()).unwrap();
    let data: Vec<u8> = (0..4 * 6000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    w.write(&data).unwrap();
    w.finish().unwrap();
    path
}

/// One damaged copy of `orig`: a mix of byte flips, extreme 32-bit values
/// (which hit size fields), truncation and appended junk.
fn damage(orig: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut v = orig.to_vec();
    for _ in 0..1 + rng.below(6) {
        if v.is_empty() {
            return v;
        }
        // Most damage is near the start, where the headers are.
        let hot = v.len().min(256);
        match rng.below(5) {
            0 | 1 => {
                let i = if rng.below(4) > 0 { rng.below(hot) } else { rng.below(v.len()) };
                v[i] = rng.next() as u8;
            }
            2 => {
                let i = rng.below(hot.saturating_sub(4));
                let val: u32 = [0, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF, 0xFFFF_FFFE][rng.below(6)];
                if i + 4 <= v.len() {
                    v[i..i + 4].copy_from_slice(&val.to_le_bytes());
                }
            }
            3 => {
                let n = rng.below(v.len());
                v.truncate(n);
            }
            _ => {
                for _ in 0..rng.below(64) {
                    v.push(rng.next() as u8);
                }
            }
        }
    }
    v
}

/// Run every reader over `path`. Errors are fine; the caller checks this
/// returns at all.
fn read_everything(path: &Path) {
    let _ = audio::detect(path);
    let _ = audio::info(path);
    if let Ok(mut r) = audio::open(path) {
        // Read in pieces until the end, with a cap so a reader that claims
        // endless data still stops: the test is about crashes and hangs.
        let mut buf = vec![0u8; 1 << 14];
        let mut total = 0u64;
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 || total > 64 << 20 {
                break;
            }
            total += n as u64;
        }
    }
    let _ = audio::test_file(path);
    let _ = taper_core::tags::read(path);
    let _ = taper_core::polywav::track_names(path);
    if let Ok(Some(m)) = taper_core::bwf::RecorderMeta::read(path) {
        let _ = m.describe();
        let f = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
        let seg = taper_core::bwf::Segment { start: 37, same_audio: false, ..taper_core::bwf::Segment::whole(f, 999) };
        let mut out = m.for_output(&seg);
        out.pick_channels(&[1, 0]);
        let _ = out.wav_chunks();
        let _ = out.flac_blocks(f, 3996);
    }
    let _ = taper_core::checksum::compute(taper_core::checksum::ChecksumKind::Ffp, path);
    if let Ok(bytes) = std::fs::read(path) {
        let _ = taper_core::shorten::decode(&bytes);
    }
    let _ = taper_core::shorten::check(path);
    // DSD files are only ever converted: their own reader, not audio::open.
    let _ = taper_core::dsd::parse_layout(path);
    if let Ok(mut r) = taper_core::dsd::DsdReader::open(path, &Default::default()) {
        let mut buf = vec![0u8; 1 << 14];
        let mut total = 0u64;
        while let Ok(n) = taper_core::audio::PcmRead::read(&mut r, &mut buf) {
            if n == 0 || total > 64 << 20 {
                break;
            }
            total += n as u64;
        }
    }
}

/// Run `f` on a thread with a time limit; report a panic or a hang.
fn guarded(label: String, f: impl FnOnce() + Send + 'static) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::Builder::new()
        .name(label.clone())
        .spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let _ = tx.send(r.is_ok());
        })
        .unwrap();
    match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(true) => {
            let _ = handle.join();
            Ok(())
        }
        Ok(false) => Err(format!("{label}: panicked")),
        // The thread is left running; the test fails anyway.
        Err(_) => Err(format!("{label}: still running after 20 s (hang?)")),
    }
}

fn fuzz_format(of: OutputFormat, seed: u64) {
    let dir = tempfile::tempdir().unwrap();
    let orig = std::fs::read(sample_file(dir.path(), of)).unwrap();
    fuzz_bytes(&orig, of, seed);
}

/// A sample file carrying recorder metadata (`bext`, iXML, marks).
fn sample_bwf_file(dir: &Path, of: OutputFormat) -> PathBuf {
    use taper_core::bwf::{Bext, Marker, RecorderMeta};
    let fmt = PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 24, float: false };
    let meta = RecorderMeta {
        sample_rate: 48000,
        bext: Some(Bext {
            originator: "Recorder".into(),
            origination_date: "2025-07-14".into(),
            origination_time: "20:00:00".into(),
            time_reference: 3_456_000_000,
            version: 2,
            umid: vec![7; 64],
            coding_history: "A=PCM,F=48000,W=24,M=stereo,T=Recorder".into(),
            ..Default::default()
        }),
        ixml: Some(
            "<BWFXML><SPEED><TIMECODE_RATE>30000/1001</TIMECODE_RATE><TIMECODE_FLAG>DF</TIMECODE_FLAG></SPEED>\
             <TRACK_LIST><TRACK><CHANNEL_INDEX>1</CHANNEL_INDEX><NAME>L</NAME></TRACK></TRACK_LIST></BWFXML>"
                .into(),
        ),
        markers: vec![Marker { frame: 100, length: 50, label: "Mark".into(), note: "n".into() }],
        other: Vec::new(),
    };
    let path = dir.join(format!("bwf.{}", of.extension()));
    let data: Vec<u8> = (0..6 * 4000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let mut w =
        audio::create_with(&path, of, fmt, Some(data.len() as u64), &WriteOptions::default(), Some(&meta)).unwrap();
    w.write(&data).unwrap();
    w.finish().unwrap();
    path
}

fn fuzz_bytes(orig: &[u8], of: OutputFormat, seed: u64) {
    let dir = tempfile::tempdir().unwrap();
    let mut rng = Rng(seed);
    let mut failures = Vec::new();
    for case in 0..cases() {
        let bytes = damage(orig, &mut rng);
        let path = dir.path().join(format!("case{case}.{}", of.extension()));
        std::fs::write(&path, &bytes).unwrap();
        let keep = path.clone();
        if let Err(e) = guarded(format!("{} case {case}", of.extension()), move || read_everything(&keep)) {
            // Keep the file for replaying.
            let saved = std::env::temp_dir().join(format!("taper-fuzz-{}-{case}.{}", seed, of.extension()));
            let _ = std::fs::copy(&path, &saved);
            failures.push(format!("{e} (file saved as {})", saved.display()));
        }
        let _ = std::fs::remove_file(&path);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn damaged_broadcast_wav_and_flac() {
    let dir = tempfile::tempdir().unwrap();
    for (of, seed) in [(OutputFormat::Wav, 21), (OutputFormat::Flac, 22)] {
        let orig = std::fs::read(sample_bwf_file(dir.path(), of)).unwrap();
        // The metadata must be there to be damaged.
        assert!(taper_core::bwf::RecorderMeta::read(&dir.path().join(format!("bwf.{}", of.extension())))
            .unwrap()
            .is_some());
        fuzz_bytes(&orig, of, seed);
    }
}

#[test]
fn damaged_wav() {
    fuzz_format(OutputFormat::Wav, 0x5741_5601);
}

#[test]
fn damaged_aiff() {
    fuzz_format(OutputFormat::Aiff, 0x4149_4602);
}

#[test]
fn damaged_flac() {
    fuzz_format(OutputFormat::Flac, 0x464c_4103);
}

#[test]
fn damaged_wavpack() {
    fuzz_format(OutputFormat::WavPack, 0x5756_5004);
}

#[test]
fn damaged_shn() {
    fuzz_format(OutputFormat::Shn, 0x5348_4e05);
}

#[test]
fn damaged_tta() {
    fuzz_format(OutputFormat::Tta, 0x5454_4106);
}

#[test]
fn damaged_ape() {
    fuzz_format(OutputFormat::Ape, 0x4150_4507);
}

#[test]
fn damaged_alac() {
    fuzz_format(OutputFormat::Alac, 0x414c_4108);
}

#[test]
fn damaged_w64() {
    fuzz_format(OutputFormat::W64, 0x5736_3409);
}

#[test]
fn damaged_au() {
    fuzz_format(OutputFormat::Au, 0x2e73_6e0a);
}

#[test]
fn damaged_caf() {
    fuzz_format(OutputFormat::Caf, 0x6361_660b);
}

#[test]
fn damaged_mp3() {
    fuzz_format(OutputFormat::Mp3, 0x4d50_330c);
}

#[test]
fn damaged_ogg_vorbis() {
    fuzz_format(OutputFormat::Ogg, 0x4f67_670d);
}

#[test]
fn damaged_opus() {
    fuzz_format(OutputFormat::Opus, 0x4f70_750e);
}

/// RF64 (the WAV form for files past 4 GB): TaperBench writes it only for
/// big outputs, so build a small one by hand from a plain WAV.
#[test]
fn damaged_rf64() {
    let dir = tempfile::tempdir().unwrap();
    let wav = std::fs::read(sample_file(dir.path(), OutputFormat::Wav)).unwrap();
    let data = &wav[44..];
    let mut v = b"RF64".to_vec();
    v.extend_from_slice(&u32::MAX.to_le_bytes());
    v.extend_from_slice(b"WAVE");
    v.extend_from_slice(b"ds64");
    v.extend_from_slice(&28u32.to_le_bytes());
    let riff = (4 + 36 + 24 + 8 + data.len()) as u64;
    v.extend_from_slice(&riff.to_le_bytes());
    v.extend_from_slice(&(data.len() as u64).to_le_bytes());
    v.extend_from_slice(&(data.len() as u64 / 4).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&wav[12..36]); // fmt chunk
    v.extend_from_slice(b"data");
    v.extend_from_slice(&u32::MAX.to_le_bytes());
    v.extend_from_slice(data);
    let p = dir.path().join("rf64.wav");
    std::fs::write(&p, &v).unwrap();
    assert_eq!(taper_core::audio::info(&p).unwrap().data_len, data.len() as u64, "sample RF64 reads");
    fuzz_bytes(&v, OutputFormat::Wav, 0x5246_3634);
}

/// `n` bytes of DSD-like bits (any bit pattern is valid DSD).
fn dsd_bytes(n: usize, seed: u64) -> Vec<u8> {
    let mut rng = Rng(seed);
    (0..n).map(|_| rng.next() as u8).collect()
}

/// A small stereo DSF file (Sony): 4096-byte blocks per channel.
fn sample_dsf() -> Vec<u8> {
    let block = 4096usize;
    let data = dsd_bytes(2 * block, 0x6473_6601);
    let samples = (block * 8) as u64;
    let mut v = b"DSD ".to_vec();
    v.extend_from_slice(&28u64.to_le_bytes());
    v.extend_from_slice(&((28 + 52 + 12 + data.len()) as u64).to_le_bytes());
    v.extend_from_slice(&0u64.to_le_bytes());
    v.extend_from_slice(b"fmt ");
    v.extend_from_slice(&52u64.to_le_bytes());
    for x in [1u32, 0, 2, 2, 2_822_400, 1] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&samples.to_le_bytes());
    v.extend_from_slice(&(block as u32).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&((12 + data.len()) as u64).to_le_bytes());
    v.extend_from_slice(&data);
    v
}

/// A small stereo DSDIFF file (Philips): big-endian chunks.
fn sample_dff() -> Vec<u8> {
    let ck = |v: &mut Vec<u8>, id: &[u8; 4], body: &[u8]| {
        v.extend_from_slice(id);
        v.extend_from_slice(&(body.len() as u64).to_be_bytes());
        v.extend_from_slice(body);
        if body.len() % 2 == 1 {
            v.push(0);
        }
    };
    let mut snd = b"SND ".to_vec();
    ck(&mut snd, b"FS  ", &2_822_400u32.to_be_bytes());
    let mut chnl = 2u16.to_be_bytes().to_vec();
    chnl.extend_from_slice(b"SLFTSRGT");
    ck(&mut snd, b"CHNL", &chnl);
    ck(&mut snd, b"CMPR", b"DSD \x0enot compressed\x00");
    let mut body = b"DSD ".to_vec();
    ck(&mut body, b"FVER", &0x0105_0000u32.to_be_bytes());
    ck(&mut body, b"PROP", &snd);
    ck(&mut body, b"DSD ", &dsd_bytes(8192, 0x6466_6601));
    let mut v = b"FRM8".to_vec();
    v.extend_from_slice(&(body.len() as u64).to_be_bytes());
    v.extend_from_slice(&body);
    v
}

/// Damaged DSD files. `fuzz_bytes` names them by `of`'s extension, so they
/// are written as `.dsf`/`.dff` here instead.
fn fuzz_dsd(orig: &[u8], ext: &str, seed: u64) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(format!("sample.{ext}"));
    std::fs::write(&p, orig).unwrap();
    taper_core::dsd::parse_layout(&p).expect("sample DSD file reads");
    let mut rng = Rng(seed);
    let mut failures = Vec::new();
    for case in 0..cases() {
        let bytes = damage(orig, &mut rng);
        let path = dir.path().join(format!("case{case}.{ext}"));
        std::fs::write(&path, &bytes).unwrap();
        let keep = path.clone();
        if let Err(e) = guarded(format!("{ext} case {case}"), move || read_everything(&keep)) {
            let saved = std::env::temp_dir().join(format!("taper-fuzz-{seed}-{case}.{ext}"));
            let _ = std::fs::copy(&path, &saved);
            failures.push(format!("{e} (file saved as {})", saved.display()));
        }
        let _ = std::fs::remove_file(&path);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn damaged_dsf() {
    fuzz_dsd(&sample_dsf(), "dsf", 0x4453_4601);
}

#[test]
fn damaged_dff() {
    fuzz_dsd(&sample_dff(), "dff", 0x4446_4601);
}

/// A trailing chunk claiming nearly 2^64 bytes once overflowed the chunk
/// walk (a panic in debug builds; in release builds a seek to the end of
/// the address space and a refused file). It is skipped like any chunk
/// that runs past the end of the file.
#[test]
fn dff_chunk_size_near_u64_max() {
    let mut bytes = sample_dff();
    bytes.extend_from_slice(b"JUNK");
    bytes.extend_from_slice(&0xFFFF_FFFF_FFFF_FFF0u64.to_be_bytes());
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big-chunk.dff");
    std::fs::write(&p, &bytes).unwrap();
    taper_core::dsd::parse_layout(&p).expect("the audio before the bad chunk still reads");
}

/// Show photos and covers come from anyone's show folder too: damaged
/// JPEG, PNG, GIF and HEIC files must give a photo or an error. Header
/// fields set to extremes (a PNG claiming 65535 x 65535 pixels, say) must
/// not make the decoder try to allocate gigabytes.
#[test]
fn damaged_photos() {
    use taper_core::upload::photos::{album_art, prepare, Options};
    let img = image::RgbImage::from_fn(40, 30, |x, y| image::Rgb([(x * 6) as u8, (y * 8) as u8, 90]));
    let mut samples: Vec<(&str, Vec<u8>)> = Vec::new();
    for (ext, f) in
        [("jpg", image::ImageFormat::Jpeg), ("png", image::ImageFormat::Png), ("gif", image::ImageFormat::Gif)]
    {
        let mut c = std::io::Cursor::new(Vec::new());
        img.write_to(&mut c, f).unwrap();
        samples.push((ext, c.into_inner()));
    }
    let heic = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/photos/rotated-gps.heic");
    samples.push(("heic", std::fs::read(heic).unwrap()));
    let dir = tempfile::tempdir().unwrap();
    let mut rng = Rng(0x7068_6f74);
    let mut failures = Vec::new();
    for (ext, orig) in &samples {
        for case in 0..cases() {
            let path = dir.path().join(format!("case{case}.{ext}"));
            std::fs::write(&path, damage(orig, &mut rng)).unwrap();
            let p = path.clone();
            if let Err(e) = guarded(format!("{ext} photo case {case}"), move || {
                for o in
                    [Options { remove_location: true, shrink: true }, Options { remove_location: false, shrink: false }]
                {
                    let _ = prepare(&p, o);
                }
                let _ = album_art(&p);
            }) {
                let saved = std::env::temp_dir().join(format!("taper-fuzz-photo-{case}.{ext}"));
                let _ = std::fs::copy(&path, &saved);
                failures.push(format!("{e} (file saved as {})", saved.display()));
            }
            let _ = std::fs::remove_file(&path);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// ALAC keeps its index (`moov`) at the end of the file, out of reach of
/// most of the damage above: damage the last few hundred bytes too.
#[test]
fn damaged_alac_index() {
    fuzz_tail(OutputFormat::Alac, 0x6d6f_6f76);
}

/// The same for the seek table appended to a Shorten file.
#[test]
fn damaged_shn_seek_table() {
    fuzz_tail(OutputFormat::Shn, 0x5345_454b);
}

/// Damage only the last 600 bytes of a sample file.
fn fuzz_tail(of: OutputFormat, seed: u64) {
    let dir = tempfile::tempdir().unwrap();
    let orig = std::fs::read(sample_file(dir.path(), of)).unwrap();
    let mut rng = Rng(seed);
    let mut failures = Vec::new();
    for case in 0..cases() {
        let mut v = orig.clone();
        let tail = v.len().min(600);
        for _ in 0..1 + rng.below(4) {
            let i = v.len() - 1 - rng.below(tail);
            if rng.below(3) == 0 && i + 4 <= v.len() {
                let val: u32 = [0, 1, 0x7FFF_FFFF, 0xFFFF_FFFF][rng.below(4)];
                v[i..i + 4].copy_from_slice(&val.to_be_bytes());
            } else {
                v[i] = rng.next() as u8;
            }
        }
        let path = dir.path().join(format!("case{case}.{}", of.extension()));
        std::fs::write(&path, &v).unwrap();
        let p = path.clone();
        if let Err(e) = guarded(format!("{} tail case {case}", of.extension()), move || read_everything(&p)) {
            failures.push(e);
        }
        let _ = std::fs::remove_file(&path);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Text formats: cue sheets, checksum lists, torrents, setlist JSON, web
/// pages and file names. Same idea, on the parsers that take text or bytes directly.
#[test]
fn damaged_text_inputs() {
    let cue = "PERFORMER \"Band\"\nTITLE \"Show\"\nFILE \"a.wav\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"One\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 00 01:02:03\n    INDEX 01 01:04:00\n";
    let ffp = "d01t01.flac:0123456789abcdef0123456789abcdef\nd01t02.flac:fedcba9876543210fedcba9876543210\n";
    let md5 = "0123456789abcdef0123456789abcdef *d01t01.flac\n0123456789abcdef0123456789abcdef  d01t02.flac\n";
    let torrent = b"d8:announce3:url4:infod5:filesld6:lengthi10e4:pathl5:a.wavee\
d6:lengthi20e4:pathl3:sub5:b.wavee\
e4:name4:show12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
    let json = r#"{"setlist":[{"eventDate":"01-02-2003","artist":{"name":"Band"},"venue":{"name":"Hall","city":{"name":"Town","state":"ST","country":{"name":"USA"}}},"sets":{"set":[{"song":[{"name":"One"},{"name":"Two"}]},{"encore":1,"song":[{"name":"Three"}]}]}}]}"#;
    let songfish = r#"{"error":false,"data":[{"show_id":1,"showdate":"2023-12-31","artist":"Goose","songname":"Arcadia","setnumber":"e2","position":"1","transition":" > ","isoriginal":0,"original_artist":"X","footnote":"<i>with</i> &amp; guest","shownotes":"<p>Notes</p>","city":"NYC","state":"NY","country":"USA","permalink":"x.html"}]}"#;
    let page = "<html><title>Show 11/22/97</title><nav><ul><li>Home</li></ul></nav><h2>Set I:</h2><p>A &gt; B, C -&gt; D</p><h2>Encore</h2><ol><li>01. E 5:32</li><li>F*</li></ol><h3>Notes</h3><p>&#x2192; &bogus; &#99999999;</p><!-- x --></html>";
    let name = "gd1977-05-08.sbd.miller.12345.d1t01.flac";
    let mut rng = Rng(0x7465_7874);
    let mut failures = Vec::new();
    for case in 0..cases() * 4 {
        let c = damage(cue.as_bytes(), &mut rng);
        let f = damage(ffp.as_bytes(), &mut rng);
        let m = damage(md5.as_bytes(), &mut rng);
        let t = damage(torrent, &mut rng);
        let j = damage(json.as_bytes(), &mut rng);
        let sf = damage(songfish.as_bytes(), &mut rng);
        let pg = damage(page.as_bytes(), &mut rng);
        let n = damage(name.as_bytes(), &mut rng);
        if let Err(e) = guarded(format!("text case {case}"), move || {
            use taper_core::checksum::{parse, ChecksumKind};
            let _ = taper_core::cue::parse(&String::from_utf8_lossy(&c));
            let _ = parse(ChecksumKind::Ffp, &String::from_utf8_lossy(&f));
            let _ = parse(ChecksumKind::Md5, &String::from_utf8_lossy(&m));
            if let Ok(t) = taper_core::torrent::parse(&t) {
                let _ = t.files();
                let _ = t.total_length();
            }
            let _ = taper_core::torrent::decode(&t);
            let _ = taper_core::online::parse_setlists(&String::from_utf8_lossy(&j));
            use taper_core::setlists::{date_in_text, fetch, generic, songfish, source};
            let _ = songfish::parse(&String::from_utf8_lossy(&sf), source("elgoose").unwrap());
            let pg = String::from_utf8_lossy(&pg);
            let _ = generic::parse(&pg, "https://example.org/show");
            let _ = generic::html_to_text(&pg);
            let _ = date_in_text(&pg);
            let _ = fetch::robots_allows(&pg, "/x");
            let _ = fetch::parse_wayback(&pg);
            let n = String::from_utf8_lossy(&n);
            let _ = taper_core::naming::parse(&n);
            let _ = taper_core::naming::check_identifier(&n);
            let _ = taper_core::naming::sanitize(&n);
            let _ = taper_core::naming::ShowDate::parse(&n);
        }) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Option strings typed by users (command line, settings files): every
/// parser must give a value or an error, never a crash.
#[test]
fn damaged_option_strings() {
    use taper_core::effects::{parse_pan, EqBand, FadeCurve, Normalize, Track};
    let samples = [
        "peak:1.5k:-2:1.4",
        "low-shelf:100:+3",
        "hp:40",
        "lufs:-16",
        "tp:-1",
        "2,pan=L30,gain=-3,eq=peak:1k:-2,mute,solo,invert,name=Vocal",
        "R75",
        "1:02.37",
        "1:02.375",
        "123456",
        "V0",
        "320",
        "24",
        "32f",
        "1,2,5-8",
        "tpdf",
        "sine",
    ];
    let fmt = taper_core::PcmFormat::CD;
    let hires = taper_core::PcmFormat::int(96000, 2, 24);
    let mut rng = Rng(0x6f70_7473);
    let mut failures = Vec::new();
    for case in 0..cases() * 4 {
        let base = samples[rng.below(samples.len())];
        let s = String::from_utf8_lossy(&damage(base.as_bytes(), &mut rng)).into_owned();
        if let Err(e) = guarded(format!("option case {case} ({s:?})"), move || {
            let _ = s.parse::<EqBand>();
            let _ = s.parse::<Normalize>();
            let _ = s.parse::<Track>();
            let _ = s.parse::<FadeCurve>();
            let _ = parse_pan(&s);
            let _ = taper_core::timefmt::parse_split_point(&s, fmt);
            let _ = taper_core::timefmt::parse_split_point(&s, hires);
            let _ = taper_core::timefmt::parse_cue_time(&s);
            let _ = s.parse::<taper_core::lossy::Mp3Mode>();
            let _ = s.parse::<taper_core::ops::SampleFormat>();
            let _ = s.parse::<taper_core::dsp::Dither>();
            let _ = taper_core::polywav::parse_channel_list(&s);
        }) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Deeply nested bencode must not overflow the stack.
#[test]
fn deeply_nested_torrent() {
    let mut deep = vec![b'l'; 1_000_000];
    deep.extend(std::iter::repeat_n(b'e', 1_000_000));
    guarded("nested torrent".into(), move || {
        let _ = taper_core::torrent::decode(&deep);
        let _ = taper_core::torrent::parse(&deep);
    })
    .unwrap();
}
