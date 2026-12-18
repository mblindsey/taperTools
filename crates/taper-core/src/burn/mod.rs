//! Burning shows to audio CD, disc-at-once, to the standard of EAC's CD
//! writer: exact gaps (with or without audio in them), hidden audio before
//! track 1, CD-Text, pre-emphasis and copy flags, a write offset
//! correction, and a secure re-read of the burned disc that checks every
//! track's CRC against the source.
//!
//! How a burn works ([`burn`]):
//!
//! 1. A [`Plan`] is made from a cue sheet ([`plan_cue`]) or from one file
//!    per track ([`plan_files`]): the disc's layout ([`DiscLayout`]: each
//!    track's pregap, length, index points, flags and CD-Text) and where
//!    its audio comes from. Tracks that don't start on a CD sector
//!    boundary are marked at the start of their sector, so the audio stays
//!    gapless and nothing is padded between tracks: burning disc-at-once
//!    is what keeps sector boundary errors from clicking.
//! 2. The drive's disc is checked (blank CD-R or CD-RW, room for the
//!    show) and, if asked, a CD-RW is blanked first.
//! 3. The audio is written by the system's own CD writer behind the
//!    [`Burner`] trait: libburn on Linux (built into TaperBench), Disc
//!    Recording on macOS, IMAPI2 on Windows (which can't mark gaps as
//!    index 00 or write CD-Text: [`Burner::marks_gaps`],
//!    [`Burner::writes_cd_text`]). The write offset correction
//!    ([`BurnOptions::write_offset`]) shifts the audio as it's sent.
//! 4. With [`BurnOptions::verify`], the disc is read back securely by the
//!    ripper ([`verify`]), with the drive's read offset, and each track's
//!    CRC compared with the source's. If they differ by a constant shift,
//!    the write offset that would fix it is worked out.
//!
//! As with ripping, burning is for live recordings: it writes the audio
//! and names it is given, with no lookups.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::rip::{self, Drive, Progress, SECTOR};

/// Sectors of silence every disc has before track 1 (2 seconds), which
/// the writer adds by itself.
pub const LEAD_GAP: u32 = 150;
/// The shortest track a CD may have: 4 seconds.
pub const MIN_TRACK: u32 = 300;
/// Most tracks on a CD.
pub const MAX_TRACKS: usize = 99;
/// What an 80-minute CD-R holds, in sectors of audio after the 2-second
/// gap (79:57.74: its lead-out may start at 79:59.74 at the latest), when
/// the disc can't say. The same figure Show info and Render plan discs by
/// ([`crate::infofile::disc_capacity`]).
pub const CAPACITY_80: u32 = 79 * 4500 + 57 * 75 + 74;

// ---------------------------------------------------------------- layout

/// One track as it goes on the disc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutTrack {
    pub number: u8,
    /// Sectors of index 00 before index 01: the gap, with whatever audio
    /// the source has there. For track 1 it is hidden audio a player only
    /// reaches by rewinding (beyond the 2 silent seconds every disc has).
    pub pregap: u32,
    /// Sectors from index 01 to the next track's index 00 (or the end).
    pub length: u32,
    /// Index 02, 03 ...: sectors after index 01.
    pub indices: Vec<u32>,
    pub pre_emphasis: bool,
    /// Digital copy permitted (`FLAGS DCP`).
    pub copy_permitted: bool,
    pub title: Option<String>,
    pub performer: Option<String>,
}

/// A whole disc: its tracks in order and its CD-Text names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscLayout {
    pub tracks: Vec<LayoutTrack>,
    pub title: Option<String>,
    pub performer: Option<String>,
}

impl DiscLayout {
    /// Sectors of audio from the disc's start (LBA 0) to its end.
    pub fn total_sectors(&self) -> u32 {
        self.tracks.iter().map(|t| t.pregap + t.length).sum()
    }

    /// Where each track's index 01 is, in sectors from the disc's start.
    pub fn starts(&self) -> Vec<u32> {
        let mut at = 0;
        self.tracks
            .iter()
            .map(|t| {
                at += t.pregap;
                let s = at;
                at += t.length;
                s
            })
            .collect()
    }

    /// Hidden audio before track 1, in sectors.
    pub fn hidden(&self) -> u32 {
        self.tracks.first().map_or(0, |t| t.pregap)
    }

    /// Whether any track or the disc has a name for CD-Text.
    pub fn has_cd_text(&self) -> bool {
        self.title.is_some() || self.performer.is_some() || self.tracks.iter().any(|t| t.title.is_some())
    }

    /// CD-Text as the disc stores it (READ TOC format 5): the same packs
    /// the ripper reads.
    pub fn cd_text_packs(&self) -> Vec<u8> {
        let mut titles = vec![self.title.clone()];
        titles.extend(self.tracks.iter().map(|t| t.title.clone()));
        let mut performers = vec![self.performer.clone()];
        performers.extend(self.tracks.iter().map(|t| t.performer.clone()));
        rip::details::encode_cd_text(&titles, &performers)
    }

    /// The byte ranges a rip makes of the disc (index 01 to the next
    /// track's index 01, gaps kept at the end of the track before), with
    /// hidden audio before track 1 first when there is any.
    pub fn rip_ranges(&self) -> Vec<(u8, u64, u64)> {
        let starts = self.starts();
        let total = self.total_sectors() as u64 * SECTOR as u64;
        let mut v = Vec::new();
        if self.hidden() > 0 {
            v.push((0, 0, self.hidden() as u64 * SECTOR as u64));
        }
        for (i, t) in self.tracks.iter().enumerate() {
            let s = starts[i] as u64 * SECTOR as u64;
            let e = starts.get(i + 1).map_or(total, |&n| n as u64 * SECTOR as u64);
            v.push((t.number, s, e - s));
        }
        v
    }
}

// ---------------------------------------------------------------- plans

/// Where a stretch of the disc's audio comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// `len` bytes of a file's audio, from byte `from` of its PCM.
    Audio { path: PathBuf, from: u64, len: u64 },
    /// `len` bytes of digital silence.
    Silence { len: u64 },
}

