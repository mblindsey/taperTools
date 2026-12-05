//! Clipping: where a recording hits full scale, how often, and how loud its
//! peaks get between samples.
//!
//! A *clip* is a run of at least [`MIN_RUN`] consecutive samples in one
//! channel at the format's full scale (the largest value it can hold, or
//! 1.0 for float files). Three in a row is the convention digital meters
//! have used since the Sony PCM-1630 to call an "over", and what Audacity's
//! Find Clipping uses by default: one full-scale sample on its own can be a
//! legitimate peak, a flat run of them is almost always a clipped waveform.
//!
//! The report also gives each channel's sample peak, its true peak (the
//! level between samples, ITU-R BS.1770), how many samples sit at full
//! scale, and how many go over 0 dBTP. Inter-sample overs don't clip the
//! file itself, but they can clip a DAC or a lossy encode of it.

use std::path::Path;

use crate::audio;
use crate::dsp::{self, TruePeakMeter};
use crate::error::Result;
use crate::format::PcmFormat;

/// Consecutive full-scale samples that count as a clip.
pub const MIN_RUN: u32 = 3;

/// Clip positions kept in a report; the counts go on past this.
pub const MAX_EVENTS: usize = 100_000;

/// The level a sample of this format counts as full scale at.
///
/// For integer formats this is the largest positive value (32767/32768 for
/// 16 bits), so both the top and the bottom of the range count. For float
/// it is 1.0 (0 dBFS); anything louder would clip when made into integers.
pub fn full_scale(fmt: &PcmFormat) -> f32 {
    if fmt.float || fmt.bits_per_sample < 2 {
        return 1.0;
    }
    let half = (1u64 << (fmt.bits_per_sample - 1)) as f64;
    ((half - 1.0) / half) as f32
}

/// One clip: a run of full-scale samples in one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipEvent {
    /// 0-based channel.
    pub channel: u16,
    /// First frame of the run.
    pub start: u64,
    /// Frames in the run.
    pub len: u32,
}

/// Levels and clipping of one channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelReport {
    /// Highest absolute sample value (linear, 1.0 = 0 dBFS).
    pub peak: f64,
    /// Highest level between samples (linear).
    pub true_peak: f64,
    /// Samples at full scale, in a run or not.
    pub full_scale: u64,
    /// Runs of [`MIN_RUN`] or more full-scale samples.
    pub clips: u64,
    /// Samples inside those runs.
    pub clipped_samples: u64,
    /// Samples where the signal goes over 0 dBTP.
    pub overs: u64,
}

impl ChannelReport {
    pub fn peak_db(&self) -> f64 {
        dsp::to_db(self.peak)
    }

