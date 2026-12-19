//! Lossy output for listening copies: MP3 (LAME), Ogg Vorbis (aoTuV libvorbis)
//! and Opus (libopus in Ogg). These are write-only; TaperBench never treats
//! a lossy file as a source.
//!
//! All three encoders take floating-point samples, so integer PCM is converted
//! to f32 on the way in (`SampleBuf`), and Opus, which only runs at 48 kHz,
//! gets other rates resampled first. Tags for these files are written
//! afterwards by [`crate::tags`].

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::num::{NonZeroU32, NonZeroU8};
use std::path::{Path, PathBuf};

use crate::audio::PcmWrite;
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::resample::{pcm_to_f32, Resampler};

/// MP3 bitrate mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mp3Mode {
    /// LAME VBR quality, 0 (best, ~245 kbps) to 9.
    Vbr(u8),
    /// Constant bitrate in kbps.
    Cbr(u16),
}

impl std::str::FromStr for Mp3Mode {
    type Err = String;
    /// `V0`..`V9` or a CBR bitrate such as `320`.
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        let s = s.trim();
        if let Some(q) = s.strip_prefix(['v', 'V']) {
            return match q.parse::<u8>() {
                Ok(q) if q <= 9 => Ok(Mp3Mode::Vbr(q)),
                _ => Err(format!("MP3 VBR quality must be V0 to V9, got {s}")),
            };
        }
        let k: u16 = s.trim_end_matches("k").parse().map_err(|_| format!("bad MP3 mode {s:?} (use V0..V9 or 320)"))?;
        if CBR_RATES.contains(&k) {
            Ok(Mp3Mode::Cbr(k))
        } else {
            Err(format!("MP3 CBR bitrate must be one of {CBR_RATES:?}"))
        }
    }
}

// The bitrates MPEG-1 Layer III allows, less 56 kbps, which the LAME
// binding can't set (it used to fall through to 320 silently).
const CBR_RATES: [u16; 13] = [32, 40, 48, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];

/// Quality settings for the lossy encoders.
#[derive(Clone, Copy, Debug)]
pub struct LossyOptions {
    /// MP3 VBR quality or CBR bitrate (default V0).
    pub mp3: Mp3Mode,
    /// Vorbis quality, -1 to 10 (oggenc's -q scale).
    pub vorbis_quality: f32,
    /// Opus bitrate in kbps (VBR target).
    pub opus_kbps: u32,
    /// AAC bit rate in kbps (see [`crate::aac::bit_rate`]).
    pub aac_kbps: u32,
}

impl Default for LossyOptions {
    fn default() -> Self {
        LossyOptions { mp3: Mp3Mode::Vbr(0), vorbis_quality: 6.0, opus_kbps: 160, aac_kbps: crate::aac::DEFAULT_KBPS }
    }
}

/// Collects whole frames from arbitrary byte chunks and converts them to f32.
pub(crate) struct SampleBuf {
    fmt: PcmFormat,
    block_align: usize,
    pending: Vec<u8>,
    pub(crate) floats: Vec<f32>,
}

impl SampleBuf {
    pub(crate) fn new(fmt: PcmFormat) -> SampleBuf {
        SampleBuf { fmt, block_align: fmt.block_align() as usize, pending: Vec::new(), floats: Vec::new() }
    }

    /// Converts `data` (plus any leftover partial frame) into `self.floats`.
    pub(crate) fn push(&mut self, data: &[u8]) {
        self.floats.clear();
        let bps = self.block_align;
        if self.pending.is_empty() {
            let whole = data.len() / bps * bps;
            pcm_to_f32(&self.fmt, &data[..whole], &mut self.floats);
            self.pending.extend_from_slice(&data[whole..]);
        } else {
            self.pending.extend_from_slice(data);
            let whole = self.pending.len() / bps * bps;
            pcm_to_f32(&self.fmt, &self.pending[..whole], &mut self.floats);
            self.pending.drain(..whole);
        }
    }
}

/// An encoder error naming the output file.
fn enc_err(path: &Path, what: &str, e: impl std::fmt::Debug) -> Error {
    Error::format(path, format!("{what}: {e:?}"))
}

// ---------------------------------------------------------------- MP3

