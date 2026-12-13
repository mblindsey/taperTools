//! TaperBench core library.
//!
//! Everything the `taper` command line and the TaperBench desktop app do is
//! implemented here; both are thin front ends over this crate.
//!
//! Everything here works on decoded PCM in the same layout as a WAV file's
//! `data` chunk (interleaved, little-endian, 8-bit unsigned / 16+ bit signed),
//! which is also the layout shntool and the etree.org tools reason about.
//!
//! # Map of the modules
//!
//! Reading and writing audio:
//! - [`audio`]: open any supported file by its contents ([`audio::open`]),
//!   create any output format ([`audio::create`]), and the [`audio::PcmRead`]
//!   / [`audio::PcmWrite`] traits every format implements.
//! - [`wav`], [`aiff`], [`w64`] (Wave64), [`caf`] (Core Audio Format),
//!   [`au`] (Sun/NeXT), [`flac`], [`wavpack`], [`alac`] (Apple Lossless in
//!   `.m4a`), [`legacy`] (Shorten, Monkey's Audio, TTA) and [`lossy`] (MP3, Vorbis, Opus encoders): one module per
//!   format. [`rawpcm`]: the uncompressed reading and writing that Wave64,
//!   AU and CAF share. [`shorten`]: Shorten seek tables (appended or `.skt`).
//! - [`mod@format`]: [`PcmFormat`] and [`OutputFormat`].
//!
//! Working on files (the shntool-style operations):
//! - [`ops`]: convert, join, split, fix sector-boundary errors, compare,
//!   pad, trim, rename.
//! - [`cue`]: cue sheets. [`timefmt`]: `m:ss.ff` style times.
//! - [`silence`]: finding the gaps between songs, to place splits.
//! - [`polywav`]: multichannel field-recorder files (pick, split, track names).
//! - [`bwf`]: recorder metadata (Broadcast WAV `bext`, iXML, marks and
//!   timecode): read from WAV, RF64 and FLAC, and carried, adjusted for each
//!   track, into WAV and FLAC output.
//! - [`resample`] and [`dsp`]: sample-rate conversion, dither, loudness and
//!   true-peak meters, filters.
//! - [`effects`]: the mastering chain (mixer, recentering, width, EQ, plugins,
//!   fades, normalization) behind `taper process` and the Editor's
//!   processing.
//! - [`recenter`]: automatic recentering of an off-center stereo image.
//! - [`plugins`]: hosting VST3, CLAP and (on macOS) Audio Unit effect plugins.
//! - [`spectrum`]: spotting lossy-sourced "lossless" files.
//!
//! Trading and archiving:
//! - [`checksum`]: `.md5`, `.ffp` (FLAC fingerprints), `.st5` (shntool),
//!   `.sfv`.
//! - [`torrent`]: create and verify `.torrent` files.
//! - [`upload`]: share a finished folder: Live Music Archive uploads, copies
//!   to a folder or cloud sync folder.
//! - [`tags`]: read and write tags in every format.
//! - [`naming`], [`bands`]: etree / archive.org style names
//!   (`gd1977-05-08.sbd.miller.flac16`) and band abbreviations.
//! - [`infofile`]: the show's info `.txt` file; [`infolines`]: its
//!   generated Recorded @, Seeded @ and Processing lines. [`online`]: setlist.fm and
//!   archive.org lookups. [`setlists`]: setlists from setlist.fm, phish.net,
//!   band fan sites and pasted links. [`profile`]: saved taper profiles and settings.
//! - [`integrate`]: right-click menus in Finder, Explorer and Linux file
//!   managers that start the desktop app on the chosen files.
//! - [`discimport`]: import shows from data discs (CD-R, DVD, BD-R):
//!   copy with retries over unreadable sectors, then check the copies
//!   against the show's checksum files.
//! - [`disc`]: audio CD tables of contents and the names of a disc's tracks.
//!   [`rip`]: secure ripping of live recordings from CD-R and CD-RW:
//!   re-reads, C2 error pointers, CD-Text, pregaps and hidden tracks.
//!   [`burn`]: burning shows to CD-R and CD-RW disc-at-once from a cue
//!   sheet or tracks, with exact gaps, CD-Text and a verifying re-read.
//!   [`cdimage`]: writing out the tracks of an audio CD image (BIN/CUE).
//! - [`inserts`]: printable CD and DVD case inserts and cassette and DAT
//!   J-cards, as PDF, from the show's details, setlist and pictures.
//! - [`util`]: small helpers (natural sorting, safe file names, ...).
//!
//! # Untrusted input
//!
//! Audio files, cue sheets, checksum lists and torrents come from anyone.
//! Every reader treats them as untrusted: sizes from headers are checked
//! against the file, arithmetic on them saturates instead of overflowing,
//! names from them are never allowed to point outside their folder, and
//! third-party decoders are wrapped so a damaged file gives an error
//! instead of a crash. `tests/fuzz.rs` checks this by feeding every reader
//! thousands of damaged files.

pub mod aac;
pub mod aiff;
pub mod alac;
pub mod au;
pub mod audio;
pub mod bands;
pub mod burn;
pub mod bwf;
pub mod caf;
pub mod cdimage;
pub mod checksum;
pub mod clip;
pub mod cue;
pub mod disc;
pub mod discimport;
pub mod divide;
pub mod dsd;
pub mod dsp;
pub mod effects;
pub mod error;
pub mod flac;
pub mod format;
pub mod iadownload;
pub mod infofile;
pub mod infolines;

pub mod inserts;
pub mod integrate;
pub mod layout;
pub mod legacy;
pub mod lossy;
pub mod lossyread;
pub mod markers;
pub mod naming;
pub mod online;
pub mod ops;
pub mod place;
pub mod plugins;
pub mod polywav;
pub mod preview;
pub mod profile;
pub mod progress;
pub mod project;
pub mod rawpcm;
pub mod recenter;
pub mod render;
pub mod repair;
pub mod resample;
pub mod rip;
pub mod setlists;
pub mod shorten;
pub mod silence;
pub mod spectrum;
pub mod tags;
pub mod timefmt;
pub mod torrent;
pub mod updates;
pub mod upload;
pub mod util;
pub mod w64;
pub mod wav;
pub mod wavpack;

pub use error::{Error, Result};
pub use format::{OutputFormat, PcmFormat, SECTOR_BYTES};
