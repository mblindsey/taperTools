//! The info file's generated lines: what the show was recorded in
//! ("Recorded @") and what these files are ("Seeded @"). (What TaperTools
//! did to the audio goes in the Seed notes, see
//! [`crate::project::Project::seed_notes`].) They are written in the
//! words etree and the Live Music Archive use, and they are only defaults:
//! a value typed in Show info, or a line changed in a hand-edited info
//! file, wins (see [`crate::infofile::refresh_lines`]).
//!
//! A multitrack field recorder (Sound Devices, Zoom, Tascam...) writes a
//! "poly WAV" holding every input as an isolated ("ISO") track. A taper
//! often uses two of those ISO tracks as the show's left and right, either
//! straight from the poly WAV (the Files tab's "Edit these channels in the
//! Editor") or from ISO files exported from it first. [`Source::read`]
//! finds that out from the files themselves, so the Recorded @ line names
//! the poly WAV and the tracks used rather than one mono file.

use std::path::{Path, PathBuf};

use crate::effects::Track;
use crate::format::{OutputFormat, PcmFormat};
use crate::lossy::Mp3Mode;
use crate::project::{Processing, RenderSettings};

/// "48", "44.1", "88.2": a sample rate in kHz as tapers write it.
pub fn khz(rate: u32) -> String {
    let v = rate as f64 / 1000.0;
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

/// "16-bit", "32-bit float".
pub fn depth(f: PcmFormat) -> String {
    format!("{}-bit{}", f.bits_per_sample, if f.float { " float" } else { "" })
}

/// "mono", "stereo", "6 channels".
pub fn channels(n: u16) -> String {
    match n {
        1 => "mono".into(),
        2 => "stereo".into(),
        n => format!("{n} channels"),
    }
}

/// One input of the recording, as the recorder wrote it.
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    /// The channels it adds to the recording (counted across all inputs).
    pub channels: u16,
    /// The ISO tracks of a poly WAV it holds: 1-based track numbers and
    /// the names the recorder gave them (empty when it gave none).
    pub iso: Vec<(usize, String)>,
}

/// What the recording's files say about how the show was recorded: read
/// from their headers once ([`Source::read`]), then described as often as
/// needed ([`Source::recorded_line`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// "WAV", "FLAC"...
    pub kind: String,
    /// The recorder wrote Broadcast WAV metadata (`bext`).
    pub bwf: bool,
    /// The format of the recorder's file: for ISO tracks, of the poly WAV
    /// they came from.
    pub format: PcmFormat,
    /// The channels of the poly WAV the ISO tracks came from, if they did.
    pub poly: Option<u16>,
    /// The recording's inputs, in order (each track of the recording).
    pub inputs: Vec<Input>,
    /// Frames in the recording (the first track, its parts end to end).
    pub frames: u64,
}

