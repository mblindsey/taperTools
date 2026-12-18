//! Cue sheet parsing and generation.
//!
//! A cue sheet is a small text file describing the tracks of a CD image:
//! `FILE` lines name the audio, `TRACK` starts each track and `INDEX 01 mm:ss:ff`
//! gives where it starts (`ff` counts CD frames, 1/75 second; `INDEX 00` marks
//! the start of a pregap). Tapers use them to split a whole-set recording
//! into tracks, and CD burners use them to put track marks on a disc.
//!
//! Cue sheets from old Windows tools are often Latin-1 rather than UTF-8;
//! [`read`] accepts both.

use std::path::Path;

use crate::error::{Error, Result};
use crate::format::SECTOR_BYTES;
use crate::timefmt::{cue_time, parse_cue_time};

/// One `TRACK` of a cue sheet.
#[derive(Clone, Debug, Default)]
pub struct CueTrack {
    /// The track number as written (normally 1, 2, 3, ...).
    pub number: u32,
    /// `TITLE` inside the track.
    pub title: Option<String>,
    /// `PERFORMER` inside the track (falls back to the sheet's when absent).
    pub performer: Option<String>,
    /// INDEX 00 (pregap start) in CD frames, if present.
    pub index0: Option<u64>,
    /// INDEX 01 (track start) in CD frames.
    pub index1: u64,
    /// The FILE this track's INDEX 01 refers to.
    pub file: Option<String>,
    /// The FILE its INDEX 00 refers to: the one before when the gap was
    /// kept at the end of the previous track's file (EAC's default).
    pub index0_file: Option<String>,
    /// INDEX 02 and later: number, CD frames, and the FILE it refers to.
    pub indices: Vec<(u32, u64, Option<String>)>,
    /// `PREGAP` and `POSTGAP`: silence (CD frames) a burner adds before
    /// INDEX 01 and after the track, which no file holds.
    pub pregap: Option<u64>,
    pub postgap: Option<u64>,
    /// `FLAGS` (`PRE`, `DCP`, `4CH`, `SCMS`), upper case.
    pub flags: Vec<String>,
}

/// A parsed cue sheet.
#[derive(Clone, Debug, Default)]
pub struct CueSheet {
    /// The sheet-level `TITLE` (album / show title).
    pub title: Option<String>,
    /// The sheet-level `PERFORMER` (the band).
    pub performer: Option<String>,
    /// Every `FILE` named, in order.
    pub files: Vec<String>,
    /// The tracks, in order.
    pub tracks: Vec<CueTrack>,
}

impl CueSheet {
    /// Split points, and the track titles that go with them, are for a
    /// sheet of one recording: in a sheet naming several files, each file's
    /// times start again at 0:00.
    pub fn one_file(&self) -> std::result::Result<(), String> {
        match self.files.len() {
            0 | 1 => Ok(()),
            n => Err(format!(
                "the cue sheet names {n} files; splitting by cue sheet works on a sheet for one file \
                 (open the recording in the Editor to use its own tracks)"
            )),
        }
    }

    /// Byte offsets (CD quality) where tracks after the first start: the split
    /// points for a single-file cue sheet. Pregaps stay with the previous track,
    /// as shntool does.
    pub fn split_points(&self) -> Vec<u64> {
        // Saturating: a huge time in the sheet lands past the end of the
        // audio, where the split refuses it, instead of wrapping around.
        self.tracks.iter().skip(1).map(|t| t.index1.saturating_mul(SECTOR_BYTES)).filter(|&b| b > 0).collect()
    }

    /// The same split points for audio in any format. Cue times count CD
    /// frames (1/75 second); every common rate (44.1, 48, 88.2, 96, 176.4,
    /// 192 kHz) is a whole number of samples per frame, so the positions are
    /// exact. For other rates they round down to the sample before.
    pub fn split_points_for(&self, fmt: &crate::format::PcmFormat) -> Vec<u64> {
        if fmt.is_cd_quality() {
            return self.split_points();
        }
        let align = fmt.block_align() as u64;
        self.tracks
            .iter()
            .skip(1)
            .map(|t| t.index1.saturating_mul(fmt.sample_rate as u64) / 75 * align)
            .filter(|&b| b > 0)
            .collect()
    }
}

/// Split a cue line into its keyword and arguments, honouring quotes.
fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut had = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                had = true;
            }
            c if c.is_whitespace() && !quoted => {
                if had || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    had = false;
                }
            }
            c => cur.push(c),
        }
    }
    if had || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Parse cue sheet text. Unknown commands (`REM`, `CATALOG`, ...) are
