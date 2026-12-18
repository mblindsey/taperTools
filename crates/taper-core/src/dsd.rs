//! DSD (1-bit) recordings, as the Korg MR series, the Tascam DA-3000 and
//! Sony's recorders make them, converted to PCM.
//!
//! DSD can't be edited or processed: it is read only to be converted, by
//! Tools › Convert and `taper convert`, to 24-bit PCM at 88.2 or
//! 176.4 kHz (96 or 192 kHz for DSD at multiples of 48 kHz), which can
//! then be edited, encoded to FLAC and traded like any other recording.
//! [`crate::audio::open`] refuses DSD with a message saying so;
//! [`crate::audio::open_source`] opens it for conversion.
//!
//! # The files
//!
//! Three containers hold DSD64 to DSD512 (2.8224 to 22.5792 MHz, or the
//! 48 kHz family): all three are read here, from each format's published
//! description.
//!
//! - **DSF** (Sony): little-endian chunks `DSD `, `fmt ` and `data`. Each
//!   channel's bits come in blocks of 4096 bytes (all of channel 1's, then
//!   channel 2's, ...), least significant bit first unless `fmt ` says 8
//!   bits per sample; the last block is padded and the sample count says
//!   where the audio ends.
//! - **DSDIFF** (`.dff`, Philips): big-endian chunks `FRM8`/`DSD `, with
//!   the rate and channels in `PROP`/`SND ` and the samples in a `DSD `
//!   chunk, one byte of each channel in turn, most significant bit first.
//!   DST-compressed DSDIFF is refused.
//! - **WSD** (1-bit Audio Consortium): a 2048-byte header (`1bit`, the rate
//!   at byte 36 and the channel count at byte 44), then the samples laid
//!   out as in DSDIFF.
//!
//! # The conversion
//!
//! A DSD stream is one bit per sample at 64 to 512 times the CD rate, with
//! its quantization noise pushed far above the audible band. Converting it
//! is low-pass filtering and keeping every Nth sample, in two stages, each
//! a linear-phase FIR filter designed here with a Kaiser window (about
//! 110 dB of stopband rejection):
//!
//! 1. At the DSD rate, keeping one output in 8. Eight bits are a byte, so
//!    the filter is evaluated a byte at a time from tables of every byte's
//!    contribution (256 entries for each byte of the filter's length).
//! 2. At an eighth of the DSD rate, keeping one output in R, down to the
//!    output rate.
//!
//! Both pass everything up to about a third of the output rate (30 kHz at
//! 88.2 kHz) unchanged and remove the noise that would fold back into it.
//! The delay of both filters is taken out exactly: PCM sample n is centred
//! on DSD sample n × (DSD rate / PCM rate). A 1 is +1 and a 0 is -1, so full
//! modulation is digital full scale and SACD's 0 dB reference (50%
//! modulation) lands at -6 dBFS; samples are rounded to 24 bits (no
//! dither: DSD's own noise is far above 24-bit's).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

/// Which DSD container a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DsdContainer {
    /// Sony DSF (`.dsf`).
    Dsf,
    /// Philips DSDIFF (`.dff`).
    Dff,
    /// 1-bit Audio Consortium WSD (`.wsd`).
    Wsd,
}

/// Where a DSD file's bits are and how they are laid out.
#[derive(Clone, Debug)]
pub struct DsdLayout {
    /// The container.
    pub container: DsdContainer,
    /// Number of channels.
    pub channels: u16,
    /// Samples (bits) per second per channel: 2822400 for DSD64.
    pub rate: u32,
    /// Byte offset of the first sample.
    pub data_offset: u64,
    /// Bits per channel the header says there are.
    pub samples: u64,
    /// Bits per channel actually in the file (fewer when it is cut short).
    pub samples_present: u64,
    /// Bytes of one channel before the next channel's: 4096 in DSF, 1 in
    /// DSDIFF and WSD.
    pub block: u64,
    /// The first sample is a byte's least significant bit (DSF).
    pub lsb_first: bool,
}

impl DsdLayout {
    /// The file is shorter than its header says.
    pub fn truncated(&self) -> bool {
        self.samples_present < self.samples
    }
    /// "DSD64", "DSD128", ...: the rate as a multiple of 44.1 kHz (or 48 kHz).
    pub fn rate_name(&self) -> String {
        let base = if self.rate.is_multiple_of(44100) { 44100 } else { 48000 };
        format!("DSD{}", self.rate / base)
    }
}

