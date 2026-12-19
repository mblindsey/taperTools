//! Shorten seek tables (`.skt` files and tables appended to `.shn` files).
//!
//! A Shorten file can only be decoded from the start: every block is
//! predicted from the samples before it. Wayne Stielau's seek-table
//! extension (shipped with `shorten` 3.x) fixes that for players by storing,
//! every 100 blocks (25,600 sample frames at the usual block size of 256),
//! a snapshot of everything the decoder needs to start there: where it was
//! in the file and in its 32-bit bit buffer, the last three samples of each
//! channel and the running means. Players such as foobar2000 (foo_input_shn),
//! Winamp and XMMS's shn plugin use the table to jump around a long `.shn`.
//!
//! `shorten` can keep the table in two places:
//! - appended to the `.shn` itself (its default since version 3), followed
//!   by a 12-byte trailer: the table's length and the text `SHNAMPSK`;
//! - in a separate `name.skt` file next to `name.shn` (`shorten -s`).
//!
//! # Layout (all numbers little-endian)
//!
//! ```text
//! "SEEK"  u32 version (1)  u32 size of the .shn without a table
//! then one 80-byte entry per snapshot:
//!   u32 sample frame
//!   u32 file position after the reader's last 512-byte read
//!   u32 file position that read started at
//!   u16 bytes of that read not yet used   u16 bytes of it used
//!   u16 bits left in the bit buffer       u32 the bit buffer
//!   u16 bit shift
//!   i32 x 3 last samples, channel 0 (most recent first), then channel 1
//!   i32 x 4 block means, channel 0 (oldest first), then channel 1
//! appended tables only: u32 length of everything above plus these 12
//!   bytes, then "SHNAMPSK"
//! ```
//!
//! The buffer fields describe `shorten`'s own reader, which takes the file
//! in 512-byte reads and the bits in 32-bit words. A snapshot is taken just
//! before the command of the first channel's block is read.
//!
//! # The decoder
//!
//! [`walk`] is a complete Shorten (versions 2 and 3) decoder, written here
//! because the snapshots need the reader's inner state; it is also the
//! program's Shorten decoder for reading audio (see [`crate::legacy`]).
//! Making a table means decoding the whole file and taking a snapshot every
//! 100 blocks; checking a table means doing the same and comparing. It
//! keeps `shorten`'s reader accounting, so the tables it makes are the ones
//! `shorten` 3.6.1 makes, byte for byte. `tests/shorten.rs` checks that
//! against files `shorten` 3.6.1 made from synthetic signals
//! (`tests/data/shorten`), and checks the decoded audio against FFmpeg's,
//! including an LPC stream (`shorten -p`) the test builds itself.
//!
//! Only mono and stereo streams get tables: an entry has room for two
//! channels, which is all `shorten` supports here.

use std::path::{Path, PathBuf};

use crate::error::{Error, IoContext, Result};

/// Magic at the start of a seek table.
pub const SEEK_MAGIC: &[u8; 4] = b"SEEK";
/// Signature at the very end of a `.shn` with an appended table.
pub const TRAILER_MAGIC: &[u8; 8] = b"SHNAMPSK";
/// Bytes in the table header (`SEEK`, version, stream size).
pub const HEADER_LEN: usize = 12;
/// Bytes in the trailer after an appended table.
pub const TRAILER_LEN: usize = 12;
/// Bytes in one entry.
pub const ENTRY_LEN: usize = 80;
/// The only table version `shorten` writes.
pub const SEEK_VERSION: u32 = 1;
/// A snapshot is taken every this many blocks.
pub const BLOCKS_PER_ENTRY: u64 = 100;
/// `shorten` reads its input in pieces this big; the buffer fields of an
/// entry are positions within such a piece.
pub const READ_SIZE: usize = 512;

// Bit widths of the Shorten bitstream's variable-length fields.
const FNSIZE: u32 = 2;
const ENERGYSIZE: u32 = 3;
const LPCQSIZE: u32 = 2;
const LPCQUANT: u32 = 5;
const ULONGSIZE: u32 = 2;
const XBYTESIZE: u32 = 7;
const VERBATIM_CKSIZE: u32 = 5;
const VERBATIM_BYTESIZE: u32 = 8;
const BITSHIFTSIZE: u32 = 2;
const NWRAP: usize = 3;

