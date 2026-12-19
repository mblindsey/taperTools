//! Rendering a show: the recording's files (joined end to end, tracks side
//! by side), through the processing chain, cut into tracks at the split
//! points and written in the output format, all in one pass. The source
//! files are only read.
//!
//! An [`Edit`] can also trim the head and tail off the show and fade each
//! track in and out on its own, as set by dragging on the Editor's
//! waveform; the show's fade in and out ([`ProcessOptions::fade_in`] and
//! [`ProcessOptions::fade_out`]) then fall at the trimmed start and end.
//! It can also cut out a set break between two tracks ([`Edit::gaps`]):
//! the audio there is read and run through the chain, so the processing
//! runs on as if nothing were cut, but it isn't written, measured or
//! counted as a track.

use std::path::{Path, PathBuf};

use crate::bwf::{RecorderMeta, Segment};
use crate::dsp::{self, Loudness, LoudnessMeter, Quantizer, TruePeakMeter};
use crate::effects::{pick_gain, FadeCurve, ProcessOptions, Source, Stage};
use crate::error::{Error, Result};
use crate::format::{PcmFormat, SECTOR_BYTES};
use crate::ops::{self, OutputSpec};

/// What `render` is doing, for a progress display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Measuring loudness and peaks for normalization.
    Measuring,
    /// Writing output track `n` (0-based).
    Writing(usize),
    /// Going through track `n` (0-based), which isn't one of the tracks
    /// picked to write (see [`Edit::only`]).
    Passing(usize),
    /// Going through a set break that is cut out before track `n`
    /// (0-based; see [`Edit::gaps`]).
    Cutting(usize),
}

/// One track written.
#[derive(Clone, Debug)]
pub struct RenderedTrack {
    /// The file written.
    pub path: PathBuf,
    /// Its length in frames (at the output rate).
    pub frames: u64,
    /// Gain applied, dB (normalization plus extra gain).
    pub gain_db: f64,
    /// Integrated loudness of the track as written (when it was measured).
    pub lufs: Option<f64>,
    /// True peak of the track as written, dBTP (when it was measured).
    pub true_peak_db: Option<f64>,
    /// The audio format written.
    pub format: PcmFormat,
}

const CHUNK: usize = 16384;

/// How the recording is cut into tracks: the splits, the trimmed start and
/// end, and each track's own fades. Positions are frames of the recording
/// as it is read (before any resampling).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    /// Where each track after the first starts, ascending.
    pub cuts: Vec<u64>,
    /// A set break cut out before each cut, in step with `cuts` (a cut
    /// past the end of the list has none): `Some(g)` leaves out the audio
    /// from `g` up to the cut, so the track before ends at `g`. `g` is
    /// after the cut before (or the start) and before this cut.
    pub gaps: Vec<Option<u64>>,
    /// The show starts here: everything before it is left out (0 keeps
    /// the whole head). The first track starts here.
    pub start: u64,
    /// The show ends here: everything after it is left out (`None` keeps
    /// the whole tail). The last track ends here.
    pub end: Option<u64>,
    /// Each track's own fade in and fade out, in seconds, in track order (a
    /// track past the end of the list has none). These are on top of the
    /// show's fades, and use the same curve.
    pub fades: Vec<(f64, f64)>,
    /// Write only these tracks (0-based, in any order); `None` writes them
    /// all. The tracks before the last picked one are still read and
    /// processed, not written, so each picked track comes out exactly as
    /// it does from a whole render: the same gain, the same plugin and EQ
    /// state, the same dither.
    pub only: Option<Vec<usize>>,
}

impl Edit {
    /// Just the splits: no trims and no track fades.
    pub fn cuts(cuts: &[u64]) -> Edit {
        Edit { cuts: cuts.to_vec(), ..Default::default() }
    }

    fn has_fades(&self) -> bool {
        self.fades.iter().any(|&(a, b)| a > 0.0 || b > 0.0)
    }

    /// Whether track `i` is written.
    pub fn writes(&self, i: usize) -> bool {
        self.only.as_ref().is_none_or(|o| o.contains(&i))
    }

    /// Where the set break before cut `k` (0-based) starts, if one is cut out.
    fn gap(&self, k: usize) -> Option<u64> {
        self.gaps.get(k).copied().flatten()
    }

    /// The edit as pieces of the recording one after another: each track,
    /// and each cut-out set break as a piece of its own between two. Gives
    /// the pieces' edit (cuts and fades) and, for each piece, the track it
    /// is (`None` for a set break).
    fn pieces(&self) -> Result<(Edit, Vec<Option<usize>>)> {
        let mut cuts = Vec::with_capacity(self.cuts.len() * 2);
        let mut fades = vec![self.fades.first().copied().unwrap_or_default()];
        let mut track = vec![Some(0)];
        for (k, &c) in self.cuts.iter().enumerate() {
            if let Some(g) = self.gap(k) {
                let before = if k == 0 { self.start } else { self.cuts[k - 1] };
                if g <= before || g >= c {
                    return Err(Error::msg(format!(
                        "a cut set break must start after the split before it and end at a split \
                         (it runs from frame {g} to {c}, and the split before is at frame {before})"
                    )));
                }
                cuts.push(g);
                fades.push((0.0, 0.0));
                track.push(None);
            }
            cuts.push(c);
            fades.push(self.fades.get(k + 1).copied().unwrap_or_default());
            track.push(Some(k + 1));
        }
        let edit = Edit { cuts, gaps: Vec::new(), start: self.start, end: self.end, fades, only: None };
        Ok((edit, track))
    }
}

/// One fade: `len` frames from `start` (output frames), rising from
/// silence or falling to it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ramp {
    start: u64,
    len: u64,
    rising: bool,
}

/// Every fade of a render, as gain over the output's frames: the show's
/// fade in and out at its (trimmed) start and end, and each track's own.
#[derive(Clone, Debug)]
struct Envelope {
    curve: FadeCurve,
    ramps: Vec<Ramp>,
}

impl Envelope {
    /// The fades for tracks that start at `bounds` (the last entry is where
    /// the last one ends), at `rate` frames per second.
    fn new(opts: &ProcessOptions, edit: &Edit, bounds: &[u64], rate: u32) -> Envelope {
        let secs = |s: f64| (s.max(0.0) * rate as f64).round() as u64;
        let mut ramps = Vec::new();
        let mut fade = |a: u64, b: u64, s: f64, rising: bool| {
            let len = secs(s).min(b - a);
            if len > 0 {
                ramps.push(Ramp { start: if rising { a } else { b - len }, len, rising });
            }
        };
        let (first, last) = (bounds[0], *bounds.last().unwrap_or(&0));
        fade(first, last, opts.fade_in, true);
        fade(first, last, opts.fade_out, false);
        for (i, &(fi, fo)) in edit.fades.iter().enumerate().take(bounds.len().saturating_sub(1)) {
            fade(bounds[i], bounds[i + 1], fi, true);
            fade(bounds[i], bounds[i + 1], fo, false);
        }
        Envelope { curve: opts.fade_curve, ramps }
    }