/// True if `head` starts a DSF, DSDIFF or WSD file.
pub fn container_of(head: &[u8]) -> Option<DsdContainer> {
    if head.len() >= 4 && &head[0..4] == b"DSD " && head.get(28..32) == Some(b"fmt ") {
        return Some(DsdContainer::Dsf);
    }
    if head.len() >= 16 && &head[0..4] == b"FRM8" && &head[12..16] == b"DSD " {
        return Some(DsdContainer::Dff);
    }
    if head.len() >= 4 && &head[0..4] == b"1bit" {
        return Some(DsdContainer::Wsd);
    }
    None
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}
fn be64(b: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(b[at..at + 8].try_into().unwrap())
}

/// Read the header of a DSD file.
pub fn parse_layout(path: &Path) -> Result<DsdLayout> {
    let mut f = File::open(path).at(path)?;
    let file_size = f.metadata().at(path)?.len();
    let mut head = vec![0u8; 2048.min(file_size as usize)];
    f.read_exact(&mut head).map_err(|_| Error::Unsupported(path.into()))?;
    let l = match container_of(&head).ok_or_else(|| Error::Unsupported(path.into()))? {
        DsdContainer::Dsf => parse_dsf(path, &head, file_size)?,
        DsdContainer::Dff => parse_dff(path, &mut f, file_size)?,
        DsdContainer::Wsd => parse_wsd(path, &head, file_size)?,
    };
    check(path, &l)?;
    Ok(l)
}

fn check(path: &Path, l: &DsdLayout) -> Result<()> {
    if l.channels == 0 || l.channels > 64 {
        return Err(Error::format(path, format!("DSD: unsupported channel count {}", l.channels)));
    }
    let family = l.rate.is_multiple_of(64 * 44100) || l.rate.is_multiple_of(64 * 48000);
    if !family || l.rate == 0 || l.rate > 64 * 48000 * 16 {
        return Err(Error::format(path, format!("DSD: unsupported sample rate {} Hz", l.rate)));
    }
    Ok(())
}

fn parse_dsf(path: &Path, h: &[u8], file_size: u64) -> Result<DsdLayout> {
    let bad = |m: &str| Error::format(path, format!("DSF: {m}"));
    if h.len() < 92 {
        return Err(bad("the header is cut short"));
    }
    let fmt_size = le64(h, 32);
    if fmt_size < 52 || 28 + fmt_size + 12 > h.len() as u64 {
        return Err(bad("the fmt chunk is damaged"));
    }
    let format_id = le32(h, 44);
    let channels = le32(h, 52);
    let rate = le32(h, 56);
    let bits = le32(h, 60);
    let samples = le64(h, 64);
    let block = le32(h, 72) as u64;
    if format_id != 0 {
        return Err(bad("only uncompressed DSD is supported"));
    }
    if bits != 1 && bits != 8 {
        return Err(bad(&format!("unsupported bits per sample {bits}")));
    }
    if block == 0 || block > 1 << 20 {
        return Err(bad("unsupported block size"));
    }
    let data = 28 + fmt_size as usize;
    if &h[data..data + 4] != b"data" {
        return Err(bad("no data chunk after the fmt chunk"));
    }
    let data_offset = data as u64 + 12;
    let data_len = le64(h, data + 4).saturating_sub(12).min(file_size.saturating_sub(data_offset));
    let channels16 = u16::try_from(channels).map_err(|_| bad("unsupported channel count"))?;
    let present = present_samples(data_len, channels16, block);
    Ok(DsdLayout {
        container: DsdContainer::Dsf,
        channels: channels16,
        rate,
        data_offset,
        samples,
        samples_present: present.min(samples),
        block,
        lsb_first: bits == 1,
    })
}

/// Bits per channel in `bytes` of audio laid out in blocks of `block`.
fn present_samples(bytes: u64, channels: u16, block: u64) -> u64 {
    if channels == 0 {
        return 0;
    }
    let ch = channels as u64;
    let group = block * ch;
    let whole = bytes / group * block;
    let rem = bytes % group;
    // A partial group holds whole blocks for the first channels only: count
    // what every channel has.
    let rest = if block == 1 { rem / ch } else { rem.saturating_sub((ch - 1) * block).min(block) };
    (whole + rest) * 8
}