impl Source {
    /// Read how `rec` was recorded from its files' headers (and, for ISO
    /// files exported from a poly WAV, from that poly WAV beside them).
    pub fn read(rec: &crate::project::Recording) -> Option<Source> {
        let tracks: Vec<&Vec<PathBuf>> = rec.layout.iter().filter(|t| !t.is_empty()).collect();
        let first = tracks.first()?.first()?;
        let a = crate::audio::info(first).ok()?;
        let bwf = |p: &Path| {
            crate::bwf::RecorderMeta::read(p).ok().flatten().is_some_and(|m| m.bext.is_some() || m.ixml.is_some())
        };
        let frames = tracks[0]
            .iter()
            .filter_map(|f| crate::audio::info(f).ok())
            .map(|i| i.data_len / i.format.block_align().max(1) as u64)
            .sum();
        // Some channels of one poly WAV, picked in the Files tab.
        if let (Some(sel), [only]) = (&rec.channels, tracks.as_slice()) {
            let poly = a.format.channels > 2;
            let inputs = if poly {
                let names = crate::polywav::track_names(&only[0]).unwrap_or_default();
                let name = |c: usize| names.iter().find(|(i, _)| *i == c).map(|(_, n)| n.clone()).unwrap_or_default();
                sel.iter().map(|&c| Input { channels: 1, iso: vec![(c + 1, name(c))] }).collect()
            } else {
                vec![Input { channels: sel.len() as u16, iso: Vec::new() }]
            };
            return Some(Source {
                kind: a.kind.name().to_uppercase(),
                bwf: bwf(first),
                format: a.format,
                poly: poly.then_some(a.format.channels),
                inputs,
                frames,
            });
        }
        let mut inputs = Vec::new();
        let mut poly: Option<(PathBuf, PcmFormat)> = None;
        let mut all_iso = true;
        for t in &tracks {
            let f = &t[0];
            let Ok(i) = crate::audio::info(f) else { return None };
            match iso_origin(f, i.format, i.data_len) {
                Some((p, fmt, chans)) if poly.as_ref().map_or(true, |(q, _)| *q == p) => {
                    let names = crate::polywav::track_names(&p).unwrap_or_default();
                    let iso = chans
                        .iter()
                        .map(|&c| {
                            (c + 1, names.iter().find(|(n, _)| *n == c).map(|(_, s)| s.clone()).unwrap_or_default())
                        })
                        .collect();
                    inputs.push(Input { channels: i.format.channels, iso });
                    poly = Some((p, fmt));
                }
                _ => {
                    all_iso = false;
                    inputs.push(Input { channels: i.format.channels, iso: Vec::new() });
                }
            }
        }
        match poly.filter(|_| all_iso) {
            Some((p, fmt)) => Some(Source {
                kind: crate::audio::info(&p).map(|i| i.kind.name().to_uppercase()).unwrap_or_else(|_| "WAV".into()),
                bwf: bwf(&p),
                format: fmt,
                poly: Some(fmt.channels),
                inputs,
                frames,
            }),
            None => Some(Source {
                kind: a.kind.name().to_uppercase(),
                bwf: bwf(first),
                format: a.format,
                poly: None,
                inputs: inputs.into_iter().map(|i| Input { iso: Vec::new(), ..i }).collect(),
                frames,
            }),
        }
    }

    /// The channels of the recording, all inputs together.
    pub fn channels(&self) -> u16 {
        self.inputs.iter().map(|i| i.channels).sum()
    }

    /// The Recorded @ line: the recorder's file format, then what was used
    /// of it and how it reaches the left and right of these files. For
    /// example "WAV (BWF), 32-bit float / 48 kHz, 4-track poly WAV, ISO
    /// tracks 3 (Ch1) and 4 (Ch2) as L/R".
    pub fn recorded_line(&self, pr: &Processing) -> String {
        let kind = if self.bwf && self.kind == "WAV" { "WAV (BWF)".to_string() } else { self.kind.clone() };
        let mut line = format!("{kind}, {} / {} kHz", depth(self.format), khz(self.format.sample_rate));
        let isos: Vec<&(usize, String)> = self.inputs.iter().flat_map(|i| &i.iso).collect();
        if let Some(n) = self.poly {
            line += &format!(", {n}-track poly WAV");
            // Every track, in the recorder's order, is the whole file.
            let whole = isos.len() == n as usize && isos.iter().enumerate().all(|(i, (t, _))| *t == i + 1);
            if !isos.is_empty() && !whole {
                let named: Vec<String> = isos
                    .iter()
                    .map(
                        |(t, name)| {
                            if name.trim().is_empty() {
                                t.to_string()
                            } else {
                                format!("{t} ({})", name.trim())
                            }
                        },
                    )
                    .collect();
                let list = and_list(&named);
                line += &format!(", ISO track{} {list}", if isos.len() == 1 { "" } else { "s" });
                if let Some(r) = self.routing(pr) {
                    line += &format!(" {r}");
                }
            }
            return line;
        }
        match self.inputs.as_slice() {
            [one] => line += &format!(", {}", channels(one.channels)),
            many => {
                let all_mono = many.iter().all(|i| i.channels == 1);
                if all_mono {
                    line += &format!(", {} mono files", many.len());
                } else {
                    line += &format!(", {} files ({} channels)", many.len(), self.channels());
                }
                if let Some(r) = self.routing(pr) {
                    line += &format!(" {r}");
                }
            }
        }
        line
    }

