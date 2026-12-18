//! Splitting one recording into separate shows: a recorder left running
//! from the opening band through the headliner (often several files the
//! recorder started at its size limit, joined end to end) holds two or more
//! bands' sets, and each should be its own show, with its own folder,
//! info file and project.
//!
//! The recording is divided at some of its splits. Each part's audio is
//! copied, sample for sample, into a new Broadcast WAV in a folder of its
//! own (the recorder's metadata comes along, each part with its own time
//! reference), and a project is saved beside it: the splits that fall in
//! the part, the processing, the render settings and the show's details,
//! with the band and date given for that part. Each project then goes
//! through the usual steps; Render makes its show folder inside the part's
//! folder, next to the WAV.
//!
//! The head and tail trims are left out, and so is a set break cut out
//! before a split the recording is divided at (the changeover between
//! bands). Other set breaks stay with their part. The recording's own
//! files are only read.

use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::layout;
use crate::project::{self, Mark, Project, Recording, Show};
use crate::render::{self, Phase};

/// One show to make: its folder (made here, or empty), the band and the
/// date it was played, and the band's abbreviation for file and folder
/// names (empty: worked out as Show info does).
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub folder: PathBuf,
    pub artist: String,
    pub date: String,
    pub abbr: String,
}

impl Part {
    /// The part's show: the recording's details (venue, city, source,
    /// lineage, taper, notes, style) with this part's band and date. A
    /// different band's show doesn't keep the setlist, album title, band
    /// web site or hand-edited info file, which were the other band's.
    pub fn show(&self, of: &Show) -> Show {
        let mut show = of.clone();
        let same_band = show.artist.trim().eq_ignore_ascii_case(self.artist.trim());
        show.artist = self.artist.trim().to_string();
        show.date = self.date.trim().to_string();
        if !same_band {
            show.abbr.clear();
            show.abbr_auto = false;
            show.setlist.clear();
            show.setlist_url.clear();
            show.setlist_site.clear();
            show.setlist_page.clear();
            show.band_site.clear();
        }
        if !self.abbr.trim().is_empty() {
            show.abbr = self.abbr.trim().to_string();
            show.abbr_auto = false;
        }
        show.album.clear();
        show.info_text = None;
        show.info_base.clear();
        show
    }
}

/// Where each part of the recording runs (frames), divided at the splits
/// `at` (indices into [`Project::marks`], each after the first). The first
/// part starts at the start trim and the last ends at the end trim
/// (`None`: the end of the recording); a part divided off at a split with
/// a set break cut out before it ends where the set break starts.
pub fn spans(project: &Project, at: &[usize]) -> Result<Vec<(u64, Option<u64>)>> {
    let marks = project.marks();
    let mut at = at.to_vec();
    at.sort_unstable();
    at.dedup();
    if at.is_empty() {
        return Err(Error::msg("pick a split to divide the recording at"));
    }
    if let Some(&bad) = at.iter().find(|&&i| i == 0 || i >= marks.len()) {
        return Err(Error::msg(format!("there's no split {:02} to divide the recording at", bad + 1)));
    }
    let mut out = Vec::with_capacity(at.len() + 1);
    let mut start = project.trim.start.max(marks[0].frame);
    for &i in &at {
        let end = marks[i].end_of_previous();
        if end <= start {
            return Err(Error::msg(format!("split {:02} is before the start of the show (the start trim)", i + 1)));
        }
        out.push((start, Some(end)));
        start = marks[i].frame;
    }
    if project.trim.end.is_some_and(|e| e <= start) {
        return Err(Error::msg("the last split to divide at is past the end of the show (the end trim)"));
    }
    out.push((start, project.trim.end));
    Ok(out)
}

/// The project for one part: the splits inside `span` (moved to start
/// from 0), the original's processing and render settings, and `part`'s
/// show and folder. `files` are the part's new audio files, one per track
/// of the recording.
pub fn part_project(project: &Project, span: (u64, Option<u64>), part: &Part, files: Vec<PathBuf>) -> Project {
    let (start, end) = span;
    let splits: Vec<Mark> = project
        .marks()
        .into_iter()
        .filter(|m| m.frame >= start && end.is_none_or(|e| m.frame < e))
        .map(|m| Mark {
            frame: m.frame - start,
            // A set break cut out before a part's first split is the
            // changeover, left out of both parts.
            cut_from: m.cut_from.filter(|_| m.frame > start).map(|c| c - start),
            ..m
        })
        .collect();
    let mut p = project.clone();
    p.base = Some(part.folder.clone());
    p.files = files.clone();
    p.arrange = if files.len() > 1 { project::Arrange::Separate } else { project::Arrange::Auto };
    p.recording = Recording {
        layout: files.into_iter().map(|f| vec![f]).collect(),
        channels: project.recording.channels.clone(),
    };
    p.splits = splits;
    p.trim = Default::default();
    p.show = part.show(&project.show);
    // Render makes the show's folder inside the part's folder.
    p.render.out_dir = None;
    p.render.save_in = None;
    p.render.overwrite = false;
    p
}

