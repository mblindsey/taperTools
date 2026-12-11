// The fill-in method (`interpolate`) is ported from Audacity's
// InterpolateAudio.cpp, Copyright (c) Dominic Mazzoni and the Audacity
// authors, GPL-2.0-or-later, used here under GPL-3.0-or-later. Changed for
// TaperTools (seeded noise, banded solver): see below and
// THIRD_PARTY_NOTICES.md.

//! Repairs, as EAC's WAV editor and Audacity offer them: filling in short
//! damaged stretches (clicks, and the problem sectors a rip log lists) from
//! the audio around them, and removing a DC offset.
//!
//! **Filling in** ([`interpolate`]) is a port of Audacity's Repair effect
//! (`InterpolateAudio.cpp` by Dominic Mazzoni, GPL-2.0-or-later): least
//! squares autoregression (LSAR). An autoregressive model of the music is
//! fitted to the good audio on both sides of the gap, and the gap is filled
//! with the samples that model predicts best from both sides at once. It
//! works well over a few milliseconds (one CD sector is 13 ms) and less well
//! the longer the gap, so longer stretches are refused ([`MAX_REPAIR`]).
//! Two things differ from Audacity, neither changing the method: the tiny
//! noise added to keep the equations well-conditioned comes from a fixed
//! seed, so a repair gives the same file every time and on every system;
//! and the equations are solved with banded Cholesky factorization (they are
//! banded), so a whole sector is repaired in a moment.
//!
//! **DC offset** ([`measure_dc`], [`remove_dc`]): the average of a
//! channel, which should be zero. Some recorders, sound cards and old
//! cassette and DAT transfers add a constant to it. It is inaudible but
//! uses up headroom and makes edits click. Removing it subtracts each
//! channel's average, rounded to a whole step of the file's bit depth, so
//! nothing else in the audio changes.
//!
//! [`repair_rip`] repairs the problem sectors a rip log lists, writing new
//! copies of the tracks and keeping the rip as it is.

use std::path::{Path, PathBuf};

use crate::audio;
use crate::error::{Error, Result};
use crate::format::PcmFormat;
use crate::ops::OutputSpec;
use crate::OutputFormat;

/// The longest stretch [`interpolate`] fills: 4 CD sectors, 2352 samples
/// (53 ms at 44.1 kHz). Audacity's own limit is 128 samples, for clicks;
/// a damaged CD sector is 588. Longer than this, a fill can't follow the
/// music well enough: listen there and fix it by hand.
pub const MAX_REPAIR: usize = 2352;

/// Audio either side of a gap used to fit the model: twice the gap, but at
/// least this many samples (as Audacity does).
const MIN_CONTEXT: usize = 128;

/// A small, fixed pseudo-random generator for the conditioning noise.
struct Lcg(u64);

impl Lcg {
    /// A value in [-0.5, 0.5).
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) - 0.5
    }
}

