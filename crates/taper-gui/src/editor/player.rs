//! Playback through the system's default output device, with the Process
//! tab's mixer, width, EQ and gain applied live.
//!
//! A decoder thread reads the file, runs the preview chain and fills a small
//! ring buffer; the audio callback only copies from it. The stream runs the
//! whole time the editor has a player, playing silence while paused, so a
//! seek can always clear the buffer through the callback.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use taper_core::effects::ProcessOptions;
use taper_core::preview::Preview;

use super::source::SeekSource;

enum Cmd {
    Seek(u64),
    Options(ProcessOptions),
}

struct Shared {
    playing: AtomicBool,
    /// The decoder asks the callback to empty the buffer (after a seek).
    flush: AtomicBool,
    /// Source frame where the current run started.
    base: AtomicU64,
    /// Output frames played since `base`.
    played: AtomicU64,
    /// The decoder reached the end of the file.
    ended: AtomicBool,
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
    pub fn new(path: &Path, opts: ProcessOptions, ctx: eframe::egui::Context) -> Result<Player, String> {
        let src = SeekSource::open(path)?;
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
            flush: AtomicBool::new(false),
            base: AtomicU64::new(0),
            played: AtomicU64::new(0),
            ended: AtomicBool::new(false),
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
        let src_rate = src.format.sample_rate;
        let frames = src.frames;
        let sh = shared.clone();
        std::thread::spawn(move || decode(src, opts, out_rate, prod, rx, sh, ctx));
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

    pub fn set_options(&self, opts: ProcessOptions) {
        let _ = self.cmd.send(Cmd::Options(opts));
    }

    /// Source frame being heard now (give or take the device's own latency).
    pub fn position(&self) -> u64 {
        let base = self.shared.base.load(Ordering::Relaxed);
        let played = self.shared.played.load(Ordering::Relaxed);
        (base + played * self.src_rate as u64 / self.out_rate as u64).min(self.frames)
    }

    pub fn warning(&self) -> Option<String> {
        self.shared.warning.lock().unwrap().clone()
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
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                if shared.flush.load(Ordering::Acquire) {
                    while cons.pop().is_ok() {}
                    shared.flush.store(false, Ordering::Release);
                }
                let playing = shared.playing.load(Ordering::Relaxed);
                let mut played = 0u64;
                for frame in data.chunks_mut(dev_ch) {
                    let lr = if playing && cons.slots() >= 2 {
                        let l = cons.pop().unwrap_or(0.0).clamp(-1.0, 1.0);
                        let r = cons.pop().unwrap_or(0.0).clamp(-1.0, 1.0);
                        played += 1;
                        Some((l, r))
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
                if playing && played == 0 && shared.ended.load(Ordering::Relaxed) {
                    shared.playing.store(false, Ordering::Relaxed);
                }
            },
            |e| eprintln!("audio output: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

fn make_preview(src: &SeekSource, opts: &ProcessOptions, out_rate: u32, shared: &Shared) -> Preview {
    match Preview::new(src.format, opts, out_rate) {
        Ok(p) => {
            *shared.warning.lock().unwrap() = None;
            p
        }
        Err(e) => {
            *shared.warning.lock().unwrap() = Some(format!("playing as recorded: {e}"));
            Preview::new(src.format, &ProcessOptions::default(), out_rate).expect("plain preview")
        }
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
    let mut preview = make_preview(&src, &opts, out_rate, &shared);
    let mut input = Vec::new();
    let mut out = Vec::new();
    // Output not yet pushed (the ring was full).
    let mut pending: Vec<f32> = Vec::new();
    loop {
        if shared.quit.load(Ordering::Relaxed) {
            return;
        }
        loop {
            match rx.try_recv() {
                Ok(Cmd::Seek(frame)) => {
                    shared.flush.store(true, Ordering::Release);
                    let t = Instant::now();
                    while shared.flush.load(Ordering::Acquire) && t.elapsed() < Duration::from_millis(500) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    pending.clear();
                    if let Err(e) = src.seek(frame) {
                        *shared.warning.lock().unwrap() = Some(e);
                    }
                    shared.base.store(frame, Ordering::Relaxed);
                    shared.played.store(0, Ordering::Relaxed);
                    shared.ended.store(false, Ordering::Relaxed);
                    preview = make_preview(&src, &opts, out_rate, &shared);
                }
                Ok(Cmd::Options(o)) => {
                    opts = o;
                    preview = make_preview(&src, &opts, out_rate, &shared);
                    ctx.request_repaint();
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if pending.is_empty() && !shared.ended.load(Ordering::Relaxed) {
            if let Err(e) = src.read(CHUNK, &mut input) {
                *shared.warning.lock().unwrap() = Some(e);
                shared.ended.store(true, Ordering::Relaxed);
                continue;
            }
            if input.is_empty() {
                shared.ended.store(true, Ordering::Relaxed);
                continue;
            }
            if let Err(e) = preview.process(&input, &mut out) {
                *shared.warning.lock().unwrap() = Some(e.to_string());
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
        if !pending.is_empty() || shared.ended.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}