    /// Fade `buf` (interleaved, `ch` channels), which starts at output frame `at`.
    fn apply(&self, at: u64, buf: &mut [f32], ch: usize) {
        let n = (buf.len() / ch.max(1)) as u64;
        for r in &self.ramps {
            let (a, b) = (r.start, r.start + r.len);
            if b <= at || a >= at + n {
                continue;
            }
            for k in a.max(at)..b.min(at + n) {
                // A fade in starts from silence; a fade out's last frame lands on it.
                let t = if r.rising { k - a } else { b - 1 - k } as f64 / r.len as f64;
                let g = self.curve.gain(t);
                let i = (k - at) as usize * ch;
                buf[i..i + ch].iter_mut().for_each(|s| *s = (*s as f64 * g) as f32);
            }
        }
    }
}

/// The source through the chain, handed out a piece at a time.
pub(crate) struct Feed {
    src: Source,
    select: Option<Vec<usize>>,
    in_ch: usize,
    ch: usize,
    pub(crate) stage: Stage,
    chunk: Vec<f32>,
    picked: Vec<f32>,
    work: Vec<f32>,
    pending: Vec<f32>,
    head: usize,
    ended: bool,
}

impl Feed {
    pub(crate) fn open(layout: &[Vec<PathBuf>], opts: &ProcessOptions) -> Result<(Feed, PcmFormat)> {
        let src = Source::open_layout(layout)?;
        let in_ch = src.fmt.channels as usize;
        let select = opts.channels.clone();
        if let Some(sel) = &select {
            if sel.is_empty() {
                return Err(Error::msg("no channels picked"));
            }
            if let Some(&c) = sel.iter().find(|&&c| c >= in_ch) {
                return Err(Error::msg(format!("channel {} doesn't exist (the recording has {in_ch})", c + 1)));
            }
        }
        let staged = PcmFormat { channels: select.as_ref().map_or(src.fmt.channels, |s| s.len() as u16), ..src.fmt };
        let stage = Stage::new(staged, src.frames, opts, true, true)?;
        let ch = stage.out_format(staged, opts).channels as usize;
        let feed = Feed {
            src,
            select,
            in_ch,
            ch,
            stage,
            chunk: Vec::new(),
            picked: Vec::new(),
            work: Vec::new(),
            pending: Vec::new(),
            head: 0,
            ended: false,
        };
        Ok((feed, staged))
    }

    fn fill(&mut self) -> Result<()> {
        self.src.next(&mut self.chunk)?;
        if self.chunk.is_empty() {
            self.stage.finish(&mut self.work)?;
            self.ended = true;
        } else {
            let input = match &self.select {
                Some(sel) => {
                    self.picked.clear();
                    for frame in self.chunk.chunks_exact(self.in_ch) {
                        self.picked.extend(sel.iter().map(|&c| frame[c]));
                    }
                    &self.picked[..]
                }
                None => &self.chunk[..],
            };
            self.stage.run(input, &mut self.work)?;
        }
        self.pending.extend_from_slice(&self.work);
        Ok(())
    }

    /// Throw away the next `n` frames of processed audio (a trimmed head).
    fn skip(&mut self, mut n: u64, buf: &mut Vec<f32>) -> Result<()> {
        while n > 0 {
            let got = self.take(CHUNK.min(n as usize), buf)?;
            if got == 0 {
                break;
            }
            n -= got as u64;
        }
        Ok(())
    }

    /// Up to `max` frames of processed audio into `out`; 0 at the end.
    pub(crate) fn take(&mut self, max: usize, out: &mut Vec<f32>) -> Result<usize> {
        out.clear();
        while (self.pending.len() - self.head) / self.ch < max && !self.ended {
            self.fill()?;
        }
        let n = max.min((self.pending.len() - self.head) / self.ch);
        out.extend_from_slice(&self.pending[self.head..self.head + n * self.ch]);
        self.head += n * self.ch;
        if self.head * 2 > self.pending.len() {
            self.pending.drain(..self.head);
            self.head = 0;
        }
        Ok(n)
    }
}

/// Write the pieces straight from the source files' PCM bytes (joined end
/// to end), for a render that changes nothing: piece `i` runs from
/// `bounds[i]` to `bounds[i + 1]` and goes to `dests[i]` when `writes(i)`
/// (the others are read past). `bounds[0]` frames of a
/// trimmed head are skipped; with `to_eof` the last track runs on to the
/// end of the files, otherwise it stops at the last bound.
#[allow(clippy::too_many_arguments)]
fn render_copy(
    files: &[PathBuf],
    out: PcmFormat,
    bounds: &[u64],
    to_eof: bool,
    spec: &OutputSpec,
    dests: &[PathBuf],
    writes: &dyn Fn(usize) -> bool,
    phase: &dyn Fn(usize) -> Phase,
    meta: &dyn Fn(usize, bool) -> Option<RecorderMeta>,
    mut progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Vec<RenderedTrack>> {
    let align = out.block_align() as u64;
    let total = *bounds.last().unwrap_or(&0);
    // The files joined as the float path joins them: a part whose data
    // ends partway through a frame (a recorder cut off mid-write) has that
    // frame finished with silence, so the next part stays on its channels.
    let mut src = crate::layout::open_parts(files, None)?;
    // Fill `buf` from the files in turn; fewer bytes only at the very end.
    let mut read = |buf: &mut [u8]| -> Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            let got = src.read(&mut buf[n..])?;
            if got == 0 {
                break;
            }
            n += got;
        }
        Ok(n)
    };
    let mut buf = vec![0u8; CHUNK * align as usize];
    // The trimmed head.
    let mut skip = bounds[0];
    while skip > 0 {
        let want = (CHUNK as u64).min(skip);
        let n = read(&mut buf[..(want * align) as usize])? as u64 / align;
        if n == 0 {
            break;
        }
        skip -= n;
    }
    let mut written = Vec::new();
    let last = (0..dests.len()).rev().find(|&i| writes(i)).unwrap_or(0);
    for (i, dest) in dests.iter().enumerate().take(last + 1) {
        let open_end = to_eof && i + 1 == dests.len();
        let len = bounds[i + 1] - bounds[i];
        let mut frames = 0u64;
        if !writes(i) {
            // Not picked: read past it. (Never the open-ended last track:
            // nothing after the last picked one is read.)
            while frames < len {
                let want = (CHUNK as u64).min(len - frames);
                let n = read(&mut buf[..(want * align) as usize])? as u64 / align;
                if n == 0 {
                    return Err(Error::msg("the recording ended before the last split"));
                }
                frames += n;
                progress(phase(i), (bounds[i] + frames).min(total), total)?;
            }
            continue;
        }
        let meta = meta(i, true);
        ops::write_audio_meta(dest, spec, out, Some(len * align), meta.as_ref(), |w| {
            loop {
                let want = if open_end { CHUNK as u64 } else { (CHUNK as u64).min(len - frames) };
                if want == 0 {
                    break;
                }
                let n = read(&mut buf[..(want * align) as usize])?;
                let whole = n as u64 / align;
                if whole == 0 {
                    break;
                }
                w.write(&buf[..(whole * align) as usize])?;
                frames += whole;
                progress(phase(i), (bounds[i] + frames).min(total), total)?;
            }
            if !open_end && frames < len {
                return Err(Error::msg("the recording ended before the last split"));
            }
            Ok(())
        })?;
        written.push(RenderedTrack {
            path: dest.clone(),
            frames,
            gain_db: 0.0,
            lufs: None,
            true_peak_db: None,
            format: out,
        });
    }
    Ok(written)
}

