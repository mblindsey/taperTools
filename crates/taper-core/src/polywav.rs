//! Polyphonic WAV ("polywav") files from multitrack field recorders: one
//! file holding many channels, often 32-bit float, with each channel an
//! isolated ("ISO") track. Track names come from the iXML chunk that
//! Sound Devices, Zoom and others write.
//!
//! [`ChannelSelect`] picks channels out of any source, so ISO tracks can be
//! exported, converted or processed like ordinary files.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::audio::{self, PcmRead};
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::ops::{self, OutputSpec};

/// Reads only some channels of a source, in the order given (0-based).
pub struct ChannelSelect {
    inner: Box<dyn PcmRead>,
    channels: Vec<usize>,
    src: PcmFormat,
    fmt: PcmFormat,
    inbuf: Vec<u8>,
    out: Vec<u8>,
    pos: usize,
}

impl ChannelSelect {
    /// Keep only `channels` (0-based, in this order; repeats allowed) of `inner`.
    pub fn new(inner: Box<dyn PcmRead>, channels: Vec<usize>) -> Result<ChannelSelect> {
        let src = inner.format();
        if channels.is_empty() {
            return Err(Error::msg("no channels selected"));
        }
        if let Some(&c) = channels.iter().find(|&&c| c >= src.channels as usize) {
            return Err(Error::msg(format!("channel {} doesn't exist (the file has {})", c + 1, src.channels)));
        }
        let fmt = PcmFormat { channels: channels.len() as u16, ..src };
        Ok(ChannelSelect { inner, channels, src, fmt, inbuf: Vec::new(), out: Vec::new(), pos: 0 })
    }
}

impl PcmRead for ChannelSelect {
    fn format(&self) -> PcmFormat {
        self.fmt
    }
    fn data_len(&self) -> u64 {
        self.inner.data_len() / self.src.block_align() as u64 * self.fmt.block_align() as u64
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if self.pos == self.out.len() {
            let align = self.src.block_align() as usize;
            let bps = self.src.bytes_per_sample() as usize;
            self.inbuf.resize(align * 4096, 0);
            let n = audio::read_full(self.inner.as_mut(), &mut self.inbuf)?;
            let n = n / align * align;
            if n == 0 {
                return Ok(0);
            }
            self.out.clear();
            self.pos = 0;
            for frame in self.inbuf[..n].chunks_exact(align) {
                for &c in &self.channels {
                    self.out.extend_from_slice(&frame[c * bps..(c + 1) * bps]);
                }
            }
        }
        let n = (self.out.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Open a file, optionally keeping only some channels (0-based).
pub fn open_channels(path: &Path, channels: Option<&[usize]>) -> Result<Box<dyn PcmRead>> {
    let r = audio::open(path)?;
    match channels {
        Some(c) => Ok(Box::new(ChannelSelect::new(r, c.to_vec())?)),
        None => Ok(r),
    }
}

/// Parse a channel list as people write it: `1,2,5-8` (1-based) into 0-based indexes.
pub fn parse_channel_list(s: &str) -> std::result::Result<Vec<usize>, String> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim(), b.trim()),
            None => (part, part),
        };
        let a: usize = a.parse().map_err(|_| format!("bad channel {part:?}"))?;
        let b: usize = b.parse().map_err(|_| format!("bad channel {part:?}"))?;
        if a == 0 || b == 0 || b < a {
            return Err(format!("bad channel range {part:?} (channels count from 1)"));
        }
        // No file has more than 64 channels; this also stops a typo like
        // `1-1000000000` from building a billion-entry list.
        if b > 64 {
            return Err(format!("bad channel {part:?} (files have at most 64 channels)"));
        }
        out.extend((a..=b).map(|c| c - 1));
    }
    if out.is_empty() {
        return Err("no channels given".into());
    }
    Ok(out)
}