/// The largest sample level (16.0 = +24 dBFS) given to LAME; see
/// `Mp3Writer::encode_floats`.
const MP3_MAX_LEVEL: f32 = 16.0;

/// Encodes PCM to MP3 with LAME (mono or stereo only).
pub struct Mp3Writer {
    path: PathBuf,
    file: File,
    enc: mp3lame_encoder::Encoder,
    channels: u16,
    samples: SampleBuf,
    out: Vec<u8>,
}

impl Mp3Writer {
    /// Create `path` and set LAME up for `fmt` and `opts.mp3`.
    pub fn create(path: &Path, fmt: PcmFormat, opts: &LossyOptions) -> Result<Mp3Writer> {
        use mp3lame_encoder::{Bitrate, Builder, Quality, VbrMode};
        if fmt.channels > 2 {
            return Err(Error::format(path, "MP3 holds at most 2 channels"));
        }
        let e = |what, err| enc_err(path, what, err);
        let mut b = Builder::new().ok_or_else(|| Error::format(path, "could not start the LAME encoder"))?;
        b.set_num_channels(fmt.channels as u8).map_err(|x| e("channels", x))?;
        b.set_sample_rate(fmt.sample_rate).map_err(|x| e("sample rate", x))?;
        b.set_quality(Quality::NearBest).map_err(|x| e("quality", x))?;
        b.set_to_write_vbr_tag(true).map_err(|x| e("vbr tag", x))?;
        match opts.mp3 {
            Mp3Mode::Vbr(q) => {
                const Q: [Quality; 10] = [
                    Quality::Best,
                    Quality::SecondBest,
                    Quality::NearBest,
                    Quality::VeryNice,
                    Quality::Nice,
                    Quality::Good,
                    Quality::Decent,
                    Quality::Ok,
                    Quality::SecondWorst,
                    Quality::Worst,
                ];
                b.set_vbr_mode(VbrMode::Mtrh).map_err(|x| e("vbr", x))?;
                b.set_vbr_quality(Q[q.min(9) as usize]).map_err(|x| e("vbr quality", x))?;
            }
            Mp3Mode::Cbr(k) => {
                let rate = match k {
                    32 => Bitrate::Kbps32,
                    40 => Bitrate::Kbps40,
                    48 => Bitrate::Kbps48,
                    64 => Bitrate::Kbps64,
                    80 => Bitrate::Kbps80,
                    96 => Bitrate::Kbps96,
                    112 => Bitrate::Kbps112,
                    128 => Bitrate::Kbps128,
                    160 => Bitrate::Kbps160,
                    192 => Bitrate::Kbps192,
                    224 => Bitrate::Kbps224,
                    256 => Bitrate::Kbps256,
                    320 => Bitrate::Kbps320,
                    k => return Err(Error::msg(format!("MP3 CBR bitrate {k} kbps isn't supported"))),
                };
                b.set_vbr_mode(VbrMode::Off).map_err(|x| e("cbr", x))?;
                b.set_brate(rate).map_err(|x| e("bitrate", x))?;
            }
        }
        let enc = b.build().map_err(|x| e("LAME setup", x))?;
        let file = File::create(path).at(path)?;
        Ok(Mp3Writer {
            path: path.into(),
            file,
            enc,
            channels: fmt.channels,
            samples: SampleBuf::new(fmt),
            out: Vec::new(),
        })
    }

    fn encode_floats(&mut self) -> Result<()> {
        use mp3lame_encoder::{InterleavedPcm, MonoPcm};
        let frames_per_call = 8192;
        let step = frames_per_call * self.channels as usize;
        let mut floats = std::mem::take(&mut self.samples.floats);
        // Float sources can hold NaN, infinity or absurd levels. LAME's own
        // checks stop the whole program on those (they guard a table read
        // that would otherwise go out of bounds), so such a file from
        // someone else would crash TaperBench. Silence what isn't a number
        // and limit the rest to +24 dBFS, far above any real recording's
        // overs; samples from integer sources (within +/-1) don't change.
        for x in &mut floats {
            *x = if x.is_finite() { x.clamp(-MP3_MAX_LEVEL, MP3_MAX_LEVEL) } else { 0.0 };
        }
        for chunk in floats.chunks(step) {
            self.out.clear();
            let frames = chunk.len() / self.channels as usize;
            self.out.reserve(frames * 5 / 4 + 7200);
            let r = if self.channels == 1 {
                self.enc.encode_to_vec(MonoPcm(chunk), &mut self.out)
            } else {
                self.enc.encode_to_vec(InterleavedPcm(chunk), &mut self.out)
            };
            r.map_err(|x| enc_err(&self.path, "MP3 encoding", x))?;
            self.file.write_all(&self.out).at(&self.path)?;
        }
        self.samples.floats = floats;
        Ok(())
    }
}