fn parse_dff(path: &Path, f: &mut File, file_size: u64) -> Result<DsdLayout> {
    let bad = |m: &str| Error::format(path, format!("DSDIFF: {m}"));
    let mut r = BufReader::new(f);
    let mut pos = 16u64;
    let mut rate = None;
    let mut channels = None;
    let mut data = None;
    // `checked_add`: a damaged chunk size can push `pos` to u64::MAX.
    while pos.checked_add(12).is_some_and(|end| end <= file_size) {
        r.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 12];
        if r.read_exact(&mut ch).is_err() {
            break;
        }
        let size = be64(&ch, 4);
        let body = pos + 12;
        match &ch[0..4] {
            b"PROP" => {
                if !(4..=1 << 20).contains(&size) {
                    return Err(bad("the PROP chunk is damaged"));
                }
                let mut b = vec![0u8; size as usize];
                r.read_exact(&mut b).map_err(|_| bad("the PROP chunk is cut short"))?;
                if &b[0..4] != b"SND " {
                    return Err(bad("the PROP chunk isn't a sound property chunk"));
                }
                let mut at = 4usize;
                while at + 12 <= b.len() {
                    let id = &b[at..at + 4];
                    let n = be64(&b, at + 4) as usize;
                    let body =
                        b.get(at + 12..(at + 12).saturating_add(n)).ok_or_else(|| bad("a property is cut short"))?;
                    match id {
                        b"FS  " if n >= 4 => rate = Some(be32(body, 0)),
                        b"CHNL" if n >= 2 => channels = Some(u16::from_be_bytes([body[0], body[1]])),
                        b"CMPR" if n >= 4 && &body[0..4] != b"DSD " => {
                            return Err(bad(&format!(
                                "'{}' compression (DST) is not supported; only plain DSD",
                                String::from_utf8_lossy(&body[0..4]).trim()
                            )));
                        }
                        _ => {}
                    }
                    at += 12 + n + (n & 1);
                }
            }
            b"DSD " => data = Some((body, size)),
            b"DST " => return Err(bad("DST-compressed audio is not supported; only plain DSD")),
            _ => {}
        }
        pos = body.saturating_add(size).saturating_add(size & 1);
    }
    let rate = rate.ok_or_else(|| bad("no sample rate (FS) property"))?;
    let channels = channels.ok_or_else(|| bad("no channels (CHNL) property"))?;
    let (data_offset, declared) = data.ok_or_else(|| bad("no DSD audio chunk"))?;
    let present = declared.min(file_size.saturating_sub(data_offset));
    let per = |bytes: u64| if channels == 0 { 0 } else { (bytes / channels as u64).saturating_mul(8) };
    Ok(DsdLayout {
        container: DsdContainer::Dff,
        channels,
        rate,
        data_offset,
        samples: per(declared),
        samples_present: per(present),
        block: 1,
        lsb_first: false,
    })
}

fn parse_wsd(path: &Path, h: &[u8], file_size: u64) -> Result<DsdLayout> {
    let bad = |m: &str| Error::format(path, format!("WSD: {m}"));
    if h.len() < 2048 {
        return Err(bad("the header is cut short"));
    }
    // The specification puts the audio at byte 2048 and stores the
    // header big-endian; some writers are said to store the rate
    // little-endian, so a rate that isn't a DSD rate is tried the other way.
    let data_offset = match be32(h, 24) as u64 {
        0 => 2048,
        o if o >= 128 && o <= file_size => o,
        _ => return Err(bad("the audio's position is damaged")),
    };
    let mut rate = be32(h, 36);
    if !rate.is_multiple_of(64 * 44100) && !rate.is_multiple_of(64 * 48000) {
        rate = le32(h, 36);
    }
    let channels = (h[44] & 0x0f) as u16;
    let bytes = file_size.saturating_sub(data_offset);
    let samples = if channels == 0 { 0 } else { (bytes / channels as u64).saturating_mul(8) };
    Ok(DsdLayout {
        container: DsdContainer::Wsd,
        channels,
        rate,
        data_offset,
        samples,
        samples_present: samples,
        block: 1,
        lsb_first: false,
    })
}

// ---------------------------------------------------------------- conversion

/// How DSD is converted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DsdOptions {
    /// The PCM rate: 88200 or 176400 (96000 or 192000 for the 48 kHz
    /// family; either spelling is taken for either family). `None`: 88.2 kHz
    /// for DSD64 and 176.4 kHz for DSD128 and up.
    pub rate: Option<u32>,
}

