//! Waveform overview: min/max per block of frames, at several zoom levels,
//! built in the background so the display fills in while a file loads.

use super::Recording;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// How much coarser each level is than the one below.
const FACTOR: usize = 8;
/// Upper bound on finest-level (min, max) pairs across all channels.
const BUDGET: u64 = 4 << 20;

pub struct Level {
    /// Frames per bucket.
    pub bucket: u64,
    /// (min, max) per bucket per channel: `data[b * channels + c]`.
    pub data: Vec<(f32, f32)>,
}

pub struct Peaks {
    pub channels: usize,
    pub levels: Vec<Level>,
}

impl Peaks {
    fn new(channels: usize, frames: u64) -> Peaks {
        let mut bucket = 256u64;
        while frames / bucket * channels as u64 > BUDGET {
            bucket *= 2;
        }
        let mut levels = vec![Level { bucket, data: Vec::new() }];
        let mut b = bucket;
        while frames / b > 2000 {
            b *= FACTOR as u64;
            levels.push(Level { bucket: b, data: Vec::new() });
        }
        Peaks { channels, levels }
    }

    pub fn finest_bucket(&self) -> u64 {
        self.levels[0].bucket
    }

    /// Add one finest-level bucket and roll it up into the coarser levels.
    fn push(&mut self, mm: &[(f32, f32)]) {
        let ch = self.channels;
        self.levels[0].data.extend_from_slice(mm);
        for k in 1..self.levels.len() {
            let n = self.levels[k - 1].data.len() / ch;
            if n % FACTOR != 0 {
                break;
            }
            self.roll_up(k, n - FACTOR, n);
        }
    }

    /// Fold buckets [from, to) of level k-1 into one bucket of level k.
    fn roll_up(&mut self, k: usize, from: usize, to: usize) {
        let ch = self.channels;
        let mut acc = vec![(f32::MAX, f32::MIN); ch];
        for b in from..to {
            for (c, a) in acc.iter_mut().enumerate() {
                let (lo, hi) = self.levels[k - 1].data[b * ch + c];
                a.0 = a.0.min(lo);
                a.1 = a.1.max(hi);
            }
        }
        self.levels[k].data.extend_from_slice(&acc);
    }

    /// Roll up the partial groups left at the end of the file.
    fn finish(&mut self) {
        let ch = self.channels;
        for k in 1..self.levels.len() {
            let below = self.levels[k - 1].data.len() / ch;
            let done = self.levels[k].data.len() * FACTOR / ch;
            if below > done {
                self.roll_up(k, done, below);
            }
        }
    }