const FN_DIFF0: u32 = 0;
const FN_DIFF1: u32 = 1;
const FN_DIFF2: u32 = 2;
const FN_DIFF3: u32 = 3;
const FN_QUIT: u32 = 4;
const FN_BLOCKSIZE: u32 = 5;
const FN_BITSHIFT: u32 = 6;
const FN_QLPC: u32 = 7;
const FN_ZERO: u32 = 8;
const FN_VERBATIM: u32 = 9;

// Limits against damaged files: no real stream comes near them.
const MAX_BLOCKSIZE: u32 = 1 << 16;
const MAX_CHANNELS: u32 = 64;
const MAX_LPC: u32 = 64;
const MAX_MEAN: u32 = 64;
const MAX_ENERGY: u32 = 32;

// ---------------------------------------------------------------- table

/// One snapshot of the decoder, taken at a block boundary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeekEntry {
    /// Sample frame the snapshot is taken at.
    pub sample: u32,
    /// File position just after the reader's last 512-byte read.
    pub read_end: u32,
    /// File position that read started at.
    pub read_start: u32,
    /// Bytes of that read not yet taken into the bit buffer.
    pub bytes_left: u16,
    /// Bytes of that read already taken (where the next word starts).
    pub buffer_pos: u16,
    /// Bits of the current word not yet used.
    pub bits_left: u16,
    /// The current 32-bit word.
    pub bit_buffer: u32,
    /// Bit shift in force.
    pub bitshift: u16,
    /// Last three samples of each channel, most recent first.
    pub history: [[i32; 3]; 2],
    /// The four block means of each channel, oldest first.
    pub means: [[i32; 4]; 2],
}

impl SeekEntry {
    fn to_bytes(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.sample.to_le_bytes());
        out.extend_from_slice(&self.read_end.to_le_bytes());
        out.extend_from_slice(&self.read_start.to_le_bytes());
        out.extend_from_slice(&self.bytes_left.to_le_bytes());
        out.extend_from_slice(&self.buffer_pos.to_le_bytes());
        out.extend_from_slice(&self.bits_left.to_le_bytes());
        out.extend_from_slice(&self.bit_buffer.to_le_bytes());
        out.extend_from_slice(&self.bitshift.to_le_bytes());
        for ch in &self.history {
            ch.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        }
        for ch in &self.means {
            ch.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        }
    }

    fn from_bytes(b: &[u8]) -> SeekEntry {
        let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let u16_at = |i: usize| u16::from_le_bytes(b[i..i + 2].try_into().unwrap());
        let i32_at = |i: usize| i32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let mut e = SeekEntry {
            sample: u32_at(0),
            read_end: u32_at(4),
            read_start: u32_at(8),
            bytes_left: u16_at(12),
            buffer_pos: u16_at(14),
            bits_left: u16_at(16),
            bit_buffer: u32_at(18),
            bitshift: u16_at(22),
            ..Default::default()
        };
        for (c, h) in e.history.iter_mut().enumerate() {
            for (i, v) in h.iter_mut().enumerate() {
                *v = i32_at(24 + c * 12 + i * 4);
            }
        }
        for (c, m) in e.means.iter_mut().enumerate() {
            for (i, v) in m.iter_mut().enumerate() {
                *v = i32_at(48 + c * 16 + i * 4);
            }
        }
        e
    }
}

/// A whole seek table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeekTable {
    /// Table format version (1).
    pub version: u32,
    /// Size in bytes of the `.shn` stream the table belongs to, without any
    /// appended table.
    pub shn_size: u32,
    /// The snapshots, in order.
    pub entries: Vec<SeekEntry>,
}

