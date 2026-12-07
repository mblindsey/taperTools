//! Time and position formats used by shntool, cue sheets and split points.

use crate::format::{PcmFormat, CD_FRAMES_PER_SEC, SECTOR_BYTES};

/// shntool-style length: `m:ss.ff` (CD frames) for CD-quality audio,
/// `m:ss.nnn` (milliseconds) otherwise (see [`format_seconds_ms`]).
pub fn format_length(data_len: u64, fmt: PcmFormat) -> String {
    if fmt.is_cd_quality() {
        // Round to the nearest CD frame, as shntool does.
        let frames = (data_len + SECTOR_BYTES / 2) / SECTOR_BYTES;
        let secs = frames / CD_FRAMES_PER_SEC;
        format!("{}:{:02}.{:02}", secs / 60, secs % 60, frames % CD_FRAMES_PER_SEC)
    } else {
        format_seconds_ms(exact_seconds(data_len, fmt))
    }
}

/// The length of `data_len` bytes of audio in seconds, as a float, the way
/// shntool works it out for audio that isn't CD quality (and adds it up
/// for a total).
pub fn exact_seconds(data_len: u64, fmt: PcmFormat) -> f64 {
    data_len as f64 / fmt.bytes_per_sec().max(1) as f64
}

/// `m:ss.nnn` for a length in seconds, rounded to the nearest millisecond
/// from the floating-point value as shntool rounds it: so 1.0005 s, which
/// is a hair under that as a float, is `0:01.000`, and 2.0005 s, a hair
/// over, is `0:02.001`.
pub fn format_seconds_ms(secs: f64) -> String {
    let secs = secs.max(0.0);
    // Whole seconds, then the fraction's milliseconds (rounding the
    // fraction alone, not secs * 1000, is what keeps 1.0005 below the half).
    let whole = secs.floor();
    let ms = ((secs - whole) * 1000.0 + 0.5).floor() as u64;
    let total_ms = whole as u64 * 1000 + ms;
    let s = total_ms / 1000;
    format!("{}:{:02}.{:03}", s / 60, s % 60, total_ms % 1000)
}

/// Cue sheet time `mm:ss:ff` for a byte offset in CD-quality audio.
pub fn cue_time(offset_bytes: u64) -> String {
    let frames = (offset_bytes + SECTOR_BYTES / 2) / SECTOR_BYTES;
    let secs = frames / CD_FRAMES_PER_SEC;
    format!("{:02}:{:02}:{:02}", secs / 60, secs % 60, frames % CD_FRAMES_PER_SEC)
}

/// Parse `mm:ss:ff` (cue sheet) into CD frames.
pub fn parse_cue_time(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let m: u64 = parts[0].parse().ok()?;
    let sec: u64 = parts[1].parse().ok()?;
    let f: u64 = parts[2].parse().ok()?;
    if sec >= 60 || f >= CD_FRAMES_PER_SEC {
        return None;
    }
    m.checked_mul(60)?.checked_add(sec)?.checked_mul(CD_FRAMES_PER_SEC)?.checked_add(f)
}

