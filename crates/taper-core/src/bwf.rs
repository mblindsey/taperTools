//! Recorder metadata: what a field recorder writes into a WAV file besides
//! the audio, and carrying it through to the files TaperTools writes.
//!
//! - **`bext`** (Broadcast WAV, EBU Tech 3285): a description, the recorder
//!   (originator), when the take started (origination date and time), the
//!   *time reference*, a UMID, loudness (version 2) and the coding history.
//!   The time reference is the take's start as a count of samples since
//!   midnight: that is the timecode video editors line audio up by.
//! - **`iXML`** (the iXML specification, used by Sound Devices, Zoom, Tascam
//!   and others): project, scene, take, tape, notes, track names and the
//!   timecode rate and drop-frame flag that turn the time reference into
//!   `hh:mm:ss:ff` timecode.
//! - **Markers**: the `cue ` chunk (positions) with the labels and region
//!   lengths of a `LIST`/`adtl` chunk, as recorders write when the mark
//!   button is pressed.
//!
//! [`RecorderMeta::read`] reads all of it from a WAV, RF64/BW64 or FLAC file
//! (FLAC keeps the WAV chunks the way `flac --keep-foreign-metadata` does:
//! as `riff` APPLICATION blocks). [`RecorderMeta::for_output`] works out
//! what a piece of the recording should carry (a split track's own time
//! reference and markers, a coding history line when the audio was
//! processed), and [`RecorderMeta::wav_chunks`] and
//! [`RecorderMeta::flac_blocks`] write it.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::{IoContext, Result};
use crate::format::PcmFormat;

/// Largest chunk body read (a FLAC APPLICATION block holds at most 16 MiB).
const MAX_CHUNK: u64 = (16 << 20) - 16;

/// Loudness values of a version 2 `bext` chunk (EBU R 128 measures).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BextLoudness {
    /// Integrated loudness, LUFS.
    pub value: Option<f64>,
    /// Loudness range, LU.
    pub range: Option<f64>,
    /// Maximum true peak, dBTP.
    pub max_true_peak: Option<f64>,
    /// Highest momentary loudness, LUFS.
    pub max_momentary: Option<f64>,
    /// Highest short-term loudness, LUFS.
    pub max_short_term: Option<f64>,
}

impl BextLoudness {
    fn is_empty(&self) -> bool {
        *self == BextLoudness::default()
    }
}

/// The `bext` chunk (EBU Tech 3285).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bext {
    /// Free text (up to 256 characters). Recorders often put settings here
    /// as `key=value` lines.
    pub description: String,
    /// Who or what made the file: usually the recorder's make and model.
    pub originator: String,
    /// The recorder's own reference for the file (often a serial number).
    pub originator_reference: String,
    /// `yyyy-mm-dd` the take started.
    pub origination_date: String,
    /// `hh:mm:ss` the take started.
    pub origination_time: String,
    /// The first sample's time as samples since midnight (the timecode).
    pub time_reference: u64,
    /// The chunk's version: 0, 1 (adds the UMID) or 2 (adds loudness).
    pub version: u16,
    /// SMPTE UMID (64 bytes, all zeros when unset).
    pub umid: Vec<u8>,
    /// Loudness (version 2).
    pub loudness: BextLoudness,
    /// What happened to the audio, one line per step (EBU R 98): `A=PCM,F=48000,W=24,M=stereo,T=...`.
    pub coding_history: String,
}

/// A marker the recorder placed (or a region, with a length).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    /// Position, frames from the start of the file's audio.
    pub frame: u64,
    /// Length in frames, for a region (0 for a point).
    pub length: u64,
    /// Label (`labl`), or empty.
    pub label: String,
    /// Note (`note`), or empty.
    pub note: String,
}

/// Timecode rate from iXML (`TIMECODE_RATE` and `TIMECODE_FLAG`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimecodeRate {
    /// Frames per second as a fraction, e.g. 30000/1001.
    pub num: u32,
    /// See `num`.
    pub den: u32,
    /// Drop-frame counting (29.97 and 59.94 only).
    pub drop: bool,
}

impl TimecodeRate {
    /// Parse iXML's `TIMECODE_RATE` ("30000/1001", "25/1", or "29.97") and
    /// `TIMECODE_FLAG` ("DF" or "NDF").
    pub fn parse(rate: &str, flag: Option<&str>) -> Option<TimecodeRate> {
        let rate = rate.trim();
        let (num, den) = match rate.split_once('/') {
            Some((n, d)) => (n.trim().parse::<u32>().ok()?, d.trim().parse::<u32>().ok()?),
            None => {
                let f: f64 = rate.parse().ok()?;
                // 23.976, 29.97 and 59.94 are the 1000/1001 rates.
                let whole = f.round();
                if (f - whole).abs() < 1e-6 {
                    (whole as u32, 1)
                } else {
                    ((f * 1.001).round() as u32 * 1000, 1001)
                }
            }
        };
        if num == 0 || den == 0 || num / den > 120 {
            return None;
        }
        let fps = Self::nominal_of(num, den);
        let drop = flag.is_some_and(|f| f.trim().eq_ignore_ascii_case("DF")) && den == 1001 && fps % 30 == 0;
        Some(TimecodeRate { num, den, drop })
    }

    fn nominal_of(num: u32, den: u32) -> u32 {
        (num + den / 2) / den
    }

    /// Whole frames per second as counted (30 for 29.97).
    pub fn nominal(&self) -> u32 {
        Self::nominal_of(self.num, self.den)
    }