impl SeekTable {
    /// The table as a `.skt` file holds it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.entries.len() * ENTRY_LEN);
        out.extend_from_slice(SEEK_MAGIC);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&self.shn_size.to_le_bytes());
        for e in &self.entries {
            e.to_bytes(&mut out);
        }
        out
    }

    /// The table plus the `SHNAMPSK` trailer, as appended to a `.shn`.
    pub fn to_appended_bytes(&self) -> Vec<u8> {
        let mut out = self.to_bytes();
        let total = (out.len() + TRAILER_LEN) as u32;
        out.extend_from_slice(&total.to_le_bytes());
        out.extend_from_slice(TRAILER_MAGIC);
        out
    }

    /// Parse a table as a `.skt` file holds it (no trailer). A partial
    /// entry at the end is ignored, as players do.
    pub fn parse(b: &[u8]) -> Option<SeekTable> {
        if b.len() < HEADER_LEN || &b[0..4] != SEEK_MAGIC {
            return None;
        }
        let version = u32::from_le_bytes(b[4..8].try_into().unwrap());
        let shn_size = u32::from_le_bytes(b[8..12].try_into().unwrap());
        let entries = b[HEADER_LEN..].chunks_exact(ENTRY_LEN).map(SeekEntry::from_bytes).collect();
        Some(SeekTable { version, shn_size, entries })
    }
}

/// Where a file's seek table was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableLocation {
    /// Appended to the `.shn`, starting at this offset.
    Appended {
        /// File offset of the `SEEK` magic (the size of the stream proper).
        at: u64,
    },
    /// In a separate file next to it.
    File(PathBuf),
}

/// The `.skt` file that goes with `shn`: the same name, extension `.skt`
/// (as `shorten -s` names it).
pub fn skt_path(shn: &Path) -> PathBuf {
    shn.with_extension("skt")
}

/// Find the table appended to a `.shn` held in `bytes`: its start offset
/// and the table, or `None` when there is no (well-formed) trailer.
pub fn appended(bytes: &[u8]) -> Option<(usize, SeekTable)> {
    let n = bytes.len();
    if n < TRAILER_LEN + HEADER_LEN || &bytes[n - 8..] != TRAILER_MAGIC {
        return None;
    }
    let total = u32::from_le_bytes(bytes[n - 12..n - 8].try_into().unwrap()) as usize;
    if total < TRAILER_LEN + HEADER_LEN || total > n {
        return None;
    }
    let at = n - total;
    let table = SeekTable::parse(&bytes[at..n - TRAILER_LEN])?;
    Some((at, table))
}

/// The seek table of the `.shn` at `path`, appended or in a `.skt` file
/// beside it (an appended table wins, as in players).
pub fn find(path: &Path) -> Result<Option<(TableLocation, SeekTable)>> {
    let bytes = std::fs::read(path).at(path)?;
    if let Some((at, t)) = appended(&bytes) {
        return Ok(Some((TableLocation::Appended { at: at as u64 }, t)));
    }
    let skt = skt_path(path);
    if skt.is_file() {
        let b = crate::util::read_capped(&skt, 64 << 20)?;
        let t = SeekTable::parse(&b).ok_or_else(|| Error::format(&skt, "not a Shorten seek table (no SEEK header)"))?;
        return Ok(Some((TableLocation::File(skt), t)));
    }
    Ok(None)
}

// ---------------------------------------------------------------- decoder