/// The PCM rate DSD at `dsd_rate` becomes.
pub fn output_rate(dsd_rate: u32, opts: &DsdOptions) -> std::result::Result<u32, String> {
    let base = if dsd_rate.is_multiple_of(44100) { 44100 } else { 48000 };
    let multiple = dsd_rate / (64 * base);
    let factor = match opts.rate {
        None if multiple <= 1 => 2,
        None => 4,
        Some(88200 | 96000) => 2,
        Some(176400 | 192000) => 4,
        Some(r) => return Err(format!("DSD converts to 88.2 or 176.4 kHz (96 or 192 for 48 kHz DSD), not {r} Hz")),
    };
    let out = base * factor;
    if !dsd_rate.is_multiple_of(8 * out) {
        return Err(format!("DSD at {dsd_rate} Hz can't be converted to {out} Hz"));
    }
    Ok(out)
}

const STOPBAND_DB: f64 = 110.0;

/// Modified Bessel function of the first kind, order 0.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..64 {
        term *= half / k as f64;
        let t2 = term * term;
        sum += t2;
        if t2 < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// Taps a Kaiser-window low-pass needs for `transition` (a fraction of the
/// sample rate) at [`STOPBAND_DB`] (Kaiser's estimate).
fn taps_for(transition: f64) -> usize {
    ((STOPBAND_DB - 8.0) / (2.285 * 2.0 * std::f64::consts::PI * transition)).ceil() as usize + 1
}