    /// "29.97 fps drop-frame", "25 fps", "23.976 fps".
    pub fn label(&self) -> String {
        let fps = self.num as f64 / self.den as f64;
        let mut s = if self.den == 1 { format!("{}", self.num) } else { format!("{fps:.3}") };
        if s.contains('.') {
            s = s.trim_end_matches('0').to_string();
        }
        s += " fps";
        if self.drop {
            s += " drop-frame";
        } else if self.den == 1001 {
            s += " non-drop";
        }
        s
    }

    /// The timecode of a time given as samples since midnight at `sample_rate`:
    /// `hh:mm:ss:ff` (`hh:mm:ss;ff` drop-frame).
    pub fn timecode(&self, samples: u64, sample_rate: u32) -> String {
        let fps = self.nominal().max(1) as u64;
        // Frames elapsed, at the real rate (29.97 runs slower than the clock).
        let mut f = (samples as u128 * self.num as u128 / (sample_rate.max(1) as u128 * self.den as u128)) as u64;
        if self.drop {
            // Drop-frame skips frame numbers 0 and 1 (0-3 at 59.94) each
            // minute except every tenth (SMPTE 12M).
            let df = fps / 15;
            let per_min = fps * 60 - df;
            let per_10 = fps * 600 - 9 * df;
            let (d, m) = (f / per_10, f % per_10);
            f += 9 * df * d + if m > df { df * ((m - df) / per_min) } else { 0 };
        }
        let ff = f % fps;
        let s = f / fps;
        format!(
            "{:02}:{:02}:{:02}{}{:02}",
            (s / 3600) % 24,
            (s / 60) % 60,
            s % 60,
            if self.drop { ';' } else { ':' },
            ff
        )
    }
}

/// Clock time of `samples` since midnight: `hh:mm:ss.mmm`.
pub fn clock_time(samples: u64, sample_rate: u32) -> String {
    let rate = sample_rate.max(1) as u64;
    let ms = samples % rate * 1000 / rate;
    let s = samples / rate;
    format!("{:02}:{:02}:{:02}.{ms:03}", (s / 3600) % 24, (s / 60) % 60, s % 60)
}

/// Everything recorder-made in a WAV file besides the audio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecorderMeta {
    /// Sample rate of the audio this describes (the time reference and
    /// marker positions count samples at this rate).
    pub sample_rate: u32,
    /// The `bext` chunk.
    pub bext: Option<Bext>,
    /// The `iXML` chunk's text.
    pub ixml: Option<String>,
    /// Markers and regions, in order.
    pub markers: Vec<Marker>,
    /// Other chunks (`LIST`/`INFO`, `axml`, `_PMX`, ...), kept as they are
    /// on copies of the whole file and left off anything else.
    pub other: Vec<([u8; 4], Vec<u8>)>,
}

/// Which outputs carry recorder metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepMeta {
    /// None: plain files.
    Drop,
    /// FLAC only. WAV stays the canonical 44-byte header that shntool, CD
    /// burners and trading expect.
    #[default]
    Flac,
    /// FLAC and WAV (Broadcast WAV).
    All,
}

impl KeepMeta {
    /// Whether output in `format` carries the metadata.
    pub fn applies(self, format: crate::format::OutputFormat) -> bool {
        use crate::format::OutputFormat;
        match self {
            KeepMeta::Drop => false,
            KeepMeta::Flac => format == OutputFormat::Flac,
            KeepMeta::All => matches!(format, OutputFormat::Flac | OutputFormat::Wav),
        }
    }
}

impl std::str::FromStr for KeepMeta {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "drop" | "none" | "no" => Ok(KeepMeta::Drop),
            "flac" => Ok(KeepMeta::Flac),
            "all" | "wav" | "yes" => Ok(KeepMeta::All),
            _ => Err(format!("{s:?}: use drop, flac or all")),
        }
    }
}

/// What a file written from (part of) a recording is, relative to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Where the output starts in the recording, in output frames (negative
    /// when silence was added before it).
    pub start: i64,
    /// Output length in frames.
    pub frames: u64,
    /// The output's audio format.
    pub format: PcmFormat,
    /// The samples are the recording's own, unchanged (cut only).
    pub same_audio: bool,
    /// The channels are the recording's own, in order.
    pub same_channels: bool,
}

impl Segment {
    /// The whole recording, unchanged, in `format`.
    pub fn whole(format: PcmFormat, frames: u64) -> Segment {
        Segment { start: 0, frames, format, same_audio: true, same_channels: true }
    }
}

fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}

/// A NUL-padded text field: up to the first NUL, trimmed.
fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

fn put_text(v: &mut Vec<u8>, s: &str, len: usize) {
    let mut b: Vec<u8> =
        s.bytes().filter(|c| c.is_ascii() && (!c.is_ascii_control() || *c == b'\r' || *c == b'\n')).collect();
    b.truncate(len);
    b.resize(len, 0);
    v.extend_from_slice(&b);
}

/// A loudness field: hundredths, 0x7FFF meaning "not set".
fn loud(b: &[u8]) -> Option<f64> {
    let v = i16::from_le_bytes([b[0], b[1]]);
    (v != 0x7FFF).then_some(v as f64 / 100.0)
}

fn put_loud(v: &mut Vec<u8>, x: Option<f64>) {
    let n = match x {
        Some(x) if x.is_finite() => (x * 100.0).round().clamp(-32768.0, 32766.0) as i16,
        _ => 0x7FFF,
    };
    v.extend_from_slice(&n.to_le_bytes());
}