/// Shorten's bit reader, including the accounting of its 512-byte file
/// reads that seek entries record.
struct Bits<'a> {
    /// The whole file.
    data: &'a [u8],
    /// Where the bitstream starts (after "ajkg" and the version byte).
    start: usize,
    /// 32-bit words taken so far.
    words: u64,
    /// The current word and how many of its bits are still unread.
    gbuffer: u32,
    nbitget: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], start: usize) -> Self {
        Bits { data, start, words: 0, gbuffer: 0, nbitget: 0 }
    }

    /// Next big-endian word. Past the end of the file: an error.
    fn word(&mut self) -> std::result::Result<u32, &'static str> {
        let at = self.start as u64 + self.words * 4;
        let at = usize::try_from(at).map_err(|_| "cut short")?;
        let mut w = [0u8; 4];
        let avail = self.data.len().saturating_sub(at).min(4);
        if avail == 0 {
            return Err("the file is cut short");
        }
        // shorten pads a short last read with zeros.
        w[..avail].copy_from_slice(&self.data[at..at + avail]);
        self.words += 1;
        Ok(u32::from_be_bytes(w))
    }

    fn uvar(&mut self, nbin: u32) -> std::result::Result<u32, &'static str> {
        if self.nbitget == 0 {
            self.gbuffer = self.word()?;
            self.nbitget = 32;
        }
        let mut result: u32 = 0;
        loop {
            self.nbitget -= 1;
            if self.gbuffer & (1u32 << self.nbitget) != 0 {
                break;
            }
            result += 1;
            if result > 1 << 20 {
                return Err("a run of zero bits too long to be real");
            }
            if self.nbitget == 0 {
                self.gbuffer = self.word()?;
                self.nbitget = 32;
            }
        }
        let mut low: u64 = 0;
        let mut need = nbin;
        while need > 0 {
            if self.nbitget == 0 {
                self.gbuffer = self.word()?;
                self.nbitget = 32;
            }
            let take = need.min(self.nbitget);
            self.nbitget -= take;
            let bits = ((self.gbuffer as u64) >> self.nbitget) & ((1u64 << take) - 1);
            low = (low << take) | bits;
            need -= take;
        }
        let v = ((result as u64) << nbin) | low;
        u32::try_from(v).map_err(|_| "a value too large to be real")
    }

    fn svar(&mut self, nbin: u32) -> std::result::Result<i32, &'static str> {
        let u = self.uvar(nbin + 1)?;
        Ok(if u & 1 != 0 { !((u >> 1) as i32) } else { (u >> 1) as i32 })
    }

    fn ulong(&mut self) -> std::result::Result<u32, &'static str> {
        let n = self.uvar(ULONGSIZE)?;
        if n > 32 {
            return Err("a header field too wide to be real");
        }
        self.uvar(n)
    }
}

/// Where `shorten`'s reader stands after taking `words` 32-bit words of a
/// bitstream that starts at byte `start` of a file of `file_len` bytes:
/// (file position after its last 512-byte read, where that read started,
/// bytes of it not yet taken, bytes of it taken). A read happens only when
/// a word is needed and fewer than 4 bytes are left, so after the last word
/// of a buffer the reader stands at its end, not at the next one's start.
fn buffer_state(start: u64, words: u64, file_len: u64) -> (u32, u32, u16, u16) {
    let read = READ_SIZE as u64;
    let reads = words.div_ceil(read / 4).max(1);
    let read_start = start + (reads - 1) * read;
    let read_end = (read_start + read).min(file_len.max(read_start));
    let taken = words * 4 - (reads - 1) * read;
    let left = (read_end - read_start).saturating_sub(taken);
    (read_end as u32, read_start as u32, left as u16, taken as u16)
}

/// Header fields of a Shorten stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    /// Bitstream version (2 or 3).
    pub version: u8,
    /// Sample type code (5 is signed 16-bit little-endian, 2 unsigned 8-bit).
    pub filetype: u32,
    /// Channels.
    pub channels: u32,
    /// Sample frames per block at the start (a stream can change it).
    pub blocksize: u32,
    /// Highest LPC order used.
    pub maxnlpc: u32,
    /// Blocks the running mean is taken over.
    pub nmean: u32,
}

/// Decoded audio, per channel, and what was learned on the way.
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    /// Samples of each channel (after any bit shift); left empty when only
    /// a table is being made.
    pub channels: Vec<Vec<i32>>,
    /// Snapshots every [`BLOCKS_PER_ENTRY`] blocks.
    pub entries: Vec<SeekEntry>,
    /// Bytes from the start of the file to the end of the bitstream (the
    /// size of the file without an appended table or anything else after
    /// the stream).
    pub stream_len: u64,
    /// Bytes stored verbatim (the original WAV header and trailer).
    pub verbatim: Vec<u8>,
}

