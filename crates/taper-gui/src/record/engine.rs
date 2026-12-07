//! The audio interface side of recording: an input stream from the chosen
//! device, live levels for every input, and a writer thread that puts the
//! ticked channels on disk through [`taper_core::record::TakeWriter`].
//!
//! The audio callback never waits on anything: it measures the levels,
//! converts the ticked channels to the file's sample format and pushes
//! the bytes into a ring buffer holding several seconds. The writer thread
//! empties it to disk. If the disk stalls for longer than the buffer holds,
//! the callback drops that audio and counts it, and the Record tab says so
//! (a dropout), rather than the stream glitching for good.
//!
//! Every two seconds the writer brings the file's header up to date and
//! flushes it to the disk (see [`taper_core::record`]), and every few
//! seconds it checks the free space; it stops the take cleanly before the
//! disk is full.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SizedSample;
use taper_core::record::{self, TakeWriter};
use taper_core::PcmFormat;

use crate::editor::meter::ClipWatch;

/// Sample rates offered, where the device supports them.
pub const RATES: [u32; 6] = [44100, 48000, 88200, 96000, 176400, 192000];

/// How often the file's header is brought up to date and flushed to disk.
const SYNC_EVERY: Duration = Duration::from_secs(2);
/// How often free disk space is checked.
const SPACE_EVERY: Duration = Duration::from_secs(3);
/// A take stops by itself when less than this much recording time is left
/// on the disk, so its files are finished properly rather than cut off by a
/// full disk.
pub const RESERVE_SECS: u64 = 30;

/// The file's sample format.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Depth {
    I16,
    I24,
    F32,
}

impl DeviceInfo {
    /// How many inputs to open at first: all of an interface's, but just a
    /// stereo pair of a software device that offers any number.
    pub fn default_count(&self) -> u16 {
        if self.counts.len() > 1 && self.counts.contains(&2) {
            2
        } else {
            self.channels
        }
    }
}

impl Depth {
    pub const ALL: [Depth; 3] = [Depth::I16, Depth::I24, Depth::F32];

    pub fn label(self) -> &'static str {
        match self {
            Depth::I16 => "16-bit",
            Depth::I24 => "24-bit",
            Depth::F32 => "32-bit float",
        }
    }

    pub fn format(self, rate: u32, channels: u16) -> PcmFormat {
        match self {
            Depth::I16 => PcmFormat::int(rate, channels, 16),
            Depth::I24 => PcmFormat::int(rate, channels, 24),
            Depth::F32 => PcmFormat::float(rate, channels, 32),
        }
    }

    fn code(self) -> u8 {
        self as u8
    }

    fn from_code(c: u8) -> Depth {
        match c {
            0 => Depth::I16,
            1 => Depth::I24,
            _ => Depth::F32,
        }
    }
}

/// An input device and what it can do.
#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: String,
    /// Most input channels it offers.
    pub channels: u16,
    /// Every channel count it can open with. An interface's own driver
    /// usually offers one; software devices (Linux's `default`, PulseAudio,
    /// PipeWire) offer a whole range.
    pub counts: Vec<u16>,
    /// The [`RATES`] it supports.
    pub rates: Vec<u32>,
    pub default_rate: Option<u32>,
}

fn device_name(d: &cpal::Device) -> String {
    d.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "audio input".into())
}

/// The input devices, and the system's default one's name.
pub fn list_inputs() -> (Vec<DeviceInfo>, Option<String>) {
    let host = cpal::default_host();
    let default = host.default_input_device().map(|d| device_name(&d));
    let mut out: Vec<DeviceInfo> = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            let Ok(cfgs) = d.supported_input_configs() else { continue };
            let cfgs: Vec<_> = cfgs.collect();
            let mut counts: Vec<u16> = cfgs.iter().map(|c| c.channels()).filter(|&c| c > 0).collect();
            counts.sort_unstable();
            counts.dedup();
            let Some(&channels) = counts.last() else { continue };
            let rates = RATES.into_iter().filter(|&r| cfgs.iter().any(|c| c.contains_rate(r))).collect();
            let default_rate = d.default_input_config().ok().map(|c| c.sample_rate());
            let name = device_name(&d);
            if out.iter().any(|o| o.name == name) {
                continue;
            }
            out.push(DeviceInfo { name, channels, counts, rates, default_rate });
        }
    }
    (out, default)
}

