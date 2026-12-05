use std::fmt;
use std::str::FromStr;

/// Bytes in one CD audio sector (1/75 second of 44.1 kHz 16-bit stereo).
pub const SECTOR_BYTES: u64 = 2352;
/// CD frames (sectors) per second.
pub const CD_FRAMES_PER_SEC: u64 = 75;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PcmFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    /// IEEE floating-point samples (32- or 64-bit) instead of integers.
    pub float: bool,
}

impl PcmFormat {
    pub const CD: PcmFormat = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };

    /// An integer PCM format.
    pub const fn int(sample_rate: u32, channels: u16, bits_per_sample: u16) -> PcmFormat {
        PcmFormat { sample_rate, channels, bits_per_sample, float: false }
    }

    /// A floating-point format (32-bit unless `bits` is 64).
    pub const fn float(sample_rate: u32, channels: u16, bits: u16) -> PcmFormat {
        PcmFormat { sample_rate, channels, bits_per_sample: bits, float: true }
    }

    pub fn bytes_per_sample(&self) -> u32 {
        (self.bits_per_sample as u32).div_ceil(8)
    }
    /// Bytes per sample frame (one sample for every channel).
    pub fn block_align(&self) -> u32 {
        self.channels as u32 * self.bytes_per_sample()
    }
    pub fn bytes_per_sec(&self) -> u64 {
        self.sample_rate as u64 * self.block_align() as u64
    }
    pub fn is_cd_quality(&self) -> bool {
        *self == Self::CD
    }
    pub fn validate(&self) -> Result<(), String> {
        // 64 covers the largest field recorders' polywav files (32 tracks
        // plus mixes). Formats with a lower limit (FLAC: 8, MP3: 2) check
        // it when writing.
        if self.channels == 0 || self.channels > 64 {
            return Err(format!("unsupported channel count {}", self.channels));
        }
        if self.float {
            if !matches!(self.bits_per_sample, 32 | 64) {
                return Err(format!("unsupported floating-point sample size {}", self.bits_per_sample));
            }
        } else if !matches!(self.bits_per_sample, 8 | 16 | 24 | 32) {
            return Err(format!("unsupported bit depth {}", self.bits_per_sample));
        }
        if self.sample_rate == 0 {
            return Err("sample rate is 0".into());
        }
        Ok(())
    }
}

impl fmt::Display for PcmFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if self.float { " float" } else { "" };
        write!(f, "{} Hz, {}-bit{kind}, {} ch", self.sample_rate, self.bits_per_sample, self.channels)
    }
}

/// Formats TaperTools can write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Wav,
    Aiff,
    Flac,
    WavPack,
    Ape,
    Shn,
    Tta,
    Mp3,
    /// Ogg Vorbis.
    Ogg,
    Opus,
}

impl OutputFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            OutputFormat::Wav => "wav",
            OutputFormat::Aiff => "aiff",
            OutputFormat::Flac => "flac",
            OutputFormat::WavPack => "wv",
            OutputFormat::Ape => "ape",
            OutputFormat::Shn => "shn",
            OutputFormat::Tta => "tta",
            OutputFormat::Mp3 => "mp3",
            OutputFormat::Ogg => "ogg",
            OutputFormat::Opus => "opus",
        }
    }

    /// Whether the format can store floating-point samples (lossy formats
    /// encode from them).
    pub fn holds_float(&self) -> bool {
        matches!(
            self,
            OutputFormat::Wav
                | OutputFormat::Aiff
                | OutputFormat::WavPack
                | OutputFormat::Mp3
                | OutputFormat::Ogg
                | OutputFormat::Opus
        )
    }

    pub fn is_lossy(&self) -> bool {
        matches!(self, OutputFormat::Mp3 | OutputFormat::Ogg | OutputFormat::Opus)
    }
}

impl FromStr for OutputFormat {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "wav" | "wave" => Ok(OutputFormat::Wav),
            "aif" | "aiff" => Ok(OutputFormat::Aiff),
            "flac" => Ok(OutputFormat::Flac),
            "wv" | "wavpack" => Ok(OutputFormat::WavPack),
            "ape" | "mac" => Ok(OutputFormat::Ape),
            "shn" | "shorten" => Ok(OutputFormat::Shn),
            "tta" => Ok(OutputFormat::Tta),
            "mp3" => Ok(OutputFormat::Mp3),
            "ogg" | "vorbis" => Ok(OutputFormat::Ogg),
            "opus" => Ok(OutputFormat::Opus),
            other => Err(format!(
                "unknown output format '{other}' (use wav, aiff, flac, wv, ape, shn, tta, mp3, ogg or opus)"
            )),
        }
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.extension())
    }
}