/// Fills `buf[first..first + n]` from the samples around it (Audacity's
/// `InterpolateAudio`: least squares autoregression), for one channel of
/// audio scaled to ±1. Falls back to a straight line (or a decay at the
/// buffer's ends) when there is too little audio around the gap.
pub fn interpolate(buf: &mut [f64], first: usize, n: usize) {
    let len = buf.len();
    if n == 0 || n >= len || first + n > len {
        return;
    }
    if first == 0 {
        // The model predicts forward, so it does poorly at a buffer's start:
        // turn the problem around.
        buf.reverse();
        interpolate(buf, len - n, n);
        buf.reverse();
        return;
    }
    let after = len - (first + n);
    let p = (n * 3).min(50).min((first.saturating_sub(1)).max(after.saturating_sub(1)));
    if p < 3 || p >= len {
        linear(buf, first, n);
        return;
    }
    // A little noise (about 1 bit of 16-bit audio, far less than a step)
    // keeps the equations from being nearly singular. Fixed seed: the same
    // repair every time.
    let mut rng = Lcg(0x5441_5045_5254_4f4f ^ len as u64 ^ ((first as u64) << 20));
    let s: Vec<f64> = buf.iter().map(|&x| x + rng.next() / 10000.0).collect();
    let good = |i: usize| i + p < first || i >= first + n;

    // The autoregression coefficients: a least squares fit to the good
    // audio, s[i + p] ≈ Σ a[c] s[i + c].
    let mut x = vec![0.0; p * p];
    let mut b = vec![0.0; p];
    for i in (0..len - p).filter(|&i| good(i)) {
        for r in 0..p {
            for c in 0..p {
                x[r * p + c] += s[i + r] * s[i + c];
            }
            b[r] += s[i + p] * s[i + r];
        }
    }
    let Some(a) = solve_dense(&mut x, &mut b, p) else {
        linear(buf, first, n);
        return;
    };

    // Each row r of the model's equations says
    //   e[r] = s[r + p] - Σ a[c] s[r + c],
    // which should be small. Writing coefficient k of row r as w(k), with
    // w(p) = 1 and w(c) = -a[c], the unknown samples u minimize Σ e[r]²:
    //   (Auᵀ Au) u = -Auᵀ (Ak sk),
    // where Au holds the coefficients of the unknown samples and Ak sk the
    // known part of each row. Auᵀ Au is banded (bandwidth p).
    let w = |k: usize| if k == p { 1.0 } else { -a[k] };
    let bw = p + 1;
    // Lower band of Auᵀ Au: band[i * bw + d] is entry (i, i - d).
    let mut band = vec![0.0; n * bw];
    let mut rhs = vec![0.0; n];
    for r in 0..len - p {
        // Columns r..=r+p; the unknown ones are first..first+n.
        let lo = r.max(first);
        let hi = (r + p).min(first + n - 1);
        if lo > hi {
            continue;
        }
        let known: f64 = (r..=r + p).filter(|&c| c < first || c >= first + n).map(|c| w(c - r) * s[c]).sum();
        for ci in lo..=hi {
            let (i, wi) = (ci - first, w(ci - r));
            rhs[i] -= wi * known;
            for cj in lo..=ci {
                let j = cj - first;
                band[i * bw + (i - j)] += wi * w(cj - r);
            }
        }
    }
    if !solve_banded(&mut band, &mut rhs, n, bw) {
        linear(buf, first, n);
        return;
    }
    buf[first..first + n].copy_from_slice(&rhs);
}

/// Audacity's fallback: a straight line across the gap, or at either end
/// of the buffer a line that decays to zero.
fn linear(buf: &mut [f64], first: usize, n: usize) {
    let len = buf.len();
    let decay = 0.9;
    if first == 0 && n + 1 < len {
        let (mut delta, mut value) = (buf[n] - buf[n + 1], buf[n]);
        for i in (0..n).rev() {
            value += delta;
            buf[i] = value;
            value *= decay;
            delta *= decay;
        }
    } else if first + n == len && first >= 2 {
        let (mut delta, mut value) = (buf[first - 1] - buf[first - 2], buf[first - 1]);
        for v in &mut buf[first..] {
            value += delta;
            *v = value;
            value *= decay;
            delta *= decay;
        }
    } else if first > 0 && first + n < len {
        let (v1, v2) = (buf[first - 1], buf[first + n]);
        let delta = (v2 - v1) / (n + 1) as f64;
        for (k, v) in buf[first..first + n].iter_mut().enumerate() {
            *v = v1 + delta * (k + 1) as f64;
        }
    } else {
        buf[first..first + n].fill(0.0);
    }
}

/// Solves the symmetric positive definite `m` (n × n, row-major) times x
/// = `b` by Cholesky factorization, in place. `None` when it isn't
/// positive definite.
fn solve_dense(m: &mut [f64], b: &mut [f64], n: usize) -> Option<Vec<f64>> {
    for j in 0..n {
        let mut d = m[j * n + j];
        for k in 0..j {
            d -= m[j * n + k] * m[j * n + k];
        }
        if d <= 0.0 || !d.is_finite() {
            return None;
        }
        let d = d.sqrt();
        m[j * n + j] = d;
        for i in j + 1..n {
            let mut v = m[i * n + j];
            for k in 0..j {
                v -= m[i * n + k] * m[j * n + k];
            }
            m[i * n + j] = v / d;
        }
    }
    for i in 0..n {
        let mut v = b[i];
        for k in 0..i {
            v -= m[i * n + k] * b[k];
        }
        b[i] = v / m[i * n + i];
    }
    for i in (0..n).rev() {
        let mut v = b[i];
        for k in i + 1..n {
            v -= m[k * n + i] * b[k];
        }
        b[i] = v / m[i * n + i];
    }
    Some(b.to_vec())
}