/// What a finished (or stopped) take left on disk.
#[derive(Clone, Debug, Default)]
pub struct TakeResult {
    /// Audio files, in order.
    pub parts: Vec<PathBuf>,
    /// The markers file, if markers were dropped.
    pub markers_file: Option<PathBuf>,
    /// Marker positions (frames from the start of the take).
    pub markers: Vec<u64>,
    /// Why it stopped, when it wasn't the Stop button.
    pub stopped_because: Option<String>,
    /// The files couldn't be finished cleanly.
    pub error: Option<String>,
    pub frames: u64,
    pub format: Option<PcmFormat>,
}

/// The take being written, as the writer thread last saw it.
#[derive(Clone, Debug, Default)]
pub struct TakeStatus {
    pub active: bool,
    pub frames: u64,
    pub bytes: u64,
    pub parts: Vec<PathBuf>,
    pub markers: usize,
    /// Free space on the take's disk, bytes.
    pub free: Option<u64>,
}

enum Cmd {
    Start(Box<TakeWriter>),
    Stop,
    Mark,
}

struct Shared {
    /// The callback hands audio to the writer while this is set.
    recording: AtomicBool,
    /// The callback is running (the writer waits for it when stopping).
    in_callback: AtomicBool,
    /// The file's sample format, as [`Depth::code`].
    depth: AtomicU8,
    /// Which of the device's channels go in the file.
    selected: Vec<AtomicBool>,
    /// Highest absolute sample per input since the meters last looked (f32 bits).
    levels: Vec<AtomicU32>,
    /// Clips per input, counted up.
    clips: Vec<AtomicU64>,
    /// Frames of audio lost because the writer fell behind.
    dropped: AtomicU64,
    /// Bytes waiting in the ring buffer, for the buffer gauge.
    waiting: AtomicU64,
    /// Milliseconds since `epoch` when audio last arrived from the device.
    last_audio_ms: AtomicU64,
    epoch: Instant,
    stream_error: Mutex<Option<String>>,
    status: Mutex<TakeStatus>,
    finished: Mutex<Option<TakeResult>>,
    quit: AtomicBool,
}

/// An open input: levels all the time, writing while a take runs.
pub struct Engine {
    stream: Option<cpal::Stream>,
    shared: Arc<Shared>,
    cmd: Sender<Cmd>,
    writer: Option<JoinHandle<()>>,
    pub device: String,
    pub rate: u32,
    pub channels: usize,
    /// What the device delivers, e.g. "32-bit integer".
    pub device_format: String,
    /// Bytes the ring buffer holds.
    pub buffer_bytes: usize,
}

/// A sample as it comes from the device.
trait InSample: SizedSample + Send + 'static {
    /// -1.0..1.0 (floats can go past).
    fn to_f32(self) -> f32;
    /// Left-justified 32-bit integer.
    fn to_i32(self) -> i32;
    /// Floats keep values past full scale in a float file.
    const FLOAT: bool = false;
}

impl InSample for f32 {
    fn to_f32(self) -> f32 {
        self
    }
    fn to_i32(self) -> i32 {
        (self as f64 * 2147483648.0).round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
    }
    const FLOAT: bool = true;
}

impl InSample for i16 {
    fn to_f32(self) -> f32 {
        self as f32 / 32768.0
    }
    fn to_i32(self) -> i32 {
        (self as i32) << 16
    }
}

impl InSample for i32 {
    fn to_f32(self) -> f32 {
        self as f32 / 2147483648.0
    }
    fn to_i32(self) -> i32 {
        self
    }
}

impl InSample for cpal::I24 {
    fn to_f32(self) -> f32 {
        self.inner() as f32 / 8388608.0
    }
    fn to_i32(self) -> i32 {
        self.inner() << 8
    }
}