impl PcmWrite for Mp3Writer {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.samples.push(data);
        self.encode_floats()
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.out.clear();
        self.out.reserve(7200);
        self.enc
            .flush_to_vec::<mp3lame_encoder::FlushGap>(&mut self.out)
            .map_err(|x| enc_err(&self.path, "MP3 encoding", x))?;
        self.file.write_all(&self.out).at(&self.path)?;
        // Replace the placeholder first frame with the finished Xing/LAME tag
        // (length, seek table and gapless-playback delays).
        let mut tag = Vec::with_capacity(self.enc.lame_tag_size());
        if self.enc.lame_tag_encode_to_vec(&mut tag).is_some() {
            self.file.seek(SeekFrom::Start(0)).at(&self.path)?;
            self.file.write_all(&tag).at(&self.path)?;
        }
        self.file.sync_all().at(&self.path)
    }
}

// ---------------------------------------------------------------- Vorbis

/// The WAV channel each Vorbis channel carries, for 3 to 8 channels. The
/// Vorbis I specification fixes its own order (section 4.3.9): 3 channels
/// are L C R, 5.1 is FL C FR RL RR LFE, 7.1 is FL C FR SL SR RL RR LFE,
/// while WAV puts the centre third and the LFE fourth. Other counts are
/// kept in WAV order (1, 2 and 4 are the same in both; above 8, Vorbis
/// leaves the order to the application).
fn wav_for_vorbis(channels: usize) -> Option<&'static [usize]> {
    match channels {
        3 => Some(&[0, 2, 1]),
        5 => Some(&[0, 2, 1, 3, 4]),
        6 => Some(&[0, 2, 1, 4, 5, 3]),
        7 => Some(&[0, 2, 1, 5, 6, 4, 3]),
        8 => Some(&[0, 2, 1, 6, 7, 4, 5, 3]),
        _ => None,
    }
}

/// Encodes PCM to Ogg Vorbis with the aoTuV-tuned libvorbis.
pub struct VorbisWriter {
    path: PathBuf,
    enc: Option<vorbis_rs::VorbisEncoder<BufWriter<File>>>,
    channels: usize,
    samples: SampleBuf,
    planar: Vec<Vec<f32>>,
}

impl VorbisWriter {
    /// Create `path` and start a VBR Vorbis stream at `opts.vorbis_quality`.
    pub fn create(path: &Path, fmt: PcmFormat, opts: &LossyOptions) -> Result<VorbisWriter> {
        use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
        let file = BufWriter::new(File::create(path).at(path)?);
        let rate = NonZeroU32::new(fmt.sample_rate).ok_or_else(|| Error::format(path, "sample rate is 0"))?;
        let ch = NonZeroU8::new(fmt.channels as u8).ok_or_else(|| Error::format(path, "no channels"))?;
        let mut b = VorbisEncoderBuilder::new(rate, ch, file).map_err(|x| enc_err(path, "Vorbis setup", x))?;
        b.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
            target_quality: (opts.vorbis_quality / 10.0).clamp(-0.1, 1.0),
        });
        let enc = b.build().map_err(|x| enc_err(path, "Vorbis setup", x))?;
        Ok(VorbisWriter {
            path: path.into(),
            enc: Some(enc),
            channels: fmt.channels as usize,
            samples: SampleBuf::new(fmt),
            planar: vec![Vec::new(); fmt.channels as usize],
        })
    }
}

// SAFETY: the encoder owns its libvorbis/libogg state exclusively (raw
// pointers into its own heap allocations, no thread-locals or shared
// globals), so moving it to another thread is sound. It is never shared.
unsafe impl Send for VorbisWriter {}