    /// How the recording's channels make these files' channels, when that
    /// is simple to say: "as L/R", "mixed to mono", "mixed to stereo".
    fn routing(&self, pr: &Processing) -> Option<String> {
        if pr.mono {
            return Some("mixed to mono".into());
        }
        let n = self.channels() as usize;
        if pr.mixer_on && !pr.tracks.is_empty() {
            let active = active_tracks(&pr.tracks);
            let hard = |t: &Track, side: f64| t.pan.is_some_and(|p| p * side >= 0.99);
            // One stereo track, balanced in the centre: the pair as it is.
            if let [t] = active.as_slice() {
                if t.right.is_some() && n == 2 && !t.pan.is_some_and(|p| p.abs() >= 0.01) {
                    let as_lr = if t.channel < t.right.unwrap_or(0) { "as L/R" } else { "as R/L" };
                    return Some(if t.mono { "L/R folded to mono".into() } else { as_lr.into() });
                }
            }
            if let [a, b] = active.as_slice() {
                if a.channel != b.channel && n == 2 {
                    if hard(a, -1.0) && hard(b, 1.0) {
                        return Some(if a.channel < b.channel { "as L/R" } else { "as R/L" }.into());
                    }
                    if hard(a, 1.0) && hard(b, -1.0) {
                        return Some(if a.channel < b.channel { "as R/L" } else { "as L/R" }.into());
                    }
                }
            }
            return Some(if active.len() == 1 { "panned in stereo".into() } else { "mixed to stereo".into() });
        }
        // Without the mixer, the channels are written side by side.
        let separate = self.poly.is_some() || self.inputs.iter().all(|i| i.channels == 1);
        (n == 2 && separate).then(|| "as L/R".into())
    }
}

/// The mixer's tracks that are heard: unmuted, and soloed when any is.
fn active_tracks(tracks: &[Track]) -> Vec<&Track> {
    let solo = tracks.iter().any(|t| t.solo);
    tracks.iter().filter(|t| !t.mute && (!solo || t.solo)).collect()
}

/// "a", "a and b", "a, b and c".
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The poly WAV an ISO file was exported from, its format and the
/// channels (0-based) the ISO file holds, when the file is named the way
/// [`crate::polywav::split`] and recorders name them
/// (`<poly stem>_<channels>[_<track names>]`, channels like `3` or `3-4`)
/// and a poly WAV of that name sits beside it, with more channels, the
/// same sample rate and the same length.
pub fn iso_origin(path: &Path, fmt: PcmFormat, data_len: u64) -> Option<(PathBuf, PcmFormat, Vec<usize>)> {
    let stem = path.file_stem()?.to_str()?;
    let dir = path.parent()?;
    let frames = data_len / fmt.block_align().max(1) as u64;
    let parts: Vec<&str> = stem.split('_').collect();
    let siblings: Vec<PathBuf> = std::fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir })
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    for i in 1..parts.len() {
        let Some(chans) = parse_channels(parts[i]) else { continue };
        if chans.len() != fmt.channels as usize {
            continue;
        }
        let base = parts[..i].join("_");
        for s in &siblings {
            let same_stem = s.file_stem().and_then(|x| x.to_str()).is_some_and(|x| x == base);
            let audio_ext = s
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| ["wav", "rf64", "w64", "flac"].contains(&x.to_ascii_lowercase().as_str()));
            if !same_stem || !audio_ext || s == path {
                continue;
            }
            let Ok(p) = crate::audio::info(s) else { continue };
            let pf = p.format;
            let p_frames = p.data_len / pf.block_align().max(1) as u64;
            if pf.channels as usize > *chans.iter().max()?
                && pf.channels > fmt.channels
                && pf.sample_rate == fmt.sample_rate
                && p_frames == frames
            {
                return Some((s.clone(), pf, chans));
            }
        }
    }
    None
}

/// `3` → [2], `3-4` → [2, 3] (1-based in the name, 0-based out).
fn parse_channels(s: &str) -> Option<Vec<usize>> {
    let v: Option<Vec<usize>> = s.split('-').map(|n| n.parse::<usize>().ok().filter(|&n| n >= 1)).collect();
    v.filter(|v| !v.is_empty() && v.len() <= 64).map(|v| v.into_iter().map(|n| n - 1).collect())
}

/// LAME's average bitrate for a VBR quality, from its documentation.
fn lame_vbr_kbps(q: u8) -> u32 {
    [245, 225, 190, 175, 165, 130, 115, 100, 85, 65][q.min(9) as usize]
}