impl Segment {
    fn len(&self) -> u64 {
        match self {
            Segment::Audio { len, .. } | Segment::Silence { len } => *len,
        }
    }
}

/// A disc to burn: its layout and its audio.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub layout: DiscLayout,
    /// The disc's audio, in order, `layout.total_sectors()` sectors in all.
    pub segments: Vec<Segment>,
    /// Things worth knowing that don't stop the burn (tracks off sector
    /// boundaries, silence added at the end).
    pub notes: Vec<String>,
}

impl Plan {
    /// The disc's layout as text: length, then each track's start, length,
    /// gap and flags, then the notes. The burn log starts with it.
    pub fn describe(&self) -> String {
        let l = &self.layout;
        let mut s = format!("Length:             {}\n\n", rip::position(l.total_sectors()));
        s.push_str("Track  Start     Length    Pregap    Flags\n");
        let starts = l.starts();
        if l.hidden() > 0 {
            s.push_str(&format!(
                "   00  0:00.00   {:<8}            (hidden, before track 1)\n",
                rip::position(l.hidden())
            ));
        }
        for (t, st) in l.tracks.iter().zip(starts) {
            let gap = if t.number > 1 && t.pregap > 0 { rip::position(t.pregap) } else { String::new() };
            let flags = [(t.pre_emphasis, "PRE"), (t.copy_permitted, "DCP")]
                .iter()
                .filter(|f| f.0)
                .map(|f| f.1)
                .collect::<Vec<_>>()
                .join(" ");
            let row = format!(
                "   {:02}  {:<8}  {:<8}  {:<8}  {flags}",
                t.number,
                rip::position(st),
                rip::position(t.length),
                gap
            );
            s.push_str(row.trim_end());
            s.push('\n');
        }
        for n in &self.notes {
            s.push_str(&format!("\nNote: {n}.\n"));
        }
        s
    }

    /// Problems that stop a burn: too many tracks, or tracks shorter than
    /// a CD allows.
    pub fn problems(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.layout.tracks.is_empty() {
            v.push("there are no tracks to burn".to_string());
        }
        if self.layout.tracks.len() > MAX_TRACKS {
            v.push(format!("{} tracks: a CD holds at most {MAX_TRACKS}", self.layout.tracks.len()));
        }
        let n = self.layout.tracks.len();
        for (i, t) in self.layout.tracks.iter().enumerate() {
            // A track's own length on the disc runs to the next index 01.
            let own = t.length + self.layout.tracks.get(i + 1).map_or(0, |n| n.pregap);
            // Burners also count a track from its own gap (index 00) to the
            // next one's, and libburn pads one shorter than 4 seconds there
            // with silence, shifting every track after it: so that must be
            // 4 seconds too.
            let from_gap = t.pregap + t.length;
            let short = own.min(from_gap);
            if short < MIN_TRACK && !(i + 1 == n && n == 1 && own == 0) {
                v.push(format!(
                    "track {} is {}{}: a CD track must be at least 4 seconds (join it to the one before or after)",
                    t.number,
                    rip::position(short),
                    if from_gap < own { " without the gap after it" } else { "" }
                ));
            }
        }
        v
    }

    /// The disc's audio, read in order, shifted by `write_offset` samples
    /// (see [`BurnOptions::write_offset`]).
    pub fn stream(&self, write_offset: i32) -> PlanStream {
        PlanStream::new(self.segments.clone(), self.layout.total_sectors() as u64 * SECTOR as u64, write_offset)
    }

    /// CRC32 of each range of [`DiscLayout::rip_ranges`] of the audio as
    /// planned (number, CRC), as a rip of the burned disc should give.
    pub fn track_crcs(&self) -> Result<Vec<(u8, u32)>> {
        let ranges = self.layout.rip_ranges();
        let mut crcs = rip::RangeCrcs::new(&ranges.iter().map(|r| (r.1 as i64, r.2)).collect::<Vec<_>>());
        let mut s = self.stream(0);
        let mut buf = vec![0u8; 64 * SECTOR];
        let mut pos = 0u64;
        while pos < s.total {
            let n = (s.total - pos).min(buf.len() as u64) as usize;
            s.read(&mut buf[..n])?;
            crcs.feed(pos, &buf[..n]);
            pos += n as u64;
        }
        Ok(ranges.iter().map(|r| r.0).zip(crcs.finish()).collect())
    }

    /// The audio of one stretch of the disc as planned.
    pub fn bytes(&self, from: u64, len: u64) -> Result<Vec<u8>> {
        let mut s = self.stream(0);
        s.skip(from)?;
        let mut out = vec![0u8; len as usize];
        s.read(&mut out)?;
        Ok(out)
    }
}

