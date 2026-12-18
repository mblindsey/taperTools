//! Playback through the system's default output device, with the Process
//! tab's mixer, width, EQ, plugins and gain, and the editor's recentering,
//! applied live.
//!
//! Plugins stay loaded in a pool for as long as the player runs, so a
//! settings change rebuilds the chain without reloading them. They run in
//! the decoder thread, ahead of the audio callback, and their latency is
//! taken off the playhead position so the playhead and meters match what is
//! heard.
//!
//! A decoder thread reads the file, runs the preview chain and fills a small
//! ring buffer; the audio callback only copies from it. The stream runs the
//! whole time the editor has a player, playing silence while paused, so a
//! seek can always clear the buffer through the callback.
//!
//! The callback also meters what it plays, before the output clamps it to
//! full scale, so the level meters show exactly what is heard (processing
//! gain and EQ included) and catch clipping the clamp would hide.
//!
//! Scrubbing (dragging the playhead) also runs on the decoder thread: the
//! GUI posts where the pointer is, [`Scrubber`] plays the "tape" chasing
//! it, and that goes through the same preview chain and ring buffer. While
//! scrubbing the decoder keeps only a few hundredths of a second queued,
//! so the sound follows the hand; the callback just plays what is there.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use taper_core::effects::ProcessOptions;
use taper_core::plugins::PluginPool;
use taper_core::preview::Preview;

use super::meter::ClipWatch;
use super::scrub::Scrubber;
use super::source::SeekSource;

enum Cmd {
    Seek(u64),
    Options(Box<ProcessOptions>),
    /// Start scrubbing at this frame, or (`None`) stop.
    Scrub(Option<u64>),
}

struct Shared {
    playing: AtomicBool,
    /// The playhead is being dragged: the callback plays what the decoder
    /// scrubs (`playing` stays off).
    scrubbing: AtomicBool,
    /// Where the pointer is while scrubbing (source frames, f64 bits).
    scrub_target: AtomicU64,
    /// The decoder asks the callback to empty the buffer (after a seek).
    flush: AtomicBool,
    /// Source frame where the current run started.
    base: AtomicU64,
    /// Output frames played since `base`.
    played: AtomicU64,
    /// How late the preview's output is (plugin latency), in source frames.
    latency: AtomicU64,
    /// The decoder reached the end of the file.
    ended: AtomicBool,
    /// Highest absolute sample per output channel since the meters last
    /// looked (f32 bits; for non-negative floats, bigger bits = bigger value).
    level: [AtomicU32; 2],
    /// Clips heard per output channel, counted up (see [`is_clip`]).
    clips: [AtomicU64; 2],
    /// Recentering readout from the decoder, or `None` when it's off.
    recenter: Mutex<Option<taper_core::recenter::Status>>,
    /// Peak of each of the file's channels (before the mixer), per chunk
    /// the decoder read, with the source frame the chunk starts at. The
    /// track meters take the chunks that have been heard.
    /// `true` with each chunk when the peaks are as the tracks are heard
    /// (after their EQ, plugins, level, mute and solo), `false` when they're
    /// the file's channels as recorded.
    channel_peaks: Mutex<std::collections::VecDeque<(u64, Vec<f32>, bool)>>,
    /// Live-preview settings could not be used; playing as recorded.
    warning: Mutex<Option<String>>,
    quit: AtomicBool,
}

pub struct Player {
    _stream: cpal::Stream,
    shared: Arc<Shared>,
    cmd: Sender<Cmd>,
    src_rate: u32,
    out_rate: u32,
    frames: u64,
    pub device: String,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
    }
}

