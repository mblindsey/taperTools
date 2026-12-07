//! Writing a live recording to disk safely: the file side of the app's
//! Record tab. (The audio interface side lives in the desktop app; this
//! module only sees bytes of PCM, so it can be tested without hardware.)
//!
//! A long show is hours of audio arriving in real time, so the writer is
//! built like a field recorder's:
//!
//! - **Crash-safe.** The WAV header's sizes are rewritten and the file is
//!   flushed to the disk every couple of seconds ([`TakeWriter::sync`]), so
//!   if the computer crashes or loses power the file is still a valid WAV
//!   holding everything up to the last sync. [`recover_take`] picks up the
//!   last few seconds after that too.
//! - **Split like a recorder.** At the chosen size (2 GB, the FAT32-safe size
//!   most recorders use, or 4 GB, the most a plain WAV can hold) the take goes
//!   on in a new file with no gap: `name.wav`, `name_part02.wav`, ... The
//!   Files tab joins such parts back into one recording, as it does a
//!   recorder's.
//! - **RF64 when not splitting.** Every file starts with a 28-byte `JUNK`
//!   chunk where an RF64 `ds64` chunk fits (EBU Tech 3306). When a file grows
//!   past 4 GB that chunk becomes the `ds64` and the file becomes RF64, in
//!   place, without moving any audio.
//! - **Polywav.** More than two channels are written as one interleaved
//!   file with `WAVE_FORMAT_EXTENSIBLE`, a `bext` chunk (start time, as
//!   recorders write it) and an `iXML` track list naming each channel, which
//!   [`crate::polywav`] and other software read back.
//!
//! While a take is being written a small marker file (`name.recording`)
//! sits next to it listing its parts. A clean stop removes it; one left
//! behind means the take was interrupted, and [`find_unfinished`] and
//! [`recover_take`] repair its files.

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;

/// Where a long take starts a new file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SplitAt {
    /// Just under 2 GiB, like most field recorders (safe on FAT32 cards
    /// and for older tools that read sizes as signed 32-bit numbers).
    #[default]
    TwoGb,
    /// Just under 4 GiB, the most a plain WAV file can hold.
    FourGb,
    /// One file however long; it becomes RF64 past 4 GB.
    Never,
}

impl SplitAt {
    /// Largest file, header included, or `None` for no limit.
    pub fn max_file_bytes(self) -> Option<u64> {
        match self {
            SplitAt::TwoGb => Some((1 << 31) - 1),
            SplitAt::FourGb => Some((1 << 32) - 1),
            SplitAt::Never => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SplitAt::TwoGb => "2 GB",
            SplitAt::FourGb => "4 GB",
            SplitAt::Never => "never (RF64 past 4 GB)",
        }
    }
}

/// The local date and time a take started, for the `bext` chunk and names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    /// Now, in the computer's time zone.
    pub fn now() -> LocalTime {
        local_now()
    }

    /// `2026-12-06`
    pub fn date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `21:04:09`
    pub fn time(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    /// A default take name: `rec-2026-12-06_2104`.
    pub fn take_name(&self) -> String {
        format!("rec-{}_{:02}{:02}", self.date(), self.hour, self.minute)
    }

    fn seconds_since_midnight(&self) -> u64 {
        self.hour as u64 * 3600 + self.minute as u64 * 60 + self.second as u64
    }
}

#[cfg(unix)]
fn local_now() -> LocalTime {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let t = t as libc::time_t;
    // SAFETY: localtime_r only writes the `tm` we give it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    LocalTime {
        year: (tm.tm_year + 1900).clamp(0, 9999) as u16,
        month: (tm.tm_mon + 1) as u8,
        day: tm.tm_mday as u8,
        hour: tm.tm_hour as u8,
        minute: tm.tm_min as u8,
        second: tm.tm_sec.min(59) as u8,
    }
}

#[cfg(windows)]
fn local_now() -> LocalTime {
    // SAFETY: GetLocalTime only fills in the struct it is given.
    let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
    LocalTime {
        year: st.wYear,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond.min(59) as u8,
    }
}

#[cfg(not(any(unix, windows)))]
fn local_now() -> LocalTime {
    LocalTime { year: 2000, month: 1, day: 1, hour: 0, minute: 0, second: 0 }
}