#[cfg(test)]
thread_local! {
    /// Files opened by [`open_cd`] on this thread (tests count them).
    pub(crate) static OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Opens an audio file for burning: it must be CD audio.
fn open_cd(path: &Path) -> Result<Box<dyn crate::audio::PcmRead>> {
    #[cfg(test)]
    OPENS.with(|c| c.set(c.get() + 1));
    let r = crate::audio::open(path)?;
    if !r.format().is_cd_quality() {
        return Err(Error::msg(format!(
            "{}: {} isn't CD audio (16-bit, 44.1 kHz, stereo). Convert it first (Tools › Convert, or resample)",
            path.display(),
            r.format()
        )));
    }
    Ok(r)
}

/// The file a cue sheet names, or one beside it with the same name and
/// another audio extension (a cue made for WAVs, with the show now in FLAC).
///
/// Only files in the cue sheet's folder (or below it) are used, as with
/// checksum files: a cue sheet from someone else can't name `../..` or an
/// absolute path and get audio from elsewhere on the computer burned.
fn find_cue_file(dir: &Path, name: &str) -> Result<PathBuf> {
    let Some(p) = crate::util::find_listed(dir, name) else {
        return Err(Error::msg(format!("the cue sheet names {name:?}, which isn't in the cue sheet's folder")));
    };
    if p.is_file() {
        return Ok(p);
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let folder = p.parent().unwrap_or(dir);
    for ext in crate::audio::AUDIO_EXTENSIONS {
        let q = folder.join(format!("{stem}.{ext}"));
        if q.is_file() {
            return Ok(q);
        }
    }
    Err(Error::msg(format!("{}: the cue sheet names it, but it isn't there", p.display())))
}

/// Builds the layout from track marks in the stream of the disc's audio:
/// (track number, index 00, index 01, further indices) as byte positions,
/// silence to insert, and the stream's length.
struct Marks {
    number: u8,
    index0: u64,
    index1: u64,
    more: Vec<u64>,
    pregap_silence: u64,
    postgap_silence: u64,
    pre_emphasis: bool,
    copy_permitted: bool,
    title: Option<String>,
    performer: Option<String>,
}

fn sectors_of(bytes: u64) -> u32 {
    (bytes / SECTOR as u64) as u32
}

/// Makes the plan from track marks over files joined end to end.
fn build(files: &[(PathBuf, u64)], marks: Vec<Marks>, title: Option<String>, performer: Option<String>) -> Plan {
    let total: u64 = files.iter().map(|f| f.1).sum();
    let mut notes = Vec::new();
    let mut layout = DiscLayout { title, performer, tracks: Vec::new() };
    let mut segments: Vec<Segment> = Vec::new();
    // Stream bytes sent to segments so far, and disc bytes so far (the
    // stream plus the silence put in).
    let (mut emitted, mut disc) = (0u64, 0u64);
    // Sends the files' audio from `emitted` up to stream byte `upto`.
    let push_audio = |segments: &mut Vec<Segment>, emitted: &mut u64, disc: &mut u64, upto: u64| {
        let mut base = 0u64;
        for (path, len) in files {
            let (a, b) = ((*emitted).max(base), upto.min(base + len));
            if a < b {
                segments.push(Segment::Audio { path: path.clone(), from: a - base, len: b - a });
                *disc += b - a;
            }
            base += len;
        }
        *emitted = (*emitted).max(upto);
    };
    let silence = |segments: &mut Vec<Segment>, disc: &mut u64, len: u64| {
        if len > 0 {
            segments.push(Segment::Silence { len });
            *disc += len;
        }
    };
    let round = |p: u64| p / SECTOR as u64 * SECTOR as u64;
    // Disc byte of the last track's index 01.
    let mut last_index1 = 0u64;
    for (i, m) in marks.iter().enumerate() {
        // Track 1's gap is everything before its index 01.
        let i0 = if i == 0 { 0 } else { round(m.index0.min(m.index1)) };
        let i1 = round(m.index1);
        if m.index1 % SECTOR as u64 != 0 {
            notes.push(format!(
                "track {} starts {} samples into a CD sector (a sector boundary error in the files): its mark is \
                 placed at the start of that sector, and the audio stays gapless",
                m.number,
                m.index1 % SECTOR as u64 / 4
            ));
        }
        if i > 0 {
            // The track before ends at this one's index 00.
            push_audio(&mut segments, &mut emitted, &mut disc, i0);
            silence(&mut segments, &mut disc, marks[i - 1].postgap_silence);
            layout.tracks.last_mut().unwrap().length = sectors_of(disc - last_index1);
        }
        let gap_start = disc;
        push_audio(&mut segments, &mut emitted, &mut disc, i1);
        silence(&mut segments, &mut disc, m.pregap_silence);
        last_index1 = disc;
        layout.tracks.push(LayoutTrack {
            number: m.number,
            pregap: sectors_of(disc - gap_start),
            length: 0,
            indices: m.more.iter().filter(|&&x| x > m.index1).map(|&x| sectors_of(round(x) - i1)).collect(),
            pre_emphasis: m.pre_emphasis,
            copy_permitted: m.copy_permitted,
            title: m.title.clone(),
            performer: m.performer.clone(),
        });
    }
    push_audio(&mut segments, &mut emitted, &mut disc, total);
    if let Some(m) = marks.last() {
        silence(&mut segments, &mut disc, m.postgap_silence);
    }
    let pad = (SECTOR as u64 - disc % SECTOR as u64) % SECTOR as u64;
    if pad > 0 {
        notes.push(format!(
            "the last track doesn't end on a CD sector boundary: {} samples of silence end the disc",
            pad / 4
        ));
        silence(&mut segments, &mut disc, pad);
    }
    if let Some(t) = layout.tracks.last_mut() {
        t.length = sectors_of(disc - last_index1);
    }
    Plan { layout, segments, notes }
}

/// A plan from a cue sheet: one file for the show or one per track, gaps
/// as `INDEX 00` (with their audio), `PREGAP`/`POSTGAP` (silence), `FLAGS
/// PRE`/`DCP`, more index points, and `TITLE`/`PERFORMER` for CD-Text.
pub fn plan_cue(cue_path: &Path) -> Result<Plan> {
    let sheet = crate::cue::read(cue_path)?;
    let dir = cue_path.parent().unwrap_or(Path::new("."));
    let mut files: Vec<(PathBuf, u64)> = Vec::new();
    let mut base = std::collections::HashMap::new();
    for name in &sheet.files {
        if base.contains_key(name) {
            continue;
        }
        let p = find_cue_file(dir, name)?;
        let len = open_cd(&p)?.data_len();
        base.insert(name.clone(), files.iter().map(|f| f.1).sum::<u64>());
        files.push((p, len));
    }
    let at = |file: &Option<String>, frames: u64| -> Result<u64> {
        let b = file.as_ref().and_then(|f| base.get(f)).copied().unwrap_or(0);
        Ok(b + frames * SECTOR as u64)
    };
    let mut marks = Vec::new();
    for t in &sheet.tracks {
        let index1 = at(&t.file, t.index1)?;
        let index0 = match t.index0 {
            Some(f) => at(if t.index0_file.is_some() { &t.index0_file } else { &t.file }, f)?,
            None => index1,
        };
        let more = t.indices.iter().map(|(_, f, file)| at(file, *f)).collect::<Result<Vec<_>>>()?;
        let number = u8::try_from(t.number)
            .ok()
            .filter(|&n| (1..=99).contains(&n))
            .ok_or_else(|| Error::format(cue_path, format!("track number {} can't go on a CD (1 to 99)", t.number)))?;
        marks.push(Marks {
            number,
            index0: index0.min(index1),
            index1,
            more,
            pregap_silence: t.pregap.unwrap_or(0) * SECTOR as u64,
            postgap_silence: t.postgap.unwrap_or(0) * SECTOR as u64,
            pre_emphasis: t.flags.iter().any(|f| f == "PRE"),
            copy_permitted: t.flags.iter().any(|f| f == "DCP"),
            title: t.title.clone(),
            performer: t.performer.clone().or(sheet.performer.clone()),
        });
    }
    if marks.windows(2).any(|w| w[1].index0 < w[0].index1) {
        return Err(Error::format(cue_path, "tracks overlap or are out of order"));
    }
    Ok(build(&files, marks, sheet.title.clone(), sheet.performer.clone()))
}

/// A plan from one file per track, burned gapless (no gaps between
/// tracks), named from the files' tags for CD-Text.
pub fn plan_files(paths: &[PathBuf]) -> Result<Plan> {
    let mut files = Vec::new();
    let mut marks = Vec::new();
    let mut at = 0u64;
    let mut album = None;
    let mut band = None;
    for (i, p) in paths.iter().enumerate() {
        let len = open_cd(p)?.data_len();
        let tags = crate::tags::read(p).unwrap_or_default();
        album = album.or(tags.album.clone());
        band = band.or(tags.album_artist.clone()).or(tags.artist.clone());
        let number = u8::try_from(i + 1)
            .ok()
            .filter(|&n| n <= 99)
            .ok_or_else(|| Error::msg(format!("{} files: a CD holds at most {MAX_TRACKS} tracks", paths.len())))?;
        marks.push(Marks {
            number,
            index0: at,
            index1: at,
            more: Vec::new(),
            pregap_silence: 0,
            postgap_silence: 0,
            pre_emphasis: false,
            copy_permitted: false,
            title: tags.title.clone(),
            performer: tags.artist.clone(),
        });
        files.push((p.clone(), len));
        at += len;
    }
    Ok(build(&files, marks, album, band))
}

/// A plan from what the user gave: a cue sheet, or audio files (and
/// folders of them) as one track each.
pub fn plan(inputs: &[PathBuf]) -> Result<Plan> {
    let cues: Vec<&PathBuf> =
        inputs.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue"))).collect();
    match (cues.len(), inputs.len()) {
        (1, 1) => plan_cue(cues[0]),
        (0, _) => plan_files(&crate::util::expand_inputs(inputs, crate::audio::AUDIO_EXTENSIONS, false)?),
        _ => Err(Error::msg("give one cue sheet, or the tracks' audio files (not both)")),
    }
}

// ---------------------------------------------------------------- audio

/// The disc's audio, read once from start to end, with the write offset
/// applied: disc sample `i` is the planned audio's sample `i + offset`,
/// with silence beyond either end.
pub struct PlanStream {
    segments: Vec<Segment>,
    seg: usize,
    /// The file being read, and where in its PCM the reader is. It is kept
    /// from one segment to the next: a single-file show is cut into one
    /// segment per track, and reopening the file at each would decode it
    /// from the start again to get there.
    reader: Option<(Box<dyn crate::audio::PcmRead>, PathBuf, u64)>,
    /// Bytes of the current segment already read.
    done: u64,
    /// Bytes of silence still to give before the audio (negative offset).
    lead: u64,
    /// Bytes of audio to drop at the start (positive offset).
    skip: u64,
    /// Bytes given so far, and in all.
    pos: u64,
    total: u64,
}

impl PlanStream {
    fn new(segments: Vec<Segment>, total: u64, write_offset: i32) -> PlanStream {
        let shift = write_offset.unsigned_abs() as u64 * 4;
        let (lead, skip) = if write_offset < 0 { (shift, 0) } else { (0, shift) };
        PlanStream { segments, seg: 0, reader: None, done: 0, lead, skip, pos: 0, total }
    }

    /// Bytes in all.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Reads planned audio (before the offset), silence once it runs out.
    fn raw(&mut self, buf: &mut [u8]) -> Result<()> {
        let mut filled = 0;
        while filled < buf.len() {
            let Some(seg) = self.segments.get(self.seg).cloned() else {
                buf[filled..].fill(0);
                return Ok(());
            };
            let left = seg.len() - self.done;
            if left == 0 {
                self.seg += 1;
                self.done = 0;
                continue;
            }
            let n = left.min((buf.len() - filled) as u64) as usize;
            let out = &mut buf[filled..filled + n];
            match &seg {
                Segment::Silence { .. } => out.fill(0),
                Segment::Audio { path, from, .. } => {
                    let want = from + self.done;
                    // Go on with the open file when this is further on in
                    // it; otherwise open it (again).
                    if !matches!(&self.reader, Some((_, p, at)) if p == path && *at <= want) {
                        self.reader = Some((open_cd(path)?, path.clone(), 0));
                    }
                    let (r, _, at) = self.reader.as_mut().unwrap();
                    let short = || Error::msg(format!("{}: shorter than it was", path.display()));
                    let mut tmp = vec![0u8; 1 << 16];
                    while *at < want {
                        let k = (want - *at).min(tmp.len() as u64) as usize;
                        let k = r.read(&mut tmp[..k])?;
                        if k == 0 {
                            return Err(short());
                        }
                        *at += k as u64;
                    }
                    let mut got = 0;
                    while got < n {
                        let k = r.read(&mut out[got..])?;
                        if k == 0 {
                            return Err(short());
                        }
                        got += k;
                    }
                    *at += n as u64;
                }
            }
            self.done += n as u64;
            filled += n;
        }
        Ok(())
    }

    /// Skips `n` bytes of the stream.
    fn skip(&mut self, mut n: u64) -> Result<()> {
        let mut buf = vec![0u8; 1 << 16];
        while n > 0 {
            let k = n.min(buf.len() as u64) as usize;
            self.read(&mut buf[..k])?;
            n -= k as u64;
        }
        Ok(())
    }

    /// Fills `buf` with the next bytes of the disc.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<()> {
        while self.skip > 0 {
            let mut tmp = vec![0u8; self.skip.min(1 << 16) as usize];
            self.raw(&mut tmp)?;
            self.skip -= tmp.len() as u64;
        }
        let lead = self.lead.min(buf.len() as u64) as usize;
        buf[..lead].fill(0);
        self.lead -= lead as u64;
        self.raw(&mut buf[lead..])?;
        // Past the end: silence (the shifted-out tail of a negative offset
        // never reaches here, as the stream stops at `total`).
        let end = self.total.saturating_sub(self.pos) as usize;
        if end < buf.len() {
            buf[end..].fill(0);
        }
        self.pos += buf.len() as u64;
        Ok(())
    }
}

// ---------------------------------------------------------------- burners

/// What is in a burner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    None,
    CdR,
    CdRw,
    /// Something a CD can't be burned on (a DVD or BD, or a pressed CD).
    Other,
}