/// Copy pieces of a recording's files (joined end to end) into new WAV
/// files, sample for sample, as Broadcast WAVs that keep the recorder's
/// metadata (each with its own time reference). Piece `i` runs from
/// `bounds[i]` to `bounds[i + 1]` (frames, exact: nothing is snapped to CD
/// sectors) and goes to `dests[i]`, or is read past when that's `None`.
/// With `to_eof` the last piece runs on to the end of the files. Existing
/// files are never replaced. `progress` hears [`Phase::Writing`] with each
/// written piece's place among the written ones.
pub fn copy_pieces(
    files: &[PathBuf],
    bounds: &[u64],
    to_eof: bool,
    dests: &[Option<PathBuf>],
    progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Vec<RenderedTrack>> {
    if bounds.len() != dests.len() + 1 || bounds.windows(2).any(|w| w[1] < w[0]) {
        return Err(Error::msg("the pieces to copy are out of order"));
    }
    let first = files.first().ok_or_else(|| Error::msg("nothing to copy"))?;
    let out = crate::audio::open(first)?.format();
    let spec = OutputSpec {
        format: crate::format::OutputFormat::Wav,
        keep_meta: crate::bwf::KeepMeta::All,
        ..Default::default()
    };
    let source = RecorderMeta::read_joined(files).ok().flatten();
    let meta = |i: usize, same_audio: bool| {
        source.as_ref().map(|m| {
            m.for_output(&Segment {
                start: bounds[i] as i64,
                frames: bounds[i + 1] - bounds[i],
                format: out,
                same_audio,
                same_channels: true,
            })
        })
    };
    let paths: Vec<PathBuf> = dests.iter().map(|d| d.clone().unwrap_or_default()).collect();
    let writes = |i: usize| dests[i].is_some();
    let phase = |i: usize| {
        let k = dests[..i].iter().filter(|d| d.is_some()).count();
        if writes(i) {
            Phase::Writing(k)
        } else {
            Phase::Cutting(k)
        }
    };
    render_copy(files, out, bounds, to_eof, &spec, &paths, &writes, &phase, &meta, progress)
}

/// A position in the recording (`in_rate`) as an output frame (`out_rate`).
fn to_out(frame: u64, in_rate: u32, out_rate: u32) -> u64 {
    if in_rate == out_rate {
        frame
    } else {
        ((frame as u128 * out_rate as u128 + in_rate as u128 / 2) / in_rate.max(1) as u128) as u64
    }
}

/// Where each output track starts and the last one ends, in output frames:
/// the show's start, each cut, and the show's end (`total` with no trim).
fn bounds(edit: &Edit, in_rate: u32, out: PcmFormat, total: u64) -> Result<Vec<u64>> {
    // CD audio is cut on sector boundaries (1/75 s), as a CD player needs:
    // counted from the show's start, so a trimmed head that isn't on one
    // still gives whole-sector tracks.
    let unit = if out.is_cd_quality() { SECTOR_BYTES / out.block_align() as u64 } else { 1 };
    let secs = |f: u64| f as f64 / out.sample_rate.max(1) as f64;
    let start = to_out(edit.start, in_rate, out.sample_rate);
    let end = edit.end.map_or(total, |e| to_out(e, in_rate, out.sample_rate).min(total));
    if start >= end {
        return Err(Error::msg(format!(
            "the trim leaves nothing: the show would start at {:.2} s and end at {:.2} s",
            secs(start),
            secs(end)
        )));
    }
    let mut b = vec![start];
    for &c in &edit.cuts {
        let at = to_out(c, in_rate, out.sample_rate);
        if at <= start {
            return Err(Error::msg(format!(
                "a split at {:.2} s is before the start of the show (trimmed at {:.2} s); move or delete one",
                secs(at),
                secs(start)
            )));
        }
        let at = start + (at - start + unit / 2) / unit * unit;
        let last = *b.last().unwrap();
        if at <= last {
            return Err(Error::msg(format!(
                "two splits fall on the same spot (at {:.2} s); move or delete one",
                secs(at)
            )));
        }
        if at >= end {
            return Err(Error::msg(if end < total {
                format!(
                    "a split at {:.2} s is past the end of the show (trimmed at {:.2} s); move or delete one",
                    secs(at),
                    secs(end)
                )
            } else {
                format!("a split at {:.2} s is past the end of the recording", secs(at))
            }));
        }
        b.push(at);
    }
    b.push(end);
    Ok(b)
}

/// The format `render` writes for this recording and processing.
pub fn output_format(layout: &[Vec<PathBuf>], opts: &ProcessOptions) -> Result<PcmFormat> {
    let layout: Vec<Vec<PathBuf>> = layout.iter().filter(|t| !t.is_empty()).cloned().collect();
    if layout.is_empty() {
        return Err(Error::msg("nothing to render"));
    }
    let (feed, staged) = Feed::open(&layout, opts)?;
    Ok(feed.stage.out_format(staged, opts))
}

/// Render `layout` (see [`crate::layout`]) through `opts` and cut it into
/// tracks starting at `cuts` (frames of the recording, ascending, without
/// the 0 at the start). The same as [`render_edit`] with no trims and no
/// track fades.
pub fn render(
    layout: &[Vec<PathBuf>],
    opts: &ProcessOptions,
    cuts: &[u64],
    spec: &OutputSpec,
    dest: impl Fn(usize) -> PathBuf,
    progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Vec<RenderedTrack>> {
    render_edit(layout, opts, &Edit::cuts(cuts), spec, dest, progress)
}

/// Render `layout` (see [`crate::layout`]) through `opts` and cut it into
/// tracks as `edit` says: from its start to its end, split at its cuts,
/// each track with its own fades. `opts.channels`, when set, picks channels
/// of the whole recording (all tracks' channels numbered one after
/// another), and the mixer's tracks count from those. The show's fades
/// (`opts.fade_in` and `opts.fade_out`) go on the start and end of the
/// whole show, after the trims. With normalization, every track gets the
/// same gain (the show as an album) unless `opts.per_track` is on; it is
/// measured with every fade applied.
///
/// `dest` names output track `i`; `progress` is called now and then and
/// can return an error to stop.
pub fn render_edit(
    layout: &[Vec<PathBuf>],
    opts: &ProcessOptions,
    edit: &Edit,
    spec: &OutputSpec,
    dest: impl Fn(usize) -> PathBuf,
    mut progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Vec<RenderedTrack>> {
    if layout.iter().all(|t| t.is_empty()) {
        return Err(Error::msg("nothing to render"));
    }
    let layout: Vec<Vec<PathBuf>> = layout.iter().filter(|t| !t.is_empty()).cloned().collect();
    // The fades go on here, by the envelope, where the trims and the track
    // bounds are known; the chain itself fades nothing.
    let chain = ProcessOptions { fade_in: 0.0, fade_out: 0.0, ..opts.clone() };
    let (feed, staged) = Feed::open(&layout, &chain)?;
    let out = feed.stage.out_format(staged, &chain);
    out.validate().map_err(|m| Error::format(&layout[0][0], m))?;
    let total = feed.stage.total;
    // From here on the recording is in pieces: the tracks, and the set
    // breaks cut out between them, which are read but never written.
    let tracks = edit.cuts.len() + 1;
    let (pieces, track_of) = edit.pieces()?;
    let bounds = bounds(&pieces, staged.sample_rate, out, total)?;
    let n = bounds.len() - 1;
    // Without a trimmed tail the last track runs to the end of the audio.
    let to_eof = bounds[n] == total;
    let envelope = Envelope::new(opts, &pieces, &bounds, out.sample_rate);
    drop(feed);

    // Never write over a source file, or two tracks to one file.
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let inputs: Vec<PathBuf> = layout.iter().flatten().map(|p| real(p)).collect();
    if let Some(bad) = edit.only.iter().flatten().find(|&&i| i >= tracks) {
        return Err(Error::msg(format!("there's no track {}: the show has {tracks}", bad + 1)));
    }
    if edit.only.as_ref().is_some_and(|o| o.is_empty()) {
        return Err(Error::msg("no tracks picked to render"));
    }
    let writes = |i: usize| track_of[i].is_some_and(|t| edit.writes(t));
    // What piece `i` is, for `progress`: a track written or passed, or a
    // set break cut out before the next track.
    let phase = |i: usize| match track_of[i] {
        Some(t) if edit.writes(t) => Phase::Writing(t),
        Some(t) => Phase::Passing(t),
        None => Phase::Cutting(track_of.get(i + 1).copied().flatten().unwrap_or(i)),
    };
    let dests: Vec<PathBuf> = track_of.iter().map(|t| t.map(&dest).unwrap_or_default()).collect();
    for (i, d) in dests.iter().enumerate().filter(|(i, _)| writes(*i)) {
        if inputs.contains(&real(d)) {
            return Err(Error::msg(format!(
                "{} would overwrite a source file; pick another output folder",
                d.display()
            )));
        }
        if dests[..i].iter().enumerate().any(|(j, e)| writes(j) && e == d) {
            return Err(Error::msg(format!(
                "two tracks would both be written to {}; check the file name pattern",
                d.display()
            )));
        }
    }

    // The recording's metadata, for each track: its own time reference
    // (where it starts) and markers. Track names stay only when the
    // channels are the recording's own.
    let source = if spec.carries_meta() { RecorderMeta::read_joined(&layout[0]).ok().flatten() } else { None };
    // Channels picked from one track (no mixing) are still named.
    let picked = opts.channels.as_ref().filter(|_| layout.len() == 1 && opts.mixer.is_none());
    let same_channels = layout.len() == 1 && opts.mixer.is_none();
    let meta = |i: usize, same_audio: bool| {
        source.as_ref().map(|m| {
            let mut m = m.for_output(&Segment {
                start: bounds[i] as i64,
                frames: bounds[i + 1] - bounds[i],
                format: out,
                same_audio,
                same_channels,
            });
            if let Some(c) = picked {
                m.pick_channels(c);
            }
            m
        })
    };

    // Nothing to change: copy the recording's own samples, byte for byte
    // (trimming only leaves some out). The float path below is exact for
    // 8-24-bit audio and 32-bit float, but not for 32-bit integer or 64-bit
    // float sources.
    if opts.is_noop() && !edit.has_fades() && layout.len() == 1 && out == staged {
        return render_copy(&layout[0], out, &bounds, to_eof, spec, &dests, &writes, &phase, &meta, progress);
    }

    // How many frames of track `i` to ask for next, `done` of `len` written.
    let want = |i: usize, done: u64, len: u64| {
        if to_eof && i + 1 == n {
            CHUNK
        } else {
            CHUNK.min((len - done) as usize)
        }
    };
    let measure = opts.normalize.is_some() || opts.true_peak_ceiling.is_some();
    let mut measured: Vec<(Loudness, f64)> = Vec::new();
    // The whole show, measured in one pass across the splits, for the
    // album gain: per-track meters restart at each split (losing gating
    // blocks and inter-sample peaks there), so moving a split would change
    // the gain.
    let mut show: Option<(Loudness, f64)> = None;
    let mut buf = Vec::new();
    if measure {
        let (mut feed, _) = Feed::open(&layout, &chain)?;
        feed.skip(bounds[0], &mut buf)?;
        let mut show_lm = LoudnessMeter::new(out);
        let mut show_tp = TruePeakMeter::new(out);
        for i in 0..n {
            let mut lm = LoudnessMeter::new(out);
            let mut tp = TruePeakMeter::new(out);
            let len = bounds[i + 1] - bounds[i];
            let mut done = 0u64;
            loop {
                let want = want(i, done, len);
                if want == 0 {
                    break;
                }
                let got = feed.take(want, &mut buf)?;
                if got == 0 {
                    break;
                }
                envelope.apply(bounds[i] + done, &mut buf, out.channels as usize);
                lm.process(&buf);
                tp.process(&buf);
                // A set break cut out isn't part of the show's level.
                if track_of[i].is_some() {
                    show_lm.process(&buf);
                    show_tp.process(&buf);
                }
                done += got as u64;
                progress(Phase::Measuring, (bounds[i] + done).min(total), total)?;
            }
            measured.push((lm.finish(), tp.peak()));
        }
        show = Some((show_lm.finish(), show_tp.peak()));
    }
    let gains: Vec<f64> = if !measure {
        vec![opts.gain_db; n]
    } else if opts.per_track {
        measured.iter().map(|(l, tp)| pick_gain(opts, dsp::integrated([l]), l.peak as f64, *tp)).collect()
    } else {
        let (l, tp) = show.as_ref().expect("measured");
        vec![pick_gain(opts, dsp::integrated([l]), l.peak as f64, *tp); n]
    };

    let (mut feed, _) = Feed::open(&layout, &chain)?;
    feed.skip(bounds[0], &mut buf)?;
    let mut q = Quantizer::with_dither(out, opts.dither);
    let align = out.block_align() as u64;
    let mut written = Vec::new();
    let mut bytes = Vec::new();
    let last = (0..n).rev().find(|&i| writes(i)).unwrap_or(0);
    // Track `i`, processed and quantized exactly as it is written, into
    // `sink`; returns the frames done.
    let mut pump = |i: usize,
                    sink: &mut dyn FnMut(&[u8]) -> Result<()>,
                    progress: &mut dyn FnMut(Phase, u64, u64) -> Result<()>|
     -> Result<u64> {
        let open_end = to_eof && i + 1 == n;
        let len = bounds[i + 1] - bounds[i];
        let gain = 10f64.powf(gains[i] / 20.0);
        let phase = phase(i);
        let mut frames = 0u64;
        loop {
            let want = want(i, frames, len);
            if want == 0 {
                break;
            }
            let got = feed.take(want, &mut buf)?;
            if got == 0 {
                break;
            }
            envelope.apply(bounds[i] + frames, &mut buf, out.channels as usize);
            if gain != 1.0 {
                buf.iter_mut().for_each(|s| *s = (*s as f64 * gain) as f32);
            }
            bytes.clear();
            // Quantized even when it isn't written, so the dither (and
            // its noise shaping) runs on into the next track as in a
            // whole render.
            q.quantize(&buf, &mut bytes);
            sink(&bytes)?;
            frames += got as u64;
            progress(phase, (bounds[i] + frames).min(total), total)?;
        }
        if !open_end && frames < len {
            return Err(Error::msg("the recording ended before the last split"));
        }
        Ok(frames)
    };
    for i in 0..=last {
        let len = bounds[i + 1] - bounds[i];
        if !writes(i) {
            pump(i, &mut |_| Ok(()), &mut progress)?;
            continue;
        }
        let mut frames = 0u64;
        let meta = meta(i, false);
        ops::write_audio_meta(&dests[i], spec, out, Some(len * align), meta.as_ref(), |w| {
            frames = pump(i, &mut |b| w.write(b), &mut progress)?;
            Ok(())
        })?;
        let (lufs, true_peak_db) = match measured.get(i) {
            Some((l, tp)) => (dsp::integrated([l]).map(|v| v + gains[i]), Some(dsp::to_db(*tp) + gains[i])),
            None => (None, None),
        };
        written.push(RenderedTrack {
            path: dests[i].clone(),
            frames,
            gain_db: gains[i],
            lufs,
            true_peak_db,
            format: out,
        });
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{self, PcmWrite};
    use crate::dsp::Dither;
    use crate::effects::Normalize;
    use crate::format::OutputFormat;

    fn fmt(ch: u16) -> PcmFormat {
        PcmFormat { sample_rate: 44100, channels: ch, bits_per_sample: 16, float: false }
    }

    /// A WAV of `frames` frames whose samples count up from `start`.
    fn wav(path: &Path, f: PcmFormat, start: i32, frames: usize, scale: i32) -> Vec<u8> {
        let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(path, f).unwrap());
        let mut data = Vec::new();
        for i in 0..frames {
            for c in 0..f.channels as i32 {
                let v = (((start + i as i32) * 7 + c * 1000) % 20000 - 10000) * scale / 100;
                data.extend_from_slice(&(v as i16).to_le_bytes());
            }
        }
        w.write(&data).unwrap();
        w.finish().unwrap();
        data
    }

    fn read(path: &Path) -> Vec<u8> {
        let mut r = audio::open(path).unwrap();
        let mut out = vec![0u8; r.data_len() as usize];
        let n = audio::read_full(r.as_mut(), &mut out).unwrap();
        out.truncate(n);
        out
    }

    fn plain() -> ProcessOptions {
        ProcessOptions { dither: Dither::None, ..Default::default() }
    }

    fn spec(dir: &Path, format: OutputFormat) -> OutputSpec {
        OutputSpec { format, dir: Some(dir.into()), ..Default::default() }
    }

    #[test]
    fn cut_off_part_keeps_later_parts_on_their_channels() {
        // A part that ends partway through a frame (a recorder cut off
        // mid-write) is finished with silence before the next part, as the
        // float path does; joining raw bytes would shift every later sample.
        let dir = tempfile::tempdir().unwrap();
        let f = PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 24, float: false };
        let mut parts = Vec::new();
        let mut datas = Vec::new();
        for k in 0..2u8 {
            let p = dir.path().join(format!("part{k}.wav"));
            let data: Vec<u8> = (0..6000u32).map(|i| (i as u8).wrapping_mul(13).wrapping_add(k * 101)).collect();
            let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(&p, f).unwrap());
            w.write(&data).unwrap();
            w.finish().unwrap();
            parts.push(p);
            datas.push(data);
        }
        // Lose the last 3 bytes of the first part (half a frame).
        let len = std::fs::metadata(&parts[0]).unwrap().len();
        std::fs::OpenOptions::new().write(true).open(&parts[0]).unwrap().set_len(len - 3).unwrap();
        let out = dir.path().join("out.wav");
        copy_pieces(&parts, &[0, 2000], true, &[Some(out.clone())], |_, _, _| Ok(())).unwrap();
        let got = read(&out);
        assert_eq!(got.len(), 12000);
        assert_eq!(got[..5997], datas[0][..5997]);
        assert_eq!(got[5997..6000], [0, 0, 0]);
        assert_eq!(got[6000..], datas[1][..]);
    }

    #[test]
    fn wide_samples_split_bit_for_bit() {
        // 32-bit integer and 64-bit float samples don't survive a trip
        // through f32 (16,777,217 becomes 16,777,216; 0.5000000000000001
        // becomes 0.5); a render that changes nothing copies them as they are.
        let dir = tempfile::tempdir().unwrap();
        for (f, sample) in [
            (PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 32, float: false }, {
                let v: Vec<u8> = 16_777_217i32.to_le_bytes().to_vec();
                v
            }),
            (PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 64, float: true }, {
                let v: Vec<u8> = 0.500_000_000_000_000_1f64.to_le_bytes().to_vec();
                v
            }),
        ] {
            let a = dir.path().join(format!("rec{}.wav", f.bits_per_sample));
            let mut data = Vec::new();
            for i in 0..10_000u32 {
                if i % 3 == 0 {
                    data.extend_from_slice(&sample);
                } else {
                    data.extend((0..f.bits_per_sample / 8).map(|k| (i as u8).wrapping_mul(31).wrapping_add(k as u8)));
                }
            }
            let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(&a, f).unwrap());
            w.write(&data).unwrap();
            w.finish().unwrap();
            let out = dir.path().join(format!("out{}", f.bits_per_sample));
            let made = render(
                &[vec![a.clone()]],
                &plain(),
                &[1234, 4000],
                &spec(&out, OutputFormat::Wav),
                |i| out.join(format!("t{i}.wav")),
                |_, _, _| Ok(()),
            )
            .unwrap();
            let joined: Vec<u8> = made.iter().flat_map(|t| read(&t.path)).collect();
            assert_eq!(joined, read(&a), "{}-bit", f.bits_per_sample);
        }
    }

    #[test]
    fn joined_parts_split_back_bit_for_bit() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("rec.wav"), dir.path().join("rec_001.wav"));
        let mut all = wav(&a, fmt(2), 0, 30_000, 100);
        all.extend(wav(&b, fmt(2), 30_000, 20_000, 100));
        let out = dir.path().join("out");
        // One split in the first part, one exactly on the join, one in the second part.
        let cuts = [588 * 20, 30_000, 588 * 70];
        let made = render(
            &[vec![a.clone(), b.clone()]],
            &plain(),
            &cuts,
            &spec(&out, OutputFormat::Flac),
            |i| out.join(format!("t{i}.flac")),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(made.len(), 4);
        // CD audio: the split on the join (not on a sector) moves to the nearest one.
        assert_eq!(made[0].frames, 588 * 20);
        assert_eq!(made[1].frames, 588 * 51 - 588 * 20);
        let mut joined = Vec::new();
        for t in &made {
            joined.extend(read(&t.path));
        }
        assert_eq!(joined, all, "the tracks put back together are the recording, sample for sample");
        // The sources are untouched.
        assert_eq!(read(&a).len(), 30_000 * 4);
    }

    #[test]
    fn not_cd_audio_splits_on_the_exact_frame() {
        let dir = tempfile::tempdir().unwrap();
        let f = PcmFormat { sample_rate: 48000, ..fmt(2) };
        let a = dir.path().join("a.wav");
        wav(&a, f, 0, 10_000, 100);
        let made = render(
            &[vec![a.clone()]],
            &plain(),
            &[1234],
            &spec(dir.path(), OutputFormat::Wav),
            |i| dir.path().join(format!("t{i}.wav")),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(made[0].frames, 1234);
        assert_eq!(made[1].frames, 10_000 - 1234);
    }

    #[test]
    fn tracks_side_by_side_and_channel_picks() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.wav"), dir.path().join("b.wav"));
        let da = wav(&a, fmt(2), 0, 5000, 100);
        let db = wav(&b, fmt(1), 50, 5000, 100);
        // Channel 3 is b's only channel; channel 1 is a's left.
        let opts = ProcessOptions { channels: Some(vec![2, 0]), ..plain() };
        let made = render(
            &[vec![a.clone()], vec![b.clone()]],
            &opts,
            &[],
            &spec(dir.path(), OutputFormat::Wav),
            |_| dir.path().join("out.wav"),
            |_, _, _| Ok(()),
        )
        .unwrap();
        let got = read(&made[0].path);
        assert_eq!(got.len(), 5000 * 4);
        for i in 0..5000 {
            assert_eq!(got[i * 4..i * 4 + 2], db[i * 2..i * 2 + 2]);
            assert_eq!(got[i * 4 + 2..i * 4 + 4], da[i * 4..i * 4 + 2]);
        }
    }

    #[test]
    fn normalizing_the_show_keeps_one_gain_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("loud.wav"), dir.path().join("quiet.wav"));
        wav(&a, fmt(2), 0, 88_200, 100);
        wav(&b, fmt(2), 0, 88_200, 20);
        let layout = [vec![a.clone(), b.clone()]];
        let opts = ProcessOptions { normalize: Some(Normalize::Peak(-1.0)), ..plain() };
        let run = |opts: &ProcessOptions, sub: &str| {
            let out = dir.path().join(sub);
            render(
                &layout,
                opts,
                &[88_200],
                &spec(&out, OutputFormat::Wav),
                |i| out.join(format!("{i}.wav")),
                |_, _, _| Ok(()),
            )
            .unwrap()
        };
        let album = run(&opts, "album");
        assert!((album[0].gain_db - album[1].gain_db).abs() < 1e-9);
        let each = run(&ProcessOptions { per_track: true, ..opts.clone() }, "each");
        // The quiet half is a fifth as loud: about 14 dB more gain.
        let diff = each[1].gain_db - each[0].gain_db;
        assert!((diff - 13.98).abs() < 0.2, "{each:?}");
    }

    #[test]
    fn album_gain_does_not_depend_on_where_the_splits_are() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        wav(&a, fmt(2), 0, 44_100 * 6, 60);
        let opts = ProcessOptions { normalize: Some(Normalize::Lufs(-16.0)), ..plain() };
        let gain = |cuts: &[u64], sub: &str| {
            let out = dir.path().join(sub);
            let made = render(
                &[vec![a.clone()]],
                &opts,
                cuts,
                &spec(&out, OutputFormat::Wav),
                |i| out.join(format!("{i}.wav")),
                |_, _, _| Ok(()),
            )
            .unwrap();
            made[0].gain_db
        };
        let none = gain(&[], "none");
        // Splits every 300 ms: each track is shorter than a 400 ms gating
        // block, so per-track meters would have measured nothing at all.
        let dense: Vec<u64> = (1..20).map(|k| k * 588 * 23).collect();
        let cut = gain(&dense, "dense");
        assert!((none - cut).abs() < 0.01, "no splits {none} dB, dense splits {cut} dB");
    }

    #[test]
    fn refuses_to_write_over_a_source() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.wav");
        wav(&a, fmt(2), 0, 1000, 100);
        let spec = OutputSpec { overwrite: true, ..spec(dir.path(), OutputFormat::Wav) };
        let err = render(&[vec![a.clone()]], &plain(), &[], &spec, |_| a.clone(), |_, _, _| Ok(())).unwrap_err();
        assert!(err.to_string().contains("overwrite a source"), "{err}");
    }

    #[test]
    fn trimming_leaves_out_the_head_and_tail_bit_for_bit() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        let all = wav(&a, fmt(2), 0, 50_000, 100);
        let out = dir.path().join("out");
        // A head trim that isn't on a sector: the tracks still are whole
        // sectors long, counted from it.
        let edit = Edit { cuts: vec![1000 + 588 * 30], start: 1000, end: Some(45_000), ..Default::default() };
        let made = render_edit(
            &[vec![a.clone()]],
            &plain(),
            &edit,
            &spec(&out, OutputFormat::Flac),
            |i| out.join(format!("t{i}.flac")),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(made[0].frames, 588 * 30);
        assert_eq!(made[1].frames, 45_000 - 1000 - 588 * 30);
        let joined: Vec<u8> = made.iter().flat_map(|t| read(&t.path)).collect();
        assert_eq!(joined, all[1000 * 4..45_000 * 4], "the tracks are the recording between the trims");
    }

    #[test]
    fn a_cut_set_break_is_left_out_bit_for_bit() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        let all = wav(&a, fmt(2), 0, 50_000, 100);
        let out = dir.path().join("out");
        // Set 1 to 20,000; a set break from there to 30,000; set 2 in two
        // tracks. The splits are all on CD sectors from the start.
        let edit =
            Edit { cuts: vec![588 * 20, 588 * 51, 588 * 70], gaps: vec![None, Some(588 * 34)], ..Default::default() };
        let mut phases = Vec::new();
        let made = render_edit(
            &[vec![a.clone()]],
            &plain(),
            &edit,
            &spec(&out, OutputFormat::Flac),
            |i| out.join(format!("t{i}.flac")),
            |p, _, _| {
                if phases.last() != Some(&p) {
                    phases.push(p);
                }
                Ok(())
            },
        )
        .unwrap();
        let names: Vec<String> =
            made.iter().map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["t0.flac", "t1.flac", "t2.flac", "t3.flac"], "the set break is no track");
        assert_eq!(made[1].frames, 588 * 14, "track 2 ends where the set break starts");
        let kept: Vec<u8> = made.iter().flat_map(|t| read(&t.path)).collect();
        let want = [&all[..588 * 34 * 4], &all[588 * 51 * 4..]].concat();
        assert_eq!(kept, want, "everything but the set break, sample for sample");
        assert_eq!(
            phases,
            [Phase::Writing(0), Phase::Writing(1), Phase::Cutting(2), Phase::Writing(2), Phase::Writing(3)]
        );
    }

    #[test]
    fn a_cut_set_break_is_not_measured_or_picked() {
        // A loud set break (applause, the PA) would turn the show down if
        // it were measured; cut out, it changes nothing.
        let dir = tempfile::tempdir().unwrap();
        let quiet = dir.path().join("quiet.wav");
        let loud = dir.path().join("loud.wav");
        let q = wav(&quiet, fmt(2), 0, 30_000, 20);
        // The middle third of the loud one is full scale (on CD sectors,
        // where the splits land).
        let (a, b) = (588 * 17, 588 * 34);
        let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(&loud, fmt(2)).unwrap());
        let mut data = q[..a * 4].to_vec();
        data.extend((0..(b - a) * 2).flat_map(|i| (if i % 4 < 2 { 32000i16 } else { -32000 }).to_le_bytes()));
        data.extend_from_slice(&q[b * 4..]);
        w.write(&data).unwrap();
        w.finish().unwrap();
        let opts = ProcessOptions { normalize: Some(Normalize::Peak(-1.0)), ..plain() };
        let edit = Edit { cuts: vec![b as u64], gaps: vec![Some(a as u64)], ..Default::default() };
        let mut gains = Vec::new();
        for f in [&quiet, &loud] {
            let out = dir.path().join(f.file_stem().unwrap());
            let made = render_edit(
                &[vec![f.to_path_buf()]],
                &opts,
                &edit,
                &spec(&out, OutputFormat::Wav),
                |i| out.join(format!("t{i}.wav")),
                |_, _, _| Ok(()),
            )
            .unwrap();
            assert_eq!(made.len(), 2);
            gains.push(made[0].gain_db);
        }
        assert!((gains[0] - gains[1]).abs() < 1e-9, "the same gain either way: {gains:?}");
        // Track numbers skip the set break: there are two tracks.
        let out = dir.path().join("picked");
        let only = Edit { only: Some(vec![1]), ..edit.clone() };
        let made = render_edit(
            &[vec![quiet.clone()]],
            &plain(),
            &only,
            &spec(&out, OutputFormat::Wav),
            |i| out.join(format!("t{i}.wav")),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(made.len(), 1);
        assert_eq!(read(&made[0].path), q[b * 4..]);
        let three = Edit { only: Some(vec![2]), ..edit.clone() };
        let err = render_edit(
            &[vec![quiet.clone()]],
            &plain(),
            &three,
            &spec(&out, OutputFormat::Wav),
            |i| out.join(format!("x{i}.wav")),
            |_, _, _| Ok(()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("the show has 2"), "{err}");
        // A set break that doesn't start between two splits is refused.
        let bad = Edit { cuts: vec![20_000], gaps: vec![Some(25_000)], ..Default::default() };
        let err = render_edit(
            &[vec![quiet.clone()]],
            &plain(),
            &bad,
            &spec(&out, OutputFormat::Wav),
            |i| out.join(format!("y{i}.wav")),
            |_, _, _| Ok(()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("set break"), "{err}");
    }

    #[test]
    fn picked_tracks_come_out_as_in_a_whole_render() {
        // Both paths: a straight copy, and processing with normalization
        // (one gain for the whole show), a 48 kHz to 44.1 kHz resample
        // (filter state across splits), 16-bit with shaped dither (state
        // that runs on from track to track) and fades.
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        wav(&a, PcmFormat { sample_rate: 48000, ..fmt(2) }, 0, 60_000, 60);
        let processed = ProcessOptions {
            normalize: Some(Normalize::Peak(-1.0)),
            rate: Some(44100),
            sample: Some(crate::ops::SampleFormat { bits: 16, float: false }),
            dither: Dither::Shaped,
            fade_in: 0.05,
            ..Default::default()
        };
        for (name, opts) in [("copy", plain()), ("processed", processed)] {
            let edit = Edit {
                cuts: vec![10_000, 25_000, 40_000],
                start: 500,
                end: None,
                fades: vec![(0.0, 0.0), (0.0, 0.1)],
                ..Default::default()
            };
            let whole = dir.path().join(format!("{name}-whole"));
            let made = render_edit(
                &[vec![a.clone()]],
                &opts,
                &edit,
                &spec(&whole, OutputFormat::Flac),
                |i| whole.join(format!("t{i}.flac")),
                |_, _, _| Ok(()),
            )
            .unwrap();
            assert_eq!(made.len(), 4);
            let some = dir.path().join(format!("{name}-some"));
            let mut passed = Vec::new();
            let picked = render_edit(
                &[vec![a.clone()]],
                &opts,
                &Edit { only: Some(vec![2, 1]), ..edit.clone() },
                &spec(&some, OutputFormat::Flac),
                |i| some.join(format!("t{i}.flac")),
                |phase, _, _| {
                    if let Phase::Passing(i) = phase {
                        passed.push(i);
                    }
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(picked.len(), 2, "{name}");
            for (t, i) in picked.iter().zip([1, 2]) {
                assert_eq!(t.path, some.join(format!("t{i}.flac")), "{name}");
                assert_eq!(read(&t.path), read(&made[i].path), "{name}: track {i}");
                assert_eq!(t.gain_db, made[i].gain_db, "{name}");
            }
            // Track 0 was gone through, not written; nothing after track 2 was read.
            assert!(passed.iter().all(|&i| i == 0) && !passed.is_empty(), "{name}: {passed:?}");
            assert!(!some.join("t0.flac").exists() && !some.join("t3.flac").exists());
        }
        // A track the show doesn't have, or none at all, is refused.
        for (only, msg) in [(vec![4], "no track 5"), (vec![], "no tracks picked")] {
            let e = render_edit(
                &[vec![a.clone()]],
                &plain(),
                &Edit { cuts: vec![10_000, 25_000, 40_000], only: Some(only), ..Default::default() },
                &spec(dir.path(), OutputFormat::Flac),
                |i| dir.path().join(format!("x{i}.flac")),
                |_, _, _| Ok(()),
            )
            .unwrap_err()
            .to_string();
            assert!(e.contains(msg), "{e}");
        }
    }

    #[test]
    fn trims_through_the_processing_too() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("show.wav");
        let all = wav(&a, PcmFormat { sample_rate: 48000, ..fmt(2) }, 0, 20_000, 100);
        // Gain of 0 dB through the float path (a 48 kHz output isn't CD
        // audio, so nothing snaps): exactly the samples between the trims.
        let opts = ProcessOptions { true_peak_ceiling: None, gain_db: 1e-9, ..plain() };
        let edit = Edit { cuts: vec![5000], start: 777, end: Some(19_001), ..Default::default() };
        let out = dir.path().join("out");
        let made = render_edit(
            &[vec![a.clone()]],
            &opts,
            &edit,
            &spec(&out, OutputFormat::Wav),
            |i| out.join(format!("t{i}.wav")),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(made[0].frames, 5000 - 777);
        assert_eq!(made[1].frames, 19_001 - 5000);
        let joined: Vec<u8> = made.iter().flat_map(|t| read(&t.path)).collect();
        assert_eq!(joined, all[777 * 4..19_001 * 4]);
    }

    /// The samples of a 16-bit WAV, as numbers.
    fn samples(path: &Path) -> Vec<i16> {
        read(path).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    /// A WAV that holds one level all the way through.
    fn steady(path: &Path, f: PcmFormat, frames: usize, v: i16) {
        let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(path, f).unwrap());
        let data: Vec<u8> = (0..frames * f.channels as usize).flat_map(|_| v.to_le_bytes()).collect();
        w.write(&data).unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn track_and_show_fades_fall_where_they_are_set() {
        let dir = tempfile::tempdir().unwrap();
        let f = PcmFormat { sample_rate: 1000, channels: 1, bits_per_sample: 16, float: false };
        let a = dir.path().join("show.wav");
        steady(&a, f, 10_000, 10_000);
        // The show runs 1 s to 9 s with a 0.5 s fade at each end; track 1
        // fades out over its last 0.2 s and track 2 in over its first 0.1 s.
        let opts = ProcessOptions { fade_in: 0.5, fade_out: 0.5, fade_curve: FadeCurve::Linear, ..plain() };
        let edit = Edit {
            cuts: vec![4000],
            start: 1000,
            end: Some(9000),
            fades: vec![(0.0, 0.2), (0.1, 0.0)],
            ..Default::default()
        };
        let out = dir.path().join("out");
        let made = render_edit(
            &[vec![a.clone()]],
            &opts,
            &edit,
            &spec(&out, OutputFormat::Wav),
            |i| out.join(format!("t{i}.wav")),
            |_, _, _| Ok(()),
        )
        .unwrap();
        let (t1, t2) = (samples(&made[0].path), samples(&made[1].path));
        assert_eq!((t1.len(), t2.len()), (3000, 5000));
        // The show's fade in: from silence at the trimmed start, full by 0.5 s.
        assert_eq!(t1[0], 0);
        assert!((t1[250] - 5000).abs() <= 1, "{}", t1[250]);
        assert_eq!(t1[500], 10_000);
        // Track 1's own fade out lands on silence at its last frame.
        assert_eq!(t1[2799], 10_000);
        assert!((t1[2900] - 5000).abs() <= 60, "{}", t1[2900]);
        assert_eq!(t1[2999], 0);
        // Track 2 fades in from silence over its first 0.1 s.
        assert_eq!(t2[0], 0);
        assert_eq!(t2[100], 10_000);
        // The show's fade out at the trimmed end.
        assert_eq!(t2[4499], 10_000);
        assert_eq!(t2[4999], 0);
    }

    #[test]
    fn a_track_fade_longer_than_the_track_stops_at_its_edges() {
        let dir = tempfile::tempdir().unwrap();
        let f = PcmFormat { sample_rate: 1000, channels: 2, bits_per_sample: 16, float: false };
        let a = dir.path().join("show.wav");
        steady(&a, f, 2000, 8000);
        let opts = ProcessOptions { fade_curve: FadeCurve::Linear, ..plain() };
        let edit = Edit { cuts: vec![1000], fades: vec![(5.0, 0.0)], ..Default::default() };
        let out = dir.path().join("out");
        let made = render_edit(
            &[vec![a.clone()]],
            &opts,
            &edit,
            &spec(&out, OutputFormat::Wav),
            |i| out.join(format!("t{i}.wav")),
            |_, _, _| Ok(()),
        )
        .unwrap();
        let (t1, t2) = (samples(&made[0].path), samples(&made[1].path));
        // The whole of track 1 is the fade; track 2 is untouched.
        assert_eq!(t1[0], 0);
        assert!(t1[1998] > 7900);
        assert!(t2.iter().all(|&v| v == 8000));
    }

    #[test]
    fn splits_outside_the_trims_are_refused() {
        let out = fmt(2);
        let edit = |cuts: &[u64], start, end| Edit { cuts: cuts.to_vec(), start, end, ..Default::default() };
        let e = bounds(&edit(&[500], 1000, None), 44100, out, 100_000).unwrap_err();
        assert!(e.to_string().contains("before the start of the show"), "{e}");
        let e = bounds(&edit(&[90_000], 0, Some(80_000)), 44100, out, 100_000).unwrap_err();
        assert!(e.to_string().contains("past the end of the show"), "{e}");
        let e = bounds(&edit(&[], 5000, Some(5000)), 44100, out, 100_000).unwrap_err();
        assert!(e.to_string().contains("leaves nothing"), "{e}");
        // A tail trim past the end is the end.
        assert_eq!(bounds(&edit(&[], 0, Some(200_000)), 44100, out, 100_000).unwrap(), vec![0, 100_000]);
    }

    #[test]
    fn splits_must_be_in_order_and_inside() {
        let out = fmt(2);
        assert!(bounds(&Edit::cuts(&[100, 100]), 44100, out, 10_000).is_err());
        assert!(bounds(&Edit::cuts(&[20_000]), 44100, out, 10_000).is_err());
        // Resampled: 48 kHz positions scale to 44.1 kHz and snap to sectors.
        let b = bounds(&Edit::cuts(&[48_000]), 48_000, out, 1_000_000).unwrap();
        assert_eq!(b, vec![0, 44_100, 1_000_000]);
    }
}