/// Decode a whole Shorten stream held in `data` (a `.shn` file's bytes,
/// with or without an appended table), keeping every sample and taking
/// seek snapshots. For long files, [`walk`] hands the audio over a block
/// at a time instead.
pub fn decode(data: &[u8]) -> std::result::Result<(StreamInfo, Decoded), String> {
    let mut d = Decoded::default();
    let mut channels: Vec<Vec<i32>> = Vec::new();
    let mut verbatim = Vec::new();
    let (info, stream_len) = walk(data, Some(&mut d.entries), |ev| {
        match ev {
            Event::Header(h) => channels = vec![Vec::new(); h.channels as usize],
            Event::Verbatim(b) => verbatim.extend_from_slice(b),
            Event::Block { channel, samples } => channels[channel].extend_from_slice(samples),
        }
        true
    })?;
    d.channels = channels;
    d.verbatim = verbatim;
    d.stream_len = stream_len;
    Ok((info, d))
}

/// What [`walk`] finds in a stream, in order.
#[derive(Debug)]
pub enum Event<'a> {
    /// The stream header, first of all.
    Header(&'a StreamInfo),
    /// Bytes stored as they were: the original file's header (or trailer).
    Verbatim(&'a [u8]),
    /// One block of one channel's samples, bit shift applied.
    Block {
        /// The channel, from 0.
        channel: usize,
        /// Its samples (for unsigned 8-bit streams, the raw byte values).
        samples: &'a [i32],
    },
}

/// Decode the Shorten stream in `data` (with or without an appended
/// table), passing each verbatim chunk and block to `on`, which returns
/// `false` to stop early. With `entries`, seek snapshots are collected
/// there. Returns the header and the length of the stream proper.
pub fn walk(
    data: &[u8],
    mut entries: Option<&mut Vec<SeekEntry>>,
    mut on: impl FnMut(Event<'_>) -> bool,
) -> std::result::Result<(StreamInfo, u64), String> {
    // An appended table is not part of the stream (and must not count as
    // the file length in the reader's buffer accounting).
    let data = stream_bytes(data);
    if data.len() < 5 || &data[0..4] != b"ajkg" {
        return Err("not a Shorten file".into());
    }
    let version = data[4];
    if !(2..=3).contains(&version) {
        return Err(format!("Shorten version {version} streams are not supported (only 2 and 3)"));
    }
    let mut b = Bits::new(data, 5);
    let e = |m: &str| m.to_string();
    let filetype = b.ulong().map_err(e)?;
    let channels = b.ulong().map_err(e)?;
    let mut blocksize = b.ulong().map_err(e)?;
    let maxnlpc = b.ulong().map_err(e)?;
    let nmean = b.ulong().map_err(e)?;
    let nskip = b.ulong().map_err(e)?;
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(format!("unsupported channel count {channels}"));
    }
    if blocksize == 0 || blocksize > MAX_BLOCKSIZE || maxnlpc > MAX_LPC || nmean > MAX_MEAN {
        return Err("implausible stream header".into());
    }
    if nskip > 1 << 20 {
        return Err("implausible stream header".into());
    }
    let mut skipped = Vec::with_capacity(nskip as usize);
    for _ in 0..nskip {
        skipped.push(b.uvar(XBYTESIZE).map_err(e)? as u8);
    }
    let info = StreamInfo { version, filetype, channels, blocksize, maxnlpc, nmean };
    if !on(Event::Header(&info)) || (!skipped.is_empty() && !on(Event::Verbatim(&skipped))) {
        return Ok((info, 5 + b.words * 4));
    }
    let nch = channels as usize;
    let nwrap = NWRAP.max(maxnlpc as usize);
    // history[ch][..nwrap]: the samples before the block, most recent last.
    let mut history = vec![vec![0i32; nwrap]; nch];
    // The running mean starts at the format's zero level: 0x80 for unsigned
    // 8-bit audio (type 2), whose samples are the raw byte values, and 0
    // otherwise. FFmpeg decodes 8-bit Shorten this way.
    let zero_level = if filetype == 2 { 0x80 } else { 0 };
    let mut offset = vec![vec![zero_level; nmean as usize]; nch];
    let mut chunk = Vec::new();
    let mut shifted = Vec::new();
    let mut bitshift: u32 = 0;
    let mut chan = 0usize;
    let mut blocks: u64 = 0;
    let mut frames: u64 = 0;
    let mut buf = vec![0i32; blocksize as usize];

    let data_len = data.len() as u64;
    let snapshot = |(words, nbitget, gbuffer): (u64, u32, u32),
                    frames: u64,
                    bitshift: u32,
                    history: &[Vec<i32>],
                    offset: &[Vec<i32>]| {
        let (read_end, read_start, bytes_left, buffer_pos) = buffer_state(5, words, data_len);
        let mut e = SeekEntry {
            sample: frames as u32,
            read_end,
            read_start,
            bytes_left,
            buffer_pos,
            bits_left: nbitget as u16,
            bit_buffer: gbuffer,
            bitshift: bitshift as u16,
            ..Default::default()
        };
        for c in 0..history.len().min(2) {
            let h = &history[c];
            for i in 0..3 {
                e.history[c][i] = h[h.len() - 1 - i];
            }
            let o = &offset[c];
            let n = o.len().min(4);
            e.means[c][..n].copy_from_slice(&o[..n]);
        }
        e
    };

    loop {
        // shorten takes its snapshot just before reading the command of the
        // first channel's block, after any verbatim (header) or bit-shift
        // commands in front of it.
        let before = (b.words, b.nbitget, b.gbuffer);
        let cmd = b.uvar(FNSIZE).map_err(e)?;
        match cmd {
            FN_QUIT => break,
            FN_BLOCKSIZE => {
                let n = b.ulong().map_err(e)?;
                if n == 0 || n > MAX_BLOCKSIZE {
                    return Err("implausible block size".into());
                }
                blocksize = n;
                buf.resize(n as usize, 0);
            }
            FN_BITSHIFT => {
                bitshift = b.uvar(BITSHIFTSIZE).map_err(e)?;
                if bitshift > 31 {
                    return Err("implausible bit shift".into());
                }
            }
            FN_VERBATIM => {
                let n = b.uvar(VERBATIM_CKSIZE).map_err(e)?;
                if n > 1 << 16 {
                    return Err("implausible verbatim chunk".into());
                }
                chunk.clear();
                for _ in 0..n {
                    chunk.push(b.uvar(VERBATIM_BYTESIZE).map_err(e)? as u8);
                }
                if !on(Event::Verbatim(&chunk)) {
                    break;
                }
            }
            FN_DIFF0 | FN_DIFF1 | FN_DIFF2 | FN_DIFF3 | FN_QLPC | FN_ZERO => {
                if chan == 0 && blocks.is_multiple_of(BLOCKS_PER_ENTRY) {
                    if let Some(entries) = entries.as_deref_mut() {
                        entries.push(snapshot(before, frames, bitshift, &history, &offset));
                    }
                }
                let bs = blocksize as usize;
                let h = &mut history[chan];
                // The running mean, as shorten 2+ rounds it.
                let coffset: i64 = if nmean == 0 {
                    0
                } else {
                    let sum: i64 = nmean as i64 / 2 + offset[chan].iter().map(|&v| v as i64).sum::<i64>();
                    let m = sum / nmean as i64;
                    if bitshift == 0 {
                        m
                    } else {
                        (m >> (bitshift - 1)) >> 1
                    }
                };
                if cmd == FN_ZERO {
                    buf.iter_mut().for_each(|s| *s = 0);
                } else {
                    // The residual size comes first, then (for LPC) the
                    // order and coefficients, as shorten and FFmpeg read them.
                    let resn = b.uvar(ENERGYSIZE).map_err(e)?;
                    if resn > MAX_ENERGY {
                        return Err("implausible residual size".into());
                    }
                    let mut coefs = Vec::new();
                    if cmd == FN_QLPC {
                        let order = b.uvar(LPCQSIZE).map_err(e)?;
                        if order as usize > h.len() {
                            return Err("LPC order larger than the header allows".into());
                        }
                        for _ in 0..order {
                            coefs.push(b.svar(LPCQUANT).map_err(e)? as i64);
                        }
                    }
                    let hl = h.len();
                    // Samples so far: the history, then the block.
                    let at = |buf: &[i32], h: &[i32], i: isize| -> i64 {
                        if i >= 0 {
                            buf[i as usize] as i64
                        } else {
                            h[(hl as isize + i) as usize] as i64
                        }
                    };
                    for i in 0..bs {
                        let r = b.svar(resn).map_err(e)? as i64;
                        let ii = i as isize;
                        let s = match cmd {
                            FN_DIFF0 => r + coffset,
                            FN_DIFF1 => r + at(&buf, h, ii - 1),
                            FN_DIFF2 => r + 2 * at(&buf, h, ii - 1) - at(&buf, h, ii - 2),
                            FN_DIFF3 => r + 3 * (at(&buf, h, ii - 1) - at(&buf, h, ii - 2)) + at(&buf, h, ii - 3),
                            _ => {
                                // Versions 2 and 3 round the prediction: the
                                // sum starts at 1 << LPCQUANT (shorten's
                                // V2LPCQOFFSET).
                                let mut sum: i64 = 1 << LPCQUANT;
                                for (j, c) in coefs.iter().enumerate() {
                                    sum += c * (at(&buf, h, ii - j as isize - 1) - coffset);
                                }
                                r + (sum >> LPCQUANT) + coffset
                            }
                        };
                        buf[i] = i32::try_from(s).map_err(|_| "a sample out of range (the file is damaged)")?;
                    }
                }
                // Running mean of this block.
                if nmean > 0 {
                    let sum: i64 = bs as i64 / 2 + buf.iter().map(|&v| v as i64).sum::<i64>();
                    let o = &mut offset[chan];
                    o.rotate_left(1);
                    let m = sum / bs as i64;
                    *o.last_mut().unwrap() = (m << bitshift) as i32;
                }
                // Keep the last samples for the next block's prediction.
                let n = h.len();
                if bs >= n {
                    h.copy_from_slice(&buf[bs - n..]);
                } else {
                    h.rotate_left(bs);
                    h[n - bs..].copy_from_slice(&buf[..bs]);
                }
                let samples = if bitshift == 0 {
                    &buf[..bs]
                } else {
                    shifted.clear();
                    shifted.extend(buf[..bs].iter().map(|&v| v.wrapping_shl(bitshift)));
                    &shifted[..]
                };
                if !on(Event::Block { channel: chan, samples }) {
                    break;
                }
                chan += 1;
                if chan == nch {
                    chan = 0;
                    blocks += 1;
                    frames += bs as u64;
                }
            }
            other => return Err(format!("unknown command {other} (the file is damaged)")),
        }
    }
    Ok((info, (5 + b.words * 4).min(data.len() as u64)))
}

/// Make the seek table for the Shorten stream in `data`.
pub fn build_table(data: &[u8]) -> std::result::Result<SeekTable, String> {
    let mut entries = Vec::new();
    let (info, stream_len) = walk(data, Some(&mut entries), |_| true)?;
    if info.channels > 2 {
        return Err(format!("seek tables hold one or two channels; this file has {}", info.channels));
    }
    Ok(SeekTable { version: SEEK_VERSION, shn_size: stream_len as u32, entries })
}

// ---------------------------------------------------------------- files

/// The bytes of a `.shn` without any appended table.
fn stream_bytes(bytes: &[u8]) -> &[u8] {
    match appended(bytes) {
        Some((at, _)) => &bytes[..at],
        None => bytes,
    }
}

/// How a seek table is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Appended to the `.shn` (shorten's default).
    Append,
    /// In a `.skt` file beside it.
    File,
}