/// The disc in a burner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Media {
    pub kind: MediaKind,
    /// Nothing has been written on it.
    pub blank: bool,
    /// Sectors of audio it holds after the 2-second gap before track 1
    /// (the latest address its lead-out may start at), when it says.
    pub capacity: Option<u32>,
}

impl Media {
    pub fn describe(&self) -> String {
        let kind = match self.kind {
            MediaKind::None => return "no disc".into(),
            MediaKind::CdR => "CD-R",
            MediaKind::CdRw => "CD-RW",
            MediaKind::Other => return "a disc that isn't a CD-R or CD-RW".into(),
        };
        let cap = self.capacity.map(|c| format!(", {} minutes", c / 4500)).unwrap_or_default();
        format!("{}{kind}{cap}", if self.blank { "blank " } else { "used " })
    }
}

/// How to write.
#[derive(Clone, Debug, Default)]
pub struct WriteOptions {
    /// Write speed as a multiple of 1x; `None` lets the drive choose.
    pub speed: Option<u16>,
    /// Go through the whole burn with the laser off (a test write), where
    /// the drive can.
    pub simulate: bool,
    /// Write the layout's names as CD-Text.
    pub cd_text: bool,
}

/// A CD writer, as burning needs it.
pub trait Burner {
    /// Vendor and model.
    fn name(&self) -> String;
    /// What is in the drive.
    fn media(&mut self) -> Result<Media>;
    /// Blanks a CD-RW (`fast`: only its table of contents).
    fn blank(&mut self, fast: bool, progress: &mut dyn FnMut(Progress)) -> Result<()>;
    /// Writes the layout disc-at-once, reading the disc's audio from
    /// `audio` from start to end, and closes the disc.
    fn write(
        &mut self,
        layout: &DiscLayout,
        audio: &mut PlanStream,
        opts: &WriteOptions,
        progress: &mut dyn FnMut(Progress),
        cancel: &dyn Fn() -> bool,
    ) -> Result<()>;
    /// The same drive as a reader, to verify what was burned.
    fn reader(&mut self) -> Result<Box<dyn Drive>>;
    /// Writes CD-Text (Windows' IMAPI2 can't).
    fn writes_cd_text(&self) -> bool {
        true
    }
    /// Marks gaps as index 00. Where it can't (IMAPI2), a gap's audio ends
    /// the track before it instead: tracks start in the same places.
    fn marks_gaps(&self) -> bool {
        true
    }
}