impl Player {
    /// Start a player for `rec`, whose sample rate and length are already
    /// known (from opening it for the Editor). The recording is opened again
    /// on the player's own thread, not here: that can take a while (a slow
    /// share, or a Shorten file, which is decoded once to count it). If it
    /// fails, [`warning`](Player::warning) says why.
    pub fn new(
        rec: &super::Recording,
        src_rate: u32,
        frames: u64,
        opts: ProcessOptions,
        ctx: eframe::egui::Context,
    ) -> Result<Player, String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("no audio output device")?;
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "audio output".into());
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let out_rate = config.sample_rate;
        let dev_ch = config.channels as usize;
        // About a fifth of a second: settings changes are heard after this long.
        let (prod, cons) = rtrb::RingBuffer::<f32>::new((out_rate as usize / 5).max(4096) * 2);
        let shared = Arc::new(Shared {
            playing: AtomicBool::new(false),
            scrubbing: AtomicBool::new(false),
            scrub_target: AtomicU64::new(0),
            flush: AtomicBool::new(false),
            base: AtomicU64::new(0),
            played: AtomicU64::new(0),
            latency: AtomicU64::new(0),
            ended: AtomicBool::new(false),
            level: [AtomicU32::new(0), AtomicU32::new(0)],
            clips: [AtomicU64::new(0), AtomicU64::new(0)],
            recenter: Mutex::new(None),
            channel_peaks: Mutex::new(Default::default()),
            warning: Mutex::new(None),
            quit: AtomicBool::new(false),
        });
        let stream = match format {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config, dev_ch, cons, shared.clone()),
            cpal::SampleFormat::I16 => build::<i16>(&device, &config, dev_ch, cons, shared.clone()),
            cpal::SampleFormat::I32 => build::<i32>(&device, &config, dev_ch, cons, shared.clone()),
            cpal::SampleFormat::U16 => build::<u16>(&device, &config, dev_ch, cons, shared.clone()),
            f => return Err(format!("unsupported output sample format {f}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        let (tx, rx) = channel();
        let sh = shared.clone();
        let rec = rec.clone();
        std::thread::spawn(move || match super::open_recording(&rec) {
            Ok(src) => decode(src, opts, out_rate, prod, rx, sh, ctx),
            Err(e) => {
                *sh.warning.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("can't play: {e}"));
                sh.ended.store(true, Ordering::Relaxed);
                sh.playing.store(false, Ordering::Relaxed);
                ctx.request_repaint();
            }
        });
        Ok(Player { _stream: stream, shared, cmd: tx, src_rate, out_rate, frames, device: name })
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn play(&self) {
        self.shared.playing.store(true, Ordering::Relaxed);
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
    }

    pub fn seek(&self, frame: u64) {
        // Show the new position at once, before the decoder catches up.
        self.shared.base.store(frame, Ordering::Relaxed);
        self.shared.played.store(0, Ordering::Relaxed);
        let _ = self.cmd.send(Cmd::Seek(frame));
    }

    /// Start scrubbing at `frame` (the playhead was grabbed). Pause first:
    /// playing and scrubbing don't mix.
    pub fn scrub_start(&self, frame: u64) {
        self.shared.scrub_target.store((frame as f64).to_bits(), Ordering::Relaxed);
        self.shared.scrubbing.store(true, Ordering::Relaxed);
        let _ = self.cmd.send(Cmd::Scrub(Some(frame)));
    }

    /// The playhead was dragged to `frame`; the sound follows.
    pub fn scrub_to(&self, frame: f64) {
        self.shared.scrub_target.store(frame.to_bits(), Ordering::Relaxed);
    }

    /// The playhead was let go. Seek after this (not before: until the
    /// decoder hears this it keeps moving the source) to play on from it.
    pub fn scrub_end(&self) {
        self.shared.scrubbing.store(false, Ordering::Relaxed);
        let _ = self.cmd.send(Cmd::Scrub(None));
    }

    pub fn set_options(&self, opts: ProcessOptions) {
        let _ = self.cmd.send(Cmd::Options(Box::new(opts)));
    }

    /// Source frame being heard now (give or take the device's own latency).
    pub fn position(&self) -> u64 {
        let base = self.shared.base.load(Ordering::Relaxed);
        let played = self.shared.played.load(Ordering::Relaxed);
        let latency = self.shared.latency.load(Ordering::Relaxed);
        // What's heard first after a seek is the plugins catching up.
        (base + (played * self.src_rate as u64 / self.out_rate as u64).saturating_sub(latency)).min(self.frames)
    }

    /// Peak level of each output channel (linear) since the last call.
    pub fn take_levels(&self) -> [f32; 2] {
        [0, 1].map(|c| f32::from_bits(self.shared.level[c].swap(0, Ordering::Relaxed)))
    }

    /// Clips heard on each output channel since the player started.
    pub fn clip_counts(&self) -> [u64; 2] {
        [0, 1].map(|c| self.shared.clips[c].load(Ordering::Relaxed))
    }

    /// What recentering sees and does, while it's on.
    pub fn recenter_status(&self) -> Option<taper_core::recenter::Status> {
        *self.shared.recenter.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Peak level (linear) of each of the file's channels for the audio
    /// heard since the last call, and whether that's as its track is heard
    /// (after the track's EQ, plugins, level, mute and solo) rather than as
    /// recorded.
    pub fn take_channel_levels(&self, channels: usize) -> (Vec<f32>, bool) {
        let pos = self.position();
        let mut out = vec![0f32; channels];
        let mut heard = true;
        if !self.is_playing() {
            return (out, heard);
        }
        let mut q = self.shared.channel_peaks.lock().unwrap_or_else(|e| e.into_inner());
        while q.front().is_some_and(|(start, _, _)| *start <= pos) {
            let (_, peaks, post) = q.pop_front().unwrap();
            heard = post;
            for (o, p) in out.iter_mut().zip(peaks) {
                *o = o.max(p);
            }
        }
        (out, heard)
    }

    pub fn warning(&self) -> Option<String> {
        self.shared.warning.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn build<T: SizedSample + FromSample<f32> + Send + 'static>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    dev_ch: usize,
    mut cons: rtrb::Consumer<f32>,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String> {
    let silence = T::from_sample(0.0f32);
    let mut watch = ClipWatch::new(2);
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                if shared.flush.load(Ordering::Acquire) {
                    while cons.pop().is_ok() {}
                    shared.flush.store(false, Ordering::Release);
                }
                let playing = shared.playing.load(Ordering::Relaxed);
                let live = playing || shared.scrubbing.load(Ordering::Relaxed);
                let mut played = 0u64;
                let mut peak = [0f32; 2];
                let mut clips = [0u64; 2];
                for frame in data.chunks_mut(dev_ch) {
                    let lr = if live && cons.slots() >= 2 {
                        let l = cons.pop().unwrap_or(0.0);
                        let r = cons.pop().unwrap_or(0.0);
                        for (c, v) in [l, r].into_iter().enumerate() {
                            peak[c] = peak[c].max(v.abs());
                            clips[c] += watch.is_clip(c, v) as u64;
                        }
                        played += 1;
                        Some((l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0)))
                    } else {
                        None
                    };
                    match (lr, frame.len()) {
                        (Some((l, r)), 1) => frame[0] = T::from_sample((l + r) * 0.5),
                        (Some((l, r)), _) => {
                            frame[0] = T::from_sample(l);
                            frame[1] = T::from_sample(r);
                            frame[2..].iter_mut().for_each(|s| *s = silence);
                        }
                        (None, _) => frame.iter_mut().for_each(|s| *s = silence),
                    }
                }
                shared.played.fetch_add(played, Ordering::Relaxed);
                for c in 0..2 {
                    if peak[c].is_finite() && peak[c] > 0.0 {
                        shared.level[c].fetch_max(peak[c].to_bits(), Ordering::Relaxed);
                    }
                    if clips[c] > 0 {
                        shared.clips[c].fetch_add(clips[c], Ordering::Relaxed);
                    }
                }
                if playing && played == 0 && shared.ended.load(Ordering::Relaxed) {
                    shared.playing.store(false, Ordering::Relaxed);
                }
            },
            |e| eprintln!("audio output: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

/// A preview chain for `opts`, with its plugins from `pool`; the recording
/// as it is when `opts` can't be applied. `None` when even that can't be
/// played at `out_rate` (a sample rate the resampler refuses): playback is
/// stopped with a warning.
fn make_preview(
    src: &SeekSource,
    opts: &ProcessOptions,
    out_rate: u32,
    shared: &Shared,
    pool: &mut PluginPool,
) -> Option<Preview> {
    let warn = |w: Option<String>| *shared.warning.lock().unwrap_or_else(|e| e.into_inner()) = w;
    let p = match Preview::new_live(src.format, opts, out_rate, pool) {
        Ok(p) => {
            warn(None);
            p
        }
        Err(e) => match Preview::new(src.format, &ProcessOptions::default(), out_rate) {
            Ok(p) => {
                warn(Some(format!("playing as recorded: {e}")));
                p
            }
            Err(plain) => {
                warn(Some(format!("can't play this recording on this output: {plain}")));
                shared.playing.store(false, Ordering::Relaxed);
                shared.ended.store(true, Ordering::Relaxed);
                return None;
            }
        },
    };
    shared.latency.store(p.latency(), Ordering::Relaxed);
    Some(p)
}

/// Replace `preview` with one for `opts`, handing its plugins over.
fn rebuild(
    preview: &mut Preview,
    src: &SeekSource,
    opts: &ProcessOptions,
    out_rate: u32,
    shared: &Shared,
    pool: &mut PluginPool,
) -> Option<()> {
    preview.release(pool);
    let old = std::mem::replace(preview, make_preview(src, opts, out_rate, shared, pool)?);
    preview.continue_from(&old);
    Some(())
}

/// Ask the callback to empty the ring, and wait (briefly) until it has.
fn flush(shared: &Shared) {
    shared.flush.store(true, Ordering::Release);
    let t = Instant::now();
    while shared.flush.load(Ordering::Acquire) && t.elapsed() < Duration::from_millis(500) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn decode(
    mut src: SeekSource,
    mut opts: ProcessOptions,
    out_rate: u32,
    mut prod: rtrb::Producer<f32>,
    rx: Receiver<Cmd>,
    shared: Arc<Shared>,
    ctx: eframe::egui::Context,
) {
    const CHUNK: usize = 2048;
    // Silence pushed past the estimated hold at the end, in case it is low.
    const DRAIN_SPARE: u64 = 2048;
    // Scrubbed audio is made this many source frames at a time...
    const SCRUB_CHUNK: usize = 128;
    // ...keeping no more than this queued (output frames): enough to ride
    // over a late wake-up, little enough that the sound follows the hand.
    let scrub_queue = (out_rate as usize / 30).max(1024) * 2;
    let ring = prod.buffer().capacity();
    let mut scrub: Option<Scrubber> = None;
    let mut pool = PluginPool::default();
    let Some(mut preview) = make_preview(&src, &opts, out_rate, &shared, &mut pool) else { return };
    let mut input = Vec::new();
    let mut out = Vec::new();
    // Output not yet pushed (the ring was full).
    let mut pending: Vec<f32> = Vec::new();
    // Source frame of the next read.
    let mut at = 0u64;
    // Frames of silence pushed after the end of the recording, to bring
    // out what the chain still holds.
    let mut drained = 0u64;
    let ch = src.format.channels.max(1) as usize;
    loop {
        if shared.quit.load(Ordering::Relaxed) {
            return;
        }
        loop {
            match rx.try_recv() {
                Ok(Cmd::Seek(frame)) => {
                    flush(&shared);
                    pending.clear();
                    at = frame;
                    drained = 0;
                    shared.channel_peaks.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    if let Err(e) = src.seek(frame) {
                        *shared.warning.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                    }
                    shared.base.store(frame, Ordering::Relaxed);
                    shared.played.store(0, Ordering::Relaxed);
                    shared.ended.store(false, Ordering::Relaxed);
                    if rebuild(&mut preview, &src, &opts, out_rate, &shared, &mut pool).is_none() {
                        return;
                    }
                }
                Ok(Cmd::Scrub(at)) => {
                    flush(&shared);
                    pending.clear();
                    shared.channel_peaks.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    scrub = at.map(|f| Scrubber::new(f as f64, src.format.sample_rate, ch));
                    // Start from a clean chain: nothing from before the grab.
                    if rebuild(&mut preview, &src, &opts, out_rate, &shared, &mut pool).is_none() {
                        return;
                    }
                }
                Ok(Cmd::Options(o)) => {
                    opts = *o;
                    if rebuild(&mut preview, &src, &opts, out_rate, &shared, &mut pool).is_none() {
                        return;
                    }
                    *shared.recenter.lock().unwrap_or_else(|e| e.into_inner()) = preview.recenter_status();
                    ctx.request_repaint();
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if let Some(s) = &mut scrub {
            if pending.is_empty() && ring - prod.slots() < scrub_queue {
                let target = f64::from_bits(shared.scrub_target.load(Ordering::Relaxed));
                if let Err(e) = s.render(target, SCRUB_CHUNK, &mut src, &mut input) {
                    *shared.warning.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                }
                if let Err(e) = preview.process(&input, &mut out) {
                    *shared.warning.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
                }
                if preview.out_channels() == 1 {
                    pending.extend(out.iter().flat_map(|&s| [s, s]));
                } else {
                    pending.extend_from_slice(&out);
                }
            }
            let room = prod.slots().min(pending.len()) & !1;
            if room > 0 {
                if let Ok(chunk) = prod.write_chunk_uninit(room) {
                    chunk.fill_from_iter(pending.drain(..room));
                }
            }
            if !pending.is_empty() || ring - prod.slots() >= scrub_queue {
                std::thread::sleep(Duration::from_millis(1));
            }
            continue;
        }
        if pending.is_empty() && !shared.ended.load(Ordering::Relaxed) {
            if let Err(e) = src.read(CHUNK, &mut input) {
                *shared.warning.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                shared.ended.store(true, Ordering::Relaxed);
                continue;
            }
            if input.is_empty() {
                // The chain holds the last moments back: the plugins'
                // latency, and the resampler's filter when the device runs
                // at another rate. Push them out with silence, re-reading
                // the latency each time and with a block to spare, so the
                // end of the recording is heard even if an estimate is low.
                let hold = preview.latency() + if out_rate != src.format.sample_rate { 1024 } else { 0 };
                let want = if hold == 0 { 0 } else { hold + DRAIN_SPARE };
                if drained >= want {
                    shared.ended.store(true, Ordering::Relaxed);
                    continue;
                }
                let n = (want - drained).min(CHUNK as u64);
                drained += n;
                input.resize(n as usize * ch, 0.0);
            }
            if let Err(e) = preview.process(&input, &mut out) {
                *shared.warning.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
            }
            // The tracks' levels as heard, or failing that the channels as recorded.
            let entry = match preview.take_track_peaks() {
                // They come out of the plugins late, with the audio.
                Some(peaks) => (at.saturating_sub(preview.latency()), peaks, true),
                None => {
                    let mut peaks = vec![0f32; ch];
                    for frame in input.chunks_exact(ch) {
                        for (p, v) in peaks.iter_mut().zip(frame) {
                            *p = p.max(v.abs());
                        }
                    }
                    (at, peaks, false)
                }
            };
            {
                let mut q = shared.channel_peaks.lock().unwrap_or_else(|e| e.into_inner());
                // Far more than the ring holds; only a stalled GUI gets here.
                if q.len() > 512 {
                    q.pop_front();
                }
                q.push_back(entry);
            }
            at += (input.len() / ch) as u64;
            *shared.recenter.lock().unwrap_or_else(|e| e.into_inner()) = preview.recenter_status();
            if preview.out_channels() == 1 {
                pending.extend(out.iter().flat_map(|&s| [s, s]));
            } else {
                pending.extend_from_slice(&out);
            }
        }
        let room = prod.slots().min(pending.len()) & !1;
        if room > 0 {
            if let Ok(chunk) = prod.write_chunk_uninit(room) {
                chunk.fill_from_iter(pending.drain(..room));
            }
        }
        if !pending.is_empty() || shared.ended.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}