/// Solves a banded symmetric positive definite system (lower band:
/// `band[i * bw + d]` is entry (i, i - d)) by Cholesky factorization, in
/// place; the answer replaces `b`. False when it isn't positive definite.
fn solve_banded(band: &mut [f64], b: &mut [f64], n: usize, bw: usize) -> bool {
    let at = |i: usize, j: usize| i * bw + (i - j);
    for j in 0..n {
        let k0 = j.saturating_sub(bw - 1);
        let mut d = band[at(j, j)];
        for k in k0..j {
            d -= band[at(j, k)] * band[at(j, k)];
        }
        if d <= 0.0 || !d.is_finite() {
            return false;
        }
        let d = d.sqrt();
        band[at(j, j)] = d;
        for i in j + 1..(j + bw).min(n) {
            let mut v = band[at(i, j)];
            for k in i.saturating_sub(bw - 1)..j {
                v -= band[at(i, k)] * band[at(j, k)];
            }
            band[at(i, j)] = v / d;
        }
    }
    for i in 0..n {
        let mut v = b[i];
        for k in i.saturating_sub(bw - 1)..i {
            v -= band[at(i, k)] * b[k];
        }
        b[i] = v / band[at(i, i)];
    }
    for i in (0..n).rev() {
        let mut v = b[i];
        for k in i + 1..(i + bw).min(n) {
            v -= band[at(k, i)] * b[k];
        }
        b[i] = v / band[at(i, i)];
    }
    true
}

// ---------------------------------------------------------------- files

/// A stretch to fill in, in sample frames from the file's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub start: u64,
    pub frames: u64,
}

/// Merges spots that touch or overlap, sorted by start.
pub fn merge_spots(mut spots: Vec<Spot>) -> Vec<Spot> {
    spots.sort_by_key(|s| s.start);
    let mut out: Vec<Spot> = Vec::new();
    for s in spots.into_iter().filter(|s| s.frames > 0) {
        match out.last_mut() {
            Some(l) if s.start <= l.start + l.frames => {
                l.frames = l.frames.max(s.start + s.frames - l.start);
            }
            _ => out.push(s),
        }
    }
    out
}

/// What [`repair_file`] did with one spot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpotResult {
    Repaired(Spot),
    /// Longer than [`MAX_REPAIR`]: left as it was.
    TooLong(Spot),
}

/// The output format a file is copied to: its own.
pub fn format_of(path: &Path) -> Result<OutputFormat> {
    Ok(match audio::detect(path)? {
        audio::AudioKind::Wav => OutputFormat::Wav,
        audio::AudioKind::Aiff => OutputFormat::Aiff,
        audio::AudioKind::Flac => OutputFormat::Flac,
        audio::AudioKind::WavPack => OutputFormat::WavPack,
        audio::AudioKind::Ape => OutputFormat::Ape,
        audio::AudioKind::Shn => OutputFormat::Shn,
        audio::AudioKind::Tta => OutputFormat::Tta,
        audio::AudioKind::Alac => OutputFormat::Alac,
    })
}

/// Copies `input` to `dest`, filling in each of `spots` from the audio
/// around it ([`interpolate`], each channel on its own). Everything outside
/// the spots is copied bit for bit. Tags are copied.
pub fn repair_file(input: &Path, dest: &Path, spec: &OutputSpec, spots: &[Spot]) -> Result<Vec<SpotResult>> {
    let mut r = audio::open(input)?;
    let fmt = r.format();
    let align = fmt.block_align() as usize;
    let total = r.data_len() / align as u64;
    let spots = merge_spots(spots.iter().filter(|s| s.start < total).copied().collect());
    let mut results = Vec::new();
    let mut todo: std::collections::VecDeque<Spot> = spots
        .into_iter()
        .map(|s| Spot { start: s.start, frames: s.frames.min(total - s.start) })
        .filter(|s| {
            let ok = s.frames as usize <= MAX_REPAIR;
            if !ok {
                results.push(SpotResult::TooLong(*s));
            }
            ok
        })
        .collect();
    let ctx = |s: &Spot| (s.frames * 2).max(MIN_CONTEXT as u64);
    let meta = spec.source_meta(input).map(|m| m.for_output(&crate::bwf::Segment::whole(fmt, total)));
    crate::ops::write_audio_meta(dest, spec, fmt, Some(total * align as u64), meta.as_ref(), |w| {
        // Audio read but not yet written, from frame `base`.
        let mut held: Vec<u8> = Vec::new();
        let mut base = 0u64;
        let mut chunk = vec![0u8; align * 16384];
        let mut eof = false;
        loop {
            if !eof {
                let n = audio::read_full(r.as_mut(), &mut chunk)?;
                held.extend_from_slice(&chunk[..n / align * align]);
                eof = n < chunk.len();
            }
            let have = base + (held.len() / align) as u64;
            // Repair every spot whose audio after it has been read.
            while let Some(s) = todo.front().copied() {
                let end = (s.start + s.frames + ctx(&s)).min(total);
                if end > have && !eof {
                    break;
                }
                let from = s.start.saturating_sub(ctx(&s)).max(base);
                let end = end.min(have);
                fill_spot(&mut held, base, from, end, s, fmt);
                results.push(SpotResult::Repaired(s));
                todo.pop_front();
            }
            // Write what no spot still needs as context.
            let keep_from = todo.front().map_or(have, |s| s.start.saturating_sub(ctx(s)).clamp(base, have));
            let n = ((keep_from - base) as usize) * align;
            w.write(&held[..n])?;
            held.drain(..n);
            base = keep_from;
            if eof && todo.is_empty() {
                w.write(&held)?;
                return Ok(());
            }
        }
    })?;
    if crate::tags::supported(input) && crate::tags::supported(dest) {
        if let Ok(t) = crate::tags::read(input) {
            let _ = crate::tags::write(dest, &t, crate::tags::WriteMode::Merge);
        }
    }
    results.sort_by_key(|r| match r {
        SpotResult::Repaired(s) | SpotResult::TooLong(s) => s.start,
    });
    Ok(results)
}

