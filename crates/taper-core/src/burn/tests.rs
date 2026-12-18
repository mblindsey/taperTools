use super::*;
use crate::disc::{Toc, TocTrack, LEAD_IN};
use crate::ops::OutputSpec;
use crate::rip::DriveToc;
use crate::{OutputFormat, PcmFormat};
use std::path::Path;

/// Deterministic noise, `bytes` long (whole samples).
fn noise(bytes: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    (0..bytes)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

fn wav(path: &Path, data: &[u8]) {
    let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
    crate::ops::write_audio(path, &spec, PcmFormat::CD, None, |w| w.write(data)).unwrap();
}

fn read_all(p: &Path) -> Vec<u8> {
    let mut r = crate::audio::open(p).unwrap();
    let mut out = Vec::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = r.read(&mut buf).unwrap();
        if n == 0 {
            return out;
        }
        out.extend_from_slice(&buf[..n]);
    }
}

fn stream_all(plan: &Plan, offset: i32) -> Vec<u8> {
    let mut s = plan.stream(offset);
    let mut v = vec![0u8; s.total() as usize];
    s.read(&mut v).unwrap();
    v
}

const S: usize = SECTOR;

#[test]
fn files_burn_gapless_and_sector_boundary_errors_stay_seamless() {
    let dir = tempfile::tempdir().unwrap();
    // Track 1 ends 100 samples into a sector: an SBE.
    let a = noise(400 * S + 400, 1);
    let b = noise(350 * S, 2);
    let c = noise(320 * S + 8, 3);
    for (n, d) in [("01 a.wav", &a), ("02 b.wav", &b), ("03 c.wav", &c)] {
        wav(&dir.path().join(n), d);
    }
    let plan = plan(&[dir.path().to_path_buf()]).unwrap();
    assert!(plan.problems().is_empty());
    let l = &plan.layout;
    assert_eq!(l.tracks.len(), 3);
    assert_eq!(l.tracks.iter().map(|t| t.pregap).collect::<Vec<_>>(), vec![0, 0, 0]);
    // Track 2 is marked at the start of the sector its audio starts in.
    assert_eq!(l.starts(), vec![0, 400, 750]);
    assert_eq!(l.total_sectors(), 1071);
    assert!(plan.notes.iter().any(|n| n.contains("track 2 starts 100 samples into a CD sector")), "{:?}", plan.notes);
    assert!(plan.notes.iter().any(|n| n.contains("silence end the disc")));
    // The audio is the files end to end, then silence to the sector.
    let all = stream_all(&plan, 0);
    let mut want = [a, b, c].concat();
    want.resize(1071 * S, 0);
    assert_eq!(all, want);
}

