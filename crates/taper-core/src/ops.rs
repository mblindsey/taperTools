//! shntool-style operations on PCM audio: len, info, join, split, cmp,
//! trim, pad, strip/convert and fix (sector boundary errors).
//!
//! These are the tools tapers and traders have used for decades (shntool,
//! xACT, CD Wave): they work on the decoded audio, whatever format it is
//! stored in, and never change an input file: results go to new files,
//! written through a temporary file and moved into place only when complete
//! ([`write_audio`]).
//!
//! # Sector boundary errors
//!
//! An audio CD stores sound in sectors of 2352 bytes (1/75 second). When a
//! show is split into tracks at arbitrary points, a track's length is
//! usually not a whole number of sectors, and burning such tracks
//! track-at-once inserts tiny gaps or clicks. This is a "sector boundary
//! error" (SBE). [`plan_fix`] / [`fix`] move each track break to a sector
//! boundary, carrying the extra samples over to the next track, so the
//! audio plays back exactly as before but every track burns cleanly.

use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::audio::{self, AudioInfo, PcmRead, PcmWrite, WriteOptions};
use crate::bwf::{KeepMeta, RecorderMeta, Segment};
use crate::error::{Error, Result};
use crate::format::{OutputFormat, PcmFormat, SECTOR_BYTES};
use crate::timefmt::format_length;

/// Minimum CD track length: 4 seconds.
pub const MIN_CD_TRACK_BYTES: u64 = 705_600;

/// Where and how operations write their output.
#[derive(Clone, Debug)]
pub struct OutputSpec {
    /// File format of the outputs.
    pub format: OutputFormat,
    /// Output folder; `None` writes next to each input.
    pub dir: Option<PathBuf>,
    /// Encoder settings.
    pub write: WriteOptions,
    /// Replace existing files.
    pub overwrite: bool,
    /// Which outputs carry the recorder metadata (BWF `bext`, iXML,
    /// markers) of the files they are made from.
    pub keep_meta: KeepMeta,
    /// How [`convert`] reads files that are only ever converted (DSD).
    pub source: audio::SourceOptions,
}

impl Default for OutputSpec {
    fn default() -> Self {
        OutputSpec {
            format: OutputFormat::Wav,
            dir: None,
            write: WriteOptions::default(),
            overwrite: false,
            keep_meta: KeepMeta::default(),
            source: Default::default(),
        }
    }
}

impl OutputSpec {
    /// The output path for `input`: the output folder (or the input's own),
    /// the input's name plus `suffix`, and this format's extension.
    pub fn path_for(&self, input: &Path, suffix: &str) -> PathBuf {
        crate::util::output_path(input, self.dir.as_deref(), suffix, self.format.extension())
    }

    /// Where [`convert`] writes `input`: [`path_for`](Self::path_for), except
    /// that a listening WAV made from a lossy file says so in its name:
    /// `song.mp3` becomes `song.from-mp3.wav`.
    pub fn convert_path(&self, input: &Path) -> PathBuf {
        let origin = match audio::source(input) {
            Ok(audio::Source::Lossy(k)) if self.format == OutputFormat::Wav => Some(k.tag().to_string()),
            _ => None,
        };
        match origin {
            Some(tag) => self.path_for(input, &format!(".from-{tag}")),
            None => self.path_for(input, ""),
        }
    }

    /// Whether this output carries recorder metadata.
    pub fn carries_meta(&self) -> bool {
        self.keep_meta.applies(self.format)
    }

    /// The recorder metadata of `input`, when this output carries it.
    pub fn source_meta(&self, input: &Path) -> Option<RecorderMeta> {
        if self.carries_meta() {
            crate::bwf::read_lenient(input)
        } else {
            None
        }
    }
}

/// Open a writer at `dest` (through a temp file), run `f`, and finish it.
pub fn write_audio(
    dest: &Path,
    spec: &OutputSpec,
    format: PcmFormat,
    hint: Option<u64>,
    f: impl FnOnce(&mut dyn PcmWrite) -> Result<()>,
) -> Result<()> {
    write_audio_meta(dest, spec, format, hint, None, f)
}

/// [`write_audio`], carrying `meta` when `spec` says this output keeps
/// recorder metadata (see [`crate::bwf`]).
pub fn write_audio_meta(
    dest: &Path,
    spec: &OutputSpec,
    format: PcmFormat,
    hint: Option<u64>,
    meta: Option<&RecorderMeta>,
    f: impl FnOnce(&mut dyn PcmWrite) -> Result<()>,
) -> Result<()> {
    write_audio_then(dest, spec, format, hint, meta, f, |_| Ok(()))
}

/// [`write_audio_meta`], then `then` on the finished temporary file,
/// before it is published under `dest`'s name.
fn write_audio_then(
    dest: &Path,
    spec: &OutputSpec,
    format: PcmFormat,
    hint: Option<u64>,
    meta: Option<&RecorderMeta>,
    f: impl FnOnce(&mut dyn PcmWrite) -> Result<()>,
    then: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let meta = meta.filter(|m| spec.carries_meta() && !m.is_empty());
    if dest.exists() && !spec.overwrite {
        return Err(Error::msg(format!("{} already exists (use --force to replace it)", dest.display())));
    }
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| Error::Io { path: parent.into(), source: e })?;
        }
    }
    // Without --force, a file that appears at `dest` while this one is being
    // written is left alone too (see `publish`).
    crate::util::write_new_or_replacing(dest, spec.overwrite, |tmp| {
        let mut w = audio::create_with(tmp, spec.format, format, hint, &spec.write, meta)?;
        f(w.as_mut())?;
        w.finish()?;
        then(tmp)
    })
}

// ---------------------------------------------------------------- len

/// One row of `taper len` (like `shntool len`): a file and what it holds.
#[derive(Clone, Debug)]
pub struct LenRow {
    /// The file.
    pub path: PathBuf,
    /// What [`audio::info`] found.
    pub info: AudioInfo,
}

impl LenRow {
    /// `cdr` column: c = not CD quality, b = not on a sector boundary, s = too short to burn.
    /// For audio that isn't CD quality, `b` and `s` don't apply and show as `x`, as in shntool.
    pub fn cdr_flags(&self) -> String {
        let i = &self.info;
        if !i.format.is_cd_quality() {
            return "cxx".into();
        }
        format!(
            "-{}{}",
            if !i.data_len.is_multiple_of(SECTOR_BYTES) { 'b' } else { '-' },
            if i.data_len < MIN_CD_TRACK_BYTES { 's' } else { '-' }
        )
    }
    /// `WAVE` column: h = non-canonical header, e = extra RIFF chunks.
    pub fn wave_flags(&self) -> String {
        let i = &self.info;
        if i.kind != audio::AudioKind::Wav {
            return "--".into();
        }
        format!("{}{}", if i.non_canonical { 'h' } else { '-' }, if i.extra_chunks { 'e' } else { '-' })
    }
    /// `problems` column: 3 = ID3v2 tag, a = not block-aligned, t = truncated, j = junk appended.
    /// shntool can't tell whether a compressed file is truncated or has junk
    /// after it, and shows `x` there; so does taper, unless it found one.
    pub fn problem_flags(&self) -> String {
        let i = &self.info;
        let compressed = !matches!(i.kind, audio::AudioKind::Wav | audio::AudioKind::Aiff);
        let unknown = if compressed { 'x' } else { '-' };
        format!(
            "{}{}-{}{}",
            if i.id3v2 { '3' } else { '-' },
            if !i.block_aligned() { 'a' } else { '-' },
            if i.truncated { 't' } else { unknown },
            if i.trailing_bytes > 0 { 'j' } else { unknown }
        )
    }
    /// CD-quality audio whose length isn't a whole number of CD sectors.
    pub fn has_sbe(&self) -> bool {
        self.info.format.is_cd_quality() && !self.info.data_len.is_multiple_of(SECTOR_BYTES)
    }
}