/// A CD writer on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BurnerInfo {
    /// What [`open`] takes.
    pub path: String,
    pub name: String,
}

/// Set to a folder, this adds a "demo" burner that writes the disc as the
/// demo drive's folder of WAVs ([`rip::DEMO_ENV`]): for trying burning,
/// its screenshots and tests, without a CD writer.
pub const DEMO_ENV: &str = "TAPERBENCH_DEMO_BURNER";
const DEMO_PATH: &str = "demo-burner:";
const DEMO_NAME: &str = "TaperBench demo burner";

/// The CD writers found.
pub fn burners() -> Vec<BurnerInfo> {
    #[allow(unused_mut)]
    let mut v: Vec<BurnerInfo> = Vec::new();
    #[cfg(target_os = "linux")]
    v.extend(linux::burners());
    #[cfg(target_os = "macos")]
    v.extend(macos::burners());
    #[cfg(windows)]
    v.extend(windows::burners());
    if std::env::var_os(DEMO_ENV).is_some() {
        v.push(BurnerInfo { path: DEMO_PATH.into(), name: DEMO_NAME.into() });
    }
    v
}

/// Opens a burner by its [`BurnerInfo::path`].
pub fn open(path: &str) -> Result<Box<dyn Burner>> {
    // "demo-burner:" writes to the folder in DEMO_ENV; "demo-burner:DIR"
    // (for tests that can't set the environment) to DIR.
    if let Some(rest) = path.strip_prefix(DEMO_PATH) {
        let dir = match rest {
            "" => std::env::var_os(DEMO_ENV).ok_or_else(|| Error::msg("the demo burner isn't set up"))?,
            dir => dir.into(),
        };
        return Ok(Box::new(DemoBurner { dir: PathBuf::from(dir) }));
    }
    #[cfg(target_os = "linux")]
    return Ok(Box::new(linux::LinuxBurner::open(path)?));
    #[cfg(target_os = "macos")]
    return Ok(Box::new(macos::MacBurner::open(path)?));
    #[cfg(windows)]
    return Ok(Box::new(windows::WinBurner::open(path)?));
    #[allow(unreachable_code)]
    Err(Error::msg(format!("{path}: burning CDs isn't supported on this system")))
}