/// A single-file show with every kind of gap, burned on the demo burner
/// and ripped back: the rip gives the planned tracks, gaps and names.
#[test]
fn cue_sheet_burns_with_gaps_hidden_audio_flags_and_cd_text() {
    let dir = tempfile::tempdir().unwrap();
    let show = noise(2000 * S, 9);
    wav(&dir.path().join("show.wav"), &show);
    // 100 sectors hidden before track 1; track 2's 75-sector gap holds
    // audio (INDEX 00); track 3 gets 150 sectors of silence (PREGAP).
    let cue = "PERFORMER \"The Example Band\"\nTITLE \"1987-11-20 The Old Hall\"\nFILE \"show.wav\" WAVE\n\
               TRACK 01 AUDIO\n  TITLE \"Opening Jam\"\n  INDEX 01 00:01:25\n\
               TRACK 02 AUDIO\n  TITLE \"River Song\"\n  FLAGS PRE\n  INDEX 00 00:08:00\n  INDEX 01 00:09:00\n  INDEX 02 00:10:00\n\
               TRACK 03 AUDIO\n  TITLE \"Encore\"\n  PREGAP 00:02:00\n  INDEX 01 00:18:00\n";
    std::fs::write(dir.path().join("show.cue"), cue).unwrap();
    let plan = plan_cue(&dir.path().join("show.cue")).unwrap();
    let l = &plan.layout;
    assert!(plan.problems().is_empty(), "{:?}", plan.problems());
    assert_eq!(l.hidden(), 100);
    assert_eq!(l.tracks[1].pregap, 75);
    assert_eq!(l.tracks[1].indices, vec![75]);
    assert!(l.tracks[1].pre_emphasis);
    assert_eq!(l.tracks[2].pregap, 150);
    assert_eq!(l.starts(), vec![100, 675, 1500]);
    assert_eq!(l.total_sectors(), 2000 + 150);
    assert_eq!(l.tracks[2].performer.as_deref(), Some("The Example Band"));
    // The silence of track 3's PREGAP is in the stream.
    let all = stream_all(&plan, 0);
    assert_eq!(&all[..1350 * S], &show[..1350 * S]);
    assert!(all[1350 * S..1500 * S].iter().all(|&b| b == 0));
    assert_eq!(&all[1500 * S..], &show[1350 * S..]);

    let out = tempfile::tempdir().unwrap();
    let mut burner = DemoBurner { dir: out.path().to_path_buf() };
    let rep = burn(&mut burner, &plan, &BurnOptions::default(), &mut |_| {}, &|| false).unwrap();
    assert!(rep.ok, "{}", rep.log_text);
    let v = rep.verify.unwrap();
    assert!(v.toc_ok);
    assert_eq!(v.tracks.len(), 4, "{v:?}");
    assert!(rep.log_text.contains("Verified: the disc holds the show bit for bit"));
    assert_eq!(rip::check_log(&rep.log_text), rip::LogCheck::Unchanged);

    // Rip it back: same tracks, CRCs, names, flags and gaps.
    let mut drive = rip::open_demo_folder(out.path()).unwrap();
    let rdir = tempfile::tempdir().unwrap();
    let ropts = rip::RipOptions {
        offset: 0,
        read: rip::ReadOptions { cache_flush_sectors: 30, ..Default::default() },
        spec: OutputSpec { format: OutputFormat::Wav, ..Default::default() },
        dir: rdir.path().to_path_buf(),
        info: None,
        tracks: vec![],
        deemphasize: false,
        speed: None,
        image: false,
    };
    let ripped = rip::rip(drive.as_mut(), &ropts, &mut |_| {}, &|| false).unwrap();
    let want: Vec<(u8, u32)> = plan.track_crcs().unwrap();
    let got: Vec<(u8, u32)> = ripped.tracks.iter().map(|t| (t.number, t.crc32)).collect();
    assert_eq!(got, want);
    assert!(ripped.log_text.contains("The Example Band - 1987-11-20 The Old Hall"), "{}", ripped.log_text);
    let cue = std::fs::read_to_string(
        ripped.folder.join(format!("{}.cue", ripped.folder.file_name().unwrap().to_string_lossy())),
    )
    .unwrap();
    assert!(cue.contains("TITLE \"River Song\""), "{cue}");
    assert!(cue.contains("FLAGS PRE"), "{cue}");

    // Ripped as one disc image, its cue sheet plans the same disc.
    let idir = tempfile::tempdir().unwrap();
    let mut drive = rip::open_demo_folder(out.path()).unwrap();
    let iopts = rip::RipOptions { dir: idir.path().to_path_buf(), image: true, ..ropts };
    let image = rip::rip(drive.as_mut(), &iopts, &mut |_| {}, &|| false).unwrap();
    assert!(image.ok, "{}", image.log_text);
    let got: Vec<(u8, u32)> = image.tracks.iter().map(|t| (t.number, t.crc32)).collect();
    assert_eq!(got, want);
    let stem = image.folder.file_name().unwrap().to_string_lossy().into_owned();
    let files: Vec<_> = std::fs::read_dir(&image.folder).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(files.iter().filter(|f| f.to_string_lossy().ends_with(".wav")).count(), 1, "{files:?}");
    let again = plan_cue(&image.folder.join(format!("{stem}.cue"))).unwrap();
    assert_eq!(again.layout.starts(), plan.layout.starts());
    assert_eq!(again.layout.hidden(), plan.layout.hidden());
    assert_eq!(again.track_crcs().unwrap(), want);
    assert!(again.layout.tracks[1].pre_emphasis);
    assert_eq!(again.layout.tracks[1].title.as_deref(), Some("River Song"));
}

/// A disc in memory: what a burner wrote, `late` samples later than it
/// was sent, read by a drive that reads `read_late` samples late.
struct MemDisc {
    data: Vec<u8>,
    starts: Vec<u32>,
    late: i64,
    read_late: i64,
    blank: bool,
    kind: MediaKind,
    capacity: Option<u32>,
}