/// Free space (bytes) on the disk holding `path`, for the person recording
/// (quota and reserved blocks taken into account). `None` if unknown.
pub fn free_space(path: &Path) -> Option<u64> {
    free_space_impl(path)
}

#[cfg(unix)]
fn free_space_impl(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs only writes the struct it is given.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    #[allow(clippy::useless_conversion)]
    Some(u64::from(s.f_bavail).saturating_mul(u64::from(s.f_frsize)))
}

#[cfg(windows)]
fn free_space_impl(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut avail = 0u64;
    // SAFETY: the path is NUL-terminated; the call writes only `avail`.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut avail,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(avail)
}

#[cfg(not(any(unix, windows)))]
fn free_space_impl(_: &Path) -> Option<u64> {
    None
}

/// What a take is and where it goes.
#[derive(Clone, Debug)]
pub struct TakeSettings {
    /// Folder the files go in.
    pub folder: PathBuf,
    /// File name without `.wav`.
    pub name: String,
    /// Sample format of the files (16-bit, 24-bit or 32-bit float are what
    /// the app offers; any integer or float WAV format works).
    pub format: PcmFormat,
    /// A name per channel for the `iXML` track list (empty: `Ch 1`, ...).
    pub channel_names: Vec<String>,
    pub split: SplitAt,
    /// Goes in the `bext` description (e.g. the device the take came from).
    pub description: String,
    pub started: LocalTime,
}

impl TakeSettings {
    /// File name of part `n` (1-based): `name.wav`, `name_part02.wav`, ...
    pub fn part_path(&self, n: usize) -> PathBuf {
        if n <= 1 {
            self.folder.join(format!("{}.wav", self.name))
        } else {
            self.folder.join(format!("{}_part{:02}.wav", self.name, n))
        }
    }

    /// The marker file that says this take is still being written.
    pub fn marker_path(&self) -> PathBuf {
        self.folder.join(format!("{}.{MARKER_EXT}", self.name))
    }

    /// Split points dropped while recording, in `taper split --points` form.
    pub fn markers_path(&self) -> PathBuf {
        self.folder.join(format!("{}-markers.txt", self.name))
    }
}

/// Extension of the "still recording" marker file.
pub const MARKER_EXT: &str = "recording";

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// Size of a `ds64` body with no table: RIFF size, data size, sample count
/// (8 bytes each) and the table length (4).
const DS64_LEN: u32 = 28;

/// One file of a take being written.
struct PartWriter {
    out: BufWriter<File>,
    path: PathBuf,
    /// Bytes before the audio.
    header_len: u64,
    /// Offset of the `data` chunk's size field.
    data_size_at: u64,
    data_len: u64,
    block: u64,
    /// The header has been turned into RF64.
    rf64: bool,
}