/// Make a seek table for the `.shn` at `path` and store it as `place`
/// says, replacing any table already there (an appended one is removed
/// when writing a `.skt`, so the file holds one table only).
pub fn write_table(path: &Path, place: Placement) -> Result<SeekTable> {
    let bytes = std::fs::read(path).at(path)?;
    let stream = stream_bytes(&bytes);
    let table = crate::legacy::guard(path, "Shorten", || build_table(stream))?.map_err(|m| Error::format(path, m))?;
    match place {
        Placement::Append => {
            let mut out = stream.to_vec();
            out.extend_from_slice(&table.to_appended_bytes());
            crate::util::write_file_replacing(path, &out)?;
        }
        Placement::File => {
            if stream.len() != bytes.len() {
                crate::util::write_file_replacing(path, stream)?;
            }
            let skt = skt_path(path);
            crate::util::write_file_replacing(&skt, &table.to_bytes())?;
        }
    }
    Ok(table)
}

/// Remove the seek table of the `.shn` at `path`: strip an appended one and
/// delete a `.skt` beside it. Returns whether there was one.
pub fn remove_table(path: &Path) -> Result<bool> {
    let bytes = std::fs::read(path).at(path)?;
    let stream = stream_bytes(&bytes);
    let mut removed = false;
    if stream.len() != bytes.len() {
        crate::util::write_file_replacing(path, stream)?;
        removed = true;
    }
    let skt = skt_path(path);
    if skt.is_file() {
        std::fs::remove_file(&skt).at(&skt)?;
        removed = true;
    }
    Ok(removed)
}