impl Burner for MemDisc {
    fn name(&self) -> String {
        "MEM BURNER".into()
    }
    fn media(&mut self) -> Result<Media> {
        Ok(Media { kind: self.kind, blank: self.blank, capacity: self.capacity })
    }
    fn blank(&mut self, _fast: bool, _p: &mut dyn FnMut(Progress)) -> Result<()> {
        self.blank = true;
        Ok(())
    }
    fn write(
        &mut self,
        layout: &DiscLayout,
        audio: &mut PlanStream,
        _o: &WriteOptions,
        _p: &mut dyn FnMut(Progress),
        _c: &dyn Fn() -> bool,
    ) -> Result<()> {
        let mut sent = vec![0u8; layout.total_sectors() as usize * S];
        audio.read(&mut sent)?;
        let shift = self.late * 4;
        self.data = (0..sent.len() as i64)
            .map(|i| if i - shift >= 0 && i - shift < sent.len() as i64 { sent[(i - shift) as usize] } else { 0 })
            .collect();
        self.starts = layout.starts();
        self.blank = false;
        Ok(())
    }
    fn reader(&mut self) -> Result<Box<dyn Drive>> {
        Ok(Box::new(MemReader { data: self.data.clone(), starts: self.starts.clone(), late: self.read_late }))
    }
}

struct MemReader {
    data: Vec<u8>,
    starts: Vec<u32>,
    late: i64,
}

impl Drive for MemReader {
    fn name(&self) -> String {
        "MEM READER".into()
    }
    fn read_toc(&mut self) -> Result<DriveToc> {
        let tracks = self
            .starts
            .iter()
            .enumerate()
            .map(|(i, &s)| TocTrack { number: i as u8 + 1, start: s + LEAD_IN, audio: true })
            .collect::<Vec<_>>();
        let control = vec![0; tracks.len()];
        Ok(DriveToc { toc: Toc { tracks, leadout: (self.data.len() / S) as u32 + LEAD_IN }, control })
    }
    fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()> {
        if lba as usize * S + buf.len() > self.data.len() {
            return Err(Error::msg("no overread"));
        }
        for (i, b) in buf.iter_mut().enumerate() {
            let p = lba as i64 * S as i64 + i as i64 - self.late * 4;
            *b = if p >= 0 && (p as usize) < self.data.len() { self.data[p as usize] } else { 0 };
        }
        Ok(())
    }
}

/// A one-file show is cut into a segment per track; the file is read
/// through once, not reopened (and decoded from the start again) at each
/// track, which stalled the stream the burner waits on.
#[test]
fn a_single_file_show_is_read_through_once() {
    let dir = tempfile::tempdir().unwrap();
    let show = noise(1500 * S, 4);
    wav(&dir.path().join("show.wav"), &show);
    let cue = "FILE \"show.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    \
               INDEX 01 00:06:00\n  TRACK 03 AUDIO\n    PREGAP 00:01:00\n    INDEX 01 00:12:00\n  TRACK 04 AUDIO\n    \
               INDEX 01 00:16:00\n";
    std::fs::write(dir.path().join("show.cue"), cue).unwrap();
    let plan = plan_cue(&dir.path().join("show.cue")).unwrap();
    assert!(plan.segments.len() >= 4, "{:?}", plan.segments);
    super::OPENS.with(|c| c.set(0));
    let all = stream_all(&plan, 0);
    assert_eq!(super::OPENS.with(|c| c.get()), 1);
    assert_eq!(&all[..900 * S], &show[..900 * S]);
    assert!(all[900 * S..975 * S].iter().all(|&b| b == 0));
    assert_eq!(&all[975 * S..], &show[900 * S..]);
}

fn three_tracks(dir: &Path) -> Plan {
    for (i, n) in [500usize, 400, 450].iter().enumerate() {
        wav(&dir.join(format!("{:02}.wav", i + 1)), &noise(n * S, i as u32 + 20));
    }
    plan(&[dir.to_path_buf()]).unwrap()
}

fn mem(late: i64, read_late: i64) -> MemDisc {
    MemDisc {
        data: vec![],
        starts: vec![],
        late,
        read_late,
        blank: true,
        kind: MediaKind::CdR,
        capacity: Some(CAPACITY_80),
    }
}