/// Size of the fixed part of a `bext` chunk.
const BEXT_FIXED: usize = 602;

impl Bext {
    /// Parse a `bext` chunk body.
    pub fn parse(b: &[u8]) -> Option<Bext> {
        if b.len() < BEXT_FIXED - 254 {
            return None;
        }
        // Some writers cut the reserved area short; read what is there.
        let mut full = b.to_vec();
        if full.len() < BEXT_FIXED {
            full.resize(BEXT_FIXED, 0);
        }
        let b = &full[..];
        let version = u16le(&b[346..348]);
        let loudness = if version >= 2 {
            BextLoudness {
                value: loud(&b[412..414]),
                range: loud(&b[414..416]),
                max_true_peak: loud(&b[416..418]),
                max_momentary: loud(&b[418..420]),
                max_short_term: loud(&b[420..422]),
            }
        } else {
            BextLoudness::default()
        };
        Some(Bext {
            description: text(&b[0..256]),
            originator: text(&b[256..288]),
            originator_reference: text(&b[288..320]),
            origination_date: text(&b[320..330]),
            origination_time: text(&b[330..338]),
            time_reference: u64::from_le_bytes(b[338..346].try_into().unwrap()),
            version,
            umid: if version >= 1 { b[348..412].to_vec() } else { vec![0; 64] },
            loudness,
            coding_history: text(&b[BEXT_FIXED..]).replace("\r\n", "\n").trim_end().replace('\n', "\r\n"),
        })
    }

    /// The chunk body.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(BEXT_FIXED + self.coding_history.len() + 2);
        put_text(&mut b, &self.description, 256);
        put_text(&mut b, &self.originator, 32);
        put_text(&mut b, &self.originator_reference, 32);
        put_text(&mut b, &self.origination_date, 10);
        put_text(&mut b, &self.origination_time, 8);
        b.extend_from_slice(&self.time_reference.to_le_bytes());
        let version = if !self.loudness.is_empty() { 2 } else { self.version.clamp(1, 2) };
        b.extend_from_slice(&version.to_le_bytes());
        let mut umid = self.umid.clone();
        umid.resize(64, 0);
        b.extend_from_slice(&umid);
        if version >= 2 {
            let l = &self.loudness;
            for x in [l.value, l.range, l.max_true_peak, l.max_momentary, l.max_short_term] {
                put_loud(&mut b, x);
            }
        } else {
            b.extend_from_slice(&[0; 10]);
        }
        b.extend_from_slice(&[0; 180]);
        let mut h = self.coding_history.trim_end().to_string();
        if !h.is_empty() {
            h += "\r\n";
        }
        put_text(&mut b, &h, h.len());
        b
    }

    /// The UMID is set (not all zeros).
    pub fn has_umid(&self) -> bool {
        self.umid.iter().any(|&b| b != 0)
    }
}

/// The text of the first `<tag>…</tag>` in an iXML document.
pub fn ixml_value(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let i = xml.find(&open)? + open.len();
    let j = xml[i..].find(&close)? + i;
    let v = xml_unescape(xml[i..j].trim());
    (!v.is_empty()).then_some(v)
}

/// Replace the text of every `<tag>…</tag>` (leaving a missing one missing).
///
/// Built in one pass: replacing in place moved the rest of the text each
/// time, which a file with many such elements made take minutes.
fn ixml_set(xml: &mut String, tag: &str, value: &str) {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml.as_str();
    while let Some(i) = rest.find(&open).map(|i| i + open.len()) {
        let Some(j) = rest[i..].find(&close).map(|j| j + i) else { break };
        out.push_str(&rest[..i]);
        out.push_str(value);
        rest = &rest[j..];
    }
    out.push_str(rest);
    *xml = out;
}

/// Remove every `<tag>…</tag>` element (in one pass, as [`ixml_set`]).
fn ixml_remove(xml: &mut String, tag: &str) {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml.as_str();
    while let Some(i) = rest.find(&open) {
        let Some(j) = rest[i..].find(&close).map(|j| j + i + close.len()) else { break };
        let j = if rest[j..].starts_with('\n') { j + 1 } else { j };
        out.push_str(&rest[..i]);
        rest = &rest[j..];
    }
    out.push_str(rest);
    *xml = out;
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Track names from an iXML document's `TRACK_LIST`, by 0-based channel.
pub fn ixml_track_names(xml: &str) -> Vec<(usize, String)> {
    let mut names = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<TRACK>") {
        let after = &rest[start + 7..];
        let end = after.find("</TRACK>").unwrap_or(after.len());
        let block = &after[..end];
        let idx = ixml_value(block, "CHANNEL_INDEX")
            .or_else(|| ixml_value(block, "INTERLEAVE_INDEX"))
            .and_then(|v| v.parse::<usize>().ok());
        if let (Some(i), Some(n)) = (idx, ixml_value(block, "NAME")) {
            if i > 0 {
                names.push((i - 1, n));
            }
        }
        rest = &after[end..];
    }
    names
}

/// Rescale a count of samples from one rate to another (rounded).
fn rescale(samples: u64, from: u32, to: u32) -> u64 {
    if from == to || from == 0 {
        samples
    } else {
        ((samples as u128 * to as u128 + from as u128 / 2) / from as u128) as u64
    }
}