/// The demo burner: writes the disc as a folder the demo drive reads (one
/// WAV per track, `00.wav` for hidden audio, and a `disc.cue` with the
/// CD-Text, flags and gaps).
struct DemoBurner {
    dir: PathBuf,
}

impl Burner for DemoBurner {
    fn name(&self) -> String {
        DEMO_NAME.into()
    }
    fn media(&mut self) -> Result<Media> {
        Ok(Media { kind: MediaKind::CdR, blank: true, capacity: Some(CAPACITY_80) })
    }
    fn blank(&mut self, _fast: bool, _progress: &mut dyn FnMut(Progress)) -> Result<()> {
        Ok(())
    }
    fn write(
        &mut self,
        layout: &DiscLayout,
        audio: &mut PlanStream,
        opts: &WriteOptions,
        progress: &mut dyn FnMut(Progress),
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        std::fs::create_dir_all(&self.dir).map_err(|e| Error::msg(format!("{}: {e}", self.dir.display())))?;
        for e in std::fs::read_dir(&self.dir).map_err(|e| Error::msg(format!("{}: {e}", self.dir.display())))? {
            let p = e.map_err(|e| Error::msg(e.to_string()))?.path();
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if n == "disc.cue" || (n.len() == 6 && n.ends_with(".wav") && n[..2].bytes().all(|b| b.is_ascii_digit())) {
                let _ = std::fs::remove_file(&p);
            }
        }
        let total = layout.total_sectors() as u64;
        let mut done = 0u64;
        let spec = crate::ops::OutputSpec { format: crate::OutputFormat::Wav, ..Default::default() };
        let mut cue = String::new();
        let q = crate::cue::quote;
        if opts.cd_text {
            for (k, v) in [("PERFORMER", &layout.performer), ("TITLE", &layout.title)] {
                if let Some(v) = v {
                    cue.push_str(&format!("{k} {}\n", q(v)));
                }
            }
        }
        cue.push_str("MEDIUM CD-R\n");
        for (number, _, len) in layout.rip_ranges() {
            if cancel() {
                return Err(Error::msg("stopped"));
            }
            progress(Progress::Stage(if number == 0 {
                "Writing the hidden track".into()
            } else {
                format!("Writing track {number}")
            }));
            let path = self.dir.join(format!("{number:02}.wav"));
            crate::ops::write_audio(&path, &spec, crate::PcmFormat::CD, Some(len), |w| {
                let mut buf = vec![0u8; 64 * SECTOR];
                let mut left = len;
                while left > 0 {
                    let n = left.min(buf.len() as u64) as usize;
                    audio.read(&mut buf[..n])?;
                    w.write(&buf[..n])?;
                    left -= n as u64;
                    done += n as u64 / SECTOR as u64;
                    progress(Progress::Sectors(done, total));
                }
                Ok(())
            })?;
            if number == 0 {
                continue;
            }
            let t = layout.tracks.iter().find(|t| t.number == number).unwrap();
            cue.push_str(&format!("TRACK {number:02} AUDIO\n"));
            if opts.cd_text {
                for (k, v) in [("TITLE", &t.title), ("PERFORMER", &t.performer)] {
                    if let Some(v) = v {
                        cue.push_str(&format!("  {k} {}\n", q(v)));
                    }
                }
            }
            if t.pre_emphasis {
                cue.push_str("  FLAGS PRE\n");
            }
            if number > 1 && t.pregap > 0 {
                cue.push_str(&format!("  PREGAP {}\n", cd_time(t.pregap)));
            }
        }
        crate::util::write_file_replacing(&self.dir.join("disc.cue"), cue.as_bytes())?;
        Ok(())
    }
    fn reader(&mut self) -> Result<Box<dyn Drive>> {
        rip::open_demo_folder(&self.dir)
    }
}

/// mm:ss:ff.
fn cd_time(sectors: u32) -> String {
    format!("{:02}:{:02}:{:02}", sectors / 4500, sectors / 75 % 60, sectors % 75)
}

// ---------------------------------------------------------------- burning

/// How to burn.
#[derive(Clone, Debug)]
pub struct BurnOptions {
    pub write: WriteOptions,
    /// The burner's write offset correction in samples: disc sample `i`
    /// gets the show's sample `i + write_offset`. Found by verifying a
    /// burn ([`VerifyReport::suggested_write_offset`]).
    pub write_offset: i32,
    /// Blank a used CD-RW first (`Some(true)`: quickly).
    pub blank: Option<bool>,
    /// Read the disc back and check it ([`verify`]).
    pub verify: bool,
    /// The burner's read offset, for verifying; `None` when it hasn't been
    /// set (verifying then assumes 0 and suggests no write offset).
    pub read_offset: Option<i32>,
}

impl Default for BurnOptions {
    fn default() -> Self {
        BurnOptions {
            write: WriteOptions { cd_text: true, ..Default::default() },
            write_offset: 0,
            blank: None,
            verify: true,
            read_offset: None,
        }
    }
}

/// What a burn did.
#[derive(Clone, Debug)]
pub struct BurnReport {
    pub verify: Option<VerifyReport>,
    /// The log's text.
    pub log_text: String,
    /// Burned, and (when asked) verified.
    pub ok: bool,
}