/// A row per path; files that can't be read keep their error, so one bad
/// file doesn't hide the rest.
pub fn len_rows(paths: &[PathBuf]) -> Vec<(PathBuf, Result<LenRow>)> {
    paths.iter().map(|p| (p.clone(), audio::info(p).map(|info| LenRow { path: p.clone(), info }))).collect()
}

/// Which `len` report to print (xACT's three `len` choices).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LenReport {
    /// A line per file, then the total (`shntool len`).
    #[default]
    Files,
    /// Only the total for the whole set (xACT's "totals only"; note that
    /// `shntool len -t` does the opposite: it leaves the totals line out).
    Totals,
    /// A subtotal per disc, worked out from `d1t01`-style names, then the total.
    ByDisc,
}

/// The disc number in a track name such as `foobar2003-10-31d1t01` or
/// `gd77-05-08d2t03.flac`: the digits of the last `d<n>t<n>` in the name.
pub fn disc_number(path: &Path) -> Option<u32> {
    let name = path.file_stem()?.to_string_lossy().to_lowercase();
    let b = name.as_bytes();
    let mut found = None;
    for i in 0..b.len() {
        if b[i] != b'd' {
            continue;
        }
        let dn = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        let t = i + 1 + dn;
        if dn > 0 && b.get(t) == Some(&b't') && b.get(t + 1).is_some_and(u8::is_ascii_digit) {
            found = name[i + 1..t].parse().ok();
        }
    }
    found
}

const LEN_HEADER: &str = "    length     expanded size    cdr  WAVE problems  fmt   ratio  filename\n";

/// Running totals for a `len` report.
#[derive(Default)]
struct LenTotals {
    len: u64,
    /// The lengths in seconds, added up as shntool does (as floats), for a
    /// total that isn't all CD audio.
    secs: f64,
    size: u64,
    expanded: u64,
    /// Whether any file isn't CD quality: then the total is `m:ss.nnn`.
    not_cd: bool,
    n: usize,
}

impl LenTotals {
    fn add(&mut self, i: &AudioInfo) {
        self.len += i.data_len;
        self.secs += crate::timefmt::exact_seconds(i.data_len, i.format);
        self.size += i.file_size;
        self.expanded += i.data_len + 44;
        self.not_cd |= !i.format.is_cd_quality();
        self.n += 1;
    }
    fn line(&self, label: &str) -> String {
        let len = if self.not_cd {
            crate::timefmt::format_seconds_ms(self.secs)
        } else {
            format_length(self.len, PcmFormat::CD)
        };
        let ratio = self.size as f64 / self.expanded.max(1) as f64;
        let files = if self.n == 1 { "1 file".to_string() } else { format!("{} files", self.n) };
        format!(
            "{} B                            {:>6.4}  ({label}{files})\n",
            len_and_size(&len, !self.not_cd, self.expanded),
            ratio
        )
    }
}

/// The length and expanded-size columns, lined up as shntool does: an
/// `m:ss.ff` length sits one place left of an `m:ss.nnn` one, so the
/// seconds line up whichever a row has.
fn len_and_size(len: &str, cd: bool, expanded: u64) -> String {
    if cd {
        format!("{len:>12} {expanded:>14}")
    } else {
        format!("{len:>13}{expanded:>14}")
    }
}

fn len_line(path: &Path, i: &AudioInfo, r: &LenRow) -> String {
    format!(
        "{} B   {:>3}   {:>2}   {:>5}   {:>4}  {:>6.4}  {}\n",
        len_and_size(&format_length(i.data_len, i.format), i.format.is_cd_quality(), i.data_len + 44),
        r.cdr_flags(),
        r.wave_flags(),
        r.problem_flags(),
        i.kind.name(),
        i.ratio(),
        path.display()
    )
}

fn len_error(e: &Error) -> String {
    format!("{:>12}  error: {}\n", "-", e)
}

/// Render rows the way `shntool len` does.
pub fn format_len_table(rows: &[(PathBuf, Result<LenRow>)]) -> String {
    format_len_report(rows, LenReport::Files)
}

/// Render rows as one of the [`LenReport`]s. Files that couldn't be read
/// are listed with their error in every report.
pub fn format_len_report(rows: &[(PathBuf, Result<LenRow>)], report: LenReport) -> String {
    let mut s = String::from(LEN_HEADER);
    let mut all = LenTotals::default();
    match report {
        LenReport::Files | LenReport::Totals => {
            for (path, row) in rows {
                match row {
                    Ok(r) => {
                        if report == LenReport::Files {
                            s.push_str(&len_line(path, &r.info, r));
                        }
                        all.add(&r.info);
                    }
                    Err(e) => s.push_str(&len_error(e)),
                }
            }
            // shntool prints the totals line even for one file.
            if all.n > 0 {
                s.push_str(&all.line(""));
            }
        }
        LenReport::ByDisc => {
            // Discs in number order; files without a disc number last.
            let mut discs: Vec<(Option<u32>, LenTotals)> = Vec::new();
            for (path, row) in rows {
                match row {
                    Ok(r) => {
                        let d = disc_number(path);
                        match discs.iter_mut().find(|(k, _)| *k == d) {
                            Some((_, t)) => t.add(&r.info),
                            None => {
                                let mut t = LenTotals::default();
                                t.add(&r.info);
                                discs.push((d, t));
                            }
                        }
                        all.add(&r.info);
                    }
                    Err(e) => s.push_str(&len_error(e)),
                }
            }
            discs.sort_by_key(|(d, _)| d.unwrap_or(u32::MAX));
            for (d, t) in &discs {
                let label = match d {
                    Some(d) => format!("disc {d}: "),
                    None => "no disc number: ".into(),
                };
                s.push_str(&t.line(&label));
            }
            if discs.len() > 1 {
                s.push_str(&all.line("total: "));
            }
        }
    }
    s
}