/// Parse a `cue ` chunk: (id, sample offset) per point.
fn parse_cue(b: &[u8]) -> Vec<(u32, u64)> {
    if b.len() < 4 {
        return Vec::new();
    }
    let n = u32le(b) as usize;
    b[4..].chunks_exact(24).take(n).map(|p| (u32le(&p[0..4]), u32le(&p[20..24]) as u64)).collect()
}

/// Labels, notes and region lengths from a `LIST`/`adtl` chunk, by cue id.
/// `labeled` holds the cue ids in `labels` so far.
fn parse_adtl(
    b: &[u8],
    labels: &mut Vec<(u32, String)>,
    labeled: &mut HashSet<u32>,
    notes: &mut Vec<(u32, String)>,
    lengths: &mut Vec<(u32, u64)>,
) {
    let mut p = 4;
    while p + 8 <= b.len() {
        let id = &b[p..p + 4];
        let size = u32le(&b[p + 4..p + 8]) as usize;
        let body = &b[p + 8..(p + 8 + size).min(b.len())];
        if body.len() >= 4 {
            let cue = u32le(body);
            match id {
                b"labl" => {
                    labeled.insert(cue);
                    labels.push((cue, text(&body[4..])));
                }
                b"note" => notes.push((cue, text(&body[4..]))),
                b"ltxt" if body.len() >= 8 => {
                    lengths.push((cue, u32le(&body[4..8]) as u64));
                    // A region's own text, when it has no label.
                    if body.len() > 20 {
                        let t = text(&body[20..]);
                        if !t.is_empty() && labeled.insert(cue) {
                            labels.push((cue, t));
                        }
                    }
                }
                _ => {}
            }
        }
        p += 8 + size + (size & 1);
    }
}

fn chunk(v: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    v.extend_from_slice(id);
    v.extend_from_slice(&(body.len() as u32).to_le_bytes());
    v.extend_from_slice(body);
    if body.len() % 2 == 1 {
        v.push(0);
    }
}

/// Chunks read from a file, in order, with the sample rate from `fmt `.
struct RawChunks {
    rate: u32,
    chunks: Vec<([u8; 4], Vec<u8>)>,
}

/// Walk a WAV/RF64 file's chunks, reading every body except the audio.
fn wav_chunks(path: &Path) -> Result<Option<RawChunks>> {
    let mut f = BufReader::new(File::open(path).at(path)?);
    let len = f.get_ref().metadata().at(path)?.len();
    let mut head = [0u8; 12];
    if f.read_exact(&mut head).is_err() {
        return Ok(None);
    }
    let mut pos = 12u64;
    if &head[0..3] == b"ID3" {
        let Some(skip) = crate::wav::id3v2_len(&head) else { return Ok(None) };
        f.seek(SeekFrom::Start(skip)).at(path)?;
        if f.read_exact(&mut head).is_err() {
            return Ok(None);
        }
        pos = skip + 12;
    }
    if !matches!(&head[0..4], b"RIFF" | b"RF64" | b"BW64") || &head[8..12] != b"WAVE" {
        return Ok(None);
    }
    let mut out = RawChunks { rate: 0, chunks: Vec::new() };
    let mut data64 = None;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let id: [u8; 4] = ch[0..4].try_into().unwrap();
        if !id.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
            break;
        }
        let mut size = u32le(&ch[4..8]) as u64;
        match &id {
            b"data" => {
                if size == 0xFFFF_FFFF {
                    size = data64.unwrap_or(len.saturating_sub(pos + 8));
                }
            }
            _ if size <= MAX_CHUNK && pos + 8 + size <= len => {
                let mut b = vec![0u8; size as usize];
                f.read_exact(&mut b).at(path)?;
                if &id == b"ds64" && b.len() >= 16 {
                    data64 = Some(u64::from_le_bytes(b[8..16].try_into().unwrap()));
                }
                if &id == b"fmt " && b.len() >= 8 {
                    out.rate = u32le(&b[4..8]);
                }
                out.chunks.push((id, b));
            }
            _ => {}
        }
        pos = pos.saturating_add(8).saturating_add(size).saturating_add(size & 1);
    }
    Ok(Some(out))
}

/// The `riff` APPLICATION blocks of a FLAC file (one chunk each), as
/// `flac --keep-foreign-metadata` stores them, with the sample rate.
fn flac_chunks(path: &Path) -> Result<Option<RawChunks>> {
    let mut f = BufReader::new(File::open(path).at(path)?);
    let mut head = [0u8; 10];
    if f.read_exact(&mut head).is_err() {
        return Ok(None);
    }
    let start = crate::wav::id3v2_len(&head).unwrap_or(0);
    f.seek(SeekFrom::Start(start)).at(path)?;
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() || &magic != b"fLaC" {
        return Ok(None);
    }
    let mut out = RawChunks { rate: 0, chunks: Vec::new() };
    loop {
        let mut h = [0u8; 4];
        if f.read_exact(&mut h).is_err() {
            break;
        }
        let last = h[0] & 0x80 != 0;
        let ty = h[0] & 0x7F;
        let size = u32::from_be_bytes([0, h[1], h[2], h[3]]) as usize;
        let mut b = vec![0u8; size];
        if f.read_exact(&mut b).is_err() {
            break;
        }
        if ty == 0 && b.len() >= 13 {
            out.rate = (u32::from_be_bytes([0, b[10], b[11], b[12]])) >> 4;
        }
        if ty == 2 && b.len() >= 12 && &b[0..4] == b"riff" {
            let c = &b[4..];
            let id: [u8; 4] = c[0..4].try_into().unwrap();
            if !matches!(&id, b"RIFF" | b"RF64") {
                let body = c[8..].to_vec();
                let n = (u32le(&c[4..8]) as usize).min(body.len());
                out.chunks.push((id, body[..n].to_vec()));
            }
        }
        if last {
            break;
        }
    }
    Ok(Some(out))
}

