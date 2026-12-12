//! Describing PCM audio: sample rate, channels and sample size
//! ([`PcmFormat`]), and the file formats TaperTools writes ([`OutputFormat`]).
//!
//! Throughout the library, decoded audio is passed around as bytes in the same
//! layout as a WAV file's `data` chunk: interleaved (L R L R ...),
//! little-endian, 8-bit samples unsigned and wider ones signed two's
//! complement, floats as IEEE 754. That layout is what shntool, the etree.org
//! checksum tools (`.st5` and `.ffp`) and CD rippers reason about, so lengths
//! and checksums computed here match theirs byte for byte.

use std::fmt;
use std::str::FromStr;

/// Bytes in one CD audio sector (1/75 second of 44.1 kHz 16-bit stereo).
pub const SECTOR_BYTES: u64 = 2352;
/// CD frames (sectors) per second.
pub const CD_FRAMES_PER_SEC: u64 = 75;

/// The shape of uncompressed audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PcmFormat {
    /// Sample frames per second (44100 for CD audio).
    pub sample_rate: u32,
    /// Number of interleaved channels (2 for stereo; polywav files have more).
    pub channels: u16,
    /// Container size of one sample in bits: 8, 16, 24 or 32 (or 64 for float).
    /// A 20-bit recording is stored in 24-bit containers and reports 24 here.
    pub bits_per_sample: u16,
    /// IEEE floating-point samples (32- or 64-bit) instead of integers.
    pub float: bool,
}

impl PcmFormat {
    /// Red Book CD audio: 44.1 kHz, 16-bit, stereo. Only this format has CD
    /// sectors, sector-boundary errors (SBEs) and cue sheet frames that map
    /// directly onto bytes.
    pub const CD: PcmFormat = PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };

    /// An integer PCM format.
    pub const fn int(sample_rate: u32, channels: u16, bits_per_sample: u16) -> PcmFormat {
        PcmFormat { sample_rate, channels, bits_per_sample, float: false }
    }

    /// A floating-point format (32-bit unless `bits` is 64).
    pub const fn float(sample_rate: u32, channels: u16, bits: u16) -> PcmFormat {
        PcmFormat { sample_rate, channels, bits_per_sample: bits, float: true }
    }

    /// Bytes in one sample of one channel (bits rounded up to whole bytes).
    pub fn bytes_per_sample(&self) -> u32 {
        (self.bits_per_sample as u32).div_ceil(8)
    }
    /// Bytes per sample frame (one sample for every channel).
    pub fn block_align(&self) -> u32 {
        self.channels as u32 * self.bytes_per_sample()
    }
    /// Bytes of PCM per second of audio.
    pub fn bytes_per_sec(&self) -> u64 {
        self.sample_rate as u64 * self.block_align() as u64
    }
    /// True for exactly 44.1 kHz, 16-bit, stereo, integer PCM.
    pub fn is_cd_quality(&self) -> bool {
        *self == Self::CD
    }
    /// Check that TaperTools can handle this format. Every reader calls this on
    /// what a file's header claims before trusting it, so a damaged header gives
    /// an error message instead of a crash later on.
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
    /// RIFF WAVE, with the canonical 44-byte header.
    Wav,
    /// Apple's AIFF (big-endian PCM).
    Aiff,
    /// FLAC, the standard for lossless trading (via the reference libFLAC).
    Flac,
    /// WavPack lossless (`.wv`), which can also hold 32-bit float.
    WavPack,
    /// Monkey's Audio (`.ape`).
    Ape,
    /// Shorten (`.shn`), the original etree trading format.
    Shn,
    /// True Audio (`.tta`).
    Tta,
    /// Apple Lossless (ALAC) in an MPEG-4 file (`.m4a`), for Apple's players.
    Alac,
    /// MP3 via LAME (lossy).
    Mp3,
    /// Ogg Vorbis.
    Ogg,
    /// Opus in Ogg (lossy).
    Opus,
    /// Sony Wave64 (`.w64`): WAV with 64-bit sizes.
    W64,
    /// Sun/NeXT AU (`.au`), big-endian PCM.
    Au,
    /// Apple's Core Audio Format (`.caf`), written as PCM.
    Caf,
    /// AAC-LC in an MPEG-4 file (`.m4a`), made by the system's own encoder
    /// on Mac and Windows (see [`crate::aac`]).
    Aac,
}