/// What [`check`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// No table, appended or beside the file.
    Missing,
    /// The table matches the audio.
    Ok(TableLocation),
    /// The table does not match (made for another file, or damaged); the
    /// first differing entry, if the entries differ.
    Mismatch(TableLocation, String),
}

/// Compare the `.shn` at `path`'s seek table with the one its audio calls for.
pub fn check(path: &Path) -> Result<Check> {
    let Some((loc, found)) = find(path)? else { return Ok(Check::Missing) };
    let bytes = std::fs::read(path).at(path)?;
    let stream = stream_bytes(&bytes);
    let want = crate::legacy::guard(path, "Shorten", || build_table(stream))?.map_err(|m| Error::format(path, m))?;
    if found.version != SEEK_VERSION {
        return Ok(Check::Mismatch(loc, format!("unknown table version {}", found.version)));
    }
    if found.entries.len() != want.entries.len() {
        return Ok(Check::Mismatch(
            loc,
            format!("{} entries; the audio calls for {}", found.entries.len(), want.entries.len()),
        ));
    }
    if let Some(i) = found.entries.iter().zip(&want.entries).position(|(a, b)| a != b) {
        return Ok(Check::Mismatch(loc, format!("entry {} (sample {}) differs", i, want.entries[i].sample)));
    }
    // `shorten` itself writes a different size into tables it makes from a
    // file that already has one, so the size field is not compared.
    Ok(Check::Ok(loc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_bytes_round_trip() {
        let e = SeekEntry {
            sample: 25600,
            read_end: 517,
            read_start: 5,
            bytes_left: 300,
            buffer_pos: 212,
            bits_left: 7,
            bit_buffer: 0xDEAD_BEEF,
            bitshift: 0,
            history: [[1, -2, 3], [-4, 5, -6]],
            means: [[7, 8, 9, 10], [-11, -12, -13, -14]],
        };
        let t = SeekTable { version: 1, shn_size: 1234, entries: vec![e.clone(), e] };
        let b = t.to_bytes();
        assert_eq!(b.len(), HEADER_LEN + 2 * ENTRY_LEN);
        assert_eq!(SeekTable::parse(&b), Some(t.clone()));
        let mut shn = b"ajkg\x02stream".to_vec();
        shn.extend_from_slice(&t.to_appended_bytes());
        let (at, back) = appended(&shn).unwrap();
        assert_eq!(at, 11);
        assert_eq!(back, t);
    }

    #[test]
    fn no_trailer_no_table() {
        assert!(appended(b"ajkg\x02just a stream with no table at all").is_none());
        // A trailer claiming more than the file holds.
        let mut b = b"ajkg\x02".to_vec();
        b.extend_from_slice(&9999u32.to_le_bytes());
        b.extend_from_slice(TRAILER_MAGIC);
        assert!(appended(&b).is_none());
    }
}