#[test]
fn verify_finds_the_write_offset_and_burning_with_it_is_exact() {
    let dir = tempfile::tempdir().unwrap();
    let plan = three_tracks(dir.path());
    // A burner that writes 40 samples late; the drive reads 6 samples late
    // and its read offset (+6) is known.
    let mut b = mem(40, 6);
    let opts = BurnOptions { read_offset: Some(6), ..Default::default() };
    let rep = burn(&mut b, &plan, &opts, &mut |_| {}, &|| false).unwrap();
    assert!(!rep.ok);
    let v = rep.verify.unwrap();
    assert!(v.toc_ok);
    assert_eq!(v.shift, Some(40), "{v:?}");
    assert_eq!(v.suggested_write_offset, Some(40));
    assert!(rep.log_text.contains("write offset correction is +40"), "{}", rep.log_text);
    // Burned again with the correction, the disc is exact (the drive
    // can't read the lead-out, so its last 6 samples aren't compared).
    let mut b = mem(40, 6);
    let opts = BurnOptions { read_offset: Some(6), write_offset: 40, ..Default::default() };
    let rep = burn(&mut b, &plan, &opts, &mut |_| {}, &|| false).unwrap();
    assert!(rep.ok, "{}", rep.log_text);
    assert_eq!(rep.verify.unwrap().edge_samples, 6 + 40);
    // A negative lateness too.
    let mut b = mem(-25, 0);
    let opts = BurnOptions { read_offset: Some(0), ..Default::default() };
    let rep = burn(&mut b, &plan, &opts, &mut |_| {}, &|| false).unwrap();
    assert_eq!(rep.verify.unwrap().suggested_write_offset, Some(-25));
}

/// With the reading drive's read offset unknown, a shift found reading
/// back may be that read offset, not the burner's: none is suggested (the
/// desktop app offered "Use it" for the drive's read offset, which would
/// have shifted every later burn).
#[test]
fn no_write_offset_is_suggested_when_the_read_offset_is_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let plan = three_tracks(dir.path());
    // The burner writes exactly; the drive reads 6 samples late.
    let mut b = mem(0, 6);
    let rep = burn(&mut b, &plan, &BurnOptions::default(), &mut |_| {}, &|| false).unwrap();
    let v = rep.verify.unwrap();
    assert_eq!(v.shift, Some(6), "{v:?}");
    assert_eq!(v.suggested_write_offset, None);
    assert!(rep.log_text.contains("read offset isn't set"), "{}", rep.log_text);
}

#[test]
fn write_offset_shifts_the_audio_sent() {
    let dir = tempfile::tempdir().unwrap();
    let plan = three_tracks(dir.path());
    let base = stream_all(&plan, 0);
    let late = stream_all(&plan, 10);
    assert_eq!(&late[..late.len() - 40], &base[40..]);
    assert!(late[late.len() - 40..].iter().all(|&b| b == 0));
    let early = stream_all(&plan, -10);
    assert!(early[..40].iter().all(|&b| b == 0));
    assert_eq!(&early[40..], &base[..base.len() - 40]);
}