/// Burns the plan. The disc must be a blank CD-R or CD-RW (or a CD-RW to
/// blank, with [`BurnOptions::blank`]) with room for it.
pub fn burn(
    burner: &mut dyn Burner,
    plan: &Plan,
    opts: &BurnOptions,
    progress: &mut dyn FnMut(Progress),
    cancel: &dyn Fn() -> bool,
) -> Result<BurnReport> {
    let problems = plan.problems();
    if !problems.is_empty() {
        return Err(Error::msg(problems.join("; ")));
    }
    let media = burner.media()?;
    // Both counted from track 1's start, after the 2-second gap.
    let need = plan.layout.total_sectors();
    let fits = |media: &Media| {
        let room = media.capacity.unwrap_or(CAPACITY_80);
        if need > room {
            return Err(Error::msg(format!(
                "the show is {} but the disc holds {}: split it over two discs",
                rip::position(need),
                rip::position(room)
            )));
        }
        Ok(())
    };
    match media.kind {
        MediaKind::None => return Err(Error::msg("there is no disc in the burner")),
        MediaKind::Other => return Err(Error::msg("the disc in the burner isn't a CD-R or CD-RW")),
        MediaKind::CdR if !media.blank => {
            return Err(Error::msg("the CD-R has already been written: use a blank one"));
        }
        MediaKind::CdRw if !media.blank => match opts.blank {
            Some(fast) => {
                // Checked before blanking, so a show that can't fit doesn't
                // cost the disc's contents; and again after, as some drives
                // only tell a blank disc's size.
                fits(&media)?;
                progress(Progress::Stage("Blanking the CD-RW".into()));
                burner.blank(fast, progress)?;
                if let Ok(m) = burner.media() {
                    fits(&m)?;
                }
            }
            None => return Err(Error::msg("the CD-RW isn't blank: blank it first (--blank)")),
        },
        _ => {}
    }
    fits(&media)?;
    let name = burner.name();
    let mut opts = opts.clone();
    opts.write.cd_text &= burner.writes_cd_text();
    let opts = &opts;
    let mut stream = plan.stream(opts.write_offset);
    progress(Progress::Stage(if opts.write.simulate { "Test writing (laser off)" } else { "Writing" }.into()));
    burner.write(&plan.layout, &mut stream, &opts.write, progress, cancel)?;
    let verify = if opts.verify && !opts.write.simulate {
        let mut drive = burner.reader()?;
        Some(verify(drive.as_mut(), plan, opts.read_offset, opts.write_offset, progress, cancel)?)
    } else {
        None
    };
    let ok = verify.as_ref().is_none_or(|v| v.ok());
    let log_text = burn_log(&name, &media, plan, opts, burner.marks_gaps(), verify.as_ref(), ok);
    Ok(BurnReport { verify, log_text, ok })
}

fn burn_log(
    name: &str,
    media: &Media,
    plan: &Plan,
    opts: &BurnOptions,
    marks_gaps: bool,
    v: Option<&VerifyReport>,
    ok: bool,
) -> String {
    let l = &plan.layout;
    let mut s = format!("TaperBench {} burn log\n\n", env!("CARGO_PKG_VERSION"));
    s.push_str(&format!("Burner:             {name}\n"));
    s.push_str(&format!("Disc:               {}\n", media.describe()));
    s.push_str(&format!(
        "Mode:               disc-at-once{}\n",
        if opts.write.simulate { ", test write (laser off)" } else { "" }
    ));
    s.push_str(&format!("Write offset:       {:+} samples\n", opts.write_offset));
    s.push_str(&format!(
        "Write speed:        {}\n",
        opts.write.speed.map_or("as the drive chooses".into(), |x| format!("{x}x"))
    ));
    s.push_str(&format!(
        "CD-Text:            {}\n",
        match (opts.write.cd_text && l.has_cd_text(), &l.performer, &l.title) {
            (false, ..) => "none".to_string(),
            (true, None, None) => "track titles".to_string(),
            (true, p, t) =>
                format!("{} - {}", p.as_deref().unwrap_or("(no performer)"), t.as_deref().unwrap_or("(no title)")),
        }
    ));
    s.push_str(&plan.describe());
    if !marks_gaps && l.tracks.iter().skip(1).any(|t| t.pregap > 0) {
        s.push_str(
            "\nNote: this burner can't mark gaps (index 00), so each gap's audio ends the track before it; \
             tracks start in the same places.\n",
        );
    }
    match v {
        Some(v) => {
            s.push('\n');
            s.push_str(&v.text());
        }
        None if opts.write.simulate => s.push_str("\nTest write only: nothing was burned.\n"),
        None => s.push_str("\nNot verified.\n"),
    }
    s.push_str(if ok { "\nBurn finished without problems.\n" } else { "\nThe burn has problems: see above.\n" });
    rip::sign_log(&s)
}

// ---------------------------------------------------------------- verifying

/// What reading the burned disc back found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerifyReport {
    /// The disc's table of contents is the planned one.
    pub toc_ok: bool,
    /// Per track (0: hidden audio): number, CRC planned, CRC read.
    pub tracks: Vec<(u8, u32, u32)>,
    /// Sectors that couldn't be read for sure.
    pub problems: usize,
    /// The burned audio sits this many samples later than planned (when
    /// the CRCs differ by a shift that was found).
    pub shift: Option<i32>,
    /// The write offset correction that would have burned it exactly.
    pub suggested_write_offset: Option<i32>,
    /// Samples at the disc's edges the drive couldn't read, left out of
    /// the comparison.
    pub edge_samples: u32,
}

impl VerifyReport {
    /// Every track read back as planned.
    pub fn ok(&self) -> bool {
        self.toc_ok && self.problems == 0 && self.tracks.iter().all(|t| t.1 == t.2)
    }

    pub fn text(&self) -> String {
        let mut s = String::from("Verify (the disc read back securely)\n");
        if !self.toc_ok {
            s.push_str("  The disc's table of contents isn't the one planned.\n");
        }
        for (n, want, got) in &self.tracks {
            let label = if *n == 0 { "Hidden".to_string() } else { format!("Track {n:>2}") };
            s.push_str(&format!(
                "  {label}  source CRC {want:08X}  disc CRC {got:08X}  {}\n",
                if want == got { "same" } else { "DIFFERENT" }
            ));
        }
        if self.problems > 0 {
            s.push_str(&format!("  {} sectors read back unsure or not at all.\n", self.problems));
        }
        if self.edge_samples > 0 {
            s.push_str(&format!(
                "  {} samples at the disc's edges weren't compared: the drive can't read them, or the write \
                 offset correction moved them off the disc.\n",
                self.edge_samples
            ));
        }
        match (self.shift, self.suggested_write_offset) {
            (Some(d), Some(w)) => s.push_str(&format!(
                "  The burned audio is {} samples {} than planned: this burner's write offset correction is {w:+}. \
                 Set it, and later burns come out exact.\n",
                d.abs(),
                if d > 0 { "later" } else { "earlier" }
            )),
            (Some(d), None) => s.push_str(&format!(
                "  The disc reads back {} samples {} than planned. The reading drive's read offset isn't set, so \
                 this may be its read offset rather than the burner's write offset: set the read offset (Rip a \
                 CD) and check again to find the write offset.\n",
                d.abs(),
                if d > 0 { "later" } else { "earlier" }
            )),
            _ => {}
        }
        s.push_str(if self.ok() { "  Verified: the disc holds the show bit for bit.\n" } else { "  NOT verified.\n" });
        s
    }
}