/// Chunks that describe the audio's layout or are filler, never carried.
fn layout_chunk(id: &[u8; 4]) -> bool {
    matches!(id, b"fmt " | b"data" | b"ds64" | b"JUNK" | b"junk" | b"PAD " | b"FLLR" | b"fact" | b"levl" | b"cue ")
}

impl RecorderMeta {
    /// Read a WAV (RIFF, RF64 or BW64) or FLAC file's recorder metadata.
    /// `None` when there is none (or the file is another format).
    pub fn read(path: &Path) -> Result<Option<RecorderMeta>> {
        let raw = match wav_chunks(path)? {
            Some(r) => r,
            None => match flac_chunks(path)? {
                Some(r) => r,
                None => return Ok(None),
            },
        };
        let mut m = RecorderMeta { sample_rate: raw.rate, ..Default::default() };
        let (mut cues, mut labels, mut notes, mut lengths) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut labeled = HashSet::new();
        for (id, body) in raw.chunks {
            match &id {
                b"bext" => m.bext = Bext::parse(&body),
                b"iXML" => {
                    let x = String::from_utf8_lossy(&body).trim_end_matches('\0').trim().to_string();
                    m.ixml = (!x.is_empty()).then_some(x);
                }
                b"cue " => cues = parse_cue(&body),
                b"LIST" if body.starts_with(b"adtl") => {
                    parse_adtl(&body, &mut labels, &mut labeled, &mut notes, &mut lengths)
                }
                _ if layout_chunk(&id) => {}
                _ => m.other.push((id, body)),
            }
        }
        // Each id's first label, note and length, looked up by id: searching
        // the lists for every cue point made a crafted file take minutes.
        fn first_by_id<T>(v: Vec<(u32, T)>) -> HashMap<u32, T> {
            let mut m = HashMap::with_capacity(v.len());
            for (id, x) in v {
                m.entry(id).or_insert(x);
            }
            m
        }
        let (labels, notes, lengths) = (first_by_id(labels), first_by_id(notes), first_by_id(lengths));
        m.markers = cues
            .into_iter()
            .map(|(id, frame)| Marker {
                frame,
                length: lengths.get(&id).copied().unwrap_or(0),
                label: labels.get(&id).cloned().unwrap_or_default(),
                note: notes.get(&id).cloned().unwrap_or_default(),
            })
            .collect();
        m.markers.sort_by_key(|k| k.frame);
        Ok((!m.is_empty()).then_some(m))
    }

    /// The metadata of files played end to end (a recorder's file set): the
    /// first file's, with every file's markers placed on the whole.
    pub fn read_joined(files: &[PathBuf]) -> Result<Option<RecorderMeta>> {
        let Some(first) = files.first() else { return Ok(None) };
        let mut meta = RecorderMeta::read(first)?;
        if files.len() > 1 {
            let starts = crate::layout::part_starts(files)?;
            for (f, at) in files[1..].iter().zip(starts) {
                if let Some(m) = RecorderMeta::read(f)? {
                    let meta =
                        meta.get_or_insert_with(|| RecorderMeta { sample_rate: m.sample_rate, ..Default::default() });
                    let at = rescale(at, m.sample_rate, meta.sample_rate);
                    meta.markers.extend(m.markers.into_iter().map(|k| Marker { frame: k.frame + at, ..k }));
                }
            }
            // Other chunks belong to the first file only.
            if let Some(m) = &mut meta {
                m.other.clear();
            }
        }
        Ok(meta)
    }

    /// Nothing worth carrying.
    pub fn is_empty(&self) -> bool {
        self.bext.is_none() && self.ixml.is_none() && self.markers.is_empty() && self.other.is_empty()
    }

    /// The time reference (samples since midnight), from `bext` or iXML.
    pub fn time_reference(&self) -> Option<u64> {
        if let Some(b) = &self.bext {
            return Some(b.time_reference);
        }
        let x = self.ixml.as_deref()?;
        let hi = |t: &str| ixml_value(x, t).and_then(|v| v.parse::<u64>().ok());
        match (hi("TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI"), hi("TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO")) {
            (Some(h), Some(l)) => Some(h << 32 | l),
            _ => None,
        }
    }

    /// The timecode rate from iXML, when the recorder wrote one.
    pub fn timecode_rate(&self) -> Option<TimecodeRate> {
        let x = self.ixml.as_deref()?;
        TimecodeRate::parse(&ixml_value(x, "TIMECODE_RATE")?, ixml_value(x, "TIMECODE_FLAG").as_deref())
    }

    /// The start time as timecode (`hh:mm:ss:ff`) when the rate is known,
    /// otherwise as a clock time (`hh:mm:ss.mmm`).
    pub fn start_timecode(&self) -> Option<String> {
        let tr = self.time_reference()?;
        Some(match self.timecode_rate() {
            Some(r) => r.timecode(tr, self.sample_rate),
            None => clock_time(tr, self.sample_rate),
        })
    }

    /// A value from the iXML document.
    pub fn ixml(&self, tag: &str) -> Option<String> {
        self.ixml.as_deref().and_then(|x| ixml_value(x, tag))
    }