fn put_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// Append a chunk (with its pad byte when the body is odd).
fn chunk(v: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    v.extend_from_slice(id);
    put_u32(v, body.len() as u32);
    v.extend_from_slice(body);
    if body.len() % 2 == 1 {
        v.push(0);
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Fixed-size, NUL-padded ASCII field for `bext`.
fn ascii_field(v: &mut Vec<u8>, s: &str, len: usize) {
    let mut b: Vec<u8> = s.bytes().filter(|c| c.is_ascii() && !c.is_ascii_control()).take(len).collect();
    b.resize(len, 0);
    v.extend_from_slice(&b);
}

/// The `fmt ` chunk body. Plain PCM for mono/stereo 16-bit (what every
/// tool reads), `WAVE_FORMAT_EXTENSIBLE` for more channels or bits.
fn fmt_body(f: PcmFormat) -> Vec<u8> {
    let mut b = Vec::new();
    let plain_tag = if f.float { WAVE_FORMAT_IEEE_FLOAT } else { WAVE_FORMAT_PCM };
    let extensible = f.channels > 2 || (f.bits_per_sample > 16 && !f.float);
    put_u16(&mut b, if extensible { WAVE_FORMAT_EXTENSIBLE } else { plain_tag });
    put_u16(&mut b, f.channels);
    put_u32(&mut b, f.sample_rate);
    put_u32(&mut b, f.bytes_per_sec() as u32);
    put_u16(&mut b, f.block_align() as u16);
    put_u16(&mut b, f.bits_per_sample);
    if extensible {
        put_u16(&mut b, 22);
        put_u16(&mut b, f.bits_per_sample);
        // Speaker positions: mono is centre, stereo is left/right; a polywav's
        // channels are separate mics with no position (0), as recorders write.
        let mask: u32 = match f.channels {
            1 => 0x4,
            2 => 0x3,
            _ => 0,
        };
        put_u32(&mut b, mask);
        // KSDATAFORMAT_SUBTYPE_PCM / _IEEE_FLOAT: the tag then a fixed GUID tail.
        put_u16(&mut b, plain_tag);
        b.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    }
    b
}

/// The `bext` (Broadcast WAV) chunk body: who, when, and the start time as
/// samples since midnight, as field recorders write it.
fn bext_body(s: &TakeSettings) -> Vec<u8> {
    let f = s.format;
    let mut b = Vec::new();
    ascii_field(&mut b, &s.description, 256);
    ascii_field(&mut b, "TaperTools", 32);
    ascii_field(&mut b, &s.name, 32);
    ascii_field(&mut b, &s.started.date(), 10);
    ascii_field(&mut b, &s.started.time(), 8);
    let time_ref = s.started.seconds_since_midnight() * f.sample_rate as u64;
    b.extend_from_slice(&time_ref.to_le_bytes());
    put_u16(&mut b, 1); // version
    b.extend_from_slice(&[0u8; 64]); // UMID
    b.extend_from_slice(&[0u8; 10]); // loudness fields (unset)
    b.extend_from_slice(&[0u8; 180]); // reserved
    let mode = match f.channels {
        1 => "mono",
        2 => "stereo",
        _ => "multitrack",
    };
    let bits = if f.float { format!("{}F", f.bits_per_sample) } else { f.bits_per_sample.to_string() };
    b.extend_from_slice(format!("A=PCM,F={},W={bits},M={mode},T=TaperTools\r\n", f.sample_rate).as_bytes());
    b
}

/// The `iXML` chunk body: a track list naming each channel.
fn ixml_body(s: &TakeSettings, part: usize) -> Vec<u8> {
    let f = s.format;
    let mut x =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<BWFXML>\n<IXML_VERSION>1.61</IXML_VERSION>\n");
    x += &format!("<PROJECT>{}</PROJECT>\n<TAKE>1</TAKE>\n", xml_escape(&s.name));
    x += &format!(
        "<SPEED><FILE_SAMPLE_RATE>{}</FILE_SAMPLE_RATE><AUDIO_BIT_DEPTH>{}</AUDIO_BIT_DEPTH></SPEED>\n",
        f.sample_rate, f.bits_per_sample
    );
    x += &format!("<FILE_SET><FILE_SET_INDEX>{part}</FILE_SET_INDEX></FILE_SET>\n");
    x += &format!("<TRACK_LIST>\n<TRACK_COUNT>{}</TRACK_COUNT>\n", f.channels);
    for c in 0..f.channels as usize {
        let name = s.channel_names.get(c).map(|n| n.trim()).filter(|n| !n.is_empty());
        let name = name.map(str::to_string).unwrap_or_else(|| format!("Ch {}", c + 1));
        x += &format!(
            "<TRACK><CHANNEL_INDEX>{i}</CHANNEL_INDEX><INTERLEAVE_INDEX>{i}</INTERLEAVE_INDEX><NAME>{}</NAME></TRACK>\n",
            xml_escape(&name),
            i = c + 1
        );
    }
    x += "</TRACK_LIST>\n</BWFXML>\n";
    x.into_bytes()
}

impl PartWriter {
    fn create(s: &TakeSettings, part: usize) -> Result<PartWriter> {
        let path = s.part_path(part);
        // Never overwrite: a take's name is new, and a clash means a mistake.
        let f = OpenOptions::new().write(true).create_new(true).open(&path).at(&path)?;
        let mut h = Vec::new();
        h.extend_from_slice(b"RIFF");
        put_u32(&mut h, 0);
        h.extend_from_slice(b"WAVE");
        // Room for a ds64 chunk, should this file pass 4 GB.
        chunk(&mut h, b"JUNK", &[0u8; DS64_LEN as usize]);
        chunk(&mut h, b"fmt ", &fmt_body(s.format));
        chunk(&mut h, b"bext", &bext_body(s));
        chunk(&mut h, b"iXML", &ixml_body(s, part));
        h.extend_from_slice(b"data");
        let data_size_at = h.len() as u64;
        put_u32(&mut h, 0);
        let header_len = h.len() as u64;
        let mut out = BufWriter::with_capacity(1 << 20, f);
        out.write_all(&h).at(&path)?;
        let mut w = PartWriter {
            out,
            path,
            header_len,
            data_size_at,
            data_len: 0,
            block: s.format.block_align() as u64,
            rf64: false,
        };
        w.sync()?;
        Ok(w)
    }

    /// Audio bytes this file can still take (whole frames), under `max`.
    fn room(&self, max: Option<u64>) -> u64 {
        match max {
            // One byte kept for a pad byte after an odd-sized data chunk.
            Some(m) => {
                let left = m.saturating_sub(self.header_len + self.data_len + 1);
                left - left % self.block
            }
            None => u64::MAX,
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<()> {
        self.out.write_all(data).at(&self.path)?;
        self.data_len += data.len() as u64;
        Ok(())
    }

    /// Write the current sizes into the header and push everything to the
    /// disk, so the file is complete as of now.
    fn sync(&mut self) -> Result<()> {
        let path = self.path.clone();
        self.out.flush().at(&path)?;
        let end = self.header_len + self.data_len;
        let riff = end - 8;
        let f = self.out.get_mut();
        if !self.rf64 && riff + 1 >= u32::MAX as u64 {
            // Past 4 GB: the JUNK chunk becomes ds64 and the file RF64. The
            // ds64 contents go first, so a crash part-way leaves a file
            // that is still readable one way or the other.
            self.rf64 = true;
        }
        if self.rf64 {
            let mut ds = Vec::with_capacity(36);
            ds.extend_from_slice(b"ds64");
            put_u32(&mut ds, DS64_LEN);
            ds.extend_from_slice(&riff.to_le_bytes());
            ds.extend_from_slice(&self.data_len.to_le_bytes());
            ds.extend_from_slice(&(self.data_len / self.block).to_le_bytes());
            put_u32(&mut ds, 0);
            f.seek(SeekFrom::Start(12)).at(&path)?;
            f.write_all(&ds).at(&path)?;
            f.seek(SeekFrom::Start(self.data_size_at)).at(&path)?;
            f.write_all(&u32::MAX.to_le_bytes()).at(&path)?;
            f.seek(SeekFrom::Start(0)).at(&path)?;
            f.write_all(b"RF64").at(&path)?;
            f.write_all(&u32::MAX.to_le_bytes()).at(&path)?;
        } else {
            f.seek(SeekFrom::Start(4)).at(&path)?;
            f.write_all(&(riff as u32).to_le_bytes()).at(&path)?;
            f.seek(SeekFrom::Start(self.data_size_at)).at(&path)?;
            f.write_all(&(self.data_len as u32).to_le_bytes()).at(&path)?;
        }
        f.seek(SeekFrom::Start(end)).at(&path)?;
        f.sync_data().at(&path)?;
        Ok(())
    }

    fn finish(mut self) -> Result<PathBuf> {
        if self.data_len % 2 == 1 {
            self.out.write_all(&[0]).at(&self.path)?;
            // The pad byte is part of the RIFF size but not the data.
            self.header_len += 1;
            self.sync()?;
            self.header_len -= 1;
        } else {
            self.sync()?;
        }
        Ok(self.path)
    }
}

/// Writes one take: whole frames in, split into parts as set, header kept
/// current by [`sync`](Self::sync).
pub struct TakeWriter {
    settings: TakeSettings,
    part: Option<PartWriter>,
    parts: Vec<PathBuf>,
    frames: u64,
    markers: Vec<u64>,
    /// A partial frame left over from the last write.
    carry: Vec<u8>,
    /// Largest file (from the settings; smaller in tests).
    max: Option<u64>,
}

impl TakeWriter {
    /// Start a take: create its first file and its "still recording" marker.
    /// Fails if a file of that name already exists.
    pub fn create(settings: TakeSettings) -> Result<TakeWriter> {
        settings.format.validate().map_err(Error::msg)?;
        std::fs::create_dir_all(&settings.folder).at(&settings.folder)?;
        // Make sure no part of this name is there already, so a take never
        // ends up interleaved with an older one's files.
        for n in 1..=99 {
            let p = settings.part_path(n);
            if p.exists() {
                return Err(Error::msg(format!("{} already exists; choose another name", p.display())));
            }
        }
        let first = PartWriter::create(&settings, 1)?;
        let max = settings.split.max_file_bytes();
        let w = TakeWriter {
            parts: vec![first.path.clone()],
            part: Some(first),
            settings,
            frames: 0,
            markers: Vec::new(),
            carry: Vec::new(),
            max,
        };
        w.write_marker_file()?;
        Ok(w)
    }

    pub fn settings(&self) -> &TakeSettings {
        &self.settings
    }

    /// The files written so far.
    pub fn parts(&self) -> &[PathBuf] {
        &self.parts
    }

    /// Frames written so far, all parts together.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Bytes written so far, all parts together.
    pub fn bytes(&self) -> u64 {
        self.frames * self.settings.format.block_align() as u64
    }

    /// Note a split point at the current position (a set break, a song).
    pub fn mark(&mut self) {
        if self.markers.last() != Some(&self.frames) && self.frames > 0 {
            self.markers.push(self.frames);
        }
    }

    pub fn markers(&self) -> &[u64] {
        &self.markers
    }

    fn write_marker_file(&self) -> Result<()> {
        let p = self.settings.marker_path();
        let mut text = String::from("# TaperTools is recording this take. If it is still here, the take was\n# interrupted: open the Record tab to recover it.\n");
        for part in &self.parts {
            text += &format!("{}\n", part.file_name().unwrap_or_default().to_string_lossy());
        }
        std::fs::write(&p, text).at(&p)
    }

    /// Write audio (interleaved, in the take's format). Any length: a
    /// partial frame is held until the rest arrives. Starts the next part
    /// when this one is full.
    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        let block = self.settings.format.block_align() as usize;
        let joined;
        let data = if self.carry.is_empty() {
            data
        } else {
            let mut v = std::mem::take(&mut self.carry);
            v.extend_from_slice(data);
            joined = v;
            &joined[..]
        };
        let whole = data.len() - data.len() % block;
        self.carry.extend_from_slice(&data[whole..]);
        let mut data = &data[..whole];
        let max = self.max;
        while !data.is_empty() {
            let part = self.part.as_mut().ok_or_else(|| Error::msg("the take has finished"))?;
            let room = part.room(max);
            if room == 0 {
                self.next_part()?;
                continue;
            }
            let n = (data.len() as u64).min(room) as usize;
            part.write(&data[..n])?;
            self.frames += (n / block) as u64;
            data = &data[n..];
        }
        Ok(())
    }

    fn next_part(&mut self) -> Result<()> {
        if let Some(p) = self.part.take() {
            p.finish()?;
        }
        let n = self.parts.len() + 1;
        let p = PartWriter::create(&self.settings, n)?;
        self.parts.push(p.path.clone());
        self.part = Some(p);
        self.write_marker_file()
    }

    /// Bring the current file's header up to date and flush it to disk.
    pub fn sync(&mut self) -> Result<()> {
        match &mut self.part {
            Some(p) => p.sync(),
            None => Ok(()),
        }
    }

    /// Finish the take: final headers, the markers file (if any split
    /// points were dropped) and the "still recording" marker removed.
    /// Returns the files written (audio parts, then the markers file).
    pub fn finish(mut self) -> Result<Vec<PathBuf>> {
        if let Some(p) = self.part.take() {
            p.finish()?;
        }
        let mut out = self.parts.clone();
        if !self.markers.is_empty() {
            let p = self.settings.markers_path();
            std::fs::write(&p, markers_text(&self.markers, self.settings.format.sample_rate)).at(&p)?;
            out.push(p);
        }
        let _ = std::fs::remove_file(self.settings.marker_path());
        Ok(out)
    }
}

/// Split points as `taper split --points` / `taper render --points` read
/// them: one `m:ss.nnn` per line, from the start of the whole take.
pub fn markers_text(frames: &[u64], rate: u32) -> String {
    let mut s = String::from("# Split points dropped while recording (minutes:seconds.milliseconds)\n");
    for &f in frames {
        let ms = f * 1000 / rate.max(1) as u64;
        s += &format!("{}:{:02}.{:03}\n", ms / 60_000, ms / 1000 % 60, ms % 1000);
    }
    s
}

/// A take whose recording was interrupted (its marker file is still there).
#[derive(Clone, Debug)]
pub struct Unfinished {
    pub marker: PathBuf,
    pub parts: Vec<PathBuf>,
}

/// Takes in `folder` that were interrupted (crash, power cut, unplugged disk).
pub fn find_unfinished(folder: &Path) -> Vec<Unfinished> {
    let Ok(rd) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if !crate::util::has_ext(&p, &[MARKER_EXT]) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let parts = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            // Only plain file names in this folder: the marker is just text.
            .filter(|l| Path::new(l).file_name().is_some_and(|n| n == std::ffi::OsStr::new(l)))
            .map(|l| folder.join(l))
            .filter(|p| p.is_file())
            .collect();
        out.push(Unfinished { marker: p, parts });
    }
    out.sort_by(|a, b| a.marker.cmp(&b.marker));
    out
}

/// Repair an interrupted take's files (see [`recover_file`]) and remove its
/// marker. Returns the parts.
pub fn recover_take(t: &Unfinished) -> Result<Vec<PathBuf>> {
    for p in &t.parts {
        recover_file(p)?;
    }
    std::fs::remove_file(&t.marker).at(&t.marker)?;
    Ok(t.parts.clone())
}

/// Make the header of a WAV this module was writing match the audio
/// actually in the file: everything written after the last sync is kept, a
/// partial last frame is cut off, and a file that grew past 4 GB becomes
/// RF64. Returns the audio bytes the file now holds.
pub fn recover_file(path: &Path) -> Result<u64> {
    let mut f = OpenOptions::new().read(true).write(true).open(path).at(path)?;
    let size = f.metadata().at(path)?.len();
    let mut head = [0u8; 12];
    f.read_exact(&mut head).map_err(|_| Error::format(path, "too short to be a WAV file"))?;
    if !(&head[0..4] == b"RIFF" || &head[0..4] == b"RF64") || &head[8..12] != b"WAVE" {
        return Err(Error::format(path, "not a WAV file"));
    }
    // Walk the header chunks (fixed sizes, written by us) to the data chunk.
    let mut pos = 12u64;
    let mut junk_at = None;
    let mut block = None;
    loop {
        if pos + 8 > size {
            return Err(Error::format(path, "no audio chunk found"));
        }
        f.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 8];
        f.read_exact(&mut ch).at(path)?;
        let len = u32::from_le_bytes(ch[4..8].try_into().unwrap()) as u64;
        match &ch[0..4] {
            b"data" => break,
            b"JUNK" | b"ds64" if len == DS64_LEN as u64 && pos == 12 => junk_at = Some(pos),
            b"fmt " => {
                let mut b = [0u8; 16];
                f.read_exact(&mut b).at(path)?;
                block = Some(u16::from_le_bytes([b[12], b[13]]) as u64);
            }
            _ => {}
        }
        pos += 8 + len + (len & 1);
    }
    let block = block.filter(|&b| b > 0).ok_or_else(|| Error::format(path, "no format chunk"))?;
    let data_at = pos + 8;
    let avail = size.saturating_sub(data_at);
    let data_len = avail - avail % block;
    f.set_len(data_at + data_len).at(path)?;
    let end = data_at + data_len;
    let riff = end - 8;
    if riff + 1 >= u32::MAX as u64 {
        let at = junk_at.ok_or_else(|| Error::format(path, "over 4 GB with no room for RF64 sizes"))?;
        let mut ds = Vec::new();
        ds.extend_from_slice(b"ds64");
        put_u32(&mut ds, DS64_LEN);
        ds.extend_from_slice(&riff.to_le_bytes());
        ds.extend_from_slice(&data_len.to_le_bytes());
        ds.extend_from_slice(&(data_len / block).to_le_bytes());
        put_u32(&mut ds, 0);
        f.seek(SeekFrom::Start(at)).at(path)?;
        f.write_all(&ds).at(path)?;
        f.seek(SeekFrom::Start(pos + 4)).at(path)?;
        f.write_all(&u32::MAX.to_le_bytes()).at(path)?;
        f.seek(SeekFrom::Start(0)).at(path)?;
        f.write_all(b"RF64").at(path)?;
        f.write_all(&u32::MAX.to_le_bytes()).at(path)?;
    } else {
        f.seek(SeekFrom::Start(0)).at(path)?;
        f.write_all(b"RIFF").at(path)?;
        f.write_all(&(riff as u32).to_le_bytes()).at(path)?;
        f.seek(SeekFrom::Start(pos + 4)).at(path)?;
        f.write_all(&(data_len as u32).to_le_bytes()).at(path)?;
    }
    f.sync_all().at(path)?;
    Ok(data_len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio;

    fn settings(dir: &Path, format: PcmFormat, split: SplitAt) -> TakeSettings {
        TakeSettings {
            folder: dir.to_path_buf(),
            name: "take".into(),
            format,
            channel_names: vec!["Kick".into(), "Snare & <Hat>".into()],
            split,
            description: "Test interface".into(),
            started: LocalTime { year: 2026, month: 12, day: 6, hour: 21, minute: 4, second: 9 },
        }
    }

    fn read_all(p: &Path) -> Vec<u8> {
        let mut r = audio::open(p).unwrap();
        let mut v = Vec::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            v.extend_from_slice(&buf[..n]);
        }
        v
    }

    #[test]
    fn a_polywav_take_reads_back_with_track_names_and_markers() {
        let dir = tempfile::tempdir().unwrap();
        let fmt = PcmFormat::int(48000, 4, 24);
        let mut s = settings(dir.path(), fmt, SplitAt::TwoGb);
        s.channel_names = vec!["Kick".into(), "Snare & <Hat>".into()];
        let mut w = TakeWriter::create(s.clone()).unwrap();
        assert!(s.marker_path().exists());
        let audio: Vec<u8> = (0..48000 * 12).map(|i| (i % 251) as u8).collect();
        // Odd-sized writes: partial frames are carried over.
        for c in audio.chunks(1001) {
            w.write(c).unwrap();
        }
        w.mark();
        w.sync().unwrap();
        let files = w.finish().unwrap();
        assert_eq!(files.len(), 2, "{files:?}");
        assert!(!s.marker_path().exists());
        assert!(read_all(&files[0]) == audio, "audio differs");
        let layout = crate::wav::parse_layout(&files[0]).unwrap();
        assert_eq!(layout.format, fmt);
        assert!(layout.extensible && !layout.rf64 && !layout.truncated());
        let names = crate::polywav::track_names(&files[0]).unwrap();
        assert_eq!(names[1], (1, "Snare & <Hat>".to_string()));
        assert_eq!(names[3], (3, "Ch 4".to_string()));
        assert_eq!(std::fs::read_to_string(&files[1]).unwrap().lines().last(), Some("0:01.000"));
    }

    #[test]
    fn stereo_16_bit_is_plain_pcm() {
        let dir = tempfile::tempdir().unwrap();
        let s = settings(dir.path(), PcmFormat::CD, SplitAt::Never);
        let mut w = TakeWriter::create(s).unwrap();
        w.write(&[1, 0, 2, 0, 3, 0, 4, 0]).unwrap();
        let files = w.finish().unwrap();
        let l = crate::wav::parse_layout(&files[0]).unwrap();
        assert!(!l.extensible && l.data_len == 8 && l.format == PcmFormat::CD);
        let info = audio::info(&files[0]).unwrap();
        assert!(!info.truncated);
    }

    #[test]
    fn an_existing_take_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let s = settings(dir.path(), PcmFormat::CD, SplitAt::TwoGb);
        std::fs::write(s.part_path(2), b"old").unwrap();
        let e = TakeWriter::create(s).err().unwrap().to_string();
        assert!(e.contains("already exists"), "{e}");
    }

    #[test]
    fn a_crashed_take_is_recovered_with_everything_written() {
        let dir = tempfile::tempdir().unwrap();
        let s = settings(dir.path(), PcmFormat::int(44100, 2, 24), SplitAt::TwoGb);
        let mut w = TakeWriter::create(s.clone()).unwrap();
        let audio: Vec<u8> = (0..60_000u32).map(|i| (i % 253) as u8).collect();
        w.write(&audio[..30_000]).unwrap();
        w.sync().unwrap();
        w.write(&audio[30_000..]).unwrap();
        // Flushed by the OS but the header was never updated: a crash.
        w.part.as_mut().unwrap().out.flush().unwrap();
        std::mem::forget(w);
        // Half a frame more, as if the crash came mid-write.
        let p = s.part_path(1);
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(&[9, 9, 9]).unwrap();
        drop(f);
        // Readable already, up to the last sync.
        assert_eq!(crate::wav::parse_layout(&p).unwrap().declared_data_len, 30_000);
        let found = find_unfinished(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].parts, vec![p.clone()]);
        recover_take(&found[0]).unwrap();
        assert!(find_unfinished(dir.path()).is_empty());
        let l = crate::wav::parse_layout(&p).unwrap();
        assert_eq!((l.data_len, l.declared_data_len, l.trailing_bytes), (60_000, 60_000, 0));
        assert!(read_all(&p) == audio, "audio differs");
    }

    #[test]
    fn a_take_splits_at_the_limit_with_no_gap() {
        // A small fake limit: the same code path as 2 GB.
        let dir = tempfile::tempdir().unwrap();
        let s = settings(dir.path(), PcmFormat::int(48000, 3, 24), SplitAt::Never);
        let mut w = TakeWriter::create(s.clone()).unwrap();
        let header = w.part.as_ref().unwrap().header_len;
        let limit = header + 9 * 1000 + 5;
        w.max = Some(limit);
        let audio: Vec<u8> = (0..24_993u32).map(|i| (i % 249) as u8).collect();
        for c in audio.chunks(777) {
            w.write(c).unwrap();
        }
        let files = w.finish().unwrap();
        assert_eq!(files.len(), 3, "{files:?}");
        assert_eq!(files[1], s.part_path(2));
        assert!(files[1].ends_with("take_part02.wav"));
        let mut joined = Vec::new();
        for f in &files {
            assert!(std::fs::metadata(f).unwrap().len() <= limit);
            joined.extend(read_all(f));
        }
        assert_eq!(joined.len(), audio.len());
        assert!(joined == audio, "audio differs");
    }

    #[test]
    fn a_file_past_4_gb_becomes_rf64_in_place() {
        // Pretend 4 GB is already written (a sparse file), then sync.
        let dir = tempfile::tempdir().unwrap();
        let s = settings(dir.path(), PcmFormat::CD, SplitAt::Never);
        let mut w = TakeWriter::create(s.clone()).unwrap();
        let part = w.part.as_mut().unwrap();
        part.out.flush().unwrap();
        let big = (1u64 << 32) + 4000;
        part.out.get_mut().set_len(part.header_len + big).unwrap();
        part.data_len = big;
        part.sync().unwrap();
        drop(w);
        let l = crate::wav::parse_layout(&s.part_path(1)).unwrap();
        assert!(l.rf64);
        assert_eq!(l.declared_data_len, big);
        assert_eq!(l.data_len, big);
        // And recovery keeps it RF64.
        assert_eq!(recover_file(&s.part_path(1)).unwrap(), big);
        assert!(crate::wav::parse_layout(&s.part_path(1)).unwrap().rf64);
    }

    #[test]
    fn markers_are_in_split_points_form() {
        let t = markers_text(&[48000 * 75 + 24], 48000);
        assert_eq!(t.lines().last(), Some("1:15.000"));
        let fmt = PcmFormat::int(48000, 2, 24);
        assert_eq!(crate::timefmt::parse_split_point("1:15.000", fmt).unwrap(), 48000 * 75 * 6);
    }

    #[test]
    fn free_space_is_known_for_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_space(dir.path()).is_some_and(|b| b > 0));
    }
}
