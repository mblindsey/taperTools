//! Audio CD images (`.bin` + `.cue`): the tracks of a ripped CD-R, as
//! traders sometimes pass them around, written out as files.
//!
//! A BIN holds the disc's raw sectors, 2352 bytes each: for audio, 588
//! stereo 16-bit samples. The cue sheet says where each track starts
//! (`INDEX 01`, in sectors from the start of its `FILE`) and what kind it
//! is (`AUDIO`, or a data track such as `MODE1/2352` or `MODE1/2048`,
//! which is skipped). Tracks are cut exactly at their `INDEX 01`, with a
//! pregap kept at the end of the track before it (as `shntool split` and
//! a CD player do), so the tracks play back gaplessly. Audio before the
//! first track's `INDEX 01` (hidden track one audio) is kept as track 00
//! unless it is silence.
//!
//! Byte order: `FILE "x.bin" BINARY` is little-endian (as a WAV file),
//! `MOTOROLA` big-endian. Some burning programs wrote big-endian BINs
//! labelled BINARY, which play as loud static; [`extract`] checks the
//! audio both ways round and uses the one that sounds like music (it is far
//! smoother from one sample to the next), and says so.
//!
//! Other image formats (CloneCD `.img`/`.ccd`, Nero `.nrg`) aren't read;
//! an `.img` with a cue sheet is the same as a `.bin`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::ops::{self, OutputSpec};
use crate::util::{find_listed, safe_file_name};

/// Bytes in a raw CD sector.
pub const RAW_SECTOR: u64 = 2352;

/// One track of an image, as bytes of its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageTrack {
    pub number: u32,
    pub title: Option<String>,
    pub file: PathBuf,
    /// Byte range in `file`.
    pub start: u64,
    pub end: u64,
    pub audio: bool,
    /// The cue sheet says big-endian (`MOTOROLA`).
    pub big_endian: bool,
}

/// One `FILE` / `TRACK` line's details the cue parser doesn't keep.
struct Raw {
    number: u32,
    title: Option<String>,
    file: String,
    file_be: bool,
    sector: u64,
    audio: bool,
    index1: u64,
}

fn cue_text(path: &Path) -> Result<String> {
    let bytes = crate::util::read_capped(path, 16 << 20)?;
    Ok(match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    })
}

/// The tracks of the image the cue sheet at `cue` describes.
pub fn tracks(cue: &Path) -> Result<Vec<ImageTrack>> {
    let text = cue_text(cue)?;
    let sheet = crate::cue::parse(&text).map_err(|e| Error::format(cue, e))?;
    // The cue module has the times; the file and track types come from here.
    let mut raws: Vec<Raw> = Vec::new();
    let (mut file, mut file_be) = (String::new(), false);
    for line in text.lines() {
        let t: Vec<&str> = line.split_whitespace().collect();
        match t.first().map(|k| k.to_ascii_uppercase()).as_deref() {
            Some("FILE") => {
                file_be = t.last().is_some_and(|k| k.eq_ignore_ascii_case("MOTOROLA"));
            }
            Some("TRACK") if t.len() >= 3 => {
                let mode = t[2].to_ascii_uppercase();
                let sector = match mode.as_str() {
                    "AUDIO" | "CDG" => RAW_SECTOR,
                    m => m.rsplit_once('/').and_then(|(_, n)| n.parse().ok()).unwrap_or(RAW_SECTOR),
                };
                raws.push(Raw {
                    number: t[1].parse().unwrap_or(0),
                    title: None,
                    file: String::new(),
                    file_be,
                    sector,
                    audio: mode == "AUDIO",
                    index1: 0,
                });
            }
            _ => {}
        }
    }
    if raws.len() != sheet.tracks.len() {
        return Err(Error::format(cue, "the cue sheet's TRACK lines can't be read"));
    }
    for (r, t) in raws.iter_mut().zip(&sheet.tracks) {
        r.title = t.title.clone();
        r.index1 = t.index1;
        file = t.file.clone().unwrap_or_else(|| file.clone());
        r.file = file.clone();
    }
    let base = cue.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut out = Vec::new();
    let mut i = 0;
    while i < raws.len() {
        // The tracks of one FILE.
        let j = (i..raws.len()).find(|&k| raws[k].file != raws[i].file).unwrap_or(raws.len());
        let path = find_listed(&base, &raws[i].file)
            .filter(|p| p.exists())
            .ok_or_else(|| Error::format(cue, format!("the image file {} isn't there", raws[i].file)))?;
        let len = std::fs::metadata(&path).at(&path)?.len();
        // Byte offsets: each stretch between INDEX 01s is in its track's sector size.
        let mut at = 0u64;
        let mut starts = Vec::new();
        for k in i..j {
            if k > i {
                at += raws[k].index1.saturating_sub(raws[k - 1].index1) * raws[k - 1].sector;
            } else {
                at = raws[k].index1 * raws[k].sector;
            }
            starts.push(at.min(len));
        }
        if i == 0 && starts[0] > 0 && raws[0].audio {
            // Hidden audio before track 1.
            out.push(ImageTrack {
                number: 0,
                title: None,
                file: path.clone(),
                start: 0,
                end: starts[0],
                audio: true,
                big_endian: raws[0].file_be,
            });
        }
        for k in i..j {
            let end = if k + 1 < j { starts[k + 1 - i] } else { len };
            out.push(ImageTrack {
                number: raws[k].number,
                title: raws[k].title.clone(),
                file: path.clone(),
                start: starts[k - i],
                end,
                audio: raws[k].audio,
                big_endian: raws[k].file_be,
            });
        }
        i = j;
    }
    Ok(out)
}