/// Fills spot `s` in `held` (PCM from frame `base`), fitting the model to
/// frames `from..end`.
fn fill_spot(held: &mut [u8], base: u64, from: u64, end: u64, s: Spot, fmt: PcmFormat) {
    let align = fmt.block_align() as usize;
    let ch = fmt.channels as usize;
    let range = (from - base) as usize * align..(end - base) as usize * align;
    let mut floats = Vec::new();
    crate::resample::pcm_to_f32(&fmt, &held[range.clone()], &mut floats);
    let frames = floats.len() / ch;
    let (first, n) = ((s.start - from) as usize, s.frames as usize);
    let mut out = vec![0f32; n * ch];
    for c in 0..ch {
        let mut buf: Vec<f64> = (0..frames).map(|i| floats[i * ch + c] as f64).collect();
        interpolate(&mut buf, first, n);
        for i in 0..n {
            out[i * ch + c] = buf[first + i].clamp(-1.0, 1.0) as f32;
        }
    }
    let mut q = crate::dsp::Quantizer::with_dither(fmt, crate::dsp::Dither::None);
    let mut bytes = Vec::new();
    q.quantize(&out, &mut bytes);
    let at = range.start + first * align;
    held[at..at + bytes.len()].copy_from_slice(&bytes);
}

/// Parses a position: `m:ss`, `m:ss.fff` (seconds with a fraction) or
/// `m:ss:ff` (CD frames), or plain seconds, into sample frames at `rate`.
pub fn parse_time(t: &str, rate: u32) -> Option<u64> {
    let t = t.trim();
    let parts: Vec<&str> = t.split(':').collect();
    let secs = match parts.as_slice() {
        [s] => s.parse::<f64>().ok()?,
        [m, s] => m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?,
        [m, s, f] => m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()? + f.parse::<f64>().ok()? / 75.0,
        _ => return None,
    };
    (secs >= 0.0 && secs.is_finite()).then(|| (secs * rate as f64).round() as u64)
}

// ---------------------------------------------------------------- rip logs

/// One track of a rip log with problem sectors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogTrack {
    pub file: String,
    /// Where the track starts in its file, in sectors (a disc image holds
    /// every track; otherwise 0).
    pub start: u32,
    /// Problem sectors from the track's start ("Suspicious at", "Unreadable at").
    pub sectors: Vec<u32>,
}

/// The read offset and the tracks with problem sectors in a TaperTools rip
/// log.
pub fn parse_rip_log(text: &str) -> (i32, Vec<LogTrack>) {
    let mut offset = 0;
    let mut tracks: Vec<LogTrack> = Vec::new();
    let mut current: Option<LogTrack> = None;
    let sector = |p: &str| -> Option<u32> {
        let (m, rest) = p.trim().split_once(':')?;
        let (s, f) = rest.split_once('.')?;
        Some((m.parse::<u32>().ok()? * 60 + s.parse::<u32>().ok()?) * 75 + f.parse::<u32>().ok()?)
    };
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Read offset:") {
            offset = v.trim().trim_end_matches("samples").trim().parse().unwrap_or(0);
        } else if line.starts_with("Track ") || line.starts_with("Hidden  ") {
            if let Some(t) = current.take().filter(|t| !t.sectors.is_empty()) {
                tracks.push(t);
            }
            let rest = line.strip_prefix("Hidden").unwrap_or_else(|| &line[5..]).trim_start();
            let file = if line.starts_with("Hidden") { rest } else { rest.split_once("  ").map_or("", |x| x.1) };
            current = Some(LogTrack { file: file.trim().to_string(), start: 0, sectors: Vec::new() });
        } else if let Some(t) = current.as_mut() {
            let l = line.trim_start();
            if let Some(v) = l.strip_prefix("Starts at:") {
                t.start = v.split_whitespace().next().and_then(sector).unwrap_or(0);
            } else if let Some(v) = l.strip_prefix("Suspicious at:").or_else(|| l.strip_prefix("Unreadable at:")) {
                t.sectors.extend(v.split(',').filter_map(sector));
            }
        }
    }
    if let Some(t) = current.filter(|t| !t.sectors.is_empty()) {
        tracks.push(t);
    }
    (offset, tracks)
}