/// Append one sample to `out` in the file's format. Integers are rounded
/// to the nearest step (no dither: a 24-bit interface into a 24-bit file is
/// copied exactly).
fn put_sample<T: InSample>(out: &mut Vec<u8>, v: T, depth: Depth) {
    match depth {
        Depth::I16 => {
            let s = ((v.to_i32() as i64 + 0x8000) >> 16).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
            out.extend_from_slice(&s.to_le_bytes());
        }
        Depth::I24 => {
            let s = ((v.to_i32() as i64 + 0x80) >> 8).clamp(-(1 << 23), (1 << 23) - 1) as i32;
            out.extend_from_slice(&s.to_le_bytes()[..3]);
        }
        Depth::F32 => {
            let f = if T::FLOAT { v.to_f32() } else { v.to_i32() as f32 / 2147483648.0 };
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
}

fn format_name(f: cpal::SampleFormat) -> &'static str {
    match f {
        cpal::SampleFormat::I16 => "16-bit integer",
        cpal::SampleFormat::I24 => "24-bit integer",
        cpal::SampleFormat::I32 => "32-bit integer",
        cpal::SampleFormat::F32 => "32-bit float",
        _ => "other",
    }
}

impl Engine {
    /// Open `device` at `rate` with `channels` inputs, for levels. Nothing
    /// is written until [`start_take`](Self::start_take).
    pub fn open(device: &str, rate: u32, channels: u16, ctx: eframe::egui::Context) -> Result<Engine, String> {
        let host = cpal::default_host();
        let dev = host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| device_name(d) == device)
            .ok_or_else(|| format!("{device} is not connected"))?;
        let cfgs: Vec<_> = dev.supported_input_configs().map_err(|e| e.to_string())?.collect();
        // The richest sample format the device has at this rate and channel count.
        let rank = |f: cpal::SampleFormat| match f {
            cpal::SampleFormat::I32 => 4,
            cpal::SampleFormat::I24 => 3,
            cpal::SampleFormat::F32 => 2,
            cpal::SampleFormat::I16 => 1,
            _ => 0,
        };
        let best = cfgs
            .iter()
            .filter(|c| c.contains_rate(rate) && c.channels() == channels && rank(c.sample_format()) > 0)
            .max_by_key(|c| rank(c.sample_format()))
            .ok_or_else(|| format!("{device} can't record {channels} inputs at {rate} Hz"))?;
        let format = best.sample_format();
        let config =
            cpal::StreamConfig { channels: best.channels(), sample_rate: rate, buffer_size: cpal::BufferSize::Default };
        let channels = config.channels as usize;
        // About ten seconds of the largest file this input can make, so a
        // slow disk moment doesn't lose audio.
        let most = rate as usize * channels * 4;
        let buffer_bytes = (most * 10).clamp(1 << 20, 256 << 20);
        let (prod, cons) = rtrb::RingBuffer::<u8>::new(buffer_bytes);
        let shared = Arc::new(Shared {
            recording: AtomicBool::new(false),
            in_callback: AtomicBool::new(false),
            depth: AtomicU8::new(Depth::I24.code()),
            selected: (0..channels).map(|_| AtomicBool::new(false)).collect(),
            levels: (0..channels).map(|_| AtomicU32::new(0)).collect(),
            clips: (0..channels).map(|_| AtomicU64::new(0)).collect(),
            dropped: AtomicU64::new(0),
            waiting: AtomicU64::new(0),
            last_audio_ms: AtomicU64::new(0),
            epoch: Instant::now(),
            stream_error: Mutex::new(None),
            status: Mutex::new(TakeStatus::default()),
            finished: Mutex::new(None),
            quit: AtomicBool::new(false),
        });
        let stream = match format {
            cpal::SampleFormat::I32 => build::<i32>(&dev, config, prod, shared.clone()),
            cpal::SampleFormat::I24 => build::<cpal::I24>(&dev, config, prod, shared.clone()),
            cpal::SampleFormat::F32 => build::<f32>(&dev, config, prod, shared.clone()),
            cpal::SampleFormat::I16 => build::<i16>(&dev, config, prod, shared.clone()),
            f => return Err(format!("unsupported input sample format {f}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        let (tx, rx) = channel();
        let sh = shared.clone();
        let writer = std::thread::Builder::new()
            .name("recording writer".into())
            .spawn(move || write_loop(cons, rx, sh, ctx))
            .map_err(|e| e.to_string())?;
        Ok(Engine {
            stream: Some(stream),
            shared,
            cmd: tx,
            writer: Some(writer),
            device: device.to_string(),
            rate,
            channels,
            device_format: format_name(format).to_string(),
            buffer_bytes,
        })
    }

    /// Start writing `channels` (device inputs, 0-based) as `depth` into
    /// a new take.
    pub fn start_take(&self, take: TakeWriter, channels: &[usize], depth: Depth) -> Result<(), String> {
        if self.is_recording() {
            return Err("already recording".into());
        }
        for (i, s) in self.shared.selected.iter().enumerate() {
            s.store(channels.contains(&i), Ordering::SeqCst);
        }
        self.shared.depth.store(depth.code(), Ordering::SeqCst);
        self.shared.dropped.store(0, Ordering::Relaxed);
        *lock(&self.shared.finished) = None;
        self.cmd.send(Cmd::Start(Box::new(take))).map_err(|_| "the recording writer stopped".to_string())?;
        self.shared.recording.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Stop the take; the writer finishes its files (see [`take_finished`](Self::take_finished)).
    pub fn stop_take(&self) {
        self.shared.recording.store(false, Ordering::SeqCst);
        let _ = self.cmd.send(Cmd::Stop);
    }

    pub fn mark(&self) {
        let _ = self.cmd.send(Cmd::Mark);
    }

    pub fn is_recording(&self) -> bool {
        self.shared.recording.load(Ordering::SeqCst) || lock(&self.shared.status).active
    }

    /// Peak (linear) of every input since the last call.
    pub fn take_levels(&self) -> Vec<f32> {
        self.shared.levels.iter().map(|l| f32::from_bits(l.swap(0, Ordering::Relaxed))).collect()
    }

    /// Clips on every input since the engine opened.
    pub fn clip_counts(&self) -> Vec<u64> {
        self.shared.clips.iter().map(|c| c.load(Ordering::Relaxed)).collect()
    }

    pub fn status(&self) -> TakeStatus {
        lock(&self.shared.status).clone()
    }

    /// The take that just finished, once.
    pub fn take_finished(&self) -> Option<TakeResult> {
        lock(&self.shared.finished).take()
    }

    /// Frames of audio lost this take because the disk fell behind.
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// How full the ring buffer is, 0.0-1.0.
    pub fn buffer_fill(&self) -> f32 {
        self.shared.waiting.load(Ordering::Relaxed) as f32 / self.buffer_bytes as f32
    }

    /// No audio has come from the device for this long.
    pub fn silent_for(&self) -> Duration {
        let now = self.shared.epoch.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(self.shared.last_audio_ms.load(Ordering::Relaxed)))
    }

    /// The device reported a problem (unplugged, ...).
    pub fn stream_error(&self) -> Option<String> {
        lock(&self.shared.stream_error).clone()
    }
}

impl Drop for Engine {
    /// Closing the input finishes any take first, so its files are complete.
    fn drop(&mut self) {
        self.shared.recording.store(false, Ordering::SeqCst);
        let _ = self.cmd.send(Cmd::Stop);
        self.shared.quit.store(true, Ordering::SeqCst);
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        self.stream.take();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn build<T: InSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut prod: rtrb::Producer<u8>,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String> {
    let ch = config.channels as usize;
    let mut watch = ClipWatch::new(ch);
    let mut peaks = vec![0f32; ch];
    let mut clips = vec![0u64; ch];
    let mut picked: Vec<usize> = Vec::with_capacity(ch);
    let mut bytes: Vec<u8> = Vec::with_capacity(1 << 16);
    let err_shared = shared.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                shared.in_callback.store(true, Ordering::SeqCst);
                let recording = shared.recording.load(Ordering::SeqCst);
                peaks.iter_mut().for_each(|p| *p = 0.0);
                clips.iter_mut().for_each(|c| *c = 0);
                for frame in data.chunks_exact(ch) {
                    for (c, &v) in frame.iter().enumerate() {
                        let f = v.to_f32();
                        peaks[c] = peaks[c].max(f.abs());
                        clips[c] += watch.is_clip(c, f) as u64;
                    }
                }
                for c in 0..ch {
                    if peaks[c].is_finite() && peaks[c] > 0.0 {
                        shared.levels[c].fetch_max(peaks[c].to_bits(), Ordering::Relaxed);
                    }
                    if clips[c] > 0 {
                        shared.clips[c].fetch_add(clips[c], Ordering::Relaxed);
                    }
                }
                shared.last_audio_ms.store(shared.epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
                if recording {
                    picked.clear();
                    picked.extend((0..ch).filter(|&c| shared.selected[c].load(Ordering::Relaxed)));
                    let depth = Depth::from_code(shared.depth.load(Ordering::Relaxed));
                    bytes.clear();
                    for frame in data.chunks_exact(ch) {
                        for &c in &picked {
                            put_sample(&mut bytes, frame[c], depth);
                        }
                    }
                    match prod.write_chunk(bytes.len()) {
                        Ok(mut chunk) => {
                            let (a, b) = chunk.as_mut_slices();
                            let split = a.len();
                            a.copy_from_slice(&bytes[..split]);
                            b.copy_from_slice(&bytes[split..]);
                            chunk.commit_all();
                        }
                        Err(_) => {
                            // The disk fell behind by more than the buffer holds.
                            let frames = (data.len() / ch) as u64;
                            shared.dropped.fetch_add(frames, Ordering::Relaxed);
                        }
                    }
                    let cap = prod.buffer().capacity();
                    shared.waiting.store((cap - prod.slots()) as u64, Ordering::Relaxed);
                }
                shared.in_callback.store(false, Ordering::SeqCst);
            },
            move |e| {
                *lock(&err_shared.stream_error) = Some(e.to_string());
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Move everything waiting in the ring buffer into the take.
fn drain(cons: &mut rtrb::Consumer<u8>, take: &mut TakeWriter) -> taper_core::Result<usize> {
    let n = cons.slots();
    if n == 0 {
        return Ok(0);
    }
    let chunk = cons.read_chunk(n).expect("slots are there");
    let (a, b) = chunk.as_slices();
    take.write(a)?;
    take.write(b)?;
    chunk.commit_all();
    Ok(n)
}

fn finish(take: TakeWriter, stopped_because: Option<String>, error: Option<String>) -> TakeResult {
    let markers = take.markers().to_vec();
    let frames = take.frames();
    let format = Some(take.settings().format);
    let parts_so_far = take.parts().to_vec();
    match take.finish() {
        Ok(files) => {
            let (parts, markers_file): (Vec<PathBuf>, Vec<PathBuf>) =
                files.into_iter().partition(|p| taper_core::util::has_ext(p, &["wav"]));
            TakeResult {
                parts,
                markers_file: markers_file.into_iter().next(),
                markers,
                stopped_because,
                error,
                frames,
                format,
            }
        }
        Err(e) => TakeResult {
            parts: parts_so_far,
            markers_file: None,
            markers,
            stopped_because,
            error: Some(error.unwrap_or_else(|| e.to_string())),
            frames,
            format,
        },
    }
}

fn write_loop(mut cons: rtrb::Consumer<u8>, rx: Receiver<Cmd>, shared: Arc<Shared>, ctx: eframe::egui::Context) {
    let mut take: Option<TakeWriter> = None;
    let mut last_sync = Instant::now();
    let mut last_space = Instant::now() - SPACE_EVERY;
    let mut free: Option<u64> = None;
    let publish = |take: &Option<TakeWriter>, free: Option<u64>| {
        let mut s = lock(&shared.status);
        match take {
            Some(t) => {
                *s = TakeStatus {
                    active: true,
                    frames: t.frames(),
                    bytes: t.bytes(),
                    parts: t.parts().to_vec(),
                    markers: t.markers().len(),
                    free,
                }
            }
            None => {
                s.active = false;
                s.free = free;
            }
        }
    };
    // End the take: no more audio is handed over, everything already in the
    // buffer is written, and the files are finished.
    let end = |take: &mut Option<TakeWriter>, cons: &mut rtrb::Consumer<u8>, why: Option<String>| {
        shared.recording.store(false, Ordering::SeqCst);
        // A callback that saw `recording` set may still be handing audio over.
        while shared.in_callback.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let Some(mut t) = take.take() else {
            // Nothing to write it to: throw away anything left over.
            while cons.pop().is_ok() {}
            return;
        };
        let err = drain(cons, &mut t).err().map(|e| e.to_string());
        let result = finish(t, why, err);
        *lock(&shared.finished) = Some(result);
        ctx.request_repaint();
    };
    loop {
        while let Ok(c) = rx.try_recv() {
            match c {
                Cmd::Start(t) => {
                    // A fresh take; anything still buffered belonged to none.
                    if take.is_none() {
                        while cons.pop().is_ok() {}
                    }
                    take = Some(*t);
                    last_sync = Instant::now();
                    last_space = Instant::now() - SPACE_EVERY;
                }
                Cmd::Mark => {
                    if let Some(t) = &mut take {
                        t.mark();
                    }
                }
                Cmd::Stop => end(&mut take, &mut cons, None),
            }
        }
        if shared.quit.load(Ordering::SeqCst) {
            end(&mut take, &mut cons, None);
            publish(&take, free);
            return;
        }
        let problem = take.as_mut().and_then(|t| {
            if let Err(e) = drain(&mut cons, t) {
                return Some(format!("writing failed: {e}"));
            }
            if let Some(e) = lock(&shared.stream_error).clone() {
                return Some(format!("the audio interface stopped: {e}"));
            }
            if last_sync.elapsed() >= SYNC_EVERY {
                last_sync = Instant::now();
                if let Err(e) = t.sync() {
                    return Some(format!("writing failed: {e}"));
                }
            }
            if last_space.elapsed() >= SPACE_EVERY {
                last_space = Instant::now();
                free = record::free_space(&t.settings().folder);
                let per_sec = t.settings().format.bytes_per_sec();
                if free.is_some_and(|f| f < per_sec * RESERVE_SECS) {
                    return Some("the disk is nearly full".into());
                }
            }
            None
        });
        if let Some(why) = problem {
            end(&mut take, &mut cons, Some(why));
        }
        shared.waiting.store(cons.slots() as u64, Ordering::Relaxed);
        publish(&take, free);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes<T: InSample>(v: T, d: Depth) -> Vec<u8> {
        let mut out = Vec::new();
        put_sample(&mut out, v, d);
        out
    }

    #[test]
    fn samples_convert_exactly_where_they_can() {
        // 24-bit from a 32-bit container: the top three bytes, unchanged.
        assert_eq!(bytes(0x12345600i32, Depth::I24), vec![0x56, 0x34, 0x12]);
        assert_eq!(bytes(cpal::I24::new(-2).unwrap(), Depth::I24), vec![0xFE, 0xFF, 0xFF]);
        // A float interface's 24-bit values survive into a 24-bit file.
        let x = -1234567.0f32 / 8388608.0;
        assert_eq!(bytes(x, Depth::I24), (-1234567i32).to_le_bytes()[..3].to_vec());
        // 16-bit is rounded, and full scale stays in range.
        assert_eq!(bytes(i32::MAX, Depth::I16), i16::MAX.to_le_bytes().to_vec());
        assert_eq!(bytes(-32768i16, Depth::I16), (-32768i16).to_le_bytes().to_vec());
        assert_eq!(bytes(0x00018000i32, Depth::I16), 2i16.to_le_bytes().to_vec());
        // Floats past full scale are kept in a float file, clamped in an integer one.
        assert_eq!(bytes(1.5f32, Depth::F32), 1.5f32.to_le_bytes().to_vec());
        assert_eq!(bytes(1.5f32, Depth::I24), vec![0xFF, 0xFF, 0x7F]);
        assert_eq!(bytes(-16384i16, Depth::F32), (-0.5f32).to_le_bytes().to_vec());
    }

    /// Record a few seconds from a real input, end to end: open the device,
    /// record two inputs, drop a marker, stop, and check the file. Run it
    /// with an interface plugged in:
    ///
    /// `TAPERTOOLS_TEST_INPUT="device name" cargo test -p taper-gui -- --ignored records_from_a_real_input`
    ///
    /// (`TAPERTOOLS_TEST_INPUT=list` prints the device names.)
    #[test]
    #[ignore]
    fn records_from_a_real_input() {
        let want = std::env::var("TAPERTOOLS_TEST_INPUT").expect("set TAPERTOOLS_TEST_INPUT");
        let (devs, default) = list_inputs();
        if want == "list" {
            for d in &devs {
                println!("{}  (inputs {:?}, rates {:?})", d.name, d.counts, d.rates);
            }
            println!("default: {default:?}");
            return;
        }
        let d = devs.iter().find(|d| d.name == want).expect("no such input");
        let rate = d.default_rate.filter(|r| d.rates.contains(r)).unwrap_or(d.rates[0]);
        let e = Engine::open(&d.name, rate, d.default_count(), eframe::egui::Context::default()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let channels: Vec<usize> = (0..e.channels.min(2)).collect();
        let settings = record::TakeSettings {
            folder: dir.path().to_path_buf(),
            name: "test".into(),
            format: Depth::I24.format(rate, channels.len() as u16),
            channel_names: vec![],
            split: record::SplitAt::TwoGb,
            description: d.name.clone(),
            started: record::LocalTime::now(),
        };
        e.start_take(TakeWriter::create(settings).unwrap(), &channels, Depth::I24).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        e.mark();
        std::thread::sleep(Duration::from_secs(2));
        let levels = e.take_levels();
        e.stop_take();
        let t0 = Instant::now();
        let done = loop {
            if let Some(r) = e.take_finished() {
                break r;
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "the take didn't finish");
            std::thread::sleep(Duration::from_millis(20));
        };
        println!("{done:?}\nlevels {levels:?}, dropped {}", e.dropped());
        assert!(done.error.is_none());
        assert_eq!(done.markers.len(), 1);
        let info = taper_core::audio::info(&done.parts[0]).unwrap();
        let secs = info.data_len as f64 / info.format.bytes_per_sec() as f64;
        println!("{secs:.2} s recorded");
        assert!(secs > 3.0, "{secs}");
    }
}