    /// Runs of finest-level buckets where every channel stays below `level`
    /// (linear, 0-1), at least `min_buckets` long: (first bucket, end bucket).
    pub fn quiet_runs(&self, level: f32, min_buckets: usize) -> Vec<(usize, usize)> {
        let ch = self.channels;
        let data = &self.levels[0].data;
        let n = data.len() / ch;
        let mut out = Vec::new();
        let mut start = None;
        for b in 0..=n {
            let quiet = b < n && data[b * ch..(b + 1) * ch].iter().all(|&(lo, hi)| lo.abs().max(hi.abs()) < level);
            match (quiet, start) {
                (true, None) => start = Some(b),
                (false, Some(s)) => {
                    if b - s >= min_buckets {
                        out.push((s, b));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        out
    }

    /// Min and max of channel `c` over frames [start, end), from the
    /// coarsest level that still has detail at this span.
    pub fn range(&self, c: usize, start: f64, end: f64) -> Option<(f32, f32)> {
        let span = (end - start).max(1.0);
        let level = self.levels.iter().rev().find(|l| (l.bucket as f64) <= span).unwrap_or(&self.levels[0]);
        let ch = self.channels;
        let n = level.data.len() / ch;
        if n == 0 || start < 0.0 {
            return None;
        }
        let b0 = (start / level.bucket as f64) as usize;
        let b1 = ((end / level.bucket as f64).ceil() as usize).max(b0 + 1).min(n);
        if b0 >= n {
            return None;
        }
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        for b in b0..b1 {
            let (l, h) = level.data[b * ch + c];
            lo = lo.min(l);
            hi = hi.max(h);
        }
        Some((lo, hi))
    }
}

/// A background build of a file's peaks.
pub struct PeakJob {
    pub peaks: Arc<Mutex<Peaks>>,
    /// Frames scanned so far.
    pub done: Arc<AtomicU64>,
    pub finished: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for PeakJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl PeakJob {
    pub fn start(src: Recording, channels: usize, frames: u64, ctx: eframe::egui::Context) -> PeakJob {
        let peaks = Arc::new(Mutex::new(Peaks::new(channels, frames)));
        let job = PeakJob {
            peaks: peaks.clone(),
            done: Arc::new(AtomicU64::new(0)),
            finished: Arc::new(AtomicBool::new(false)),
            error: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let (done, finished, error, cancel) =
            (job.done.clone(), job.finished.clone(), job.error.clone(), job.cancel.clone());
        std::thread::spawn(move || {
            let res = scan(&src, &peaks, &done, &cancel, &ctx);
            if let Err(e) = res {
                *error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            }
            finished.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
        job
    }
}

fn scan(
    rec: &Recording,
    peaks: &Mutex<Peaks>,
    done: &AtomicU64,
    cancel: &AtomicBool,
    ctx: &eframe::egui::Context,
) -> Result<(), String> {
    let mut src = super::open_recording(rec)?;
    let ch = src.format.channels as usize;
    let bucket = peaks.lock().unwrap_or_else(|e| e.into_inner()).finest_bucket() as usize;
    // Read many buckets at a time, then hand them over under one lock.
    let per_read = bucket * (65536 / bucket).max(1);
    let mut buf = Vec::new();
    let mut acc = vec![(f32::MAX, f32::MIN); ch];
    let mut in_bucket = 0usize;
    let mut ready: Vec<(f32, f32)> = Vec::new();
    let mut total = 0u64;
    let mut last_paint = std::time::Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        src.read(per_read, &mut buf)?;
        if buf.is_empty() {
            break;
        }
        for frame in buf.chunks_exact(ch) {
            for (a, &v) in acc.iter_mut().zip(frame) {
                a.0 = a.0.min(v);
                a.1 = a.1.max(v);
            }
            in_bucket += 1;
            if in_bucket == bucket {
                ready.extend_from_slice(&acc);
                acc.iter_mut().for_each(|a| *a = (f32::MAX, f32::MIN));
                in_bucket = 0;
            }
        }
        total += (buf.len() / ch) as u64;
        {
            let mut p = peaks.lock().unwrap_or_else(|e| e.into_inner());
            for b in ready.chunks_exact(ch) {
                p.push(b);
            }
        }
        ready.clear();
        done.store(total, Ordering::Relaxed);
        if last_paint.elapsed().as_millis() > 150 {
            ctx.request_repaint();
            last_paint = std::time::Instant::now();
        }
    }
    let mut p = peaks.lock().unwrap_or_else(|e| e.into_inner());
    if in_bucket > 0 {
        p.push(&acc);
    }
    p.finish();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `TT_BENCH=file cargo test --release -p taper-gui bench_scan -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_scan() {
        let path = std::path::PathBuf::from(std::env::var("TT_BENCH").unwrap());
        let src = super::super::source::SeekSource::open(&path).unwrap();
        let (ch, frames) = (src.format.channels as usize, src.frames);
        let peaks = Mutex::new(Peaks::new(ch, frames));
        let t = std::time::Instant::now();
        let ctx = eframe::egui::Context::default();
        scan(&super::Recording::file(&path), &peaks, &AtomicU64::new(0), &AtomicBool::new(false), &ctx).unwrap();
        let p = peaks.lock().unwrap_or_else(|e| e.into_inner());
        let pairs: usize = p.levels.iter().map(|l| l.data.len()).sum();
        println!(
            "{:.1} min of audio scanned in {:.2?}; {} levels, {:.1} MB of peaks",
            frames as f64 / src.format.sample_rate as f64 / 60.0,
            t.elapsed(),
            p.levels.len(),
            pairs as f64 * 8.0 / 1e6
        );
    }

    #[test]
    fn finds_quiet_runs() {
        let mut p = Peaks::new(2, 256 * 100);
        for i in 0..100 {
            let v = if (20..40).contains(&i) || (60..62).contains(&i) { 0.001 } else { 0.5 };
            p.push(&[(-v, v), (-v * 0.5, v * 0.5)]);
        }
        assert_eq!(p.quiet_runs(0.01, 5), vec![(20, 40)]);
        assert_eq!(p.quiet_runs(0.01, 2), vec![(20, 40), (60, 62)]);
        assert!(p.quiet_runs(0.0001, 1).is_empty());
    }

    #[test]
    fn levels_roll_up() {
        let mut p = Peaks::new(1, 256 * 100_000);
        assert!(p.levels.len() >= 3);
        for i in 0..100_000 {
            let v = (i % 1000) as f32 / 1000.0;
            p.push(&[(-v, v)]);
        }
        p.finish();
        let n1 = p.levels[1].data.len();
        assert_eq!(n1, 100_000 / FACTOR);
        // Whole-file range from a coarse level finds the extremes.
        let (lo, hi) = p.range(0, 0.0, 256.0 * 100_000.0).unwrap();
        assert!((hi - 0.999).abs() < 1e-6 && (lo + 0.999).abs() < 1e-6);
        // A single bucket.
        let (lo, hi) = p.range(0, 256.0 * 10.0, 256.0 * 11.0).unwrap();
        assert!((hi - 0.01).abs() < 1e-6 && (lo + 0.01).abs() < 1e-6);
    }
}