/// What [`repair_rip`] did with one file.
#[derive(Clone, Debug)]
pub struct RepairedFile {
    pub input: PathBuf,
    pub output: PathBuf,
    pub spots: Vec<SpotResult>,
}

/// The folder [`repair_rip`] writes into, beside the rip's files.
pub const REPAIRED_FOLDER: &str = "Repaired";

/// Repairs the problem sectors (suspicious or unreadable) a TaperTools rip
/// log lists: each track with any is copied, filled in there, to a
/// `Repaired` folder beside the log. The rip itself is left as it is.
pub fn repair_rip(log: &Path) -> Result<Vec<RepairedFile>> {
    let text = std::fs::read(log).map_err(|e| Error::msg(format!("{}: {e}", log.display())))?;
    let (offset, tracks) = parse_rip_log(&String::from_utf8_lossy(&text));
    let dir = log.parent().unwrap_or(Path::new("."));
    let out_dir = dir.join(REPAIRED_FOLDER);
    // Spots per file (a disc image's tracks share one).
    let mut files: Vec<(String, Vec<Spot>)> = Vec::new();
    for t in &tracks {
        let spots = t.sectors.iter().map(|&k| {
            // Sector k of the track holds frames from k * 588 - offset.
            let start = ((t.start + k) as i64 * 588 - offset as i64).max(0) as u64;
            Spot { start, frames: 588 }
        });
        match files.iter_mut().find(|f| f.0 == t.file) {
            Some(f) => f.1.extend(spots),
            None => files.push((t.file.clone(), spots.collect())),
        }
    }
    if files.is_empty() {
        return Ok(Vec::new());
    }
    // A log can come from anywhere (a trade), so the files it names must be
    // in its folder: `../` or an absolute name would read, and write into
    // Repaired, files elsewhere. Checked for all of them before writing.
    let mut paths = Vec::new();
    for (name, spots) in files {
        match (crate::util::resolve_listed(dir, &name), crate::util::resolve_listed(&out_dir, &name)) {
            (Some(input), Some(output)) if input.is_file() => paths.push((input, output, spots)),
            _ => return Err(Error::msg(format!("{}: {name:?} isn't a file in the log's folder", log.display()))),
        }
    }
    std::fs::create_dir_all(&out_dir).map_err(|e| Error::msg(format!("{}: {e}", out_dir.display())))?;
    let mut done = Vec::new();
    for (input, output, spots) in paths {
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::msg(format!("{}: {e}", parent.display())))?;
        }
        let spec = OutputSpec { format: format_of(&input)?, ..Default::default() };
        let spots = repair_file(&input, &output, &spec, &spots)?;
        done.push(RepairedFile { input, output, spots });
    }
    let flacs: Vec<PathBuf> =
        done.iter().map(|f| f.output.clone()).filter(|p| p.extension().is_some_and(|e| e == "flac")).collect();
    if !flacs.is_empty() {
        let ffp = out_dir.join("Repaired.ffp");
        if let Ok(text) = crate::checksum::create(crate::checksum::ChecksumKind::Ffp, &flacs, &ffp, |_| {}) {
            let _ = crate::util::write_file_replacing(&ffp, text.as_bytes());
        }
    }
    Ok(done)
}

/// A spot as the log says it: "1:23.456 (13 ms)".
pub fn describe_spot(s: &Spot, rate: u32) -> String {
    let secs = s.start as f64 / rate as f64;
    format!(
        "{}:{:06.3} ({} ms)",
        (secs / 60.0) as u64,
        secs % 60.0,
        (s.frames as f64 * 1000.0 / rate as f64).round() as u64
    )
}

// ---------------------------------------------------------------- DC offset