#[test]
fn burns_that_cant_work_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let plan = three_tracks(dir.path());
    let run = |b: &mut MemDisc, o: &BurnOptions| {
        burn(b, &plan, o, &mut |_| {}, &|| false).map(|_| ()).unwrap_err().to_string()
    };
    let mut b = mem(0, 0);
    b.blank = false;
    assert!(run(&mut b, &BurnOptions::default()).contains("already been written"));
    b.kind = MediaKind::CdRw;
    assert!(run(&mut b, &BurnOptions::default()).contains("isn't blank"));
    // Blanked first, it burns.
    let o = BurnOptions { blank: Some(true), ..Default::default() };
    let r = burn(&mut b, &plan, &o, &mut |_| {}, &|| false).unwrap();
    assert!(r.ok, "{}", r.log_text);
    let mut b = mem(0, 0);
    b.capacity = Some(1000);
    assert!(run(&mut b, &BurnOptions::default()).contains("split it over two discs"));
    // A used CD-RW the show can't fit isn't blanked for nothing.
    let mut b = mem(0, 0);
    b.capacity = Some(1000);
    b.kind = MediaKind::CdRw;
    b.blank = false;
    assert!(run(&mut b, &o).contains("split it over two discs"));
    assert!(!b.blank, "the CD-RW was blanked before the show was found too long");
    let mut b = mem(0, 0);
    b.kind = MediaKind::None;
    assert!(run(&mut b, &BurnOptions::default()).contains("no disc"));

    // Too-short tracks and non-CD audio.
    let d2 = tempfile::tempdir().unwrap();
    wav(&d2.path().join("01.wav"), &noise(500 * S, 1));
    wav(&d2.path().join("02.wav"), &noise(100 * S, 2));
    wav(&d2.path().join("03.wav"), &noise(500 * S, 3));
    let p = super::plan(&[d2.path().to_path_buf()]).unwrap();
    assert!(p.problems().iter().any(|x| x.contains("track 2 is 0:01.25")), "{:?}", p.problems());

    // 4 seconds to the next track's index 01, but under 4 seconds to its
    // gap (index 00): a burner would pad it with silence.
    let d4 = tempfile::tempdir().unwrap();
    wav(&d4.path().join("show.wav"), &noise(1000 * S, 4));
    let cue = "FILE \"show.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n\
               TRACK 02 AUDIO\n    INDEX 00 00:02:50\n    INDEX 01 00:04:50\n";
    std::fs::write(d4.path().join("show.cue"), cue).unwrap();
    let p = plan_cue(&d4.path().join("show.cue")).unwrap();
    assert_eq!((p.layout.tracks[0].length, p.layout.tracks[1].pregap), (200, 150));
    assert!(
        p.problems().iter().any(|x| x.contains("track 1 is 0:02.50 without the gap after it")),
        "{:?}",
        p.problems()
    );
    let d3 = tempfile::tempdir().unwrap();
    let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
    let hi = PcmFormat { sample_rate: 48000, ..PcmFormat::CD };
    crate::ops::write_audio(&d3.path().join("x.wav"), &spec, hi, None, |w| w.write(&noise(48000 * 4 * 5, 4))).unwrap();
    assert!(super::plan(&[d3.path().join("x.wav")]).unwrap_err().to_string().contains("isn't CD audio"));
}

#[test]
fn a_cue_sheet_for_wavs_finds_the_flacs_and_keeps_gaps_in_the_file_before() {
    let dir = tempfile::tempdir().unwrap();
    // Gaps kept at the end of the file before (EAC's default), and the
    // cue still names .wav while the show is now FLAC.
    let a = noise(400 * S, 5);
    let b = noise(380 * S, 6);
    let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
    for (n, d) in [("01.flac", &a), ("02.flac", &b)] {
        crate::ops::write_audio(&dir.path().join(n), &spec, PcmFormat::CD, None, |w| w.write(d)).unwrap();
    }
    let cue =
        "FILE \"01.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 00 00:04:25\n\
               FILE \"02.wav\" WAVE\n    INDEX 01 00:00:00\n";
    std::fs::write(dir.path().join("x.cue"), cue).unwrap();
    let p = plan_cue(&dir.path().join("x.cue")).unwrap();
    assert_eq!(p.layout.tracks[1].pregap, 400 - 325);
    assert_eq!(p.layout.starts(), vec![0, 400]);
    assert_eq!(stream_all(&p, 0), [a, b].concat());
    assert_eq!(read_all(&dir.path().join("02.flac")).len(), 380 * S);
}

#[test]
fn a_cue_sheet_only_names_files_in_its_own_folder() {
    let dir = tempfile::tempdir().unwrap();
    let show = dir.path().join("show");
    std::fs::create_dir_all(show.join("disc 1")).unwrap();
    std::fs::write(dir.path().join("private.wav"), b"x").unwrap();
    std::fs::write(show.join("t01.flac"), b"x").unwrap();
    std::fs::write(show.join("disc 1").join("t02.wav"), b"x").unwrap();
    // In the folder, below it, and a WAV name finding the FLAC beside it.
    assert_eq!(find_cue_file(&show, "t01.flac").unwrap(), show.join("t01.flac"));
    assert_eq!(find_cue_file(&show, "t01.wav").unwrap(), show.join("t01.flac"));
    assert_eq!(find_cue_file(&show, "disc 1/t02.wav").unwrap(), show.join("disc 1").join("t02.wav"));
    // Never above it, whichever way it's written.
    for name in ["../private.wav", "..\\private.wav", "disc 1/../../private.wav"] {
        let e = find_cue_file(&show, name).unwrap_err().to_string();
        assert!(e.contains("isn't in the cue sheet's folder"), "{name}: {e}");
    }
    // An absolute path is taken as inside the folder, where it isn't.
    let abs = dir.path().join("private.wav");
    assert!(find_cue_file(&show, abs.to_str().unwrap()).is_err());
}