impl OutputFormat {
    /// The usual file extension, without the dot.
    pub fn extension(&self) -> &'static str {
        match self {
            OutputFormat::Wav => "wav",
            OutputFormat::Aiff => "aiff",
            OutputFormat::Flac => "flac",
            OutputFormat::WavPack => "wv",
            OutputFormat::Ape => "ape",
            OutputFormat::Shn => "shn",
            OutputFormat::Tta => "tta",
            OutputFormat::Alac => "m4a",
            OutputFormat::Mp3 => "mp3",
            OutputFormat::Ogg => "ogg",
            OutputFormat::Opus => "opus",
            OutputFormat::W64 => "w64",
            OutputFormat::Au => "au",
            OutputFormat::Caf => "caf",
            OutputFormat::Aac => "m4a",
        }
    }

    /// The name shown in menus and messages: the extension in capitals
    /// ("FLAC", "SHN"), except "ALAC", whose files end in `.m4a`.
    pub fn label(&self) -> &'static str {
        match self {
            OutputFormat::Wav => "WAV",
            OutputFormat::Aiff => "AIFF",
            OutputFormat::Flac => "FLAC",
            OutputFormat::WavPack => "WV",
            OutputFormat::Ape => "APE",
            OutputFormat::Shn => "SHN",
            OutputFormat::Tta => "TTA",
            OutputFormat::Alac => "ALAC",
            OutputFormat::Mp3 => "MP3",
            OutputFormat::Ogg => "OGG",
            OutputFormat::Opus => "OPUS",
            OutputFormat::W64 => "W64",
            OutputFormat::Au => "AU",
            OutputFormat::Caf => "CAF",
            OutputFormat::Aac => "AAC",
        }
    }

    /// Whether the format can store floating-point samples (lossy formats
    /// encode from them).
    pub fn holds_float(&self) -> bool {
        matches!(
            self,
            OutputFormat::Wav
                | OutputFormat::Aiff
                | OutputFormat::W64
                | OutputFormat::Au
                | OutputFormat::Caf
                | OutputFormat::WavPack
                | OutputFormat::Mp3
                | OutputFormat::Ogg
                | OutputFormat::Opus
                | OutputFormat::Aac
        )
    }

    /// True for formats that throw information away (MP3, Vorbis, Opus, AAC):
    /// these never get checksums or "lossless" claims.
    pub fn is_lossy(&self) -> bool {
        matches!(self, OutputFormat::Mp3 | OutputFormat::Ogg | OutputFormat::Opus | OutputFormat::Aac)
    }

    /// The sample formats Render offers for this format, as (bits, float),
    /// from the depths it has (16, 24, 32 and 32-bit float). Empty for the
    /// lossy formats: their encoders take the audio as floating point and
    /// store no bit depth, so there is no depth (and no dither) to choose.
    pub fn bit_depths(&self) -> &'static [(u16, bool)] {
        match self {
            OutputFormat::Wav
            | OutputFormat::Aiff
            | OutputFormat::W64
            | OutputFormat::Au
            | OutputFormat::Caf
            | OutputFormat::WavPack => &[(16, false), (24, false), (32, false), (32, true)],
            OutputFormat::Flac | OutputFormat::Alac => &[(16, false), (24, false), (32, false)],
            OutputFormat::Ape | OutputFormat::Tta => &[(16, false), (24, false)],
            // Shorten also holds 8-bit, which Render doesn't offer.
            OutputFormat::Shn => &[(16, false)],
            OutputFormat::Mp3 | OutputFormat::Ogg | OutputFormat::Opus | OutputFormat::Aac => &[],
        }
    }

    /// Whether the sample rate can be chosen: not for Opus, which always
    /// encodes at 48 kHz, or AAC, at 44.1 or 48 kHz (any other rate would be
    /// resampled twice).
    pub fn has_rate_choice(&self) -> bool {
        !matches!(self, OutputFormat::Opus | OutputFormat::Aac)
    }

    /// Why this format can't be written on this system, or `None` where it
    /// can: AAC needs the system's encoder (Mac and Windows).
    pub fn unavailable(&self) -> Option<&'static str> {
        match self {
            OutputFormat::Aac => crate::aac::unavailable(),
            _ => None,
        }
    }

    /// Whether TaperTools writes tags in this format: all but SHN, TTA,
    /// Wave64, AU and CAF, which have no tags it can write (see [`crate::tags`]).
    pub fn holds_tags(&self) -> bool {
        !matches!(
            self,
            OutputFormat::Shn | OutputFormat::Tta | OutputFormat::W64 | OutputFormat::Au | OutputFormat::Caf
        )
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
            "alac" | "m4a" => Ok(OutputFormat::Alac),
            "aac" => Ok(OutputFormat::Aac),
            "mp3" => Ok(OutputFormat::Mp3),
            "ogg" | "vorbis" => Ok(OutputFormat::Ogg),
            "opus" => Ok(OutputFormat::Opus),
            "w64" | "wave64" => Ok(OutputFormat::W64),
            "au" | "snd" => Ok(OutputFormat::Au),
            "caf" => Ok(OutputFormat::Caf),
            other => Err(format!(
                "unknown output format '{other}' (use wav, aiff, w64, caf, au, flac, wv, ape, shn, tta, alac, mp3, aac, ogg or opus)"
            )),
        }
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.extension())
    }
}