impl PcmWrite for VorbisWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.samples.push(data);
        for p in &mut self.planar {
            p.clear();
        }
        match wav_for_vorbis(self.channels) {
            Some(map) => {
                for frame in self.samples.floats.chunks_exact(self.channels) {
                    for (p, &from) in self.planar.iter_mut().zip(map) {
                        p.push(frame[from]);
                    }
                }
            }
            None => {
                for frame in self.samples.floats.chunks_exact(self.channels) {
                    for (p, &v) in self.planar.iter_mut().zip(frame) {
                        p.push(v);
                    }
                }
            }
        }
        if self.planar[0].is_empty() {
            return Ok(());
        }
        let enc = self.enc.as_mut().expect("not finished");
        for start in (0..self.planar[0].len()).step_by(4096) {
            let end = (start + 4096).min(self.planar[0].len());
            let block: Vec<&[f32]> = self.planar.iter().map(|p| &p[start..end]).collect();
            enc.encode_audio_block(&block).map_err(|x| enc_err(&self.path, "Vorbis encoding", x))?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        let enc = self.enc.take().expect("not finished");
        let mut w = enc.finish().map_err(|x| enc_err(&self.path, "Vorbis encoding", x))?;
        w.flush().at(&self.path)?;
        w.get_ref().sync_all().at(&self.path)
    }
}

// ---------------------------------------------------------------- Opus

/// Opus always encodes at 48 kHz internally; other rates are resampled.
const OPUS_RATE: u32 = 48000;
/// 20 ms frames.
/// Samples per channel in one Opus frame (20 ms at 48 kHz).
const OPUS_FRAME: usize = 960;

/// Encodes PCM to Opus in an Ogg container (`.opus`), resampling to 48 kHz.
pub struct OpusWriter {
    path: PathBuf,
    ogg: ogg::PacketWriter<'static, BufWriter<File>>,
    serial: u32,
    enc: opus::Encoder,
    channels: usize,
    samples: SampleBuf,
    resampler: Option<Resampler>,
    /// 48 kHz interleaved samples waiting to fill a frame.
    queue: Vec<f32>,
    resampled: Vec<f32>,
    pre_skip: u64,
    /// 48 kHz frames of real audio received.
    frames_in: u64,
    /// 48 kHz frames handed to the encoder (audio plus padding).
    frames_encoded: u64,
    /// The last encoded packet, held back so the final one can carry the
    /// end-of-stream flag and the trimmed granule position.
    held: Option<Vec<u8>>,
    packet: Vec<u8>,
}

/// A libopus error naming the output file.
fn opus_err(path: &Path, e: opus::Error) -> Error {
    enc_err(path, "Opus", e)
}

impl OpusWriter {
    /// Create `path`, write the Ogg Opus headers (`OpusHead`, `OpusTags`) and set
    /// the encoder up at `opts.opus_kbps`.
    pub fn create(path: &Path, fmt: PcmFormat, opts: &LossyOptions) -> Result<OpusWriter> {
        let channels = match fmt.channels {
            1 => opus::Channels::Mono,
            2 => opus::Channels::Stereo,
            _ => return Err(Error::format(path, "Opus output supports 1 or 2 channels")),
        };
        let mut enc =
            opus::Encoder::new(OPUS_RATE, channels, opus::Application::Audio).map_err(|e| opus_err(path, e))?;
        enc.set_bitrate(opus::Bitrate::Bits((opts.opus_kbps.clamp(6, 510) * 1000) as i32))
            .map_err(|e| opus_err(path, e))?;
        enc.set_vbr(true).map_err(|e| opus_err(path, e))?;
        enc.set_complexity(10).map_err(|e| opus_err(path, e))?;
        let pre_skip = enc.get_lookahead().map_err(|e| opus_err(path, e))?.max(0) as u64;

        let serial = {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            (t.subsec_nanos() ^ (t.as_secs() as u32).rotate_left(16)) | 1
        };
        let mut ogg = ogg::PacketWriter::new(BufWriter::new(File::create(path).at(path)?));
        let mut head = Vec::with_capacity(19);
        head.extend_from_slice(b"OpusHead");
        head.push(1);
        head.push(fmt.channels as u8);
        head.extend_from_slice(&(pre_skip as u16).to_le_bytes());
        head.extend_from_slice(&fmt.sample_rate.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes());
        head.push(0); // mapping family 0: mono or stereo
        ogg.write_packet(head, serial, ogg::PacketWriteEndInfo::EndPage, 0).at(path)?;
        let vendor = format!("TaperBench {} ({})", env!("CARGO_PKG_VERSION"), opus::version());
        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor.as_bytes());
        tags.extend_from_slice(&0u32.to_le_bytes());
        ogg.write_packet(tags, serial, ogg::PacketWriteEndInfo::EndPage, 0).at(path)?;

