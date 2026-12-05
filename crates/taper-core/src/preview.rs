//! Real-time preview of the processing chain, for auditioning settings
//! while audio plays: channel selection, the track mixer (EQ, gain, pan,
//! polarity, mute, solo), recentering, stereo width, master EQ and extra gain, resampled
//! to the output device's rate.
//!
//! Fades and normalization are left out: they depend on where the whole
//! file starts and ends, or on measuring it first. Plugins are left out too:
//! they run in offline mode, which isn't safe for live playback.

use crate::effects::{ProcessOptions, Stage};
use crate::error::{Error, Result};
use crate::format::PcmFormat;

pub struct Preview {
    stage: Stage,
    select: Option<Vec<usize>>,
    in_ch: usize,
    out_ch: usize,
    gain: f32,
    selected: Vec<f32>,
}

impl Preview {
    /// A chain for interleaved float input in `src`'s layout, producing
    /// stereo (or mono, when the mixer says so) at `out_rate`.
    pub fn new(src: PcmFormat, opts: &ProcessOptions, out_rate: u32) -> Result<Preview> {
        let in_ch = src.channels as usize;
        let select = opts.channels.clone();
        if let Some(sel) = &select {
            if let Some(&c) = sel.iter().find(|&&c| c >= in_ch) {
                return Err(Error::msg(format!("channel {} doesn't exist (the file has {in_ch})", c + 1)));
            }
            if sel.is_empty() {
                return Err(Error::msg("no channels selected"));
            }
        }
        let mut mixer = opts.mixer.clone().unwrap_or_default();
        // Plugins run in offline mode, so they are left out here (see above).
        for t in &mut mixer.tracks {
            t.plugins.clear();
        }
        let out_ch = if mixer.mono { 1 } else { 2 };
        let chain = ProcessOptions {
            channels: None,
            mixer: Some(mixer),
            recenter: opts.recenter.clone(),
            width: opts.width,
            rate: (out_rate != src.sample_rate).then_some(out_rate),
            eq: opts.eq.clone(),
            ..Default::default()
        };
        let staged = PcmFormat { channels: select.as_ref().map_or(src.channels, |s| s.len() as u16), ..src };
        // No fades, so the length only has to be long enough never to end.
        let stage = Stage::new(staged, 1 << 40, &chain, false, false)?;
        Ok(Preview { stage, select, in_ch, out_ch, gain: 10f64.powf(opts.gain_db / 20.0) as f32, selected: Vec::new() })
    }

    /// Channels in each output frame (2, or 1 for mono).
    pub fn out_channels(&self) -> usize {
        self.out_ch
    }

    /// Recentering readout (lean, correction, correlation), or `None` when
    /// recentering is off.
    pub fn recenter_status(&self) -> Option<crate::recenter::Status> {
        self.stage.recenter().map(|r| r.status())
    }

    /// Carry the recentering state over from the chain this one replaces.
    pub fn continue_from(&mut self, old: &Preview) {
        if let (Some(new), Some(old)) = (self.stage.recenter_mut(), old.stage.recenter()) {
            new.continue_from(old);
        }
    }

    /// Run a chunk of interleaved input through the chain into `out`
    /// (replacing its contents).
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<()> {
        let input = match &self.select {
            Some(sel) => {
                self.selected.clear();
                for frame in input.chunks_exact(self.in_ch) {
                    self.selected.extend(sel.iter().map(|&c| frame[c]));
                }
                &self.selected[..]
            }
            None => input,
        };
        self.stage.run(input, out)?;
        if self.gain != 1.0 {
            out.iter_mut().for_each(|s| *s *= self.gain);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{Mixer, Track};

    fn fmt(ch: u16, rate: u32) -> PcmFormat {
        PcmFormat { channels: ch, bits_per_sample: 16, sample_rate: rate, float: false }
    }

    #[test]
    fn stereo_passes_through() {
        let mut p = Preview::new(fmt(2, 44100), &ProcessOptions::default(), 44100).unwrap();
        let input: Vec<f32> = (0..200).map(|i| (i as f32 / 200.0) - 0.5).collect();
        let mut out = Vec::new();
        p.process(&input, &mut out).unwrap();
        assert_eq!(out.len(), input.len());
        for (a, b) in input.iter().zip(&out) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn mute_and_gain() {
        let mut t0 = Track::new(0);
        t0.mute = true;
        let opts = ProcessOptions {
            mixer: Some(Mixer { tracks: vec![t0, Track::new(1)], mono: false }),
            gain_db: -6.0206,
            ..Default::default()
        };
        let mut p = Preview::new(fmt(2, 48000), &opts, 48000).unwrap();
        let mut out = Vec::new();
        p.process(&[1.0, 1.0, 1.0, 1.0], &mut out).unwrap();
        assert!(out[0].abs() < 1e-6);
        assert!((out[1] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn resamples_and_selects() {
        let opts = ProcessOptions { channels: Some(vec![2, 3]), ..Default::default() };
        let mut p = Preview::new(fmt(4, 48000), &opts, 96000).unwrap();
        let input = vec![0.1f32; 4 * 4800];
        let mut out = Vec::new();
        p.process(&input, &mut out).unwrap();
        assert_eq!(p.out_channels(), 2);
        // Roughly twice the frames (the resampler holds a little back).
        assert!(out.len() / 2 > 9000, "{}", out.len());
        assert!(Preview::new(fmt(2, 48000), &opts, 48000).is_err());
    }
}
