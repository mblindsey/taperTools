//! TaperTools core library.
//!
//! Everything here works on decoded PCM in the same layout as a WAV file's
//! `data` chunk (interleaved, little-endian, 8-bit unsigned / 16+ bit signed),
//! which is also the layout shntool and the etree.org tools reason about.

pub mod aiff;
pub mod audio;
pub mod bands;
pub mod checksum;
pub mod clip;
pub mod cue;
pub mod dsp;
pub mod effects;
pub mod error;
pub mod flac;
pub mod format;
pub mod infofile;
pub mod legacy;
pub mod lossy;
pub mod naming;
pub mod online;
pub mod ops;
pub mod plugins;
pub mod polywav;
pub mod preview;
pub mod profile;
pub mod resample;
pub mod spectrum;
pub mod tags;
pub mod timefmt;
pub mod torrent;
pub mod util;
pub mod wav;
pub mod wavpack;

pub use error::{Error, Result};
pub use format::{OutputFormat, PcmFormat, SECTOR_BYTES};