    /// The date the take started, `yyyy-mm-dd`, from `bext` or iXML.
    pub fn date(&self) -> Option<String> {
        let d = self
            .bext
            .as_ref()
            .map(|b| b.origination_date.clone())
            .filter(|d| !d.is_empty())
            .or_else(|| self.ixml("BWF_ORIGINATION_DATE"))?;
        // EBU allows any of - _ : space . between the fields.
        let digits: Vec<&str> = d.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).collect();
        match digits.as_slice() {
            [y, m, dd] if y.len() == 4 => Some(format!("{y}-{m:0>2}-{dd:0>2}")),
            _ => None,
        }
    }

    /// The recorder, as it names itself.
    pub fn recorder(&self) -> Option<String> {
        self.bext.as_ref().map(|b| b.originator.clone()).filter(|s| !s.is_empty())
    }

    /// Label → value rows for showing, in a sensible order. Only what is set.
    pub fn describe(&self) -> Vec<(&'static str, String)> {
        let mut rows = Vec::new();
        let mut add = |k: &'static str, v: Option<String>| {
            if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
                rows.push((k, v));
            }
        };
        add("Recorder", self.recorder());
        if let Some(b) = &self.bext {
            add("Recorder reference", Some(b.originator_reference.clone()));
            add("Started", Some(format!("{} {}", b.origination_date, b.origination_time).trim().to_string()));
        }
        if let Some(tr) = self.time_reference() {
            let tc = match self.timecode_rate() {
                Some(r) => format!("{} ({})", r.timecode(tr, self.sample_rate), r.label()),
                None => format!("{} (time of day)", clock_time(tr, self.sample_rate)),
            };
            add("Timecode", Some(tc));
            add("Time reference", Some(format!("{tr} samples since midnight")));
        }
        for (k, t) in [("Project", "PROJECT"), ("Scene", "SCENE"), ("Take", "TAKE"), ("Tape", "TAPE"), ("Note", "NOTE")]
        {
            add(k, self.ixml(t));
        }
        if let Some(x) = &self.ixml {
            let names = ixml_track_names(x);
            if !names.is_empty() {
                add("Tracks", Some(names.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")));
            }
        }
        if let Some(b) = &self.bext {
            add("Description", Some(b.description.replace("\r\n", "  ").replace('\n', "  ")));
            let l = &b.loudness;
            if let Some(v) = l.value {
                let mut s = format!("{v:.1} LUFS");
                if let Some(r) = l.range {
                    s += &format!(", range {r:.1} LU");
                }
                if let Some(p) = l.max_true_peak {
                    s += &format!(", true peak {p:.1} dBTP");
                }
                add("Loudness", Some(s));
            }
            if b.has_umid() {
                add("UMID", Some(crate::util::hex(&b.umid[..32.min(b.umid.len())])));
            }
            add("Coding history", Some(b.coding_history.replace("\r\n", "  ").trim().to_string()));
        }
        if !self.markers.is_empty() {
            let rate = self.sample_rate.max(1) as f64;
            let list: Vec<String> = self
                .markers
                .iter()
                .map(|m| {
                    let secs = m.frame as f64 / rate;
                    let t = format!("{}:{:05.2}", (secs / 60.0) as u64, secs % 60.0);
                    if m.label.is_empty() {
                        t
                    } else {
                        format!("{t} {}", m.label)
                    }
                })
                .collect();
            add("Markers", Some(list.join(", ")));
        }
        rows
    }

    /// What a file made from part of this recording should carry: its own
    /// time reference (the recording's plus where it starts) and markers,
    /// and a coding history line when the audio was changed. Things that
    /// identify the original audio (the UMID, loudness) are left off
    /// anything that isn't the same audio, and the track names when the
    /// channels changed.
    pub fn for_output(&self, seg: &Segment) -> RecorderMeta {
        let out_rate = seg.format.sample_rate;
        let whole = seg.start == 0 && seg.same_audio && seg.same_channels && out_rate == self.sample_rate;
        let shift = |x: u64| -> Option<u64> {
            let at = rescale(x, self.sample_rate, out_rate) as i64 - seg.start;
            (at >= 0).then_some(at as u64)
        };
        let tr_out = |tr: u64| (rescale(tr, self.sample_rate, out_rate) as i64 + seg.start).max(0) as u64;
        let format_changed = out_rate != self.sample_rate || !seg.same_audio;
        let mut bext = self.bext.clone();
        if let Some(b) = &mut bext {
            b.time_reference = tr_out(b.time_reference);
            if !whole {
                b.umid = vec![0; 64];
            }
            if !seg.same_audio {
                b.loudness = BextLoudness::default();
            }
            if format_changed {
                let line = coding_history_line(seg.format);
                if !b.coding_history.trim().is_empty() {
                    b.coding_history = format!("{}\r\n{line}", b.coding_history.trim_end());
                } else {
                    b.coding_history = line;
                }
            }
        }
        let tr = self.time_reference().map(tr_out);
        let ixml = self.ixml.clone().map(|mut x| {
            if let Some(tr) = tr {
                for (hi, lo) in [
                    ("TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI", "TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO"),
                    ("BWF_TIME_REFERENCE_HIGH", "BWF_TIME_REFERENCE_LOW"),
                ] {
                    ixml_set(&mut x, hi, &(tr >> 32).to_string());
                    ixml_set(&mut x, lo, &(tr & 0xFFFF_FFFF).to_string());
                }
            }
            if out_rate != self.sample_rate {
                for t in ["FILE_SAMPLE_RATE", "TIMESTAMP_SAMPLE_RATE"] {
                    ixml_set(&mut x, t, &out_rate.to_string());
                }
            }
            ixml_set(&mut x, "AUDIO_BIT_DEPTH", &seg.format.bits_per_sample.to_string());
            if let Some(b) = &bext {
                ixml_set(&mut x, "BWF_CODING_HISTORY", &b.coding_history.replace("\r\n", "\n"));
                ixml_set(&mut x, "BWF_UMID", "");
            }
            if !seg.same_channels {
                ixml_remove(&mut x, "TRACK_LIST");
            }
            x
        });
        let markers = self
            .markers
            .iter()
            .filter_map(|m| {
                let frame = shift(m.frame)?;
                (frame < seg.frames).then(|| Marker {
                    frame,
                    length: rescale(m.length, self.sample_rate, out_rate).min(seg.frames - frame),
                    ..m.clone()
                })
            })
            .collect();
        RecorderMeta {
            sample_rate: out_rate,
            bext,
            ixml,
            markers,
            other: if whole { self.other.clone() } else { Vec::new() },
        }
    }

    /// Describe a file that keeps only `channels` (0-based, in this order)
    /// of the recording: the iXML track list names those, renumbered, and
    /// the UMID and loudness (which describe all the channels) go. So do
    /// the other chunks (`axml`, `chna`, `_PMX`, ...): this isn't a copy of
    /// the whole file, and some of them describe every channel.
    pub fn pick_channels(&mut self, channels: &[usize]) {
        if let Some(b) = &mut self.bext {
            b.umid = vec![0; 64];
            b.loudness = BextLoudness::default();
        }
        self.other.clear();
        let Some(x) = &mut self.ixml else { return };
        let names = ixml_track_names(x);
        if names.is_empty() {
            return;
        }
        let mut list = format!("<TRACK_LIST>\n<TRACK_COUNT>{}</TRACK_COUNT>\n", channels.len());
        for (i, c) in channels.iter().enumerate() {
            let name = names.iter().find(|(n, _)| n == c).map_or_else(|| format!("Ch {}", c + 1), |(_, n)| n.clone());
            list += &format!(
                "<TRACK><CHANNEL_INDEX>{n}</CHANNEL_INDEX><INTERLEAVE_INDEX>{n}</INTERLEAVE_INDEX><NAME>{}</NAME></TRACK>\n",
                xml_escape(&name),
                n = i + 1
            );
        }
        list += "</TRACK_LIST>";
        if let (Some(a), Some(b)) = (x.find("<TRACK_LIST>"), x.find("</TRACK_LIST>")) {
            if a < b {
                x.replace_range(a..b + "</TRACK_LIST>".len(), &list);
            }
        }
    }

    /// The chunks to write into a WAV file: those before the audio (`bext`,
    /// `iXML`, others) and those after it (markers).
    pub fn wav_chunks(&self) -> (Vec<u8>, Vec<u8>) {
        let mut before = Vec::new();
        if let Some(b) = &self.bext {
            chunk(&mut before, b"bext", &b.to_bytes());
        }
        if let Some(x) = &self.ixml {
            chunk(&mut before, b"iXML", x.as_bytes());
        }
        for (id, body) in &self.other {
            chunk(&mut before, id, body);
        }
        let mut after = Vec::new();
        if !self.markers.is_empty() {
            let mut cue = Vec::new();
            cue.extend_from_slice(&(self.markers.len() as u32).to_le_bytes());
            let mut adtl = b"adtl".to_vec();
            for (i, m) in self.markers.iter().enumerate() {
                let id = i as u32 + 1;
                let pos = m.frame.min(u32::MAX as u64) as u32;
                cue.extend_from_slice(&id.to_le_bytes());
                cue.extend_from_slice(&pos.to_le_bytes());
                cue.extend_from_slice(b"data");
                cue.extend_from_slice(&[0; 8]);
                cue.extend_from_slice(&pos.to_le_bytes());
                if !m.label.is_empty() {
                    let mut l = id.to_le_bytes().to_vec();
                    l.extend_from_slice(m.label.as_bytes());
                    l.push(0);
                    chunk(&mut adtl, b"labl", &l);
                }
                if !m.note.is_empty() {
                    let mut l = id.to_le_bytes().to_vec();
                    l.extend_from_slice(m.note.as_bytes());
                    l.push(0);
                    chunk(&mut adtl, b"note", &l);
                }
                if m.length > 0 {
                    let mut l = id.to_le_bytes().to_vec();
                    l.extend_from_slice(&(m.length.min(u32::MAX as u64) as u32).to_le_bytes());
                    l.extend_from_slice(b"rgn ");
                    l.extend_from_slice(&[0; 8]);
                    chunk(&mut adtl, b"ltxt", &l);
                }
            }
            chunk(&mut after, b"cue ", &cue);
            if adtl.len() > 4 {
                chunk(&mut after, b"LIST", &adtl);
            }
        }
        (before, after)
    }

    /// The bodies of the `riff` APPLICATION blocks (without the `riff` id)
    /// that let `flac -d --keep-foreign-metadata` give back a WAV file
    /// carrying this metadata, for `data_len` bytes of audio in `format`.
    /// Matches the layout `flac` itself writes and checks: the RIFF (or
    /// RF64 and `ds64`) header, the `fmt ` chunk as `flac` writes it, the
    /// chunks before the audio, the `data` header, and the chunks after.
    pub fn flac_blocks(&self, format: PcmFormat, data_len: u64) -> Vec<Vec<u8>> {
        let (before, after) = self.wav_chunks();
        let split = |bytes: &[u8]| -> Vec<Vec<u8>> {
            let mut v = Vec::new();
            let mut p = 0;
            while p + 8 <= bytes.len() {
                let size = u32le(&bytes[p + 4..p + 8]) as usize;
                let end = p + 8 + size + (size & 1);
                v.push(bytes[p..end].to_vec());
                p = end;
            }
            v.retain(|c| c.len() as u64 <= MAX_CHUNK);
            v
        };
        let (before, after) = (split(&before), split(&after));
        let foreign: u64 = before.iter().chain(&after).map(|c| c.len() as u64).sum();
        let aligned = data_len + (data_len & 1);
        let bits = format.bits_per_sample;
        let riff_size = |rf64: bool, fmt_len: u64| 4 + if rf64 { 36 } else { 0 } + 8 + fmt_len + 8 + foreign + aligned;
        // flac's own choice of fmt: WAVE_FORMAT_EXTENSIBLE for over 2
        // channels or bits other than 8 and 16 (an RF64 file), or as the
        // stored fmt chunk says (a RIFF one); this writes the stored one
        // that way for the same cases, so the two always agree.
        let ext = format.channels > 2 || (bits != 8 && bits != 16);
        let fmt_len = if ext { 40 } else { 16 };
        let rf64 = riff_size(false, fmt_len) >= 0xFFFF_FFF4;
        let mut blocks = Vec::new();
        let mut h = Vec::new();
        h.extend_from_slice(if rf64 { b"RF64" } else { b"RIFF" });
        let size = riff_size(rf64, fmt_len);
        h.extend_from_slice(&(if rf64 { u32::MAX } else { size as u32 }).to_le_bytes());
        h.extend_from_slice(b"WAVE");
        blocks.push(h);
        if rf64 {
            let mut ds = Vec::new();
            ds.extend_from_slice(&size.to_le_bytes());
            ds.extend_from_slice(&data_len.to_le_bytes());
            ds.extend_from_slice(&(data_len / format.block_align().max(1) as u64).to_le_bytes());
            ds.extend_from_slice(&0u32.to_le_bytes());
            let mut c = Vec::new();
            chunk(&mut c, b"ds64", &ds);
            blocks.push(c);
        }
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&(if ext { 0xFFFEu16 } else { 1 }).to_le_bytes());
        fmt.extend_from_slice(&format.channels.to_le_bytes());
        fmt.extend_from_slice(&format.sample_rate.to_le_bytes());
        fmt.extend_from_slice(&(format.bytes_per_sec() as u32).to_le_bytes());
        fmt.extend_from_slice(&(format.block_align() as u16).to_le_bytes());
        fmt.extend_from_slice(&bits.div_ceil(8).saturating_mul(8).to_le_bytes());
        if ext {
            fmt.extend_from_slice(&22u16.to_le_bytes());
            fmt.extend_from_slice(&bits.to_le_bytes());
            let mask: u32 = match format.channels {
                1 => 0x4,
                2 => 0x3,
                3 => 0x7,
                4 => 0x33,
                5 => 0x607,
                6 => 0x60f,
                7 => 0x70f,
                8 => 0x63f,
                _ => 0,
            };
            fmt.extend_from_slice(&mask.to_le_bytes());
            fmt.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        }
        let mut c = Vec::new();
        chunk(&mut c, b"fmt ", &fmt);
        blocks.push(c);
        blocks.extend(before);
        let mut d = b"data".to_vec();
        d.extend_from_slice(&(if rf64 { u32::MAX } else { data_len as u32 }).to_le_bytes());
        blocks.push(d);
        blocks.extend(after);
        blocks
    }
}