/// A file name for track `lane` of `lanes` of a part in `folder`: the
/// folder's name (`goose2026-11-04.wav`), with the original file's name
/// after it when the recording has more than one track.
fn audio_name(folder: &Path, lane: usize, lanes: usize, original: &Path) -> String {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "show".into());
    if lanes == 1 {
        format!("{name}.wav")
    } else {
        let stem = original.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        crate::ops::sanitize_file_name(&format!("{name} {} {stem}.wav", lane + 1))
    }
}

/// Why these parts can't be written: a missing band or date, two parts in
/// one folder, or a folder that already holds files.
pub fn problems(parts: &[Part]) -> Vec<String> {
    let mut out = Vec::new();
    for (k, p) in parts.iter().enumerate() {
        let n = k + 1;
        if p.artist.trim().is_empty() {
            out.push(format!("show {n}: give the band"));
        }
        if p.date.trim().is_empty() {
            out.push(format!("show {n}: give the date it was played"));
        }
        let name = p.folder.file_name().map(|n| n.to_string_lossy().trim().to_string()).unwrap_or_default();
        if name.is_empty() {
            out.push(format!("show {n}: give its folder a name"));
        } else if parts[..k].iter().any(|q| q.folder == p.folder) {
            out.push(format!("show {n}: another show already goes in {name}"));
        } else if std::fs::read_dir(&p.folder).is_ok_and(|mut d| d.next().is_some()) {
            out.push(format!("show {n}: {} already has files in it; pick another name", p.folder.display()));
        }
    }
    out
}