/// Reads a burned disc back securely and compares it with the plan:
/// the table of contents, then each track's CRC. `read_offset` is the
/// drive's read offset, `None` when it isn't known (0 is assumed, and no
/// write offset is suggested: a shift found could be the read offset);
/// `write_offset` the correction it was burned with.
pub fn verify(
    drive: &mut dyn Drive,
    plan: &Plan,
    known_read_offset: Option<i32>,
    write_offset: i32,
    progress: &mut dyn FnMut(Progress),
    cancel: &dyn Fn() -> bool,
) -> Result<VerifyReport> {
    let l = &plan.layout;
    progress(Progress::Stage("Verifying: reading the disc back".into()));
    let toc = drive.read_toc()?.toc;
    let starts = l.starts();
    let toc_ok = toc.tracks.len() == l.tracks.len()
        && toc.tracks.iter().zip(&starts).all(|(t, &s)| t.audio && t.start == s + crate::disc::LEAD_IN)
        && toc.leadout == l.total_sectors() + crate::disc::LEAD_IN;
    let total = l.total_sectors();
    let read_offset = known_read_offset.unwrap_or(0);
    let ext = (read_offset.unsigned_abs() as u64 * 4).div_ceil(SECTOR as u64) as u32;
    let (ra, mut rb) = if read_offset < 0 { (0, total) } else { (0, total + ext) };
    let mut edge = 0u32;
    if read_offset < 0 {
        edge = read_offset.unsigned_abs();
    } else if read_offset > 0 {
        let mut probe = vec![0u8; ext as usize * SECTOR];
        if drive.read_audio(total, &mut probe).is_err() {
            rb = total;
            edge = read_offset as u32;
        }
    }
    let shift = read_offset as i64 * 4;
    let ranges = l.rip_ranges();
    // The bytes the drive can give: leave out what lies past its reach.
    let (mut lo, mut hi) = (if read_offset < 0 { -shift } else { 0 }, (rb - ra) as i64 * SECTOR as i64 - shift);
    // A write offset correction moves a few samples off the disc: before
    // its start (a positive one; the burner writes silence there) or past
    // its end (a negative one). They can't be on the disc to compare.
    let w = write_offset as i64 * 4;
    if w > 0 {
        lo = lo.max(w);
    } else {
        hi = hi.min(total as i64 * SECTOR as i64 + w);
    }
    edge += write_offset.unsigned_abs();
    let clip = |s: u64, len: u64| {
        let (a, b) = ((s as i64).max(lo), (s as i64 + len as i64).min(hi));
        (a, (b - a).max(0) as u64)
    };
    let want_ranges: Vec<(i64, u64)> = ranges.iter().map(|r| clip(r.1, r.2)).collect();
    let read_ranges: Vec<(i64, u64)> = want_ranges.iter().map(|&(s, len)| (s + shift, len)).collect();
    let dir = tempfile_dir()?;
    // Made exclusively under a name no one can guess: the temporary folder
    // is shared with other users on macOS and Linux.
    let (tmp_path, mut f) = crate::util::create_exclusive(&dir, ".taperbench-verify-", ".raw")?;
    struct Remove(PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Remove(tmp_path.clone());
    let opts = rip::ReadOptions::default();
    let rep = rip::read_secure(drive, ra, rb, &mut f, &opts, &[], progress, cancel)?;
    let got = rip::file_range_crcs(&mut f, &read_ranges)?;
    // The plan's CRCs over the same (clipped) ranges.
    let want = {
        let mut crcs = rip::RangeCrcs::new(&want_ranges);
        let mut s = plan.stream(0);
        let mut buf = vec![0u8; 64 * SECTOR];
        let mut pos = 0u64;
        while pos < s.total() {
            let n = (s.total() - pos).min(buf.len() as u64) as usize;
            s.read(&mut buf[..n])?;
            crcs.feed(pos, &buf[..n]);
            pos += n as u64;
        }
        crcs.finish()
    };
    let tracks: Vec<(u8, u32, u32)> =
        ranges.iter().zip(want.iter().zip(&got)).map(|(r, (&w, &g))| (r.0, w, g)).collect();
    let problems = rep.suspicious.len() + rep.unreadable.len();
    let mut report =
        VerifyReport { toc_ok, tracks, problems, shift: None, suggested_write_offset: None, edge_samples: edge };
    if toc_ok && problems == 0 && report.tracks.iter().any(|t| t.1 != t.2) {
        // Maybe the whole disc is shifted: find it with the longest track.
        if let Some(i) = (0..ranges.len()).filter(|&i| ranges[i].0 > 0).max_by_key(|&i| ranges[i].2) {
            progress(Progress::Stage("Verifying: looking for a shift".into()));
            let reference = plan.bytes(ranges[i].1, ranges[i].2)?;
            if let Ok(m) = rip::find_offset(drive, &reference) {
                let d = m.offset - read_offset;
                if d != 0 {
                    report.shift = Some(d);
                    report.suggested_write_offset = known_read_offset.map(|_| write_offset + d);
                }
            }
        }
    }
    Ok(report)
}

/// A folder for the verify read's temporary file.
fn tempfile_dir() -> Result<PathBuf> {
    Ok(std::env::temp_dir())
}

#[cfg(test)]
mod tests;