/// Parse one split point into a byte offset, using shntool's rules:
///
/// * `12345` - a byte offset
/// * `m:ss` - minutes and seconds
/// * `m:ss.ff` - minutes, seconds and CD frames (CD-quality audio only)
/// * `m:ss.nnn` - minutes, seconds and milliseconds
///
/// The result is rounded down to a whole sample frame.
pub fn parse_split_point(s: &str, fmt: PcmFormat) -> Result<u64, String> {
    let s = s.trim();
    let block = fmt.block_align() as u64;
    if let Ok(b) = s.parse::<u64>() {
        return Ok(b - b % block);
    }
    let (min, rest) = s.split_once(':').ok_or_else(|| format!("bad split point '{s}'"))?;
    let min: u64 = min.parse().map_err(|_| format!("bad minutes in '{s}'"))?;
    let (sec, frac) = match rest.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let sec: u64 = sec.parse().map_err(|_| format!("bad seconds in '{s}'"))?;
    if sec >= 60 {
        return Err(format!("seconds must be below 60 in '{s}'"));
    }
    let too_far = || format!("'{s}' is too far into the recording");
    let whole = min
        .checked_mul(60)
        .and_then(|m| m.checked_add(sec))
        .and_then(|t| t.checked_mul(fmt.bytes_per_sec()))
        .ok_or_else(too_far)?;
    let extra = match frac {
        None => 0,
        Some(f) if f.len() == 2 => {
            if !fmt.is_cd_quality() {
                return Err(format!("'{s}' uses CD frames (m:ss.ff) but the audio is not CD quality"));
            }
            let ff: u64 = f.parse().map_err(|_| format!("bad frames in '{s}'"))?;
            if ff >= CD_FRAMES_PER_SEC {
                return Err(format!("frames must be below 75 in '{s}'"));
            }
            ff * SECTOR_BYTES
        }
        Some(f) if f.len() == 3 => {
            let ms: u64 = f.parse().map_err(|_| format!("bad milliseconds in '{s}'"))?;
            ms * fmt.bytes_per_sec() / 1000
        }
        Some(_) => return Err(format!("'{s}': use m:ss, m:ss.ff or m:ss.nnn")),
    };
    let b = whole.checked_add(extra).ok_or_else(too_far)?;
    Ok(b - b % block)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milliseconds round the way shntool's do (checked against shntool
    /// 3.0.10 by tests/reference.rs in taper-cli).
    #[test]
    fn milliseconds_round_like_shntool() {
        let r48 = PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 24, float: false };
        let r96 = PcmFormat { sample_rate: 96000, ..r48 };
        // 1.0005 s is just under the half as a float; 2.0005 s just over.
        assert_eq!(format_length(48024 * 6, r48), "0:01.000");
        assert_eq!(format_length(192_048 * 6, r96), "0:02.001");
        // A total is the lengths added as floats: 2.0005 + 1.003 = 3.003.
        assert_eq!(format_seconds_ms(exact_seconds(192_048 * 6, r96) + exact_seconds(96288 * 6, r96)), "0:03.003");
        // Rounding up carries into the seconds and minutes.
        assert_eq!(format_seconds_ms(59.9999), "1:00.000");
    }

    #[test]
    fn huge_times_are_refused_not_wrapped() {
        assert_eq!(parse_cue_time("99999999999999999:00:00"), None);
        let e = parse_split_point("9999999999999999:00", PcmFormat::CD).unwrap_err();
        assert!(e.contains("too far"), "{e}");
        assert_eq!(parse_split_point("1:00", PcmFormat::CD).unwrap(), 60 * 176_400);
    }

    #[test]
    fn lengths() {
        let cd = PcmFormat::CD;
        assert_eq!(format_length(176400 * 62 + 2352 * 3, cd), "1:02.03");
        let hi = PcmFormat { sample_rate: 96000, channels: 2, bits_per_sample: 24, float: false };
        assert_eq!(format_length(hi.bytes_per_sec() * 61 + hi.bytes_per_sec() / 2, hi), "1:01.500");
    }

    #[test]
    fn split_points() {
        let cd = PcmFormat::CD;
        assert_eq!(parse_split_point("1:00", cd).unwrap(), 176400 * 60);
        assert_eq!(parse_split_point("1:00.01", cd).unwrap(), 176400 * 60 + 2352);
        assert_eq!(parse_split_point("0:01.500", cd).unwrap(), 176400 + 88200);
        assert_eq!(parse_split_point("1001", cd).unwrap(), 1000);
        assert!(parse_split_point("0:61", cd).is_err());
    }

    #[test]
    fn cue_times() {
        assert_eq!(cue_time(176400 * 61 + 2352 * 5), "01:01:05");
        assert_eq!(parse_cue_time("01:01:05"), Some(61 * 75 + 5));
    }
}