/// Divide `project`'s recording at the splits `at` into `parts` (one more
/// than `at`): copy each part's audio into its folder and save its
/// project there. Returns the project files written. `note` hears each
/// file written; `progress` can stop it by returning an error (what is
/// written stays: nothing in the recording is changed).
pub fn divide(
    project: &Project,
    at: &[usize],
    parts: &[Part],
    mut note: impl FnMut(String),
    mut progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Vec<PathBuf>> {
    let spans = spans(project, at)?;
    if parts.len() != spans.len() {
        return Err(Error::msg(format!("{} splits make {} shows, not {}", at.len(), spans.len(), parts.len())));
    }
    if let Some(p) = problems(parts).first() {
        return Err(Error::msg(p.clone()));
    }
    let lanes: Vec<Vec<PathBuf>> = project.recording.layout.iter().filter(|t| !t.is_empty()).cloned().collect();
    if lanes.is_empty() {
        return Err(Error::msg("the project has no recording"));
    }
    let lengths = layout::track_frames(&lanes)?;
    let parts: Vec<Part> = parts
        .iter()
        .map(|p| Part { folder: std::path::absolute(&p.folder).unwrap_or_else(|_| p.folder.clone()), ..p.clone() })
        .collect();
    for p in &parts {
        std::fs::create_dir_all(&p.folder).at(&p.folder)?;
    }
    // Each track of the recording, cut into the parts (and the gaps
    // between them: a set break cut out at a divide, or nothing).
    let mut files: Vec<Vec<PathBuf>> = vec![Vec::new(); parts.len()];
    for (lane, sources) in lanes.iter().enumerate() {
        let total = lengths[lane];
        let mut bounds = Vec::new();
        let mut dests = Vec::new();
        let mut to_eof = false;
        for (k, (&(a, b), part)) in spans.iter().zip(&parts).enumerate() {
            if k == 0 {
                bounds.push(a);
            } else if bounds.last() != Some(&a) {
                // The changeover between the parts, read past.
                bounds.push(a);
                dests.push(None);
            }
            match b {
                Some(b) => bounds.push(b.min(total)),
                None => {
                    bounds.push(total);
                    to_eof = true;
                }
            }
            let name = audio_name(&part.folder, lane, lanes.len(), &sources[0]);
            let dest = part.folder.join(name);
            files[k].push(dest.clone());
            dests.push(Some(dest));
        }
        if bounds[0] > 0 {
            // The trimmed head, read past.
            bounds.insert(0, 0);
            dests.insert(0, None);
        }
        let made = render::copy_pieces(sources, &bounds, to_eof, &dests, &mut progress)?;
        for t in made {
            note(format!("wrote {}", t.path.display()));
        }
    }
    let mut written = Vec::new();
    for ((span, part), files) in spans.iter().zip(&parts).zip(files) {
        let first = files.first().cloned();
        let p = part_project(project, *span, part, files);
        let path = part.folder.join(project::file_name(&p.show, first.as_deref()));
        let text = p.to_text().map_err(|m| crate::Error::format(&path, m))?;
        crate::util::write_file_new_or_replacing(&path, false, text.as_bytes())?;
        note(format!("wrote the project {}", path.display()));
        written.push(path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{self, PcmWrite};
    use crate::format::PcmFormat;

    fn fmt() -> PcmFormat {
        PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 24, float: false }
    }

    /// A 24-bit WAV of `frames` frames whose samples count up from `start`.
    fn wav(path: &Path, start: u32, frames: u32) -> Vec<u8> {
        let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(path, fmt()).unwrap());
        let mut data = Vec::new();
        for i in start..start + frames {
            for c in 0..2u32 {
                data.extend_from_slice(&((i * 3 + c * 7) & 0xFF_FFFF).to_le_bytes()[..3]);
            }
        }
        w.write(&data).unwrap();
        w.finish().unwrap();
        data
    }

    fn pcm(path: &Path) -> Vec<u8> {
        let mut r = audio::open(path).unwrap();
        let mut out = vec![0u8; r.data_len() as usize];
        let n = audio::read_full(r.as_mut(), &mut out).unwrap();
        out.truncate(n);
        out
    }

    fn part(dir: &Path, folder: &str, band: &str) -> Part {
        Part { folder: dir.join(folder), artist: band.into(), date: "2026-11-04".into(), ..Default::default() }
    }

    #[test]
    fn two_bands_on_two_joined_files_become_two_shows_bit_for_bit() {
        let dir = tempfile::tempdir().unwrap();
        // A recorder that started a new file partway through the opener.
        let (a, b) = (dir.path().join("ZOOM0001.WAV"), dir.path().join("ZOOM0001_002.WAV"));
        let mut all = wav(&a, 0, 30_000);
        all.extend(wav(&b, 30_000, 50_000));
        let block = 6;
        let mut p = Project { recording: Recording::joined(vec![a.clone(), b.clone()]), ..Default::default() };
        p.show.venue = "The Bowl".into();
        p.show.artist = "Headliner".into();
        p.show.setlist = "Headliner song 1".into();
        p.trim.start = 1_000;
        // Opener: two tracks; changeover 40,000 to 45,000 cut out; the
        // headliner: two tracks, with a set break cut out of its own.
        p.splits = vec![
            Mark::at(0),
            Mark { title: "Opener song 2".into(), ..Mark::at(20_000) },
            Mark { cut_from: Some(40_000), title: "Headliner song 1".into(), ..Mark::at(45_000) },
            Mark { cut_from: Some(60_000), ..Mark::at(65_000) },
        ];
        let parts = [part(dir.path(), "op2026-11-04", "The Openers"), part(dir.path(), "hl2026-11-04", "Headliner")];
        let mut phases = Vec::new();
        let written = divide(
            &p,
            &[2],
            &parts,
            |_| {},
            |ph, _, _| {
                phases.push(ph);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(written.len(), 2);
        let opener = dir.path().join("op2026-11-04/op2026-11-04.wav");
        let headliner = dir.path().join("hl2026-11-04/hl2026-11-04.wav");
        assert_eq!(pcm(&opener), all[1_000 * block..40_000 * block], "the opener, after the head trim");
        assert_eq!(pcm(&headliner), all[45_000 * block..], "the headliner, after the changeover");
        // The opener's project: its splits, from 0, and its own band.
        let op = Project::open(&written[0]).unwrap();
        assert_eq!(op.recording.layout, vec![vec![opener.clone()]]);
        assert_eq!(op.show.artist, "The Openers");
        assert_eq!(op.show.venue, "The Bowl", "the rest of the show's details come along");
        assert_eq!(op.show.setlist, "", "the headliner's setlist isn't the opener's");
        let frames: Vec<u64> = op.marks().iter().map(|m| m.frame).collect();
        assert_eq!(frames, [0, 19_000]);
        assert_eq!(op.marks()[1].title, "Opener song 2");
        assert_eq!(op.trim, Default::default());
        assert_eq!(op.render.save_in, None);
        assert_eq!(op.base.as_deref(), Some(dir.path().join("op2026-11-04").as_path()));
        // The headliner's: the changeover gone, its own set break kept.
        let hl = Project::open(&written[1]).unwrap();
        let marks = hl.marks();
        assert_eq!(
            marks.iter().map(|m| (m.frame, m.cut_from)).collect::<Vec<_>>(),
            [(0, None), (20_000, Some(15_000))]
        );
        assert_eq!(marks[0].title, "Headliner song 1");
        assert_eq!(hl.show.setlist, "Headliner song 1", "the same band keeps it");
        assert!(written[1].file_name().unwrap().to_string_lossy().contains("Headliner"));
        assert!(phases.contains(&Phase::Writing(1)));
        // Nothing is replaced: doing it again is refused.
        let err = divide(&p, &[2], &parts, |_| {}, |_, _, _| Ok(())).unwrap_err();
        assert!(err.to_string().contains("already has files"), "{err}");
    }

    #[test]
    fn a_festival_stage_recorded_all_day_becomes_a_show_per_act() {
        // Six acts, never stopped between them, a changeover cut out
        // before each act after the first.
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("stage.wav");
        let all = wav(&f, 0, 60_000);
        let mut splits = vec![Mark::at(0)];
        for k in 1..6u64 {
            splits.push(Mark { cut_from: Some(k * 10_000 - 1_000), ..Mark::at(k * 10_000) });
            // A song split inside each act stays with it.
            splits.push(Mark::at(k * 10_000 + 5_000));
        }
        let p = Project { recording: Recording::file(&f), splits, ..Default::default() };
        let marks = p.marks();
        let at: Vec<usize> = (1..marks.len()).filter(|&i| marks[i].cut_from.is_some()).collect();
        assert_eq!(at.len(), 5);
        let parts: Vec<Part> = (0..6).map(|k| part(dir.path(), &format!("act{k}"), &format!("Act {k}"))).collect();
        let written = divide(&p, &at, &parts, |_| {}, |_, _, _| Ok(())).unwrap();
        assert_eq!(written.len(), 6);
        for k in 0..6usize {
            let got = pcm(&dir.path().join(format!("act{k}/act{k}.wav")));
            let end = if k == 5 { 60_000 } else { (k + 1) * 10_000 - 1_000 };
            assert_eq!(got, all[k * 10_000 * 6..end * 6], "act {k}, without the changeover after it");
            let q = Project::open(&written[k]).unwrap();
            assert_eq!(q.show.artist, format!("Act {k}"));
            let frames: Vec<u64> = q.marks().iter().map(|m| m.frame).collect();
            let want: Vec<u64> = if k == 0 { vec![0] } else { vec![0, 5_000] };
            assert_eq!(frames, want);
            assert!(q.marks().iter().all(|m| m.cut_from.is_none()), "the changeovers are in no show");
        }
    }

    #[test]
    fn the_recorders_time_reference_follows_each_part() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("rec.wav");
        let data = wav(&dir.path().join("plain.wav"), 0, 20_000);
        let meta = crate::bwf::RecorderMeta {
            sample_rate: 48000,
            bext: Some(crate::bwf::Bext { time_reference: 48000 * 3600, ..Default::default() }),
            ..Default::default()
        };
        let mut w = crate::wav::WavWriter::create_with(&src, fmt(), Some(&meta), None).unwrap();
        w.write(&data).unwrap();
        Box::new(w).finish().unwrap();
        let p = Project {
            recording: Recording::file(&src),
            splits: vec![Mark::at(0), Mark::at(12_000)],
            ..Default::default()
        };
        let parts = [part(dir.path(), "a", "A"), part(dir.path(), "b", "B")];
        divide(&p, &[1], &parts, |_| {}, |_, _, _| Ok(())).unwrap();
        let tr = |f: &Path| crate::bwf::RecorderMeta::read(f).unwrap().unwrap().bext.unwrap().time_reference;
        assert_eq!(tr(&dir.path().join("a/a.wav")), 48000 * 3600);
        assert_eq!(tr(&dir.path().join("b/b.wav")), 48000 * 3600 + 12_000);
    }

    #[test]
    fn spans_and_problems() {
        let mut p = Project { splits: vec![Mark::at(0), Mark::at(100), Mark::at(200)], ..Default::default() };
        p.trim.end = Some(300);
        assert_eq!(spans(&p, &[1, 2]).unwrap(), [(0, Some(100)), (100, Some(200)), (200, Some(300))]);
        assert!(spans(&p, &[]).is_err());
        assert!(spans(&p, &[0]).is_err());
        p.trim.start = 150;
        assert!(spans(&p, &[1]).unwrap_err().to_string().contains("before the start"));
        let dir = tempfile::tempdir().unwrap();
        let mut a = part(dir.path(), "x", "");
        a.date.clear();
        let b = part(dir.path(), "x", "B");
        let found = problems(&[a, b]);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].contains("band") && found[1].contains("date") && found[2].contains("another show"));
    }
}