    pub fn true_peak_db(&self) -> f64 {
        dsp::to_db(self.true_peak)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipReport {
    pub format: PcmFormat,
    pub frames: u64,
    /// The full-scale level used (linear).
    pub level: f32,
    pub channels: Vec<ChannelReport>,
    /// Clips in time order (then by channel), at most [`MAX_EVENTS`].
    pub events: Vec<ClipEvent>,
    /// More clips were found than `events` holds.
    pub truncated: bool,
}

impl ClipReport {
    pub fn clips(&self) -> u64 {
        self.channels.iter().map(|c| c.clips).sum()
    }

    pub fn clipped_samples(&self) -> u64 {
        self.channels.iter().map(|c| c.clipped_samples).sum()
    }

    pub fn full_scale_samples(&self) -> u64 {
        self.channels.iter().map(|c| c.full_scale).sum()
    }

    pub fn overs(&self) -> u64 {
        self.channels.iter().map(|c| c.overs).sum()
    }

    pub fn peak(&self) -> f64 {
        self.channels.iter().map(|c| c.peak).fold(0.0, f64::max)
    }

    pub fn true_peak(&self) -> f64 {
        self.channels.iter().map(|c| c.true_peak).fold(0.0, f64::max)
    }

    pub fn is_clipped(&self) -> bool {
        self.clips() > 0
    }

    /// One line for people: "clean" or how much clips.
    pub fn verdict(&self) -> String {
        let n = self.clips();
        if n == 0 {
            if self.overs() > 0 {
                return format!(
                    "no clipping in the file, but {} sample{} go over 0 dBTP between samples",
                    self.overs(),
                    if self.overs() == 1 { "" } else { "s" }
                );
            }
            return "no clipping".into();
        }
        let samples = self.clipped_samples();
        format!(
            "{n} clip{} ({samples} clipped sample{})",
            if n == 1 { "" } else { "s" },
            if samples == 1 { "" } else { "s" }
        )
    }

    /// The first clip at or after `frame`, in any channel.
    pub fn next_clip(&self, frame: u64) -> Option<&ClipEvent> {
        let i = self.events.partition_point(|e| e.start < frame);
        self.events.get(i)
    }

    /// The last clip that starts before `frame`.
    pub fn prev_clip(&self, frame: u64) -> Option<&ClipEvent> {
        let i = self.events.partition_point(|e| e.start < frame);
        i.checked_sub(1).map(|i| &self.events[i])
    }
}

/// Finds clips in interleaved float samples, chunk by chunk.
pub struct ClipDetector {
    channels: usize,
    level: f32,
    min_run: u32,
    pos: usize,
    frame: u64,
    /// Per channel: (start frame, length) of the full-scale run in progress.
    runs: Vec<(u64, u32)>,
    stats: Vec<ChannelReport>,
    events: Vec<ClipEvent>,
    max_events: usize,
    truncated: bool,
}

impl ClipDetector {
    pub fn new(fmt: PcmFormat) -> ClipDetector {
        ClipDetector::with_level(fmt.channels.max(1) as usize, full_scale(&fmt))
    }

    pub fn with_level(channels: usize, level: f32) -> ClipDetector {
        ClipDetector {
            channels,
            level,
            min_run: MIN_RUN,
            pos: 0,
            frame: 0,
            runs: vec![(0, 0); channels],
            stats: vec![ChannelReport::default(); channels],
            events: Vec::new(),
            max_events: MAX_EVENTS,
            truncated: false,
        }
    }

    pub fn process(&mut self, interleaved: &[f32]) {
        for &s in interleaved {
            let c = self.pos;
            let a = s.abs();
            let st = &mut self.stats[c];
            st.peak = st.peak.max(a as f64);
            if a >= self.level {
                st.full_scale += 1;
                let r = &mut self.runs[c];
                if r.1 == 0 {
                    r.0 = self.frame;
                }
                r.1 = r.1.saturating_add(1);
            } else if self.runs[c].1 > 0 {
                self.end_run(c);
            }
            self.pos += 1;
            if self.pos == self.channels {
                self.pos = 0;
                self.frame += 1;
            }
        }
    }

    fn end_run(&mut self, c: usize) {
        let (start, len) = std::mem::take(&mut self.runs[c]);
        if len >= self.min_run {
            let st = &mut self.stats[c];
            st.clips += 1;
            st.clipped_samples += len as u64;
            if self.events.len() < self.max_events {
                self.events.push(ClipEvent { channel: c as u16, start, len });
            } else {
                self.truncated = true;
            }
        }
    }

    /// Close any run still open at the end and return the per channel
    /// statistics and clips (in time order).
    pub fn finish(mut self) -> (Vec<ChannelReport>, Vec<ClipEvent>, bool) {
        for c in 0..self.channels {
            if self.runs[c].1 > 0 {
                self.end_run(c);
            }
        }
        self.events.sort_by_key(|e| (e.start, e.channel));
        (self.stats, self.events, self.truncated)
    }
}

/// Scan a whole file for clipping.
///
/// `progress` is called now and then with the frames read so far; return
/// `false` from it to stop, and `scan` returns `Ok(None)`.
pub fn scan(path: &Path, mut progress: impl FnMut(u64) -> bool) -> Result<Option<ClipReport>> {
    let mut r = audio::open(path)?;
    let fmt = r.format();
    let ch = fmt.channels.max(1) as usize;
    let align = fmt.block_align() as usize;
    let mut buf = vec![0u8; align * 16384];
    let mut floats = Vec::new();
    let mut det = ClipDetector::new(fmt);
    let mut tp = TruePeakMeter::new(fmt);
    let mut frames = 0u64;
    loop {
        let n = audio::read_full(r.as_mut(), &mut buf)? / align * align;
        if n == 0 {
            break;
        }
        floats.clear();
        crate::resample::pcm_to_f32(&fmt, &buf[..n], &mut floats);
        det.process(&floats);
        tp.process(&floats);
        frames += (floats.len() / ch) as u64;
        if !progress(frames) {
            return Ok(None);
        }
    }
    let level = det.level;
    let (mut channels, events, truncated) = det.finish();
    for (c, rep) in channels.iter_mut().enumerate() {
        // The true peak is never below the sample peak.
        rep.true_peak = tp.channel_peaks()[c].max(rep.peak);
        rep.overs = tp.overs()[c];
    }
    Ok(Some(ClipReport { format: fmt, frames, level, channels, events, truncated }))
}

/// Scan a whole recording laid out as [`crate::layout`] describes (each
/// track's files end to end, tracks side by side), keeping only `channels`
/// of it (numbered across all tracks) when given. Clip positions are frames
/// of the joined recording.
pub fn scan_layout(
    layout: &[Vec<std::path::PathBuf>],
    channels: Option<&[usize]>,
    mut progress: impl FnMut(u64) -> bool,
) -> Result<Option<ClipReport>> {
    let mut src = crate::effects::Source::open_layout(layout)?;
    let in_ch = src.fmt.channels.max(1) as usize;
    if let Some(sel) = channels {
        if sel.is_empty() || sel.iter().any(|&c| c >= in_ch) {
            return Err(crate::Error::msg("the picked channels aren't all in this recording"));
        }
    }
    // Full scale for the lowest bit depth: the strictest of the tracks.
    let mut level = 1.0f32;
    for t in layout.iter().filter(|t| !t.is_empty()) {
        level = level.min(full_scale(&audio::open(&t[0])?.format()));
    }
    let fmt = PcmFormat { channels: channels.map_or(src.fmt.channels, |s| s.len() as u16), ..src.fmt };
    let ch = fmt.channels.max(1) as usize;
    let mut det = ClipDetector::with_level(ch, level);
    let mut tp = TruePeakMeter::new(fmt);
    let (mut chunk, mut picked) = (Vec::new(), Vec::new());
    let mut frames = 0u64;
    loop {
        src.next(&mut chunk)?;
        if chunk.is_empty() {
            break;
        }
        let data = match channels {
            Some(sel) => {
                picked.clear();
                for f in chunk.chunks_exact(in_ch) {
                    picked.extend(sel.iter().map(|&c| f[c]));
                }
                &picked[..]
            }
            None => &chunk[..],
        };
        det.process(data);
        tp.process(data);
        frames += (data.len() / ch) as u64;
        if !progress(frames) {
            return Ok(None);
        }
    }
    let (mut chans, events, truncated) = det.finish();
    for (c, rep) in chans.iter_mut().enumerate() {
        rep.true_peak = tp.channel_peaks()[c].max(rep.peak);
        rep.overs = tp.overs()[c];
    }
    Ok(Some(ClipReport { format: fmt, frames, level, channels: chans, events, truncated }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt16(ch: u16) -> PcmFormat {
        PcmFormat { sample_rate: 44100, channels: ch, bits_per_sample: 16, float: false }
    }

    #[test]
    fn full_scale_levels() {
        assert_eq!(full_scale(&fmt16(2)), 32767.0 / 32768.0);
        let f24 = PcmFormat { bits_per_sample: 24, ..fmt16(2) };
        assert_eq!(full_scale(&f24), 8_388_607.0 / 8_388_608.0);
        let f32f = PcmFormat { bits_per_sample: 32, float: true, ..fmt16(2) };
        assert_eq!(full_scale(&f32f), 1.0);
    }

    #[test]
    fn runs_of_three_are_clips() {
        let fs = 32767.0 / 32768.0;
        let mut d = ClipDetector::new(fmt16(2));
        // Left: a lone full-scale peak at frame 1, a run of 3 at frames 4..7
        // (positive) and a run of 2 negative. Right: a run of 4 at the end.
        let left = [0.1, fs, 0.2, 0.0, fs, fs, -1.0, 0.0, -1.0, -1.0, 0.0, 0.0, 0.0, 0.0];
        let right = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, fs, -1.0, fs];
        let inter: Vec<f32> = left.iter().zip(&right).flat_map(|(&l, &r)| [l, r]).collect();
        // Feed in odd-sized pieces to check state carries across chunks.
        for piece in inter.chunks(3) {
            d.process(piece);
        }
        let (st, ev, trunc) = d.finish();
        assert!(!trunc);
        assert_eq!(st[0].full_scale, 6);
        assert_eq!(st[0].clips, 1);
        assert_eq!(st[0].clipped_samples, 3);
        assert_eq!(st[1].clips, 1);
        assert_eq!(st[1].clipped_samples, 4);
        assert_eq!(ev, vec![ClipEvent { channel: 0, start: 4, len: 3 }, ClipEvent { channel: 1, start: 10, len: 4 }]);
        assert!((st[0].peak - 1.0).abs() < 1e-9);
    }

    #[test]
    fn next_and_previous() {
        let rep = ClipReport {
            format: fmt16(1),
            frames: 1000,
            level: 1.0,
            channels: vec![ChannelReport { clips: 3, ..Default::default() }],
            events: [10, 200, 700].iter().map(|&s| ClipEvent { channel: 0, start: s, len: 3 }).collect(),
            truncated: false,
        };
        assert_eq!(rep.next_clip(0).unwrap().start, 10);
        assert_eq!(rep.next_clip(11).unwrap().start, 200);
        assert!(rep.next_clip(701).is_none());
        assert_eq!(rep.prev_clip(200).unwrap().start, 10);
        assert!(rep.prev_clip(10).is_none());
    }

    #[test]
    fn scan_a_clipped_sine() {
        use crate::audio::PcmWrite;
        let dir = std::env::temp_dir().join(format!("tt-clip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hot.wav");
        let fmt = fmt16(2);
        let mut w: Box<dyn PcmWrite> = Box::new(crate::wav::WavWriter::create(&path, fmt).unwrap());
        let mut data = Vec::new();
        // One second of 441 Hz: left at twice full scale (hard clipped),
        // right at half scale.
        for i in 0..44100 {
            let s = (2.0 * std::f64::consts::PI * 441.0 * i as f64 / 44100.0).sin();
            let l = (s * 2.0 * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
            let r = (s * 0.5 * 32768.0).round() as i16;
            data.extend_from_slice(&l.to_le_bytes());
            data.extend_from_slice(&r.to_le_bytes());
        }
        w.write(&data).unwrap();
        w.finish().unwrap();
        let rep = scan(&path, |_| true).unwrap().unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(rep.frames, 44100);
        // Two flat tops (one up, one down) per cycle, 441 cycles.
        assert_eq!(rep.channels[0].clips, 882);
        assert_eq!(rep.channels[1].clips, 0);
        assert!(rep.channels[1].peak_db() < -5.9 && rep.channels[1].peak_db() > -6.1);
        assert!(rep.events.iter().all(|e| e.channel == 0 && e.len >= MIN_RUN));
        assert!(rep.events.windows(2).all(|w| w[0].start < w[1].start));
        // The clipped square overshoots between samples.
        assert!(rep.channels[0].true_peak > 1.0);
        assert!(rep.channels[0].overs > 0);
        assert!(rep.is_clipped());
        assert!(rep.verdict().starts_with("882 clips"));
    }
}