/// A linear-phase low-pass of `taps` taps with its -6 dB point at `cutoff`
/// (a fraction of the sample rate), Kaiser-windowed, with unity gain at DC.
/// Kept as f32, as the resampler's are: the rounding hides any last-digit
/// difference between platforms' `sin`.
fn lowpass(taps: usize, cutoff: f64) -> Vec<f32> {
    let beta = 0.1102 * (STOPBAND_DB - 8.7);
    let mid = (taps - 1) as f64 / 2.0;
    let norm = bessel_i0(beta);
    let h: Vec<f64> = (0..taps)
        .map(|i| {
            let t = i as f64 - mid;
            let x = 2.0 * cutoff * t;
            let sinc =
                if x.abs() < 1e-12 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
            let r = if mid == 0.0 { 0.0 } else { t / mid };
            let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / norm;
            2.0 * cutoff * sinc * w
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter().map(|v| (v / sum) as f32).collect()
}

/// The two filters for one DSD rate and output rate, shared by every channel.
#[derive(Debug)]
struct Design {
    /// Stage 1, as tables: `tables[j][byte]` is what the byte `j` bytes
    /// back adds to the output.
    tables: Vec<[f64; 256]>,
    /// Stage 2's taps.
    g: Vec<f64>,
    /// Stage 2 keeps one sample in `r`.
    r: u64,
    /// Stage 1 samples of delay through both stages, a multiple of `r`.
    delay: u64,
}

impl Design {
    fn new(dsd_rate: u32, out_rate: u32) -> Design {
        let fs = dsd_rate as f64;
        let fs2 = fs / 8.0;
        let out = out_rate as f64;
        let pass = 0.34 * out;
        // Stage 1: nothing that would fold into the pass band at fs/8.
        let stop1 = fs2 - pass;
        let n1 = taps_for((stop1 - pass) / fs);
        // 16k + 1 taps, after 7 zero taps, fill 2k + 1 bytes exactly. Then
        // an output made at a byte's last sample is centred 8k samples
        // back, on the first sample of a byte: a whole number (k) of stage 1
        // samples, so the delay can be taken out exactly.
        let k = n1.saturating_sub(1).div_ceil(16).max(1);
        let t = 2 * k + 1;
        let h = lowpass(16 * k + 1, (pass + stop1) / 2.0 / fs);
        let tap = |m: usize| if m < 7 { 0.0 } else { h[m - 7] as f64 };
        let mut tables = vec![[0f64; 256]; t];
        for (j, table) in tables.iter_mut().enumerate() {
            for (byte, v) in table.iter_mut().enumerate() {
                // Bit k (the most significant first) is the k-th sample of
                // the byte; output time is the byte's last sample.
                *v = (0..8)
                    .map(|b| {
                        let s = if byte >> (7 - b) & 1 == 1 { 1.0 } else { -1.0 };
                        tap(8 * j + 7 - b) * s
                    })
                    .sum();
            }
        }
        // Stage 2: down to the output rate.
        let r = (dsd_rate / 8 / out_rate) as u64;
        let stop2 = out - pass;
        let mut n2 = taps_for((stop2 - pass) / fs2) | 1;
        // Make the whole delay a whole number of output samples, so it can
        // be taken out exactly.
        while !(k as u64 + (n2 as u64 - 1) / 2).is_multiple_of(r) {
            n2 += 2;
        }
        let g = lowpass(n2, out / 2.0 / fs2).into_iter().map(f64::from).collect();
        let delay = k as u64 + (n2 as u64 - 1) / 2;
        Design { tables, g, r, delay }
    }
}

/// One channel's filters and history.
struct Channel {
    /// The last bytes in, newest at `bytes[pos]`.
    bytes: Vec<u8>,
    pos: usize,
    /// Bytes seen so far (before the first, history counts as silence).
    seen: u64,
    /// Stage 1 output history, newest at `hist[hpos]`.
    hist: Vec<f64>,
    hpos: usize,
    /// Stage 1 samples produced.
    s: u64,
}

impl Channel {
    fn new(d: &Design) -> Channel {
        Channel { bytes: vec![0; d.tables.len()], pos: 0, seen: 0, hist: vec![0.0; d.g.len()], hpos: 0, s: 0 }
    }

    /// Stage 1 for one byte.
    fn stage1(&mut self, d: &Design, byte: u8) -> f64 {
        let t = self.bytes.len();
        self.pos = (self.pos + 1) % t;
        self.bytes[self.pos] = byte;
        self.seen += 1;
        let n = (self.seen as usize).min(t);
        let mut acc = 0.0;
        for (j, table) in d.tables.iter().enumerate().take(n) {
            acc += table[self.bytes[(self.pos + t - j) % t] as usize];
        }
        acc
    }

    /// Stage 2 for one stage 1 sample: an output sample when one is due.
    fn stage2(&mut self, d: &Design, x: f64) -> Option<f64> {
        let n = self.hist.len();
        self.hpos = (self.hpos + 1) % n;
        self.hist[self.hpos] = x;
        let s = self.s;
        self.s += 1;
        if s < d.delay || !(s - d.delay).is_multiple_of(d.r) {
            return None;
        }
        // hist[hpos - i] is stage 1 sample s - i.
        let (newer, older) = self.hist.split_at(self.hpos + 1);
        let mut acc = 0.0;
        let mut i = 0;
        for v in newer.iter().rev() {
            acc += d.g[i] * v;
            i += 1;
        }
        for v in older.iter().rev() {
            acc += d.g[i] * v;
            i += 1;
        }
        Some(acc)
    }
}

/// Reads a DSD file as 24-bit PCM.
pub struct DsdReader {
    path: PathBuf,
    file: BufReader<File>,
    layout: DsdLayout,
    format: PcmFormat,
    design: Design,
    channels: Vec<Channel>,
    /// PCM frames this reader hands out in all.
    frames: u64,
    /// PCM frames made so far.
    made: u64,
    /// Bytes per channel still to read from the file.
    left: u64,
    /// The next block group, as read.
    group: Vec<u8>,
    /// Each channel's outputs not yet interleaved.
    outs: Vec<Vec<f64>>,
    /// PCM bytes made and not yet handed out.
    pending: Vec<u8>,
    pending_pos: usize,
    bitrev: [u8; 256],
}

/// The PCM a DSD file converts to, and how long it is, without converting.
pub fn pcm_shape(layout: &DsdLayout, opts: &DsdOptions) -> std::result::Result<(PcmFormat, u64), String> {
    let out = output_rate(layout.rate, opts)?;
    let per = (layout.rate / out) as u64;
    let format = PcmFormat::int(out, layout.channels, 24);
    Ok((format, layout.samples_present / per))
}

impl DsdReader {
    /// Open a DSD file to convert it.
    pub fn open(path: &Path, opts: &DsdOptions) -> Result<DsdReader> {
        let layout = parse_layout(path)?;
        let (format, frames) = pcm_shape(&layout, opts).map_err(|m| Error::format(path, m))?;
        let design = Design::new(layout.rate, format.sample_rate);
        let mut f = File::open(path).at(path)?;
        f.seek(SeekFrom::Start(layout.data_offset)).at(path)?;
        let channels = (0..layout.channels).map(|_| Channel::new(&design)).collect();
        let mut bitrev = [0u8; 256];
        for (i, b) in bitrev.iter_mut().enumerate() {
            *b = (i as u8).reverse_bits();
        }
        Ok(DsdReader {
            path: path.into(),
            file: BufReader::with_capacity(1 << 16, f),
            left: layout.samples_present.div_ceil(8),
            outs: vec![Vec::new(); layout.channels as usize],
            layout,
            format,
            design,
            channels,
            frames,
            made: 0,
            group: Vec::new(),
            pending: Vec::new(),
            pending_pos: 0,
            bitrev,
        })
    }

    /// What the header said.
    pub fn layout(&self) -> &DsdLayout {
        &self.layout
    }

    /// Convert the next stretch of the file into `self.pending`.
    fn fill(&mut self) -> Result<()> {
        let ch = self.layout.channels as usize;
        // Bytes per channel this time: a DSF block, or 4096 interleaved bytes.
        let per = if self.layout.block > 1 { self.layout.block } else { 4096 };
        let take = per.min(self.left);
        for o in &mut self.outs {
            o.clear();
        }
        if take > 0 {
            let group_len = if self.layout.block > 1 { per * ch as u64 } else { take * ch as u64 };
            // The last DSF group may be cut short in a damaged file: read
            // what is there.
            self.group.resize(group_len as usize, 0);
            let mut got = 0;
            while got < self.group.len() {
                let n = self.file.read(&mut self.group[got..]).at(&self.path)?;
                if n == 0 {
                    break;
                }
                got += n;
            }
            self.group[got..].fill(0x69); // DSD idle pattern for anything missing
            for c in 0..ch {
                for i in 0..take as usize {
                    let at = if self.layout.block > 1 { c * per as usize + i } else { i * ch + c };
                    let mut b = self.group[at];
                    if self.layout.lsb_first {
                        b = self.bitrev[b as usize];
                    }
                    let x = self.channels[c].stage1(&self.design, b);
                    if let Some(y) = self.channels[c].stage2(&self.design, x) {
                        self.outs[c].push(y);
                    }
                }
            }
            self.left -= take;
        } else {
            // The file is done: run silence through stage 2 until every
            // frame has come out.
            for c in 0..ch {
                for _ in 0..self.design.r * 64 {
                    if let Some(y) = self.channels[c].stage2(&self.design, 0.0) {
                        self.outs[c].push(y);
                    }
                }
            }
        }
        let n = self.outs[0].len().min((self.frames - self.made) as usize);
        self.pending.clear();
        self.pending_pos = 0;
        self.pending.reserve(n * ch * 3);
        for i in 0..n {
            for o in &self.outs {
                let v = (o[i] * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                self.pending.extend_from_slice(&v.to_le_bytes()[..3]);
            }
        }
        self.made += n as u64;
        Ok(())
    }
}

impl crate::audio::PcmRead for DsdReader {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        self.frames * self.format.block_align() as u64
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        while self.pending_pos == self.pending.len() {
            if self.made >= self.frames {
                return Ok(0);
            }
            self.fill()?;
        }
        let n = (self.pending.len() - self.pending_pos).min(buf.len());
        buf[..n].copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + n]);
        self.pending_pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_rates() {
        let d = DsdOptions::default();
        assert_eq!(output_rate(2_822_400, &d), Ok(88200));
        assert_eq!(output_rate(5_644_800, &d), Ok(176400));
        assert_eq!(output_rate(22_579_200, &d), Ok(176400));
        assert_eq!(output_rate(3_072_000, &d), Ok(96000));
        assert_eq!(output_rate(2_822_400, &DsdOptions { rate: Some(176400) }), Ok(176400));
        assert_eq!(output_rate(3_072_000, &DsdOptions { rate: Some(176400) }), Ok(192000));
        assert!(output_rate(2_822_400, &DsdOptions { rate: Some(44100) }).is_err());
    }

    #[test]
    fn designs_have_unity_gain_and_whole_delays() {
        for (dsd, out) in [(2_822_400, 88200), (2_822_400, 176400), (11_289_600, 88200), (6_144_000, 192000)] {
            let d = Design::new(dsd, out);
            assert_eq!(d.delay % d.r, 0);
            let dc: f64 = d.tables.iter().map(|t| t[255]).sum();
            assert!((dc - 1.0).abs() < 1e-6, "{dc}");
            let g: f64 = d.g.iter().sum();
            assert!((g - 1.0).abs() < 1e-6, "{g}");
        }
    }

    #[test]
    fn dsf_partial_groups_count_what_every_channel_has() {
        assert_eq!(present_samples(4096 * 2 * 3, 2, 4096), 4096 * 3 * 8);
        assert_eq!(present_samples(4096 * 2 * 3 + 5000, 2, 4096), (4096 * 3 + 904) * 8);
        assert_eq!(present_samples(10, 2, 1), 40);
    }
}