/// Detailed, human-readable description of one file (like `shntool info`).
pub fn format_info(path: &Path, i: &AudioInfo) -> String {
    let f = i.format;
    let mut s = format!(
        "-------------------------------------------------------------------\nFile name:                 {}\n",
        path.display()
    );
    s.push_str(&format!("Handled by:                {} format module\n", i.kind.name()));
    s.push_str(&format!("Length:                    {}\n", format_length(i.data_len, f)));
    s.push_str(&format!("Channels:                  {}\n", f.channels));
    s.push_str(&format!("Bits/sample:               {}\n", f.bits_per_sample));
    s.push_str(&format!("Sample format:             {}\n", if f.float { "IEEE float" } else { "integer PCM" }));
    if let Some(fl) = &i.flac {
        if fl.stored_bits != f.bits_per_sample {
            s.push_str(&format!("Stored bits/sample:        {}\n", fl.stored_bits));
        }
    }
    s.push_str(&format!("Samples/sec:               {}\n", f.sample_rate));
    s.push_str(&format!("Average bytes/sec:         {}\n", f.bytes_per_sec()));
    s.push_str(&format!("Block align:               {}\n", f.block_align()));
    s.push_str(&format!("Header size:               {} bytes\n", i.header_len));
    s.push_str(&format!("Data size:                 {} bytes\n", i.data_len));
    s.push_str(&format!("Total size (header + data): {} bytes\n", i.file_size));
    s.push_str(&format!("Compression ratio:         {:.4}\n", i.ratio()));
    s.push_str(&format!("CD quality properties:     {}\n", if f.is_cd_quality() { "yes" } else { "no" }));
    if f.is_cd_quality() {
        let ok = i.data_len.is_multiple_of(SECTOR_BYTES);
        s.push_str(&format!(
            "Sector boundary:           {}\n",
            if ok { "ok".to_string() } else { format!("not aligned ({} bytes over)", i.data_len % SECTOR_BYTES) }
        ));
        s.push_str(&format!(
            "Long enough to burn:       {}\n",
            if i.data_len >= MIN_CD_TRACK_BYTES { "yes" } else { "no" }
        ));
    }
    if i.kind == audio::AudioKind::Wav {
        s.push_str(&format!("Canonical header:          {}\n", if i.non_canonical { "no" } else { "yes" }));
        s.push_str(&format!("Extra RIFF chunks:         {}\n", if i.extra_chunks { "yes" } else { "no" }));
        s.push_str(&format!("WAVE_FORMAT_EXTENSIBLE:    {}\n", if i.extensible { "yes" } else { "no" }));
    }
    if i.id3v2 {
        s.push_str("ID3v2 tag:                 yes\n");
    }
    if i.truncated {
        s.push_str("Truncated:                 yes\n");
    }
    if i.trailing_bytes > 0 {
        s.push_str(&format!("Junk appended:             {} bytes\n", i.trailing_bytes));
    }
    if i.kind == audio::AudioKind::Shn {
        // Only the table's place and size: checking it means decoding the
        // whole file, which `taper test` and `taper skt check` do.
        let t = match crate::shorten::find(path) {
            Ok(Some((crate::shorten::TableLocation::Appended { .. }, t))) => {
                format!("appended ({} entries)", t.entries.len())
            }
            Ok(Some((crate::shorten::TableLocation::File(p), t))) => {
                format!("{} ({} entries)", p.file_name().unwrap_or_default().to_string_lossy(), t.entries.len())
            }
            Ok(None) => "none".into(),
            Err(e) => format!("unreadable ({e})"),
        };
        s.push_str(&format!("Seek table:                {t}\n"));
    }
    if let Some(fl) = &i.flac {
        s.push_str(&format!(
            "FLAC MD5 (ffp):            {}\n",
            if fl.md5_is_set() { fl.md5_hex() } else { "not set".into() }
        ));
    }
    // What the recorder wrote: BWF, iXML, markers, timecode.
    if let Some(m) = crate::bwf::read_lenient(path) {
        for (k, v) in m.describe() {
            s.push_str(&format!("{:<27}{v}\n", format!("{k}:")));
        }
    }
    s
}

// ---------------------------------------------------------------- convert / strip

/// Decode `input` and write it in `spec.format`: canonical headers with no
/// extra chunks, except the recorder metadata `spec.keep_meta` keeps
/// (`taper strip` keeps none).
///
/// What `input` may become follows [`audio::Source::conversion_problem`]:
/// DSD only becomes lossless PCM, and a lossy file only another lossy
/// format or a WAV for listening. That WAV is 16-bit (TPDF-dithered) at the
/// file's own rate, and is marked inside as decoded from lossy (see
/// [`crate::wav::mark_lossy_origin`]) so that nothing but Convert opens it;
/// [`OutputSpec::convert_path`] also puts the lossy format in its name.
///
/// `dest` may never be `input` itself (or another name for it), even with
/// "Replace existing files": a converted copy replacing its original would
/// lose the original's tags and anything else only it holds.
pub fn convert(input: &Path, dest: &Path, spec: &OutputSpec) -> Result<()> {
    if dest.exists() && crate::util::same_file(input, dest) {
        return Err(Error::format(
            input,
            format!(
                "the converted file would replace this file itself ({}): choose another output folder or format",
                dest.display()
            ),
        ));
    }
    let src = audio::source(input)?;
    if let Some(why) = src.conversion_problem(spec.format) {
        return Err(Error::format(input, why));
    }
    let mut r = audio::open_source(input, &spec.source)?;
    if src.is_lossy() && spec.format == OutputFormat::Wav {
        let origin = match &src {
            audio::Source::Lossy(k) => k.name().to_string(),
            audio::Source::Listening(o) => o.clone(),
            _ => unreachable!(),
        };
        let mut q = Dithered16::new(r);
        let fmt = q.format();
        let len = q.data_len();
        let plain = OutputSpec { keep_meta: crate::bwf::KeepMeta::Drop, ..spec.clone() };
        // The mark goes on before the WAV gets its name, so a listening
        // copy is never found without it (by a failed write, say).
        return write_audio_then(
            dest,
            &plain,
            fmt,
            Some(len),
            None,
            |w| {
                audio::copy_pcm(&mut q, w, None)?;
                Ok(())
            },
            |tmp| crate::wav::mark_lossy_origin(tmp, &origin),
        );
    }
    let fmt = r.format();
    let len = r.data_len();
    let meta = spec.source_meta(input).map(|m| m.for_output(&Segment::whole(fmt, len / fmt.block_align() as u64)));
    write_audio_meta(dest, spec, fmt, Some(len), meta.as_ref(), |w| {
        audio::copy_pcm(r.as_mut(), w, None)?;
        Ok(())
    })
}

/// Float PCM, TPDF-dithered to 16-bit as it is read: a lossy file's
/// listening WAV.
struct Dithered16 {
    inner: Box<dyn PcmRead>,
    format: PcmFormat,
    q: crate::dsp::Quantizer,
    raw: Vec<u8>,
    floats: Vec<f32>,
    pending: Vec<u8>,
    pos: usize,
}

impl Dithered16 {
    fn new(inner: Box<dyn PcmRead>) -> Dithered16 {
        let f = inner.format();
        let format = PcmFormat::int(f.sample_rate, f.channels, 16);
        Dithered16 {
            inner,
            format,
            q: crate::dsp::Quantizer::new(format),
            raw: vec![0; 1 << 16],
            floats: Vec::new(),
            pending: Vec::new(),
            pos: 0,
        }
    }
}