/// Vorbis's nominal bitrate for a quality (at 44.1 kHz stereo).
fn vorbis_kbps(q: f32) -> u32 {
    let table = [
        (-1.0, 45),
        (0.0, 64),
        (1.0, 80),
        (2.0, 96),
        (3.0, 112),
        (4.0, 128),
        (5.0, 160),
        (6.0, 192),
        (7.0, 224),
        (8.0, 256),
        (9.0, 320),
        (10.0, 500),
    ];
    table.iter().min_by(|a, b| (a.0 - q).abs().total_cmp(&(b.0 - q).abs())).map_or(192, |t| t.1)
}

/// The format and its encoder settings as tapers write them: "FLAC
/// (level 8)", "MP3 (LAME V0 VBR, ~245 kbps)", "Ogg Vorbis (q6, ~192
/// kbps)".
pub fn format_name(r: &RenderSettings) -> String {
    match r.output_format() {
        OutputFormat::Flac => format!("FLAC (level {})", r.flac_level.min(8)),
        OutputFormat::Mp3 => match r.mp3.parse::<Mp3Mode>().unwrap_or(Mp3Mode::Vbr(0)) {
            Mp3Mode::Vbr(q) => format!("MP3 (LAME V{q} VBR, ~{} kbps)", lame_vbr_kbps(q)),
            Mp3Mode::Cbr(k) => format!("MP3 (LAME {k} kbps CBR)"),
        },
        OutputFormat::Ogg => {
            let q = r.vorbis_quality;
            let qs = if q.fract() == 0.0 { format!("{q:.0}") } else { format!("{q:.1}") };
            format!("Ogg Vorbis (q{qs}, ~{} kbps)", vorbis_kbps(q))
        }
        OutputFormat::Opus => format!("Opus ({} kbps)", r.opus_kbps),
        OutputFormat::Aac => format!("AAC ({} kbps)", crate::aac::bit_rate(r.aac_kbps)),
        OutputFormat::WavPack => "WavPack".into(),
        OutputFormat::Ape => "Monkey's Audio (APE)".into(),
        OutputFormat::Shn => "Shorten (SHN)".into(),
        OutputFormat::Alac => "ALAC".into(),
        OutputFormat::W64 => "Wave64".into(),
        f => f.label().to_string(),
    }
}