/// skipped; a track without `INDEX 01` is an error.
pub fn parse(text: &str) -> std::result::Result<CueSheet, String> {
    let mut sheet = CueSheet::default();
    let mut current_file: Option<String> = None;
    let mut track: Option<CueTrack> = None;
    let mut have_index1 = false;
    for (lineno, raw) in text.lines().enumerate() {
        let t = tokens(raw.trim_start_matches('\u{feff}'));
        let Some(kw) = t.first() else { continue };
        let arg = |i: usize| t.get(i).cloned();
        match kw.to_ascii_uppercase().as_str() {
            "FILE" => {
                let f = arg(1).ok_or_else(|| format!("line {}: FILE without a name", lineno + 1))?;
                sheet.files.push(f.clone());
                current_file = Some(f);
            }
            "TRACK" => {
                if let Some(tr) = track.take() {
                    if !have_index1 {
                        return Err(format!("track {} has no INDEX 01", tr.number));
                    }
                    sheet.tracks.push(tr);
                }
                let n: u32 = arg(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("line {}: bad TRACK number", lineno + 1))?;
                track = Some(CueTrack { number: n, file: current_file.clone(), ..Default::default() });
                have_index1 = false;
            }
            "TITLE" => match track.as_mut() {
                Some(tr) => tr.title = arg(1),
                None => sheet.title = arg(1),
            },
            "PERFORMER" => match track.as_mut() {
                Some(tr) => tr.performer = arg(1),
                None => sheet.performer = arg(1),
            },
            "INDEX" => {
                let tr = track.as_mut().ok_or_else(|| format!("line {}: INDEX outside a TRACK", lineno + 1))?;
                let idx: u32 =
                    arg(1).and_then(|s| s.parse().ok()).ok_or_else(|| format!("line {}: bad INDEX", lineno + 1))?;
                let time = arg(2)
                    .as_deref()
                    .and_then(parse_cue_time)
                    .ok_or_else(|| format!("line {}: bad INDEX time", lineno + 1))?;
                match idx {
                    0 => {
                        tr.index0 = Some(time);
                        tr.index0_file = current_file.clone();
                    }
                    1 => {
                        tr.index1 = time;
                        tr.file = current_file.clone();
                        have_index1 = true;
                    }
                    n => tr.indices.push((n, time, current_file.clone())),
                }
            }
            "PREGAP" | "POSTGAP" => {
                let tr = track.as_mut().ok_or_else(|| format!("line {}: {kw} outside a TRACK", lineno + 1))?;
                let time = arg(1)
                    .as_deref()
                    .and_then(parse_cue_time)
                    .ok_or_else(|| format!("line {}: bad {kw} time", lineno + 1))?;
                if kw.eq_ignore_ascii_case("PREGAP") {
                    tr.pregap = Some(time);
                } else {
                    tr.postgap = Some(time);
                }
            }
            "FLAGS" => {
                if let Some(tr) = track.as_mut() {
                    tr.flags = t[1..].iter().map(|f| f.to_ascii_uppercase()).collect();
                }
            }
            _ => {}
        }
    }
    if let Some(tr) = track.take() {
        if !have_index1 {
            return Err(format!("track {} has no INDEX 01", tr.number));
        }
        sheet.tracks.push(tr);
    }
    if sheet.tracks.is_empty() {
        return Err("no tracks found".into());
    }
    Ok(sheet)
}

/// Read and parse the cue sheet at `path` (UTF-8 or Latin-1).
pub fn read(path: &Path) -> Result<CueSheet> {
    let bytes = crate::util::read_capped(path, 16 << 20)?;
    // Cue sheets are often Latin-1; fall back byte-for-byte when not UTF-8.
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    };
    parse(&text).map_err(|m| Error::format(path, m))
}