impl PcmRead for Dithered16 {
    fn format(&self) -> PcmFormat {
        self.format
    }
    fn data_len(&self) -> u64 {
        let f = self.inner.format();
        self.inner.data_len() / f.block_align() as u64 * self.format.block_align() as u64
    }
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        while self.pos == self.pending.len() {
            let align = self.inner.format().block_align() as usize;
            let n = audio::read_full(self.inner.as_mut(), &mut self.raw[..(1 << 16) / align * align])?;
            if n == 0 {
                return Ok(0);
            }
            self.floats.clear();
            crate::resample::pcm_to_f32(&self.inner.format(), &self.raw[..n], &mut self.floats);
            self.pending.clear();
            self.pos = 0;
            self.q.quantize(&self.floats, &mut self.pending);
        }
        let n = (self.pending.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

// ---------------------------------------------------------------- join

/// Where `join` adds silence so CD-quality output ends on a sector boundary
/// (shntool join -e, -b and -n).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JoinPad {
    /// Silence after the audio (shntool's default).
    #[default]
    End,
    /// Silence before the audio.
    Beginning,
    /// No padding: the output may end mid-sector.
    None,
}

/// Join `inputs` (all in the same format) end to end into `dest`.
pub fn join(inputs: &[PathBuf], dest: &Path, pad: JoinPad, spec: &OutputSpec) -> Result<()> {
    if inputs.is_empty() {
        return Err(Error::msg("nothing to join"));
    }
    // The joined file may never be one of the files joined, even with
    // "Replace existing files": it is written through a temporary file, so
    // the audio would come out right, but the original would be gone.
    crate::util::check_new_outputs(&[(inputs, dest.to_path_buf())])?;
    let mut readers = Vec::new();
    let mut total = 0;
    for p in inputs {
        let r = audio::open(p)?;
        total += r.data_len();
        readers.push((p, r));
    }
    let fmt = readers[0].1.format();
    for (p, r) in &readers {
        if r.format() != fmt {
            return Err(Error::format(*p, format!("format {} differs from {}", r.format(), fmt)));
        }
    }
    let padding = if fmt.is_cd_quality() && pad != JoinPad::None {
        (SECTOR_BYTES - total % SECTOR_BYTES) % SECTOR_BYTES
    } else {
        0
    };
    let zeros = vec![0u8; padding as usize];
    let align = fmt.block_align() as u64;
    let meta = if spec.carries_meta() { RecorderMeta::read_joined(inputs).ok().flatten() } else { None };
    let meta = meta.map(|m| {
        let start = if pad == JoinPad::Beginning { -((padding / align) as i64) } else { 0 };
        m.for_output(&Segment { start, ..Segment::whole(fmt, (total + padding) / align) })
    });
    write_audio_meta(dest, spec, fmt, Some(total + padding), meta.as_ref(), |w| {
        if pad == JoinPad::Beginning {
            w.write(&zeros)?;
        }
        for (_, r) in readers.iter_mut() {
            audio::copy_pcm(r.as_mut(), w, None)?;
        }
        if pad == JoinPad::End {
            w.write(&zeros)?;
        }
        Ok(())
    })
}

// ---------------------------------------------------------------- split

/// Naming for split output: `%n` track number (2 digits), `%t` title, `%p` performer.
#[derive(Clone, Debug)]
pub struct SplitNames {
    /// Name pattern, without extension.
    pub pattern: String,
    /// Title of each output track, for `%t`.
    pub titles: Vec<Option<String>>,
    /// Performer of each output track, for `%p`.
    pub performers: Vec<Option<String>>,
    /// Number of the first output track.
    pub first: u32,
}

impl Default for SplitNames {
    fn default() -> Self {
        SplitNames { pattern: "split-track%n".into(), titles: vec![], performers: vec![], first: 1 }
    }
}

/// A split track's file name, safe on every system (see
/// [`crate::util::safe_file_name`]); `_` when nothing is left.
pub fn sanitize_file_name(s: &str) -> String {
    let s = crate::util::safe_file_name(s, '-');
    if s.is_empty() {
        "_".into()
    } else {
        s
    }
}

impl SplitNames {
    /// The file name (without extension) for output track `i` (0-based), made
    /// safe for every system.
    pub fn name(&self, i: usize) -> String {
        let num = format!("{:02}", self.first as usize + i);
        let title = self.titles.get(i).cloned().flatten().unwrap_or_else(|| format!("Track {num}"));
        let perf = self.performers.get(i).cloned().flatten().unwrap_or_default();
        let s = self.pattern.replace("%n", &num).replace("%t", &title).replace("%p", &perf);
        sanitize_file_name(&s)
    }
}

/// What the whole show adds to each split track's tags.
#[derive(Clone, Debug, Default)]
pub struct ShowTags {
    /// Album (the show), e.g. "2023-07-14 Red Rocks".
    pub album: Option<String>,
    /// The band; also each track's artist when it has no performer of its own.
    pub artist: Option<String>,
    /// Show date as text ("2023-07-14").
    pub date: Option<String>,
}

/// Tag the files `split` wrote: each gets its title, performer (or the
/// show's artist), the album, album artist and date, and its track number
/// and the total. Tags already there (copied from the source) are kept
/// unless these replace them. Files whose format has no tags are skipped.
/// Returns a line per file that couldn't be tagged.
pub fn tag_split(written: &[PathBuf], names: &SplitNames, show: &ShowTags) -> Vec<String> {
    let total = written.len() as u32;
    let mut problems = Vec::new();
    for (i, path) in written.iter().enumerate() {
        if !crate::tags::supported(path) {
            continue;
        }
        let title = names.titles.get(i).cloned().flatten();
        let artist = names.performers.get(i).cloned().flatten().or_else(|| show.artist.clone());
        let t = crate::tags::TagSet {
            title,
            artist,
            album_artist: show.artist.clone(),
            album: show.album.clone(),
            date: show.date.clone(),
            // Saturating: a cue sheet can start at TRACK 00, or claim a
            // huge number.
            track: Some(names.first.saturating_add(i as u32)),
            track_total: Some(names.first.saturating_add(total).saturating_sub(1)),
            ..Default::default()
        };
        if let Err(e) = crate::tags::write(path, &t, crate::tags::WriteMode::Merge) {
            problems.push(format!("{}: {e}", path.display()));
        }
    }
    problems
}

/// What [`split_checked`] did: the files written, and a warning for each
/// split point that is off a CD sector boundary.
#[derive(Debug, Default)]
pub struct SplitResult {
    pub written: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

/// Split `input` at byte offsets `points` (ascending). Returns the files
/// written. Sector-boundary warnings are dropped; use [`split_checked`] to
/// get them.
pub fn split(input: &Path, points: &[u64], names: &SplitNames, spec: &OutputSpec) -> Result<Vec<PathBuf>> {
    split_checked(input, points, names, spec).map(|r| r.written)
}

/// Like [`split`], and also returns a warning for each split point of a
/// CD-quality file that is not on a CD sector boundary, for the caller to show.
pub fn split_checked(input: &Path, points: &[u64], names: &SplitNames, spec: &OutputSpec) -> Result<SplitResult> {
    let mut warnings = Vec::new();
    let mut r = audio::open(input)?;
    let fmt = r.format();
    let total = r.data_len();
    let mut bounds = vec![0u64];
    for &p in points {
        if p <= *bounds.last().unwrap() {
            return Err(Error::msg(format!("split points must increase (got {p} after {})", bounds.last().unwrap())));
        }
        if p >= total {
            return Err(Error::msg(format!("split point {p} is beyond the end of the audio ({total} bytes)")));
        }
        if fmt.is_cd_quality() && p % SECTOR_BYTES != 0 {
            warnings.push(format!("warning: split point {p} is not on a CD sector boundary"));
        }
        bounds.push(p);
    }
    bounds.push(total);
    let dir = spec.dir.clone().unwrap_or_else(|| input.parent().map(Path::to_path_buf).unwrap_or_default());
    let meta = spec.source_meta(input);
    let align = fmt.block_align() as u64;
    // Every track's name is worked out, and checked, before any is
    // written: no track may land on the file being split (even with
    // "Replace existing files"), and no two on one file (titles that are
    // the same, or become the same once cleaned up for a file name).
    let dests: Vec<PathBuf> =
        (0..bounds.len() - 1).map(|i| dir.join(format!("{}.{}", names.name(i), spec.format.extension()))).collect();
    crate::util::check_track_outputs(input, &dests)?;
    let mut written = Vec::new();
    for (i, dest) in dests.into_iter().enumerate() {
        let len = bounds[i + 1] - bounds[i];
        // Each track's own time reference (where it starts) and markers.
        let seg = Segment { start: (bounds[i] / align) as i64, ..Segment::whole(fmt, len / align) };
        let meta = meta.as_ref().map(|m| m.for_output(&seg));
        write_audio_meta(&dest, spec, fmt, Some(len), meta.as_ref(), |w| {
            let got = audio::copy_pcm(r.as_mut(), w, Some(len))?;
            if got != len {
                return Err(Error::format(input, "audio ended before the last split point"));
            }
            Ok(())
        })?;
        written.push(dest);
    }
    Ok(SplitResult { written, warnings })
}

// ---------------------------------------------------------------- cmp

/// How two files' audio compares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CmpResult {
    /// Same format and every byte of audio the same.
    Identical,
    /// Different sample formats, so the audio can't be compared byte for byte.
    FormatsDiffer(PcmFormat, PcmFormat),
    /// First differing byte of PCM data; `len_a`/`len_b` are the data lengths.
    Differ {
        /// Byte offset into the audio.
        offset: u64,
        /// Audio length of the first file.
        len_a: u64,
        /// Audio length of the second file.
        len_b: u64,
    },
    /// One file is a prefix of the other.
    LengthDiffers {
        /// Audio length of the first file.
        len_a: u64,
        /// Audio length of the second file.
        len_b: u64,
    },
}

/// Compare the decoded audio of two files (like `shntool cmp`): a FLAC and
/// the WAV it was made from compare identical.
pub fn cmp(a: &Path, b: &Path) -> Result<CmpResult> {
    let mut ra = audio::open(a)?;
    let mut rb = audio::open(b)?;
    if ra.format() != rb.format() {
        return Ok(CmpResult::FormatsDiffer(ra.format(), rb.format()));
    }
    let (len_a, len_b) = (ra.data_len(), rb.data_len());
    let mut ba = vec![0u8; 1 << 16];
    let mut bb = vec![0u8; 1 << 16];
    let mut offset = 0u64;
    loop {
        let na = audio::read_full(ra.as_mut(), &mut ba)?;
        let nb = audio::read_full(rb.as_mut(), &mut bb)?;
        let n = na.min(nb);
        if let Some(i) = ba[..n].iter().zip(&bb[..n]).position(|(x, y)| x != y) {
            return Ok(CmpResult::Differ { offset: offset + i as u64, len_a, len_b });
        }
        offset += n as u64;
        if na != nb {
            return Ok(CmpResult::LengthDiffers { len_a: offset + (na - n) as u64, len_b: offset + (nb - n) as u64 });
        }
        if na == 0 {
            return Ok(CmpResult::Identical);
        }
    }
}

// ---------------------------------------------------------------- trim

fn frame_is_silent(frame: &[u8], bytes_per_sample: usize) -> bool {
    if bytes_per_sample == 1 {
        frame.iter().all(|&b| b == 0x80)
    } else {
        frame.iter().all(|&b| b == 0)
    }
}

/// Byte range [start, end) of `input` that remains after trimming digital silence.
/// Like shntool, every silent sample frame is removed. With `sector_aligned`
/// (CD-quality audio only) only whole silent sectors are removed, so no SBEs appear.
pub fn trim_range(input: &Path, begin: bool, end: bool, sector_aligned: bool) -> Result<(u64, u64)> {
    let mut r = audio::open(input)?;
    let fmt = r.format();
    let total = r.data_len();
    let block = fmt.block_align() as usize;
    let bps = fmt.bytes_per_sample() as usize;
    let mut buf = vec![0u8; block * 16384];
    let mut pos = 0u64;
    let mut first: Option<u64> = None;
    let mut last_end = 0u64;
    loop {
        let n = audio::read_full(r.as_mut(), &mut buf)?;
        if n == 0 {
            break;
        }
        for (i, frame) in buf[..n - n % block].chunks_exact(block).enumerate() {
            if !frame_is_silent(frame, bps) {
                let at = pos + (i * block) as u64;
                first.get_or_insert(at);
                last_end = at + block as u64;
            }
        }
        pos += n as u64;
    }
    let Some(first) = first else {
        return Ok((0, 0));
    };
    let (mut s, mut e) = (if begin { first } else { 0 }, if end { last_end } else { total });
    if sector_aligned && fmt.is_cd_quality() {
        s -= s % SECTOR_BYTES;
        if end && e % SECTOR_BYTES != 0 {
            e = (e + SECTOR_BYTES - e % SECTOR_BYTES).min(total);
        }
    }
    Ok((s, e))
}

/// Write `input` to `dest` without its leading (`begin`) and/or trailing
/// (`end`) digital silence. Returns the byte range kept.
pub fn trim(
    input: &Path,
    dest: &Path,
    begin: bool,
    end: bool,
    sector_aligned: bool,
    spec: &OutputSpec,
) -> Result<(u64, u64)> {
    let (s, e) = trim_range(input, begin, end, sector_aligned)?;
    let mut r = audio::open(input)?;
    let fmt = r.format();
    let align = fmt.block_align() as u64;
    let seg = Segment { start: (s / align) as i64, ..Segment::whole(fmt, (e - s) / align) };
    let meta = spec.source_meta(input).map(|m| m.for_output(&seg));
    write_audio_meta(dest, spec, fmt, Some(e - s), meta.as_ref(), |w| {
        skip(r.as_mut(), s)?;
        audio::copy_pcm(r.as_mut(), w, Some(e - s))?;
        Ok(())
    })?;
    Ok((s, e))
}

fn skip(r: &mut dyn PcmRead, mut n: u64) -> Result<()> {
    let mut buf = vec![0u8; 1 << 16];
    while n > 0 {
        let want = (n as usize).min(buf.len());
        let got = r.read(&mut buf[..want])?;
        if got == 0 {
            break;
        }
        n -= got as u64;
    }
    Ok(())
}

// ---------------------------------------------------------------- pad

/// Pad CD-quality audio with silence up to the next sector boundary,
/// at the end (default) or the beginning. Returns bytes of padding added.
pub fn pad(input: &Path, dest: &Path, at_beginning: bool, spec: &OutputSpec) -> Result<u64> {
    let mut r = audio::open(input)?;
    let fmt = r.format();
    if !fmt.is_cd_quality() {
        return Err(Error::format(input, "padding only applies to CD-quality audio"));
    }
    let len = r.data_len();
    let padding = (SECTOR_BYTES - len % SECTOR_BYTES) % SECTOR_BYTES;
    let zeros = vec![0u8; padding as usize];
    let align = fmt.block_align() as u64;
    // Silence before the audio moves the start (and the timecode) earlier.
    let start = if at_beginning { -((padding / align) as i64) } else { 0 };
    let seg = Segment { start, ..Segment::whole(fmt, (len + padding) / align) };
    let meta = spec.source_meta(input).map(|m| m.for_output(&seg));
    write_audio_meta(dest, spec, fmt, Some(len + padding), meta.as_ref(), |w| {
        if at_beginning {
            w.write(&zeros)?;
        }
        audio::copy_pcm(r.as_mut(), w, None)?;
        if !at_beginning {
            w.write(&zeros)?;
        }
        Ok(())
    })?;
    Ok(padding)
}

// ---------------------------------------------------------------- fix (SBE)

/// Which way `fix` moves a track break that is not on a sector boundary
/// (shntool fix -b, -f and -u).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BreakShift {
    /// Back to the previous boundary (default).
    #[default]
    Backward,
    /// Forward to the next boundary.
    Forward,
    /// To the nearest boundary (exactly half way goes forward).
    Nearest,
}