/// Each channel's DC offset: its average, as a fraction of full scale.
pub fn measure_dc(input: &Path) -> Result<Vec<f64>> {
    let mut r = audio::open(input)?;
    let fmt = r.format();
    let ch = fmt.channels as usize;
    let mut sums = vec![0.0f64; ch];
    let mut frames = 0u64;
    let align = fmt.block_align() as usize;
    let mut buf = vec![0u8; align * 16384];
    let mut floats = Vec::new();
    loop {
        let n = audio::read_full(r.as_mut(), &mut buf)?;
        let whole = n / align * align;
        floats.clear();
        crate::resample::pcm_to_f32(&fmt, &buf[..whole], &mut floats);
        for f in floats.chunks_exact(ch) {
            for (s, &v) in sums.iter_mut().zip(f) {
                *s += v as f64;
            }
        }
        frames += (whole / align) as u64;
        if n < buf.len() {
            break;
        }
    }
    Ok(sums.into_iter().map(|s| if frames == 0 { 0.0 } else { s / frames as f64 }).collect())
}

/// A DC offset in percent of full scale, as EAC shows it.
pub fn dc_percent(v: f64) -> String {
    format!("{:+.3} %", v * 100.0)
}

/// The step an offset is rounded to: one step of the file's bit depth
/// (none for floating point).
fn step(fmt: &PcmFormat) -> Option<f64> {
    (!fmt.float).then(|| 1.0 / (1u64 << (fmt.bits_per_sample - 1)) as f64)
}

/// Take an offset off one stored sample `b` (little-endian, as in WAV):
/// `steps` whole steps for integer audio, held at full scale, or `dc` for
/// float audio, in the sample's own precision.
fn shift_sample(fmt: &PcmFormat, b: &mut [u8], steps: i64, dc: f64) {
    match (fmt.float, b.len()) {
        (true, 4) => {
            let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]) - dc as f32;
            b.copy_from_slice(&v.to_le_bytes());
        }
        (true, 8) => {
            let v = f64::from_le_bytes(b[..8].try_into().expect("8 bytes")) - dc;
            b.copy_from_slice(&v.to_le_bytes());
        }
        (false, n @ 1..=4) => {
            let bits = 8 * n as u32;
            let v = match n {
                // 8-bit WAV is unsigned.
                1 => b[0] as i64 - 128,
                2 => i16::from_le_bytes([b[0], b[1]]) as i64,
                3 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as i64,
                _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64,
            };
            let (lo, hi) = (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1);
            let v = (v - steps).clamp(lo, hi);
            match n {
                1 => b[0] = (v + 128) as u8,
                _ => b.copy_from_slice(&v.to_le_bytes()[..n]),
            }
        }
        _ => {}
    }
}