/// How rough 16-bit stereo audio is: the mean step between samples. Music
/// is smooth; the same bytes read with the wrong byte order are noise.
fn roughness(pcm: &[u8], swap: bool) -> f64 {
    let mut prev = [0i32; 2];
    let (mut sum, mut n) = (0f64, 0u64);
    for (i, s) in pcm.chunks_exact(2).enumerate() {
        let v = if swap { i16::from_be_bytes([s[0], s[1]]) } else { i16::from_le_bytes([s[0], s[1]]) } as i32;
        let c = i % 2;
        if i >= 2 {
            sum += (v - prev[c]).unsigned_abs() as f64;
            n += 1;
        }
        prev[c] = v;
    }
    if n == 0 {
        0.0
    } else {
        sum / n as f64
    }
}

/// Whether the audio tracks' bytes need swapping to be little-endian:
/// what the cue sheet says, unless the audio clearly says otherwise.
/// The second value is true when the audio overrode the cue sheet.
pub fn needs_swap(tracks: &[ImageTrack]) -> Result<(bool, bool)> {
    let said_be = tracks.iter().any(|t| t.audio && t.big_endian);
    // A few seconds from the middle of each audio track.
    let mut sample = Vec::new();
    for t in tracks.iter().filter(|t| t.audio && t.end > t.start) {
        let mut f = File::open(&t.file).at(&t.file)?;
        let mid = (t.start + (t.end - t.start) / 2) & !3;
        let n = (t.end - mid).min(4 * 44100 * 2);
        f.seek(SeekFrom::Start(mid)).at(&t.file)?;
        let mut buf = vec![0u8; n as usize];
        f.read_exact(&mut buf).at(&t.file)?;
        sample.extend(buf);
    }
    let (le, be) = (roughness(&sample, false), roughness(&sample, true));
    // Silence or near-silence says nothing: go by the cue sheet.
    if le.min(be) < 1.0 || (le - be).abs() < le.min(be) {
        return Ok((said_be, false));
    }
    let swap = be < le;
    Ok((swap, swap != said_be))
}