/// Settings for [`plan_fix`].
#[derive(Clone, Debug)]
pub struct FixOptions {
    /// Which way breaks move.
    pub shift: BreakShift,
    /// Do not pad the last file with silence.
    pub no_pad_last: bool,
    /// Suffix added to output names (shntool uses "-fixed"; xACT uses none).
    pub suffix: String,
    /// Also write files that need no change.
    pub write_unchanged: bool,
}

impl Default for FixOptions {
    fn default() -> Self {
        FixOptions { shift: BreakShift::Backward, no_pad_last: false, suffix: String::new(), write_unchanged: false }
    }
}

/// What [`fix`] will write for one input.
#[derive(Clone, Debug)]
pub struct FixPlan {
    /// The input file this output stands for (the fix never replaces it).
    pub input: PathBuf,
    /// Range of the joined audio this output will hold.
    pub start: u64,
    /// End of the range (exclusive).
    pub end: u64,
    /// Bytes of silence added at the end (last file only).
    pub padding: u64,
    /// The output differs from the input (unchanged files are skipped unless asked for).
    pub changed: bool,
}

/// Work out how to move track breaks onto sector boundaries for a set of
/// CD-quality files that play back to back.
pub fn plan_fix(inputs: &[PathBuf], opts: &FixOptions) -> Result<Vec<FixPlan>> {
    if inputs.is_empty() {
        return Err(Error::msg("no files to fix"));
    }
    let mut lens = Vec::new();
    for p in inputs {
        let i = audio::info(p)?;
        if !i.format.is_cd_quality() {
            return Err(Error::format(
                p,
                "sector boundary fixing only applies to CD-quality audio (44.1 kHz, 16-bit, stereo)",
            ));
        }
        lens.push(i.data_len);
    }
    let mut plans = Vec::new();
    let mut orig_start = 0u64;
    let mut new_start = 0u64;
    let total: u64 = lens.iter().sum();
    for (k, p) in inputs.iter().enumerate() {
        let orig_end = orig_start + lens[k];
        let last = k + 1 == inputs.len();
        let new_end = if last {
            total
        } else {
            let rem = orig_end % SECTOR_BYTES;
            if rem == 0 {
                orig_end
            } else {
                let forward = match opts.shift {
                    BreakShift::Backward => false,
                    BreakShift::Forward => true,
                    BreakShift::Nearest => rem >= SECTOR_BYTES / 2,
                };
                if forward {
                    (orig_end + SECTOR_BYTES - rem).min(total)
                } else {
                    orig_end - rem
                }
            }
        };
        let new_end = new_end.max(new_start);
        let padding = if last && !opts.no_pad_last {
            (SECTOR_BYTES - (new_end - new_start) % SECTOR_BYTES) % SECTOR_BYTES
        } else {
            0
        };
        let changed = new_start != orig_start || new_end != orig_end || padding != 0;
        plans.push(FixPlan { input: p.clone(), start: new_start, end: new_end, padding, changed });
        orig_start = orig_end;
        new_start = new_end;
    }
    Ok(plans)
}