/// Quote a value for a cue sheet. The format has no escape character, so
/// quotes inside become apostrophes, and line breaks and other control
/// characters (a title from a tag could hold them) become spaces, so a value
/// can never start a new cue command.
pub(crate) fn quote(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| {
            if c == '"' {
                '\''
            } else if c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    format!("\"{clean}\"")
}

impl CueSheet {
    /// The sheet as text, every track in one file `file_name`
    /// (the layout CD Wave Editor and EAC write for a whole-show image).
    pub fn to_text(&self, file_name: &str) -> String {
        let mut s = String::new();
        if let Some(p) = &self.performer {
            s.push_str(&format!("PERFORMER {}\n", quote(p)));
        }
        if let Some(t) = &self.title {
            s.push_str(&format!("TITLE {}\n", quote(t)));
        }
        s.push_str(&format!("FILE {} WAVE\n", quote(file_name)));
        for (i, t) in self.tracks.iter().enumerate() {
            s.push_str(&format!("  TRACK {:02} AUDIO\n", i + 1));
            if let Some(v) = &t.title {
                s.push_str(&format!("    TITLE {}\n", quote(v)));
            }
            if let Some(v) = &t.performer {
                s.push_str(&format!("    PERFORMER {}\n", quote(v)));
            }
            if let Some(p) = t.index0.filter(|&p| p < t.index1) {
                s.push_str(&format!("    INDEX 00 {}\n", cue_time(p * SECTOR_BYTES)));
            }
            s.push_str(&format!("    INDEX 01 {}\n", cue_time(t.index1 * SECTOR_BYTES)));
        }
        s
    }
}

/// A single-file cue sheet for audio made by joining tracks of the given
/// lengths (bytes of CD-quality PCM), like `shntool cue`.
pub fn generate_joined(file_name: &str, track_lengths: &[u64], titles: &[Option<String>]) -> String {
    let mut s = format!("FILE {} WAVE\n", quote(file_name));
    let mut pos = 0u64;
    for (i, len) in track_lengths.iter().enumerate() {
        s.push_str(&format!("  TRACK {:02} AUDIO\n", i + 1));
        if let Some(Some(t)) = titles.get(i) {
            s.push_str(&format!("    TITLE {}\n", quote(t)));
        }
        s.push_str(&format!("    INDEX 01 {}\n", cue_time(pos)));
        pos += len;
    }
    s
}

/// A multi-file cue sheet listing each file as its own track (DAO-compatible,
/// no gaps), which burning software can use to write a gapless disc.
pub fn generate_per_file(file_names: &[String], titles: &[Option<String>]) -> String {
    let mut s = String::new();
    for (i, f) in file_names.iter().enumerate() {
        s.push_str(&format!("FILE {} WAVE\n", quote(f)));
        s.push_str(&format!("  TRACK {:02} AUDIO\n", i + 1));
        if let Some(Some(t)) = titles.get(i) {
            s.push_str(&format!("    TITLE {}\n", quote(t)));
        }
        s.push_str("    INDEX 01 00:00:00\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r#"PERFORMER "Band"
TITLE "Live 1977"
FILE "show.wav" WAVE
  TRACK 01 AUDIO
    TITLE "Opener"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Second Song"
    INDEX 00 03:10:00
    INDEX 01 03:12:37
"#;

    #[test]
    fn parses() {
        let c = parse(SHEET).unwrap();
        assert_eq!(c.performer.as_deref(), Some("Band"));
        assert_eq!(c.tracks.len(), 2);
        assert_eq!(c.tracks[1].title.as_deref(), Some("Second Song"));
        assert_eq!(c.tracks[1].index1, (3 * 60 + 12) * 75 + 37);
        assert_eq!(c.split_points(), vec![((3 * 60 + 12) * 75 + 37) * 2352]);
    }

    #[test]
    fn writes_and_reads_back() {
        let c = parse(SHEET).unwrap();
        let text = c.to_text("show.flac");
        assert!(text.contains("FILE \"show.flac\" WAVE"));
        let d = parse(&text).unwrap();
        assert_eq!(d.performer.as_deref(), Some("Band"));
        assert_eq!(d.title.as_deref(), Some("Live 1977"));
        assert_eq!(d.tracks.len(), 2);
        assert_eq!(d.tracks[1].title.as_deref(), Some("Second Song"));
        assert_eq!(d.tracks[1].index0, c.tracks[1].index0);
        assert_eq!(d.tracks[1].index1, c.tracks[1].index1);
    }

    #[test]
    fn roundtrip_generated() {
        let s = generate_joined("joined.wav", &[2352 * 75 * 10, 2352 * 75 * 5], &[Some("A".into()), None]);
        let c = parse(&s).unwrap();
        assert_eq!(c.tracks.len(), 2);
        assert_eq!(c.split_points(), vec![2352 * 75 * 10]);
        let hires = crate::format::PcmFormat { sample_rate: 96000, channels: 2, bits_per_sample: 24, float: false };
        assert_eq!(c.split_points_for(&hires), vec![96000 * 6 * 10]);
    }

    #[test]
    fn a_sheet_of_several_files_is_not_split_points() {
        let one = parse(
            "FILE \"a.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 01 05:00:00\n",
        )
        .unwrap();
        assert!(one.one_file().is_ok());
        let two = parse(
            "FILE \"a.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\nFILE \"b.wav\" WAVE\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n",
        )
        .unwrap();
        assert!(two.one_file().unwrap_err().contains("2 files"));
    }
}