/// Copies `input` to `dest` without its DC offset: each channel's average,
/// rounded to a whole step of the bit depth, is subtracted, so the rest of
/// the audio is unchanged (samples pushed past full scale are held there).
/// Returns the offsets removed (as [`measure_dc`] gives them).
///
/// The samples are changed as they are stored, not through 32-bit float,
/// so 32-bit integer and 64-bit float audio keep every bit too.
pub fn remove_dc(input: &Path, dest: &Path, spec: &OutputSpec) -> Result<Vec<f64>> {
    let dc = measure_dc(input)?;
    let mut r = audio::open(input)?;
    let fmt = r.format();
    let ch = fmt.channels as usize;
    let bps = fmt.bytes_per_sample() as usize;
    // Integer audio: whole steps to subtract (step() is one step of the
    // depth). Float audio: the offset itself.
    let steps: Vec<i64> = dc.iter().map(|&d| step(&fmt).map_or(0, |q| (d / q).round() as i64)).collect();
    let align = fmt.block_align() as usize;
    let len = r.data_len();
    let seg = crate::bwf::Segment { same_audio: false, ..crate::bwf::Segment::whole(fmt, len / align as u64) };
    let meta = spec.source_meta(input).map(|m| m.for_output(&seg));
    crate::ops::write_audio_meta(dest, spec, fmt, Some(len), meta.as_ref(), |w| {
        let mut buf = vec![0u8; align * 16384];
        loop {
            let n = audio::read_full(r.as_mut(), &mut buf)?;
            let whole = n / align * align;
            for frame in buf[..whole].chunks_exact_mut(align) {
                for (c, b) in frame.chunks_exact_mut(bps).enumerate().take(ch) {
                    shift_sample(&fmt, b, steps[c], dc[c]);
                }
            }
            w.write(&buf[..whole])?;
            if n < buf.len() {
                return Ok(());
            }
        }
    })?;
    if crate::tags::supported(input) && crate::tags::supported(dest) {
        if let Ok(t) = crate::tags::read(input) {
            let _ = crate::tags::write(dest, &t, crate::tags::WriteMode::Merge);
        }
    }
    Ok(dc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A few seconds of something music-like: tones with a slow wobble.
    fn music(n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| {
                let t = i as f64 / 44100.0;
                0.3 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
                    + 0.2 * (2.0 * std::f64::consts::PI * 331.0 * t + 0.4).sin()
                    + 0.1 * (2.0 * std::f64::consts::PI * 1250.0 * t).sin() * (1.0 + (t * 3.0).sin())
            })
            .collect()
    }

    fn rms(a: &[f64], b: &[f64]) -> f64 {
        (a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f64>() / a.len() as f64).sqrt()
    }

    #[test]
    fn a_lost_sector_is_filled_close_to_the_original() {
        let truth = music(588 * 5);
        let mut buf = truth.clone();
        let (first, n) = (588 * 2, 588);
        buf[first..first + n].fill(0.0);
        interpolate(&mut buf, first, n);
        let err = rms(&buf[first..first + n], &truth[first..first + n]);
        // Silence would be off by the music's level (about 0.27 RMS).
        assert!(err < 0.01, "rms error {err}");
        // Outside the gap nothing changes.
        assert_eq!(&buf[..first], &truth[..first]);
        assert_eq!(&buf[first + n..], &truth[first + n..]);
        // The same every time.
        let mut again = truth.clone();
        again[first..first + n].fill(0.0);
        interpolate(&mut again, first, n);
        assert_eq!(again, buf);
    }

    #[test]
    fn a_click_at_the_start_or_end_is_filled_too() {
        let truth = music(2000);
        let mut buf = truth.clone();
        buf[..20].fill(0.9);
        interpolate(&mut buf, 0, 20);
        assert!(rms(&buf[..20], &truth[..20]) < 0.02);
        let mut buf = truth.clone();
        buf[1980..].fill(-0.9);
        interpolate(&mut buf, 1980, 20);
        assert!(rms(&buf[1980..], &truth[1980..]) < 0.02);
        // Too little around it: a straight line.
        let mut tiny = vec![0.0, 0.5, 9.0, 1.0];
        interpolate(&mut tiny, 2, 1);
        assert_eq!(tiny[2], 0.75);
    }

    #[test]
    fn banded_and_dense_solvers_agree() {
        // A banded SPD matrix: 4 on the diagonal, -1 and 0.5 off it.
        let n = 9;
        let bw = 3;
        let mut dense = vec![0.0; n * n];
        let mut band = vec![0.0; n * bw];
        for i in 0..n {
            for d in 0..bw.min(i + 1) {
                let v = [4.0, -1.0, 0.5][d];
                band[i * bw + d] = v;
                dense[i * n + i - d] = v;
                dense[(i - d) * n + i] = v;
            }
        }
        let b: Vec<f64> = (0..n).map(|i| i as f64 - 3.0).collect();
        let x = solve_dense(&mut dense.clone(), &mut b.clone(), n).unwrap();
        let mut y = b.clone();
        assert!(solve_banded(&mut band, &mut y, n, bw));
        for (p, q) in x.iter().zip(&y) {
            assert!((p - q).abs() < 1e-12);
        }
        // And x solves it.
        for i in 0..n {
            let s: f64 = (0..n).map(|j| dense[i * n + j] * x[j]).sum();
            assert!((s - b[i]).abs() < 1e-9);
        }
    }

    /// Writes `pcm` as a WAV in `fmt`, takes its DC offset off and returns
    /// the result's PCM and the offsets removed.
    fn dc_round_trip(dir: &Path, fmt: PcmFormat, pcm: &[u8]) -> (Vec<u8>, Vec<f64>) {
        use crate::audio::PcmWrite;
        let src = dir.join(format!("in-{}{}.wav", fmt.bits_per_sample, if fmt.float { "f" } else { "" }));
        let mut w = crate::wav::WavWriter::create(&src, fmt).unwrap();
        w.write(pcm).unwrap();
        Box::new(w).finish().unwrap();
        let dest = src.with_extension("dc.wav");
        let spec = OutputSpec { format: crate::OutputFormat::Wav, ..Default::default() };
        let dc = remove_dc(&src, &dest, &spec).unwrap();
        let mut r = audio::open(&dest).unwrap();
        assert_eq!(r.format(), fmt);
        let mut out = vec![0u8; pcm.len() + 16];
        let n = audio::read_full(r.as_mut(), &mut out).unwrap();
        out.truncate(n);
        (out, dc)
    }

    #[test]
    fn dc_removal_keeps_32_bit_and_64_bit_float_audio_exact() {
        let dir = tempfile::tempdir().unwrap();
        let wave = music(4410);
        // 32-bit integer, mono, with an offset of 12345 steps on top.
        let fmt = PcmFormat { sample_rate: 44100, channels: 1, bits_per_sample: 32, float: false };
        let ints: Vec<i32> = wave.iter().map(|v| (v * 2e9) as i32 + 12345 + 1_000_000).collect();
        let pcm: Vec<u8> = ints.iter().flat_map(|v| v.to_le_bytes()).collect();
        let (out, dc) = dc_round_trip(dir.path(), fmt, &pcm);
        let got: Vec<i32> = out.chunks_exact(4).map(|b| i32::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(got.len(), ints.len());
        // Every sample moved by the same whole number of steps: the offset.
        let k = (dc[0] * 2f64.powi(31)).round() as i32;
        assert!(k > 1_000_000, "{k}");
        assert!(got.iter().zip(&ints).all(|(g, i)| i - g == k), "32-bit samples changed by more than the offset");

        // 64-bit float, stereo: the offset comes off in f64.
        let fmt = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 64, float: true };
        let floats: Vec<f64> = wave.iter().flat_map(|v| [v * 0.5 + 0.01 + 1e-12, v * 0.5]).collect();
        let pcm: Vec<u8> = floats.iter().flat_map(|v| v.to_le_bytes()).collect();
        let (out, dc) = dc_round_trip(dir.path(), fmt, &pcm);
        let got: Vec<f64> = out.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).collect();
        for (i, (g, v)) in got.iter().zip(&floats).enumerate() {
            assert_eq!(*g, v - dc[i % 2], "sample {i}");
        }
    }

    #[test]
    fn spots_merge_and_times_parse() {
        let s = |start, frames| Spot { start, frames };
        assert_eq!(merge_spots(vec![s(600, 588), s(0, 588), s(588, 12)]), vec![s(0, 1188)]);
        assert_eq!(merge_spots(vec![s(0, 10), s(20, 10)]), vec![s(0, 10), s(20, 10)]);
        assert_eq!(parse_time("1:02.5", 44100), Some(62 * 44100 + 22050));
        assert_eq!(parse_time("0:01:15", 44100), Some(44100 + 8820));
        assert_eq!(parse_time("3", 1000), Some(3000));
        assert_eq!(parse_time("x", 1000), None);
    }

    #[test]
    fn a_rip_log_cannot_name_files_outside_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let rip = dir.path().join("rip");
        std::fs::create_dir(&rip).unwrap();
        // A file outside the rip's folder that the log points at. A
        // leading slash is taken as relative (as in checksum files), so
        // that name is looked for inside the folder.
        std::fs::write(dir.path().join("outside.wav"), b"not touched").unwrap();
        let outside = dir.path().join("outside.wav").to_string_lossy().into_owned();
        let mut names = vec!["../outside.wav".to_string(), outside, String::new()];
        if cfg!(windows) {
            names.push("C:outside.wav".into());
        }
        for name in names {
            let log = rip.join("rip.log");
            std::fs::write(&log, format!("Track  1  {name}\n  Suspicious at:    0:00.01\n")).unwrap();
            let e = repair_rip(&log).unwrap_err().to_string();
            assert!(e.contains("isn't a file in the log's folder"), "{name:?}: {e}");
            assert!(!rip.join(REPAIRED_FOLDER).exists(), "{name:?}: wrote a Repaired folder");
        }
        assert_eq!(std::fs::read(dir.path().join("outside.wav")).unwrap(), b"not touched");
    }

    #[test]
    fn rip_logs_give_their_problem_sectors() {
        let log = "Read offset:        +6 samples\n\nTrack  1  01 Intro.flac\n  Copy CRC: 1\n\n\
                   Track  2  02 Jam > Song.flac\n  Suspicious at:    0:01.03, 0:01.04\n  Unreadable at:    2:00.00\n\n\
                   Hidden  00 Hidden track.flac\n  Unreadable at:    0:00.10\n";
        let (offset, tracks) = parse_rip_log(log);
        assert_eq!(offset, 6);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].file, "02 Jam > Song.flac");
        assert_eq!(tracks[0].sectors, vec![78, 79, 9000]);
        assert_eq!(tracks[1].file, "00 Hidden track.flac");
        assert_eq!(tracks[1].sectors, vec![10]);
        let image =
            "Read offset:        -12 samples\nTrack  3  Show.flac\n  Starts at:        1:00.00 in the image\n  \
                     Suspicious at:    0:00.01\n";
        let (offset, tracks) = parse_rip_log(image);
        assert_eq!(offset, -12);
        assert_eq!((tracks[0].start, tracks[0].sectors.clone()), (4500, vec![1]));
    }
}