/// Run the fix. Returns (plan, output written) per input.
pub fn fix(inputs: &[PathBuf], opts: &FixOptions, spec: &OutputSpec) -> Result<Vec<(FixPlan, Option<PathBuf>)>> {
    let plans = plan_fix(inputs, opts)?;
    // Every output is checked before anything is written. Fixing moves
    // audio across track breaks and pads the last track, so the originals
    // could not be rebuilt from the result: no output may land on any of
    // the files read, even with "Replace existing files" (`--force`), and
    // however the folder is spelled (`.`, `sub/..`, through a link, in
    // other case).
    let writes: Vec<(&[PathBuf], PathBuf)> = plans
        .iter()
        .filter(|p| p.changed || opts.write_unchanged)
        .map(|p| (std::slice::from_ref(&p.input), spec.path_for(&p.input, &opts.suffix)))
        .collect();
    crate::util::check_stream_outputs(inputs, &writes)?;
    // A virtual stream over all inputs in order.
    let mut readers = inputs.iter();
    let mut cur: Option<Box<dyn PcmRead>> = None;
    let mut stream_pos = 0u64;
    let mut buf = vec![0u8; 1 << 16];
    let mut results = Vec::new();
    let mut pending: Vec<(crate::util::TempFile, PathBuf, Option<crate::tags::Saved>)> = Vec::new();
    let mut untagged = Vec::new();

    let mut read_stream = |out: &mut [u8], cur: &mut Option<Box<dyn PcmRead>>| -> Result<usize> {
        loop {
            if cur.is_none() {
                match readers.next() {
                    Some(p) => *cur = Some(audio::open(p)?),
                    None => return Ok(0),
                }
            }
            let n = cur.as_mut().unwrap().read(out)?;
            if n > 0 {
                return Ok(n);
            }
            *cur = None;
        }
    };

    for plan in &plans {
        let len = plan.end - plan.start;
        let write_it = plan.changed || opts.write_unchanged;
        // Advance the stream to plan.start (it never needs to go back).
        while stream_pos < plan.start {
            let want = ((plan.start - stream_pos) as usize).min(buf.len());
            let n = read_stream(&mut buf[..want], &mut cur)?;
            if n == 0 {
                break;
            }
            stream_pos += n as u64;
        }
        if !write_it {
            results.push((plan.clone(), None));
            continue;
        }
        let dest = spec.path_for(&plan.input, &opts.suffix);
        // Two inputs of the same name (d1/t01.wav, d2/t01.wav) into one
        // folder would silently leave only the last.
        if pending.iter().any(|(_, d, _)| *d == dest) {
            return Err(Error::msg(format!(
                "two of the files would both be written to {}: use --suffix, or fix each folder on its own",
                dest.display()
            )));
        }
        // A file already there (never an original, checked above) is
        // replaced only when asked.
        if dest.exists() && !spec.overwrite {
            return Err(Error::msg(format!("{} already exists (use --force to replace it)", dest.display())));
        }
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| Error::Io { path: parent.into(), source: e })?;
            }
        }
        // Write to a temp file; all renames happen after every input is closed
        // (Windows cannot replace a file that is still open for reading).
        // Files waiting in one folder share one handle on it, and each is
        // closed once written (`TempFile::close`), so a long show holds no
        // file per track.
        let mut tmp = match pending.last() {
            Some((prev, _, _)) => prev.sibling(&dest)?,
            None => crate::util::reserve_temp(&dest)?,
        };
        let res = (|| -> Result<()> {
            let mut w = audio::create(tmp.path(), spec.format, PcmFormat::CD, Some(len + plan.padding), &spec.write)?;
            let mut left = len;
            while left > 0 {
                let want = (left as usize).min(buf.len());
                let n = read_stream(&mut buf[..want], &mut cur)?;
                if n == 0 {
                    return Err(Error::msg("audio ended early while fixing"));
                }
                w.write(&buf[..n])?;
                left -= n as u64;
            }
            if plan.padding > 0 {
                w.write(&vec![0u8; plan.padding as usize])?;
            }
            w.finish()
        })();
        // On an error, the temporary files go as they're dropped.
        res.map_err(|e| tmp.relabel(e))?;
        tmp.close();
        // The track keeps its tags (title, VENUE, cover...).
        // WAV and AIFF stay canonical for trading (as in convert): they get
        // tags only from a file of their own kind, which had them already.
        let same_kind = |p: &Path| p.extension().map(|e| e.to_ascii_lowercase());
        let keep = spec.format.holds_tags()
            && (!matches!(spec.format, OutputFormat::Wav | OutputFormat::Aiff)
                || same_kind(&plan.input) == same_kind(&dest));
        let saved = if keep {
            crate::tags::Saved::read(&plan.input).unwrap_or_else(|e| {
                untagged.push(format!("{}: {e}", dest.display()));
                None
            })
        } else {
            None
        };
        pending.push((tmp, dest.clone(), saved));
        stream_pos += len;
        results.push((plan.clone(), Some(dest)));
    }
    drop(cur);
    for (tmp, dest, saved) in pending {
        crate::util::publish(tmp, &dest, spec.overwrite)?;
        if let Some(saved) = saved {
            if let Err(e) = saved.write(&dest) {
                untagged.push(format!("{}: {e}", dest.display()));
            }
        }
    }
    if !untagged.is_empty() {
        return Err(Error::msg(format!(
            "the sector boundaries were fixed, but tags weren't copied to {}",
            untagged.join("; ")
        )));
    }
    Ok(results)
}

