//! Rendering a show: the recording's files (joined end to end, tracks side
//! by side), through the processing chain, cut into tracks at the split
//! points and written in the output format, all in one pass. The source
//! files are only read.

use std::path::{Path, PathBuf};

use crate::dsp::{self, Loudness, LoudnessMeter, Quantizer, TruePeakMeter};
use crate::effects::{pick_gain, ProcessOptions, Source, Stage};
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

/// The source through the chain, handed out a piece at a time.
struct Feed {
    src: Source,
    select: Option<Vec<usize>>,
    in_ch: usize,
    ch: usize,
    stage: Stage,
    chunk: Vec<f32>,
    picked: Vec<f32>,
    work: Vec<f32>,
    pending: Vec<f32>,
    head: usize,
    ended: bool,
}

impl Feed {
    fn open(layout: &[Vec<PathBuf>], opts: &ProcessOptions) -> Result<(Feed, PcmFormat)> {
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

    /// Up to `max` frames of processed audio into `out`; 0 at the end.
    fn take(&mut self, max: usize, out: &mut Vec<f32>) -> Result<usize> {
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

/// Write the tracks straight from the source files' PCM bytes (joined end
/// to end), for a render that changes nothing.
fn render_copy(
    files: &[PathBuf],
    out: PcmFormat,
    bounds: &[u64],
    spec: &OutputSpec,
    dests: &[PathBuf],
    mut progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Vec<RenderedTrack>> {
    let align = out.block_align() as u64;
    let total = *bounds.last().unwrap_or(&0);
    let mut sources = files.iter();
    let mut cur: Option<Box<dyn crate::audio::PcmRead>> = None;
    // Fill `buf` from the files in turn; fewer bytes only at the very end.
    let mut read = |buf: &mut [u8]| -> Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            if cur.is_none() {
                match sources.next() {
                    Some(f) => cur = Some(crate::audio::open(f)?),
                    None => break,
                }
            }
            let got = cur.as_mut().unwrap().read(&mut buf[n..])?;
            if got == 0 {
                cur = None;
            } else {
                n += got;
            }
        }
        Ok(n)
    };
    let mut buf = vec![0u8; CHUNK * align as usize];
    let mut written = Vec::new();
    for (i, dest) in dests.iter().enumerate() {
        let last = i + 1 == dests.len();
        let len = bounds[i + 1] - bounds[i];
        let mut frames = 0u64;
        ops::write_audio(dest, spec, out, Some(len * align), |w| {
            loop {
                let want = if last { CHUNK as u64 } else { (CHUNK as u64).min(len - frames) };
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
                progress(Phase::Writing(i), (bounds[i] + frames).min(total), total)?;
            }
            if !last && frames < len {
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

/// Where each output track starts and the last one ends, in output frames.
fn bounds(cuts: &[u64], in_rate: u32, out: PcmFormat, total: u64) -> Result<Vec<u64>> {
    let mut b = vec![0u64];
    // CD audio is cut on sector boundaries (1/75 s), as a CD player needs.
    let unit = if out.is_cd_quality() { SECTOR_BYTES / out.block_align() as u64 } else { 1 };
    let secs = |f: u64| f as f64 / out.sample_rate.max(1) as f64;
    for &c in cuts {
        let mut at = if in_rate == out.sample_rate {
            c
        } else {
            ((c as u128 * out.sample_rate as u128 + in_rate as u128 / 2) / in_rate.max(1) as u128) as u64
        };
        at = (at + unit / 2) / unit * unit;
        let last = *b.last().unwrap();
        if at <= last {
            return Err(Error::msg(format!(
                "two splits fall on the same spot (at {:.2} s); move or delete one",
                secs(at)
            )));
        }
        if at >= total {
            return Err(Error::msg(format!("a split at {:.2} s is past the end of the recording", secs(at))));
        }
        b.push(at);
    }
    b.push(total);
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
/// the 0 at the start). `opts.channels`, when set, picks channels of the
/// whole recording (all tracks' channels numbered one after another), and
/// the mixer's tracks count from those. Fades go on the start and end of
/// the whole show. With normalization, every track gets the same gain
/// (the show as an album) unless `opts.per_track` is on.
///
/// `dest` names output track `i`; `progress` is called now and then and
/// can return an error to stop.
pub fn render(
    layout: &[Vec<PathBuf>],
    opts: &ProcessOptions,
    cuts: &[u64],
    spec: &OutputSpec,
    dest: impl Fn(usize) -> PathBuf,
    mut progress: impl FnMut(Phase, u64, u64) -> Result<()>,
) -> Result<Vec<RenderedTrack>> {
    if layout.iter().all(|t| t.is_empty()) {
        return Err(Error::msg("nothing to render"));
    }
    let layout: Vec<Vec<PathBuf>> = layout.iter().filter(|t| !t.is_empty()).cloned().collect();
    let (feed, staged) = Feed::open(&layout, opts)?;
    let out = feed.stage.out_format(staged, opts);
    out.validate().map_err(|m| Error::format(&layout[0][0], m))?;
    let total = feed.stage.total;
    let bounds = bounds(cuts, staged.sample_rate, out, total)?;
    let n = bounds.len() - 1;
    drop(feed);

    // Never write over a source file, or two tracks to one file.
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let inputs: Vec<PathBuf> = layout.iter().flatten().map(|p| real(p)).collect();
    let dests: Vec<PathBuf> = (0..n).map(&dest).collect();
    for (i, d) in dests.iter().enumerate() {
        if inputs.contains(&real(d)) {
            return Err(Error::msg(format!(
                "{} would overwrite a source file; pick another output folder",
                d.display()
            )));
        }
        if dests[..i].contains(d) {
            return Err(Error::msg(format!(
                "two tracks would both be written to {}; check the file name pattern",
                d.display()
            )));
        }
    }

    // Nothing to change: copy the recording's own samples, byte for byte.
    // The float path below is exact for 8-24-bit audio and 32-bit float,
    // but not for 32-bit integer or 64-bit float sources.
    if opts.is_noop() && layout.len() == 1 && out == staged {
        return render_copy(&layout[0], out, &bounds, spec, &dests, progress);
    }

    let measure = opts.normalize.is_some() || opts.true_peak_ceiling.is_some();
    let mut measured: Vec<(Loudness, f64)> = Vec::new();
    // The whole show, measured in one pass across the splits, for the
    // album gain: per-track meters restart at each split (losing gating
    // blocks and inter-sample peaks there), so moving a split would change
    // the gain.
    let mut show: Option<(Loudness, f64)> = None;
    let mut buf = Vec::new();
    if measure {
        let (mut feed, _) = Feed::open(&layout, opts)?;
        let mut show_lm = LoudnessMeter::new(out);
        let mut show_tp = TruePeakMeter::new(out);
        for i in 0..n {
            let mut lm = LoudnessMeter::new(out);
            let mut tp = TruePeakMeter::new(out);
            let mut pos = bounds[i];
            loop {
                let want = if i + 1 == n { CHUNK } else { CHUNK.min((bounds[i + 1] - pos) as usize) };
                if want == 0 {
                    break;
                }
                let got = feed.take(want, &mut buf)?;
                if got == 0 {
                    break;
                }
                lm.process(&buf);
                tp.process(&buf);
                show_lm.process(&buf);
                show_tp.process(&buf);
                pos += got as u64;
                progress(Phase::Measuring, pos.min(total), total)?;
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

    let (mut feed, _) = Feed::open(&layout, opts)?;
    let mut q = Quantizer::with_dither(out, opts.dither);
    let align = out.block_align() as u64;
    let mut written = Vec::new();
    let mut bytes = Vec::new();
    for i in 0..n {
        let last = i + 1 == n;
        let len = bounds[i + 1] - bounds[i];
        let gain = 10f64.powf(gains[i] / 20.0);
        let mut frames = 0u64;
        ops::write_audio(&dests[i], spec, out, Some(len * align), |w| {
            loop {
                let want = if last { CHUNK } else { CHUNK.min((len - frames) as usize) };
                if want == 0 {
                    break;
                }
                let got = feed.take(want, &mut buf)?;
                if got == 0 {
                    break;
                }
                if gain != 1.0 {
                    buf.iter_mut().for_each(|s| *s = (*s as f64 * gain) as f32);
                }
                bytes.clear();
                q.quantize(&buf, &mut bytes);
                w.write(&bytes)?;
                frames += got as u64;
                progress(Phase::Writing(i), (bounds[i] + frames).min(total), total)?;
            }
            if !last && frames < len {
                return Err(Error::msg("the recording ended before the last split"));
            }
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
    fn splits_must_be_in_order_and_inside() {
        let out = fmt(2);
        assert!(bounds(&[100, 100], 44100, out, 10_000).is_err());
        assert!(bounds(&[20_000], 44100, out, 10_000).is_err());
        // Resampled: 48 kHz positions scale to 44.1 kHz and snap to sectors.
        let b = bounds(&[48_000], 48_000, out, 1_000_000).unwrap();
        assert_eq!(b, vec![0, 44_100, 1_000_000]);
    }
}