/// Track names from a WAV file's iXML chunk, by 0-based channel.
pub fn track_names(path: &Path) -> Result<Vec<(usize, String)>> {
    let Some(xml) = read_ixml(path)? else { return Ok(Vec::new()) };
    let mut names = Vec::new();
    let mut rest = xml.as_str();
    while let Some(start) = rest.find("<TRACK>") {
        let after = &rest[start + 7..];
        let end = after.find("</TRACK>").unwrap_or(after.len());
        let block = &after[..end];
        let tag = |t: &str| {
            let open = format!("<{t}>");
            let close = format!("</{t}>");
            let i = block.find(&open)? + open.len();
            let j = block[i..].find(&close)? + i;
            Some(block[i..j].trim().to_string())
        };
        let idx = tag("CHANNEL_INDEX").or_else(|| tag("INTERLEAVE_INDEX")).and_then(|v| v.parse::<usize>().ok());
        if let (Some(i), Some(n)) = (idx, tag("NAME")) {
            if i > 0 && !n.is_empty() {
                names.push((i - 1, xml_unescape(&n)));
            }
        }
        rest = &after[end..];
    }
    Ok(names)
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn read_ixml(path: &Path) -> Result<Option<String>> {
    let mut f = BufReader::new(File::open(path).at(path)?);
    let mut head = [0u8; 12];
    if f.read_exact(&mut head).is_err()
        || !(&head[0..4] == b"RIFF" || &head[0..4] == b"RF64")
        || &head[8..12] != b"WAVE"
    {
        return Ok(None);
    }
    let len = f.get_ref().metadata().at(path)?.len();
    let mut pos = 12u64;
    let mut data64 = None;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).at(path)?;
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let mut size = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        if &ch[0..4] == b"ds64" {
            let mut d = [0u8; 16];
            f.read_exact(&mut d).at(path)?;
            data64 = Some(u64::from_le_bytes(d[8..16].try_into().unwrap()));
        }
        if &ch[0..4] == b"data" && size == 0xFFFF_FFFF {
            match data64 {
                Some(d) => size = d,
                None => break,
            }
        }
        if &ch[0..4] == b"iXML" {
            let mut b = vec![0u8; size.min(4 << 20) as usize];
            f.read_exact(&mut b).at(path)?;
            return Ok(Some(String::from_utf8_lossy(&b).trim_end_matches('\0').to_string()));
        }
        // Saturating: a damaged RF64 size near 2^64 must end the walk, not
        // wrap around and restart it.
        pos = pos.saturating_add(8).saturating_add(size).saturating_add(size & 1);
    }
    Ok(None)
}

/// Per-channel peak and RMS level in dBFS.
#[derive(Clone, Debug)]
pub struct ChannelLevel {
    /// Highest sample level, dBFS (negative infinity for silence).
    pub peak_db: f64,
    /// Average (RMS) level, dBFS.
    pub rms_db: f64,
}

/// Peak and RMS level of every channel of a file, for spotting the live and
/// dead tracks of a polywav at a glance. Decodes the whole file.
pub fn channel_levels(path: &Path) -> Result<Vec<ChannelLevel>> {
    let mut r = audio::open(path)?;
    let fmt = r.format();
    let ch = fmt.channels as usize;
    let align = fmt.block_align() as usize;
    let mut buf = vec![0u8; align * 8192];
    let mut floats = Vec::new();
    let mut peak = vec![0f64; ch];
    let mut sum = vec![0f64; ch];
    let mut frames = 0u64;
    loop {
        let n = audio::read_full(r.as_mut(), &mut buf)? / align * align;
        if n == 0 {
            break;
        }
        floats.clear();
        crate::resample::pcm_to_f32(&fmt, &buf[..n], &mut floats);
        for frame in floats.chunks_exact(ch) {
            for (c, &v) in frame.iter().enumerate() {
                let v = v as f64;
                peak[c] = peak[c].max(v.abs());
                sum[c] += v * v;
            }
            frames += 1;
        }
    }
    let db = |v: f64| if v > 0.0 { 20.0 * v.log10() } else { f64::NEG_INFINITY };
    Ok((0..ch)
        .map(|c| ChannelLevel { peak_db: db(peak[c]), rms_db: db((sum[c] / frames.max(1) as f64).sqrt()) })
        .collect())
}

/// Write the chosen channels of a polywav as separate files (one per
/// group: a single channel gives a mono ISO track, `[3, 4]` a stereo pair).
/// Files are named `<stem>_<channels>[_<track name>].<ext>`.
pub fn split(path: &Path, groups: &[Vec<usize>], spec: &OutputSpec) -> Result<Vec<PathBuf>> {
    let names = track_names(path).unwrap_or_default();
    let name_of = |c: usize| names.iter().find(|(i, _)| *i == c).map(|(_, n)| n.clone());
    let mut out = Vec::new();
    for g in groups {
        let label = g.iter().map(|c| (c + 1).to_string()).collect::<Vec<_>>().join("-");
        let track = g.iter().filter_map(|&c| name_of(c)).collect::<Vec<_>>().join("+");
        let suffix = if track.is_empty() {
            format!("_{label}")
        } else {
            format!("_{label}_{}", ops::sanitize_file_name(&track).replace(' ', "_"))
        };
        let dest = spec.path_for(path, &suffix);
        let mut r = open_channels(path, Some(g))?;
        let fmt = r.format();
        let len = r.data_len();
        ops::write_audio(&dest, spec, fmt, Some(len), |w| {
            audio::copy_pcm(r.as_mut(), w, None)?;
            Ok(())
        })?;
        out.push(dest);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_lists() {
        assert_eq!(parse_channel_list("1,2,5-7").unwrap(), [0, 1, 4, 5, 6]);
        assert!(parse_channel_list("0").is_err());
        assert!(parse_channel_list("3-1").is_err());
        assert!(parse_channel_list("").is_err());
    }
}