/// An EBU R 98 coding history line for audio written by TaperTools in `f`.
pub fn coding_history_line(f: PcmFormat) -> String {
    let mode = match f.channels {
        1 => "mono",
        2 => "stereo",
        _ => "multitrack",
    };
    let bits = if f.float { format!("{}F", f.bits_per_sample) } else { f.bits_per_sample.to_string() };
    format!("A=PCM,F={},W={bits},M={mode},T=TaperTools {}", f.sample_rate, env!("CARGO_PKG_VERSION"))
}

/// Read a file's recorder metadata, treating a read error as "none" (the
/// audio is what matters; the caller is about to read the file anyway).
pub fn read_lenient(path: &Path) -> Option<RecorderMeta> {
    RecorderMeta::read(path).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ixml_elements_are_set_and_removed() {
        let mut x = "<A><B>1</B><C>x</C><B>2</B></A>".to_string();
        ixml_set(&mut x, "B", "<B>9</B>");
        assert_eq!(x, "<A><B><B>9</B></B><C>x</C><B><B>9</B></B></A>", "a value is never searched again");
        let mut x = "<A><T>1</T>\n<C/><T>2</T></A><T>open".to_string();
        ixml_remove(&mut x, "T");
        assert_eq!(x, "<A><C/></A><T>open", "an element left open is kept");
        let mut x = "<D></D>".repeat(200_000);
        let t = std::time::Instant::now();
        ixml_set(&mut x, "D", "24");
        ixml_remove(&mut x, "D");
        assert!(x.is_empty() && t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    }
}
