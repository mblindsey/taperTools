//! Cue sheet parsing and generation.

use std::path::Path;

use crate::error::{Error, IoContext, Result};
use crate::format::SECTOR_BYTES;
use crate::timefmt::{cue_time, parse_cue_time};

#[derive(Clone, Debug, Default)]
pub struct CueTrack {
    pub number: u32,
    pub title: Option<String>,
    pub performer: Option<String>,
    /// INDEX 00 (pregap start) in CD frames, if present.
    pub index0: Option<u64>,
    /// INDEX 01 (track start) in CD frames.
    pub index1: u64,
    /// The FILE this track's INDEX 01 refers to.
    pub file: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CueSheet {
    pub title: Option<String>,
    pub performer: Option<String>,
    pub files: Vec<String>,
    pub tracks: Vec<CueTrack>,
}

impl CueSheet {
    /// Byte offsets (CD quality) where tracks after the first start: the split
    /// points for a single-file cue sheet. Pregaps stay with the previous track,
    /// as shntool does.
    pub fn split_points(&self) -> Vec<u64> {
        self.tracks.iter().skip(1).map(|t| t.index1 * SECTOR_BYTES).filter(|&b| b > 0).collect()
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
                    0 => tr.index0 = Some(time),
                    1 => {
                        tr.index1 = time;
                        tr.file = current_file.clone();
                        have_index1 = true;
                    }
                    _ => {}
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

pub fn read(path: &Path) -> Result<CueSheet> {
    let bytes = std::fs::read(path).at(path)?;
    // Cue sheets are often Latin-1; fall back byte-for-byte when not UTF-8.
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    };
    parse(&text).map_err(|m| Error::format(path, m))
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'"))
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
    }
}