/// The Seeded @ line for files written as `fmt`: "FLAC (level 8), 16-bit
/// / 44.1 kHz, stereo", "MP3 (LAME V0 VBR, ~245 kbps), 48 kHz, stereo".
/// A lossy file has no bit depth, so none is given.
pub fn seeded_line(r: &RenderSettings, fmt: PcmFormat) -> String {
    let depth = if r.output_format().is_lossy() { String::new() } else { format!("{} / ", depth(fmt)) };
    format!("{}, {depth}{} kHz, {}", format_name(r), khz(fmt.sample_rate), channels(fmt.channels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bwf::{KeepMeta, RecorderMeta};
    use crate::effects::Track;
    use crate::ops::OutputSpec;
    use crate::project::Recording;

    const FLOAT4: PcmFormat = PcmFormat { sample_rate: 48000, channels: 4, bits_per_sample: 32, float: true };

    /// A MixPre-style 4-track poly WAV (BWF with an iXML track list):
    /// MixL, MixR, Ch1, Ch2.
    fn poly(dir: &Path) -> PathBuf {
        let path = dir.join("MixPre-002.WAV");
        let names = ["MixL", "MixR", "Ch1", "Ch2"];
        let tracks: String = names
            .iter()
            .enumerate()
            .map(|(i, n)| format!("<TRACK><CHANNEL_INDEX>{0}</CHANNEL_INDEX><INTERLEAVE_INDEX>{0}</INTERLEAVE_INDEX><NAME>{n}</NAME></TRACK>", i + 1))
            .collect();
        let meta = RecorderMeta {
            sample_rate: 48000,
            ixml: Some(format!("<BWFXML><TRACK_LIST><TRACK_COUNT>4</TRACK_COUNT>{tracks}</TRACK_LIST></BWFXML>")),
            ..Default::default()
        };
        let spec = OutputSpec { keep_meta: KeepMeta::All, ..Default::default() };
        let frames = 4800usize;
        let mut data = Vec::with_capacity(frames * 16);
        for i in 0..frames {
            for c in 0..4 {
                data.extend_from_slice(&((i as f32 * 0.001 * (c + 1) as f32).sin() * 0.1).to_le_bytes());
            }
        }
        crate::ops::write_audio_meta(&path, &spec, FLOAT4, Some(data.len() as u64), Some(&meta), |w| w.write(&data))
            .unwrap();
        path
    }

    fn lr_mixer() -> Processing {
        Processing {
            mixer_on: true,
            tracks: vec![Track { pan: Some(-1.0), ..Track::new(0) }, Track { pan: Some(1.0), ..Track::new(1) }],
            ..Default::default()
        }
    }

    #[test]
    fn channels_picked_from_a_poly_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = poly(dir.path());
        let rec = Recording { layout: vec![vec![p]], channels: Some(vec![2, 3]) };
        let s = Source::read(&rec).unwrap();
        let want = "WAV (BWF), 32-bit float / 48 kHz, 4-track poly WAV, ISO tracks 3 (Ch1) and 4 (Ch2) as L/R";
        assert_eq!(s.recorded_line(&Processing::default()), want);
        assert_eq!(s.recorded_line(&lr_mixer()), want);
        let mono = Processing { mono: true, ..Default::default() };
        assert!(s.recorded_line(&mono).ends_with("4 (Ch2) mixed to mono"));
    }

    #[test]
    fn iso_files_exported_from_a_poly_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = poly(dir.path());
        // Exported as the Files tab does: plain WAV, one mono file each.
        let made = crate::polywav::split(&p, &[vec![2], vec![3]], &OutputSpec::default()).unwrap();
        assert!(made[0].file_name().unwrap().to_str().unwrap().starts_with("MixPre-002_3_Ch1"));
        let rec = Recording { layout: made.iter().map(|m| vec![m.clone()]).collect(), channels: None };
        let s = Source::read(&rec).unwrap();
        assert_eq!(s.poly, Some(4));
        assert_eq!(
            s.recorded_line(&lr_mixer()),
            "WAV (BWF), 32-bit float / 48 kHz, 4-track poly WAV, ISO tracks 3 (Ch1) and 4 (Ch2) as L/R"
        );
        // Panned the other way round.
        let mut swapped = lr_mixer();
        swapped.tracks[0].pan = Some(1.0);
        swapped.tracks[1].pan = Some(-1.0);
        assert!(s.recorded_line(&swapped).ends_with("as R/L"), "{}", s.recorded_line(&swapped));
        // Without its poly WAV beside it, an ISO file is just a mono file.
        std::fs::remove_file(&p).unwrap();
        let s = Source::read(&rec).unwrap();
        assert_eq!(s.recorded_line(&lr_mixer()), "WAV, 32-bit float / 48 kHz, 2 mono files as L/R");
        let one = Recording { layout: vec![vec![made[0].clone()]], channels: None };
        assert_eq!(
            Source::read(&one).unwrap().recorded_line(&Processing::default()),
            "WAV, 32-bit float / 48 kHz, mono"
        );
    }

    #[test]
    fn seeded_lines_name_the_encoder_settings() {
        let stereo = |rate, bits| PcmFormat { sample_rate: rate, channels: 2, bits_per_sample: bits, float: false };
        let r =
            |format: &str, mp3: &str| RenderSettings { format: format.into(), mp3: mp3.into(), ..Default::default() };
        assert_eq!(seeded_line(&r("mp3", "V0"), stereo(48000, 16)), "MP3 (LAME V0 VBR, ~245 kbps), 48 kHz, stereo");
        assert_eq!(seeded_line(&r("mp3", "320"), stereo(44100, 16)), "MP3 (LAME 320 kbps CBR), 44.1 kHz, stereo");
        assert_eq!(seeded_line(&r("flac", "V0"), stereo(44100, 16)), "FLAC (level 8), 16-bit / 44.1 kHz, stereo");
        assert_eq!(seeded_line(&r("ogg", "V0"), stereo(48000, 16)), "Ogg Vorbis (q6, ~192 kbps), 48 kHz, stereo");
        let mono = PcmFormat { channels: 1, ..stereo(96000, 24) };
        assert_eq!(seeded_line(&r("wv", "V0"), mono), "WavPack, 24-bit / 96 kHz, mono");
    }
}