/// Writes each audio track of the image the cue sheet at `cue` describes
/// into `spec.dir` (or beside the cue sheet), named `NN - Title.ext` (or
/// `NN.ext`). Returns the files written and notes for the log.
pub fn extract(
    cue: &Path,
    spec: &OutputSpec,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<(Vec<PathBuf>, Vec<String>)> {
    let all = tracks(cue)?;
    let (swap, overrode) = needs_swap(&all)?;
    let mut notes = Vec::new();
    if overrode {
        notes.push(format!(
            "The cue sheet says {}, but the audio is {}: read as {}.",
            if swap { "little-endian (BINARY)" } else { "big-endian (MOTOROLA)" },
            if swap { "big-endian" } else { "little-endian" },
            if swap { "big-endian" } else { "little-endian" }
        ));
    }
    let skipped = all.iter().filter(|t| !t.audio).count();
    if skipped > 0 {
        notes.push(format!("Skipped {skipped} data track(s)."));
    }
    let dir = spec.dir.clone().unwrap_or_else(|| cue.parent().map(Path::to_path_buf).unwrap_or_default());
    let audio: Vec<&ImageTrack> = all.iter().filter(|t| t.audio).collect();
    let mut written = Vec::new();
    for (i, t) in audio.iter().enumerate() {
        let len = (t.end - t.start) & !3;
        let mut f = File::open(&t.file).at(&t.file)?;
        f.seek(SeekFrom::Start(t.start)).at(&t.file)?;
        if t.number == 0 {
            let mut buf = vec![0u8; len.min(64 << 20) as usize];
            f.read_exact(&mut buf).at(&t.file)?;
            if buf.iter().all(|&b| b == 0) {
                notes.push("The pregap before track 1 is silence: not kept.".into());
                continue;
            }
            notes.push("Track 00 is audio hidden before track 1 (in its pregap).".into());
            f.seek(SeekFrom::Start(t.start)).at(&t.file)?;
        }
        let name = match &t.title {
            Some(title) if !safe_file_name(title, '_').is_empty() => {
                format!("{:02} - {}.{}", t.number, safe_file_name(title, '_'), spec.format.extension())
            }
            _ => format!("{:02}.{}", t.number, spec.format.extension()),
        };
        let dest = dir.join(name);
        ops::write_audio(&dest, spec, PcmFormat::CD, Some(len), |w| {
            let mut left = len;
            let mut buf = vec![0u8; 1 << 16];
            while left > 0 {
                let n = left.min(buf.len() as u64) as usize;
                f.read_exact(&mut buf[..n]).at(&t.file)?;
                if swap {
                    for s in buf[..n].chunks_exact_mut(2) {
                        s.swap(0, 1);
                    }
                }
                w.write(&buf[..n])?;
                left -= n as u64;
            }
            Ok(())
        })?;
        written.push(dest);
        progress(i + 1, audio.len());
    }
    Ok((written, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine-ish ramp of `secs` seconds as CD PCM, little-endian.
    fn music(sectors: usize, phase: f64) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..sectors * 588 {
            let x = ((i as f64 / 40.0 + phase).sin() * 8000.0) as i16;
            v.extend(x.to_le_bytes());
            v.extend(x.to_le_bytes());
        }
        v
    }

    fn read_pcm(p: &Path) -> Vec<u8> {
        let mut r = crate::audio::open(p).unwrap();
        let mut out = Vec::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = r.read(&mut buf).unwrap();
            if n == 0 {
                return out;
            }
            out.extend(&buf[..n]);
        }
    }

    fn setup(be: bool, label_be: bool) -> (tempfile::TempDir, Vec<u8>, Vec<u8>) {
        let t = tempfile::tempdir().unwrap();
        // Track 1: 100 sectors; track 2: 2-sector pregap then 80 sectors.
        let a = music(100, 0.0);
        let b = music(82, 1.0);
        let mut bin: Vec<u8> = [a.clone(), b.clone()].concat();
        if be {
            for s in bin.chunks_exact_mut(2) {
                s.swap(0, 1);
            }
        }
        std::fs::write(t.path().join("show.bin"), bin).unwrap();
        let cue = format!(
            "FILE \"SHOW.BIN\" {}\n  TRACK 01 AUDIO\n    TITLE \"Intro: Jam\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 00 00:01:25\n    INDEX 01 00:01:27\n",
            if label_be { "MOTOROLA" } else { "BINARY" }
        );
        std::fs::write(t.path().join("show.cue"), cue).unwrap();
        // Track 1 holds track 2's pregap.
        let one = [a, b[..2 * 2352].to_vec()].concat();
        let two = b[2 * 2352..].to_vec();
        (t, one, two)
    }

    #[test]
    fn cuts_tracks_gaplessly_at_index_01() {
        for (be, label) in [(false, false), (true, true), (true, false)] {
            let (t, one, two) = setup(be, label);
            let spec =
                OutputSpec { format: crate::OutputFormat::Flac, dir: Some(t.path().join("out")), ..Default::default() };
            let (files, notes) = extract(&t.path().join("show.cue"), &spec, &mut |_, _| {}).unwrap();
            assert_eq!(files.len(), 2);
            assert!(files[0].ends_with("01 - Intro_ Jam.flac"), "{files:?}");
            assert!(files[1].ends_with("02.flac"));
            assert_eq!(read_pcm(&files[0]), one);
            assert_eq!(read_pcm(&files[1]), two);
            assert_eq!(notes.iter().any(|n| n.contains("big-endian")), be != label, "{notes:?}");
        }
    }

    #[test]
    fn skips_data_tracks_of_another_sector_size() {
        let t = tempfile::tempdir().unwrap();
        let data = vec![0x5Au8; 10 * 2048];
        let a = music(50, 0.0);
        std::fs::write(t.path().join("x.bin"), [data, a.clone()].concat()).unwrap();
        std::fs::write(
            t.path().join("x.cue"),
            "FILE x.bin BINARY\nTRACK 1 MODE1/2048\nINDEX 1 00:00:00\nTRACK 2 AUDIO\nINDEX 1 00:00:10\n",
        )
        .unwrap();
        let tr = tracks(&t.path().join("x.cue")).unwrap();
        assert_eq!((tr[1].start, tr[1].end), (10 * 2048, 10 * 2048 + a.len() as u64));
        let spec = OutputSpec { dir: Some(t.path().join("o")), ..Default::default() };
        let (files, notes) = extract(&t.path().join("x.cue"), &spec, &mut |_, _| {}).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(read_pcm(&files[0]), a);
        assert!(notes.iter().any(|n| n.contains("data track")));
    }
}