// ---------------------------------------------------------------- hashing

/// MD5 of the decoded PCM data (what `shntool hash` and .st5 files use).
pub fn pcm_md5(path: &Path) -> Result<[u8; 16]> {
    let mut r = audio::open(path)?;
    let mut h = Md5::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

// ---------------------------------------------------------------- DSP

/// Read `input` as interleaved floats in whole frames, `f` once per chunk.
fn read_floats(r: &mut dyn audio::PcmRead, mut f: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
    let fmt = r.format();
    let align = fmt.block_align() as usize;
    let mut buf = vec![0u8; align * 16384];
    let mut floats = Vec::new();
    loop {
        let n = audio::read_full(r, &mut buf)?;
        let whole = n / align * align;
        if whole > 0 {
            floats.clear();
            crate::resample::pcm_to_f32(&fmt, &buf[..whole], &mut floats);
            f(&floats)?;
        }
        if n < buf.len() {
            return Ok(());
        }
    }
}

/// Sample format for `resample`: integer bits, or 32/64-bit float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleFormat {
    /// Bits per sample: 8, 16, 24 or 32 (or 64 for float).
    pub bits: u16,
    /// IEEE floating point instead of integers.
    pub float: bool,
}

impl std::str::FromStr for SampleFormat {
    type Err = String;
    /// `8`, `16`, `24`, `32` (integer) or `32f` / `float` / `64f`.
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "8" | "16" | "24" | "32" => Ok(SampleFormat { bits: s.parse().unwrap(), float: false }),
            "32f" | "f32" | "float" => Ok(SampleFormat { bits: 32, float: true }),
            "64f" | "f64" | "double" => Ok(SampleFormat { bits: 64, float: true }),
            _ => Err(format!("bad sample format {s:?} (use 8, 16, 24, 32 or 32f)")),
        }
    }
}

/// Change sample rate and/or sample format (with TPDF dither when going to
/// fewer integer bits).
pub fn resample(
    input: &Path,
    dest: &Path,
    rate: Option<u32>,
    sample: Option<SampleFormat>,
    spec: &OutputSpec,
) -> Result<()> {
    resample_dithered(input, dest, rate, sample, crate::dsp::Dither::Tpdf, spec)
}

/// `resample` with a choice of dither for integer output.
pub fn resample_dithered(
    input: &Path,
    dest: &Path,
    rate: Option<u32>,
    sample: Option<SampleFormat>,
    dither: crate::dsp::Dither,
    spec: &OutputSpec,
) -> Result<()> {
    let mut r = audio::open(input)?;
    let src = r.format();
    let out = PcmFormat {
        sample_rate: rate.unwrap_or(src.sample_rate),
        bits_per_sample: sample.map_or(src.bits_per_sample, |s| s.bits),
        float: sample.map_or(src.float, |s| s.float),
        ..src
    };
    out.validate().map_err(|m| Error::format(input, m))?;
    if !(8000..=768_000).contains(&out.sample_rate) {
        return Err(Error::format(input, "sample rate must be between 8000 and 768000 Hz"));
    }
    if out.sample_rate != src.sample_rate {
        crate::resample::Resampler::check(src.sample_rate, out.sample_rate).map_err(|m| Error::format(input, m))?;
    }
    let frames = r.data_len() / src.block_align() as u64;
    let mut rs = (out.sample_rate != src.sample_rate)
        .then(|| crate::resample::Resampler::new(src.sample_rate, out.sample_rate, src.channels as usize));
    let out_frames = rs.as_ref().map_or(frames, |rs| rs.output_len(frames));
    let mut q = crate::dsp::Quantizer::with_dither(out, dither);
    let seg = Segment { same_audio: false, ..Segment::whole(out, out_frames) };
    let meta = spec.source_meta(input).map(|m| m.for_output(&seg));
    write_audio_meta(dest, spec, out, Some(out_frames * out.block_align() as u64), meta.as_ref(), |w| {
        let mut tmp = Vec::new();
        let mut bytes = Vec::new();
        read_floats(r.as_mut(), |chunk| {
            bytes.clear();
            match &mut rs {
                Some(rs) => {
                    tmp.clear();
                    rs.process(chunk, &mut tmp);
                    q.quantize(&tmp, &mut bytes);
                }
                None => q.quantize(chunk, &mut bytes),
            }
            w.write(&bytes)
        })?;
        if let Some(rs) = &mut rs {
            tmp.clear();
            rs.finish(&mut tmp);
            bytes.clear();
            q.quantize(&tmp, &mut bytes);
            w.write(&bytes)?;
        }
        Ok(())
    })
}