        if fmt.sample_rate != OPUS_RATE {
            Resampler::check(fmt.sample_rate, OPUS_RATE).map_err(|m| Error::format(path, m))?;
        }
        let resampler =
            (fmt.sample_rate != OPUS_RATE).then(|| Resampler::new(fmt.sample_rate, OPUS_RATE, fmt.channels as usize));
        Ok(OpusWriter {
            path: path.into(),
            ogg,
            serial,
            enc,
            channels: fmt.channels as usize,
            samples: SampleBuf::new(fmt),
            resampler,
            queue: Vec::new(),
            resampled: Vec::new(),
            pre_skip,
            frames_in: 0,
            frames_encoded: 0,
            held: None,
            packet: vec![0u8; 4000],
        })
    }

    fn emit_held(&mut self, last: bool) -> Result<()> {
        if let Some(p) = self.held.take() {
            let (info, granule) = if last {
                (ogg::PacketWriteEndInfo::EndStream, self.pre_skip + self.frames_in)
            } else {
                (ogg::PacketWriteEndInfo::NormalPacket, self.frames_encoded)
            };
            self.ogg.write_packet(p, self.serial, info, granule).at(&self.path)?;
        }
        Ok(())
    }

    /// Encode every whole frame in the queue.
    fn encode_queue(&mut self) -> Result<()> {
        let step = OPUS_FRAME * self.channels;
        let whole = self.queue.len() / step * step;
        let mut off = 0;
        while off < whole {
            let n = self
                .enc
                .encode_float(&self.queue[off..off + step], &mut self.packet)
                .map_err(|e| opus_err(&self.path, e))?;
            // The held packet ends where this one starts.
            self.emit_held(false)?;
            self.held = Some(self.packet[..n].to_vec());
            self.frames_encoded += OPUS_FRAME as u64;
            off += step;
        }
        self.queue.drain(..whole);
        Ok(())
    }

    fn queue_audio(&mut self, floats: &[f32]) -> Result<()> {
        match &mut self.resampler {
            Some(r) => {
                self.resampled.clear();
                r.process(floats, &mut self.resampled);
                self.frames_in += (self.resampled.len() / self.channels) as u64;
                self.queue.extend_from_slice(&self.resampled);
            }
            None => {
                self.frames_in += (floats.len() / self.channels) as u64;
                self.queue.extend_from_slice(floats);
            }
        }
        self.encode_queue()
    }
}

impl PcmWrite for OpusWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.samples.push(data);
        let floats = std::mem::take(&mut self.samples.floats);
        let r = self.queue_audio(&floats);
        self.samples.floats = floats;
        r
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        if let Some(r) = &mut self.resampler {
            self.resampled.clear();
            r.finish(&mut self.resampled);
            self.frames_in += (self.resampled.len() / self.channels) as u64;
            let tail = std::mem::take(&mut self.resampled);
            self.queue.extend_from_slice(&tail);
        }
        // Pad with silence until the encoder has emitted every real sample
        // (they come out `pre_skip` frames late).
        let needed = self.pre_skip + self.frames_in;
        let queued = self.frames_encoded + (self.queue.len() / self.channels) as u64;
        let target = needed.max(1).div_ceil(OPUS_FRAME as u64) * OPUS_FRAME as u64;
        if target > queued {
            self.queue.resize(self.queue.len() + (target - queued) as usize * self.channels, 0.0);
        }
        self.encode_queue()?;
        self.emit_held(true)?;
        let w = self.ogg.inner_mut();
        w.flush().at(&self.path)?;
        w.get_ref().sync_all().at(&self.path)
    }
}