/// Undo CD/DAT pre-emphasis (50/15 µs).
pub fn deemphasize(input: &Path, dest: &Path, spec: &OutputSpec) -> Result<()> {
    let mut r = audio::open(input)?;
    let fmt = r.format();
    let len = r.data_len();
    let mut de = crate::dsp::Deemphasis::new(fmt);
    let mut q = crate::dsp::Quantizer::new(fmt);
    let seg = Segment { same_audio: false, ..Segment::whole(fmt, len / fmt.block_align() as u64) };
    let meta = spec.source_meta(input).map(|m| m.for_output(&seg));
    write_audio_meta(dest, spec, fmt, Some(len), meta.as_ref(), |w| {
        let mut work = Vec::new();
        let mut bytes = Vec::new();
        read_floats(r.as_mut(), |chunk| {
            work.clear();
            work.extend_from_slice(chunk);
            de.process(&mut work);
            bytes.clear();
            q.quantize(&work, &mut bytes);
            w.write(&bytes)
        })
    })
}

/// Measure a file's loudness and peak for ReplayGain.
pub fn loudness(input: &Path) -> Result<crate::dsp::Loudness> {
    let mut r = audio::open(input)?;
    let mut m = crate::dsp::LoudnessMeter::new(r.format());
    read_floats(r.as_mut(), |chunk| {
        m.process(chunk);
        Ok(())
    })?;
    Ok(m.finish())
}

// ---------------------------------------------------------------- rename

/// Characters not allowed in file names on at least one of Windows, macOS
/// and Linux.
/// A tag value going into a renamed file's name: separators and other
/// characters Windows forbids become `_`, so a title like `AC/DC` can't
/// add a folder level. The whole name then goes through
/// [`crate::util::safe_file_name`].
fn clean_name_part(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

/// New names for `files` (kept in their folders, extensions kept) from a
/// pattern. Tokens: `%a` artist, `%b` album, `%t` title, `%n` track number
/// (2 digits; position in the list when untagged), `%d` disc, `%y` date,
/// `%i` position in the list (2 digits), `%f` the current name, `%%` a percent sign.
pub fn rename_plan(files: &[PathBuf], pattern: &str) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut plan = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let t = if crate::tags::supported(f) { crate::tags::read(f)? } else { Default::default() };
        let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut name = String::new();
        let mut chars = pattern.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                name.push(c);
                continue;
            }
            let need = |v: &Option<String>, what: &str| {
                v.clone().ok_or_else(|| Error::format(f, format!("no {what} tag for the rename pattern")))
            };
            let part = match chars.next() {
                Some('a') => need(&t.artist, "artist")?,
                Some('b') => need(&t.album, "album")?,
                Some('t') => need(&t.title, "title")?,
                Some('y') => need(&t.date, "date")?,
                Some('n') => format!("{:02}", t.track.unwrap_or(i as u32 + 1)),
                Some('d') => t.disc.unwrap_or(1).to_string(),
                Some('i') => format!("{:02}", i + 1),
                Some('f') => stem.clone(),
                Some('%') => "%".into(),
                other => return Err(Error::msg(format!("unknown rename token %{}", other.unwrap_or(' ')))),
            };
            name.push_str(&clean_name_part(&part));
        }
        let name = crate::util::safe_file_name(&name, '_');
        if name.is_empty() {
            return Err(Error::format(f, "the rename pattern gives an empty name"));
        }
        let mut dest = f.with_file_name(name);
        if let Some(ext) = f.extension() {
            let mut s = dest.into_os_string();
            s.push(".");
            s.push(ext);
            dest = PathBuf::from(s);
        }
        plan.push((f.clone(), dest));
    }
    let mut seen = std::collections::HashSet::new();
    for (src, dest) in &plan {
        let key = dest.to_string_lossy().to_lowercase();
        if !seen.insert(key) {
            return Err(Error::format(dest, "two files would get this name"));
        }
        // Moving onto a file outside the set would destroy it.
        if dest != src && dest.exists() && !plan.iter().any(|(s, _)| crate::util::same_file(s, dest)) {
            return Err(Error::format(dest, "already exists"));
        }
    }
    Ok(plan)
}

/// Whether `a` and `b` are the same file (after resolving links), or the
/// same path when either doesn't exist.
pub fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Carry out a plan from `rename_plan`, safely even when names swap
/// (`a`→`b` and `b`→`a`).
///
/// Every file is first moved to a temporary hidden name, then to its new
/// name, so no step lands on a name another file still has. If a step fails
/// (a file is locked by another program on Windows, a disk error), the files
/// not yet renamed are put back under their old names, so nothing is left
/// behind under a temporary name; the error is still returned.
pub fn rename_apply(plan: &[(PathBuf, PathBuf)]) -> Result<()> {
    let moves: Vec<_> = plan.iter().filter(|(s, d)| s != d).collect();
    let mut temps: Vec<PathBuf> = Vec::new();
    for (i, (src, _)) in moves.iter().enumerate() {
        let tmp = src.with_file_name(format!(".taper-rename-{i}-{}", std::process::id()));
        if let Err(e) = std::fs::rename(src, &tmp) {
            // Undo the moves to temporary names made so far.
            for (t, (s, _)) in temps.iter().zip(&moves) {
                let _ = std::fs::rename(t, s);
            }
            return Err(Error::Io { path: src.clone(), source: e });
        }
        temps.push(tmp);
    }
    for (k, (tmp, (_, dest))) in temps.iter().zip(&moves).enumerate() {
        if let Err(e) = std::fs::rename(tmp, dest) {
            // Files from here on haven't reached their new names: give them
            // their old names back, unless another file already took that
            // name (a swap); rename would replace it on macOS and Linux.
            let mut stranded = Vec::new();
            for (t, (s, _)) in temps.iter().zip(&moves).skip(k) {
                if s.exists() || std::fs::rename(t, s).is_err() {
                    stranded.push(t.display().to_string());
                }
            }
            if !stranded.is_empty() {
                return Err(Error::msg(format!(
                    "couldn't rename {} ({e}); these files are left under temporary names: {}",
                    dest.display(),
                    stranded.join(", ")
                )));
            }
            return Err(Error::Io { path: dest.clone(), source: e });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_numbers_from_track_names() {
        let d = |s: &str| disc_number(Path::new(s));
        assert_eq!(d("foobar2003-10-31d1t01.flac"), Some(1));
        assert_eq!(d("/shows/gd77-05-08d2t03.wav"), Some(2));
        assert_eq!(d("ph1997-11-22.sbd.d3t12.shn"), Some(3));
        assert_eq!(d("Dead2003-10-31D10T01.flac"), Some(10));
        assert_eq!(d("gd77-05-08t03.flac"), None);
        assert_eq!(d("dt01.flac"), None);
        assert_eq!(d("drums d1.wav"), None);
    }
}
