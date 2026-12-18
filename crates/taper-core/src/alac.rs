//! Apple Lossless (ALAC) in an MPEG-4 audio file (`.m4a`).
//!
//! ALAC is the lossless format of Apple's players and of iTunes and Music
//! libraries, so a show that is traded as FLAC is often converted to ALAC to
//! be played on an iPhone. TaperBench reads and writes it like any other
//! lossless format.
//!
//! The codec work is done by two crates: `alac` (Edward Barnard,
//! MIT/Apache-2.0, vendored in `crates/alac-decoder` with a fix to its bit
//! reader) decodes, and `alac-encoder` (a Rust port of Apple's open-source
//! encoder, vendored in `crates/alac-encoder` so it can take 24- and 32-bit
//! input) encodes. This module does the container: it reads the MPEG-4
//! atoms that say where each compressed packet is, and writes a plain
//! `.m4a` with one audio track. It also puts 3 or more channels into
//! ALAC's channel order on the way in and back into WAV order on the way
//! out (see `WAV_FROM_ALAC`).
//!
//! # The file layout written here
//!
//! ```text
//! ftyp  M4A , compatible with M4A /mp42/isom
//! wide  (8 bytes; becomes part of a 64-bit mdat header if the audio passes 4 GB)
//! mdat  the ALAC packets, 4096 sample frames each (the last one shorter)
//! moov  mvhd, trak (tkhd, mdia (mdhd, hdlr soun, minf (smhd, dinf, stbl)))
//! ```
//!
//! The index (`moov`) goes after the audio, as iTunes and `afconvert` also
//! allow: then the packets can be written as they are encoded, and adding
//! tags later (which grows `moov`) never moves the audio, so no chunk
//! offsets have to be rewritten. Tags and album art are written into
//! `moov/udta/meta/ilst` by [`crate::tags`], like any other M4A.
//!
//! # Reading
//!
//! Any MPEG-4 file whose first audio track is ALAC is read, wherever its
//! `moov` is. An M4A holding AAC (lossy) is recognized and refused with a
//! message saying so. ALAC packets decode independently, so
//! [`AlacReader::seek_frame`] jumps straight to the packet holding a
//! position, which the editor uses for playback.
//!
//! ALAC carries no checksum of its own; `taper test` checks that every
//! packet decodes and that the length matches the index.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::audio::{PcmRead, PcmWrite};
use crate::error::{Error, IoContext, Result};
use crate::format::PcmFormat;
use crate::legacy::guard;

/// Sample frames in each ALAC packet TaperBench writes (Apple's default).
pub const FRAMES_PER_PACKET: u32 = 4096;

/// Biggest `moov` atom read into memory. An hour of 4096-frame packets
/// needs a few hundred kilobytes of index; this allows days.
const MAX_MOOV: u64 = 256 << 20;

/// Most packets an index may list. At 4096 frames a packet this is about
/// 16 days of 48 kHz audio (4 days at 192 kHz); it keeps a damaged or
/// hostile sample table from asking for gigabytes of index (about 28 bytes
/// a packet) before the tables are cross-checked.
const MAX_PACKETS: u64 = 1 << 24;

/// Most top-level atoms looked at. A real file has a handful (`ftyp`,
/// `moov`, `mdat`, perhaps `free`, `wide`, `uuid`); a file of millions of
/// tiny atoms would otherwise cost a seek and read for each.
const MAX_TOP_LEVEL_ATOMS: usize = 10_000;

/// For each channel count, the WAV channel each ALAC channel carries, in the
/// order ALAC stores them. ALAC's channel layouts (the ones the magic
/// cookie's `chan` atom names) put the centre first: 3 channels are
/// C L R, 5.1 is C L R Ls Rs LFE, and so on, while WAV puts left and right
/// first (L R C LFE ...). Mono and stereo need no change. The tables match
/// how FFmpeg (and so most players) maps ALAC channels to its own order,
/// checked by `ffmpeg_agrees_on_multichannel_and_8_bit` in
/// `taper-cli/tests/reference.rs`.
const WAV_FROM_ALAC: [&[usize]; 8] = [
    &[0],
    &[0, 1],
    &[2, 0, 1],
    &[2, 0, 1, 3],
    &[2, 0, 1, 3, 4],
    &[2, 0, 1, 4, 5, 3],
    &[2, 0, 1, 4, 5, 6, 3],
    &[2, 6, 7, 0, 1, 4, 5, 3],
];

/// [`WAV_FROM_ALAC`] for `channels` (1 to 8).
fn wav_from_alac(channels: u16) -> &'static [usize] {
    WAV_FROM_ALAC[(channels as usize).clamp(1, 8) - 1]
}

// ---------------------------------------------------------------- atoms

/// One atom (box): its type, where its contents start and how long they are.
#[derive(Clone, Copy, Debug)]
struct Atom {
    kind: [u8; 4],
    body: u64,
    len: u64,
}

/// Walk the atoms in `data[..]` (contents of a parent atom).
fn atoms_in(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 8 <= data.len() {
        let size32 = u32::from_be_bytes(data[p..p + 4].try_into().unwrap()) as u64;
        let kind: [u8; 4] = data[p + 4..p + 8].try_into().unwrap();
        let (hdr, size) = match size32 {
            0 => (8u64, (data.len() - p) as u64),
            1 => {
                if p + 16 > data.len() {
                    break;
                }
                (16, u64::from_be_bytes(data[p + 8..p + 16].try_into().unwrap()))
            }
            s => (8, s),
        };
        if size < hdr || size > (data.len() - p) as u64 {
            break;
        }
        out.push((kind, &data[p + hdr as usize..p + size as usize]));
        p += size as usize;
    }
    out
}

/// The first child atom of type `kind`.
fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    atoms_in(data).into_iter().find(|(k, _)| k == kind).map(|(_, b)| b)
}

/// Follow a path of nested atoms.
fn nested<'a>(mut data: &'a [u8], kinds: &[&[u8; 4]]) -> Option<&'a [u8]> {
    for k in kinds {
        data = child(data, k)?;
    }
    Some(data)
}

/// The top-level atoms of a file, read from their headers only.
fn top_level(f: &mut (impl Read + Seek), file_len: u64) -> std::io::Result<Vec<Atom>> {
    let mut out = Vec::new();
    let mut pos = 0u64;
    while pos + 8 <= file_len {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8])?;
        let size32 = u32::from_be_bytes(h[0..4].try_into().unwrap()) as u64;
        let kind: [u8; 4] = h[4..8].try_into().unwrap();
        let (hdr, size) = match size32 {
            0 => (8, file_len - pos),
            1 => {
                if pos + 16 > file_len {
                    break;
                }
                f.read_exact(&mut h[8..16])?;
                (16, u64::from_be_bytes(h[8..16].try_into().unwrap()))
            }
            s => (8, s),
        };
        if size < hdr || size > file_len - pos {
            break;
        }
        out.push(Atom { kind, body: pos + hdr, len: size - hdr });
        pos += size;
        if out.len() >= MAX_TOP_LEVEL_ATOMS {
            break;
        }
    }
    Ok(out)
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

// ---------------------------------------------------------------- index

/// What the `moov` atom says about the ALAC track.
#[derive(Clone, Debug)]
struct Index {
    /// ALACSpecificConfig: the 24 bytes (or more) the decoder starts from.
    cookie: Vec<u8>,
    /// Bits per sample the encoder used (16, 20, 24 or 32).
    alac_bits: u8,
    format: PcmFormat,
    /// File offset and size of every packet, in order.
    packets: Vec<(u64, u32)>,
    /// First sample frame of every packet, plus the total at the end.
    starts: Vec<u64>,
}

impl Index {
    fn total_frames(&self) -> u64 {
        *self.starts.last().unwrap_or(&0)
    }
}

/// An MPEG-4 file's `moov` atom, and the file's length.
fn read_moov(path: &Path) -> Result<(Vec<u8>, u64)> {
    let bad = |m: &str| Error::format(path, format!("ALAC: {m}"));
    let mut f = File::open(path).at(path)?;
    let file_len = f.metadata().at(path)?.len();
    let atoms = top_level(&mut f, file_len).at(path)?;
    let moov = atoms.iter().find(|a| &a.kind == b"moov").ok_or_else(|| bad("no moov atom (the file is incomplete)"))?;
    if moov.len > MAX_MOOV {
        return Err(bad("the moov atom is implausibly large"));
    }
    let mut buf = vec![0u8; moov.len as usize];
    f.seek(SeekFrom::Start(moov.body)).at(path)?;
    f.read_exact(&mut buf).map_err(|_| bad("the moov atom is cut short"))?;
    Ok((buf, file_len))
}

/// The codec of an MPEG-4 file's first sound track (`alac`, `mp4a` for
/// AAC, ...), if it has one.
pub fn audio_codec(path: &Path) -> Option<[u8; 4]> {
    let (buf, _) = read_moov(path).ok()?;
    for (kind, trak) in atoms_in(&buf) {
        if &kind != b"trak" {
            continue;
        }
        let Some(stbl) = nested(trak, &[b"mdia", b"minf", b"stbl"]) else { continue };
        let Some(entries) = child(stbl, b"stsd").and_then(|s| s.get(8..)) else { continue };
        if let Some((codec, _)) = atoms_in(entries).into_iter().next() {
            return Some(codec);
        }
    }
    None
}

/// An MPEG-4 file's edit list for its first sound track, in sample
/// frames: how many to drop at the start (an AAC encoder's priming) and how
/// many to keep after that, when the list says. `None` when there is no
/// edit list.
pub fn sound_edit(path: &Path) -> Option<(u64, Option<u64>)> {
    let (buf, _) = read_moov(path).ok()?;
    let version_at = |b: &[u8]| b.first().copied();
    let mvhd = child(&buf, b"mvhd")?;
    let movie_scale = if version_at(mvhd)? == 1 { be32(mvhd, 20)? } else { be32(mvhd, 12)? } as u64;
    for (kind, trak) in atoms_in(&buf) {
        if &kind != b"trak" || nested(trak, &[b"mdia", b"minf", b"smhd"]).is_none() {
            continue;
        }
        let mdhd = nested(trak, &[b"mdia", b"mdhd"])?;
        let media_scale = if version_at(mdhd)? == 1 { be32(mdhd, 20)? } else { be32(mdhd, 12)? } as u64;
        let elst = nested(trak, &[b"edts", b"elst"])?;
        let v1 = version_at(elst)? == 1;
        if be32(elst, 4)? == 0 || media_scale == 0 || movie_scale == 0 {
            return None;
        }
        let (dur, time) = if v1 {
            let d = u64::from_be_bytes(elst.get(8..16)?.try_into().ok()?);
            let t = i64::from_be_bytes(elst.get(16..24)?.try_into().ok()?);
            (d, t)
        } else {
            (be32(elst, 8)? as u64, be32(elst, 12)? as i32 as i64)
        };
        if time < 0 {
            return None;
        }
        let keep = (dur > 0).then(|| (dur as u128 * media_scale as u128 / movie_scale as u128) as u64);
        return Some((time as u64, keep));
    }
    None
}

/// Read and check the index of an MPEG-4 file.
fn read_index(path: &Path) -> Result<Index> {
    let bad = |m: &str| Error::format(path, format!("ALAC: {m}"));
    let (buf, file_len) = read_moov(path)?;

    let mut lossy = false;
    for (kind, trak) in atoms_in(&buf) {
        if &kind != b"trak" {
            continue;
        }
        let Some(stbl) = nested(trak, &[b"mdia", b"minf", b"stbl"]) else { continue };
        let Some(stsd) = child(stbl, b"stsd") else { continue };
        // stsd: version/flags, entry count, then sample entries (atoms).
        let Some(entries) = stsd.get(8..) else { continue };
        let Some((codec, entry)) = atoms_in(entries).into_iter().next() else { continue };
        match &codec {
            b"alac" => return index_from_track(path, entry, stbl, file_len),
            b"mp4a" | b"ac-3" | b"ec-3" | b"Opus" => lossy = true,
            _ => {}
        }
    }
    Err(if lossy {
        bad("this M4A holds lossy audio (AAC or similar), not Apple Lossless")
    } else {
        bad("no Apple Lossless audio track")
    })
}

/// Build the index from the `alac` sample entry and the sample tables.
fn index_from_track(path: &Path, entry: &[u8], stbl: &[u8], file_len: u64) -> Result<Index> {
    let bad = |m: &str| Error::format(path, format!("ALAC: {m}"));
    // AudioSampleEntry: 6 reserved, data ref index, then version (QuickTime
    // sound descriptions 1 and 2 add 16 or 36 bytes) and the 20-byte rest.
    let version = entry.get(8..10).map(|v| u16::from_be_bytes([v[0], v[1]])).unwrap_or(0);
    let fixed = 28
        + match version {
            1 => 16,
            2 => 36,
            _ => 0,
        };
    let children = entry.get(fixed..).ok_or_else(|| bad("sample description is cut short"))?;
    let cfg = child(children, b"alac").ok_or_else(|| bad("no ALAC configuration (magic cookie)"))?;
    // The inner alac atom: version/flags, then ALACSpecificConfig.
    let cookie = cfg.get(4..).ok_or_else(|| bad("the ALAC configuration is cut short"))?;
    let (format, alac_bits, frame_length) = cookie_format(path, cookie)?;

    // Packet sizes.
    let stsz = child(stbl, b"stsz").ok_or_else(|| bad("no sample size table"))?;
    let fixed_size = be32(stsz, 4).ok_or_else(|| bad("sample size table is cut short"))?;
    let count = be32(stsz, 8).ok_or_else(|| bad("sample size table is cut short"))? as u64;
    // Check the count against what holds it before allocating for it: with
    // one size for every packet, the packets must fit in the file; with a
    // size each, the sizes must fit in the table.
    let holds = if fixed_size != 0 {
        count.saturating_mul(fixed_size as u64) <= file_len
    } else {
        count.saturating_mul(4) <= stsz.len().saturating_sub(12) as u64
    };
    if !holds {
        return Err(bad("the sample size table claims more packets than the file can hold"));
    }
    if count > MAX_PACKETS {
        return Err(bad("the sample size table lists implausibly many packets"));
    }
    let count = count as usize;
    let sizes: Vec<u32> = if fixed_size != 0 {
        vec![fixed_size; count]
    } else {
        let t = &stsz[12..12 + count * 4];
        t.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect()
    };

    // Chunk offsets.
    let chunks: Vec<u64> = if let Some(stco) = child(stbl, b"stco") {
        let n = be32(stco, 4).ok_or_else(|| bad("chunk offset table is cut short"))? as usize;
        let t = stco.get(8..8 + n.saturating_mul(4)).ok_or_else(|| bad("chunk offset table is cut short"))?;
        t.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap()) as u64).collect()
    } else if let Some(co64) = child(stbl, b"co64") {
        let n = be32(co64, 4).ok_or_else(|| bad("chunk offset table is cut short"))? as usize;
        let t = co64.get(8..8 + n.saturating_mul(8)).ok_or_else(|| bad("chunk offset table is cut short"))?;
        t.chunks_exact(8).map(|c| u64::from_be_bytes(c.try_into().unwrap())).collect()
    } else {
        return Err(bad("no chunk offset table"));
    };

    // Packets per chunk: runs of (first chunk, packets per chunk).
    let stsc = child(stbl, b"stsc").ok_or_else(|| bad("no sample-to-chunk table"))?;
    let runs = be32(stsc, 4).ok_or_else(|| bad("sample-to-chunk table is cut short"))? as usize;
    let mut stsc_runs: Vec<(usize, usize)> = Vec::new();
    for i in 0..runs.min(chunks.len().max(1)) {
        let first = be32(stsc, 8 + i * 12).ok_or_else(|| bad("sample-to-chunk table is cut short"))?;
        let per = be32(stsc, 12 + i * 12).ok_or_else(|| bad("sample-to-chunk table is cut short"))?;
        let first = first.max(1) as usize - 1;
        // Runs start at increasing chunks (the format requires it), which
        // lets the chunks below be matched to runs in one pass: looking
        // each chunk's run up from scratch made a crafted table take hours.
        if stsc_runs.last().is_some_and(|&(prev, _)| first < prev) {
            return Err(bad("the sample-to-chunk table is out of order"));
        }
        stsc_runs.push((first, per as usize));
    }
    let mut packets = Vec::with_capacity(count);
    // The last run starting at or before the chunk, as the table means it.
    let mut run = 0;
    'chunks: for (ci, &off) in chunks.iter().enumerate() {
        while stsc_runs.get(run + 1).is_some_and(|&(first, _)| first <= ci) {
            run += 1;
        }
        let per = stsc_runs.get(run).filter(|(first, _)| *first <= ci).map_or(0, |r| r.1);
        let mut at = off;
        for _ in 0..per {
            let Some(&size) = sizes.get(packets.len()) else { break 'chunks };
            if at.saturating_add(size as u64) > file_len {
                return Err(bad("a packet lies past the end of the file (the file is cut short)"));
            }
            packets.push((at, size));
            at += size as u64;
        }
    }
    if packets.len() != count {
        return Err(bad("the sample tables disagree on the number of packets"));
    }

    // Frames per packet, from the time-to-sample table. `t` can't overflow:
    // at most MAX_PACKETS packets of at most 65536 frames is under 2^40.
    let stts = child(stbl, b"stts").ok_or_else(|| bad("no time-to-sample table"))?;
    let runs = be32(stts, 4).ok_or_else(|| bad("time-to-sample table is cut short"))? as usize;
    let mut starts = Vec::with_capacity(count + 1);
    let mut t = 0u64;
    'runs: for i in 0..runs.min(count.max(1)) {
        let n = be32(stts, 8 + i * 8).ok_or_else(|| bad("time-to-sample table is cut short"))?;
        let d = be32(stts, 12 + i * 8).ok_or_else(|| bad("time-to-sample table is cut short"))?;
        if d > frame_length {
            return Err(bad("a packet claims more sample frames than the stream allows"));
        }
        for _ in 0..n {
            if starts.len() == count {
                break 'runs;
            }
            starts.push(t);
            t += d as u64;
        }
    }
    if starts.len() != count {
        return Err(bad("the time-to-sample table does not cover every packet"));
    }
    starts.push(t);

    Ok(Index { cookie: cookie.to_vec(), alac_bits, format, packets, starts })
}

/// Check an ALACSpecificConfig (the "magic cookie") and read the format,
/// bits per sample and packet length from it.
fn cookie_format(path: &Path, cookie: &[u8]) -> Result<(PcmFormat, u8, u32)> {
    let bad = |m: &str| Error::format(path, format!("ALAC: {m}"));
    if cookie.len() < 24 {
        return Err(bad("the ALAC configuration is cut short"));
    }
    let frame_length = be32(cookie, 0).unwrap_or(0);
    let alac_bits = cookie[5];
    let channels = cookie[9];
    let sample_rate = be32(cookie, 20).unwrap_or(0);
    if frame_length == 0 || frame_length > 1 << 16 {
        return Err(bad("unsupported packet length"));
    }
    if !matches!(alac_bits, 16 | 20 | 24 | 32) {
        return Err(bad(&format!("unsupported bit depth {alac_bits}")));
    }
    if !(1..=8).contains(&channels) {
        return Err(bad(&format!("unsupported channel count {channels}")));
    }
    // 20-bit audio is handed out in 24-bit containers, as WAV stores it.
    let container = if alac_bits == 20 { 24 } else { alac_bits as u16 };
    let format = PcmFormat::int(sample_rate, channels as u16, container);
    format.validate().map_err(|m| bad(&m))?;
    Ok((format, alac_bits, frame_length))
}

/// An ALAC stream that isn't in an MPEG-4 file (a CAF file's, see
/// [`crate::caf`]): its magic cookie, where each packet is, and how many
/// sample frames there are in all. Every packet but the last holds the
/// cookie's packet length; the last holds what is left.
pub(crate) fn open_packets(path: &Path, cookie: &[u8], packets: Vec<(u64, u32)>, frames: u64) -> Result<AlacReader> {
    let bad = |m: &str| Error::format(path, format!("ALAC: {m}"));
    // A CAF cookie may still carry the `frma` and `alac` atom headers that
    // QuickTime puts around it.
    let mut cookie = cookie;
    if cookie.get(4..8) == Some(b"frma") {
        cookie = &cookie[12.min(cookie.len())..];
    }
    if cookie.get(4..8) == Some(b"alac") {
        cookie = &cookie[12.min(cookie.len())..];
    }
    let (format, alac_bits, frame_length) = cookie_format(path, cookie)?;
    let n = packets.len() as u64;
    let per = frame_length as u64;
    if n == 0 && frames > 0 || n > 0 && (frames > n * per || frames <= (n - 1) * per) {
        return Err(bad("the packet table and the length disagree"));
    }
    let mut starts: Vec<u64> = (0..n).map(|i| i * per).collect();
    starts.push(frames);
    let mut r = AlacReader::from_index(path, Index { cookie: cookie.to_vec(), alac_bits, format, packets, starts })?;
    // Some writers (ffmpeg among them) count the last packet as full in the
    // table. The packet itself says how many frames it holds: decode it once
    // and believe it.
    if let Some(last) = r.ix.packets.len().checked_sub(1) {
        let frames = r.packet_frames(last)?;
        let start = r.ix.starts[last];
        *r.ix.starts.last_mut().unwrap() = start + frames;
    }
    Ok(r)
}

/// True if the MPEG-4 file at `path` holds an Apple Lossless track. Used by
/// [`crate::audio::detect`] after it has seen an `ftyp` atom.
pub fn is_alac(path: &Path) -> bool {
    read_index(path).is_ok()
}

/// Format and PCM length from the index, without decoding.
pub fn header(path: &Path) -> Result<(PcmFormat, u64)> {
    let ix = read_index(path)?;
    Ok((ix.format, ix.total_frames() * ix.format.block_align() as u64))
}

// ---------------------------------------------------------------- reader

/// Streams decoded PCM from an ALAC `.m4a`, a packet at a time.
pub struct AlacReader {
    path: PathBuf,
    file: BufReader<File>,
    ix: Index,
    decoder: alac::Decoder,
    /// Next packet to decode.
    next: usize,
    /// Decoded bytes not handed out yet, and how far into them we are.
    pending: Vec<u8>,
    pending_pos: usize,
    packet: Vec<u8>,
    samples: Vec<i32>,
}

impl AlacReader {
    /// Open an ALAC file. Reads only the index; packets are decoded as
    /// [`read`](PcmRead::read) asks for them.
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_index(path, read_index(path)?)
    }

    fn from_index(path: &Path, ix: Index) -> Result<Self> {
        let info = alac::StreamInfo::from_cookie(&ix.cookie)
            .map_err(|e| Error::format(path, format!("ALAC: bad configuration: {e}")))?;
        let samples = vec![0i32; info.max_samples_per_packet() as usize];
        let file = BufReader::with_capacity(1 << 16, File::open(path).at(path)?);
        Ok(AlacReader {
            path: path.into(),
            file,
            decoder: alac::Decoder::new(info),
            ix,
            next: 0,
            pending: Vec::new(),
            pending_pos: 0,
            packet: Vec::new(),
            samples,
        })
    }

    /// Continue reading from sample frame `frame`: decode the packet that
    /// holds it and skip to the frame. Past the end means end of audio.
    pub fn seek_frame(&mut self, frame: u64) -> Result<()> {
        self.pending.clear();
        self.pending_pos = 0;
        let total = self.ix.total_frames();
        if frame >= total {
            self.next = self.ix.packets.len();
            return Ok(());
        }
        // starts is sorted; find the last packet starting at or before frame.
        let i = self.ix.starts.partition_point(|&s| s <= frame) - 1;
        self.next = i;
        self.decode_next()?;
        let skip = (frame - self.ix.starts[i]) * self.ix.format.block_align() as u64;
        self.pending_pos = (skip as usize).min(self.pending.len());
        Ok(())
    }

    /// The sample frames packet `i` decodes to, whatever the index says.
    fn packet_frames(&mut self, i: usize) -> Result<u64> {
        let (off, size) = self.ix.packets[i];
        self.packet.resize(size as usize, 0);
        self.file.seek(SeekFrom::Start(off)).at(&self.path)?;
        self.file.read_exact(&mut self.packet).at(&self.path)?;
        let (decoder, packet, samples) = (&mut self.decoder, &self.packet, &mut self.samples);
        let got = guard(&self.path, "ALAC", || decoder.decode_packet::<i32>(packet, samples).map(|s| s.len()))?
            .map_err(|e| Error::format(&self.path, format!("ALAC: damaged packet {}: {e}", i + 1)))?;
        Ok((got / self.ix.format.channels as usize) as u64)
    }

    /// Decode packet `self.next` into `self.pending`.
    fn decode_next(&mut self) -> Result<()> {
        let (off, size) = self.ix.packets[self.next];
        let want = self.ix.starts[self.next + 1] - self.ix.starts[self.next];
        self.next += 1;
        self.packet.resize(size as usize, 0);
        self.file.seek(SeekFrom::Start(off)).at(&self.path)?;
        self.file.read_exact(&mut self.packet).at(&self.path)?;
        let (decoder, packet, samples) = (&mut self.decoder, &self.packet, &mut self.samples);
        let got = guard(&self.path, "ALAC", || decoder.decode_packet::<i32>(packet, samples).map(|s| s.len()))?
            .map_err(|e| Error::format(&self.path, format!("ALAC: damaged packet {}: {e}", self.next)))?;
        let ch = self.ix.format.channels as usize;
        let frames = (got / ch) as u64;
        if frames != want {
            return Err(Error::format(
                &self.path,
                format!("ALAC: packet {} holds {frames} sample frames, the index says {want}", self.next),
            ));
        }
        // The decoder left-justifies every sample in 32 bits; keep the top
        // bytes of the container size.
        let bps = self.ix.format.bytes_per_sample() as usize;
        self.pending.clear();
        self.pending_pos = 0;
        self.pending.resize(got * bps, 0);
        // Put the channels back in WAV order.
        let map = wav_from_alac(self.ix.format.channels);
        for (f, frame) in self.samples[..got].chunks_exact(ch).enumerate() {
            for (&v, &to) in frame.iter().zip(map) {
                let at = (f * ch + to) * bps;
                self.pending[at..at + bps].copy_from_slice(&v.to_le_bytes()[4 - bps..]);
            }
        }
        Ok(())
    }

    /// Bits per sample the file was encoded at (20-bit files report 24 in
    /// [`PcmRead::format`]).
    pub fn encoded_bits(&self) -> u8 {
        self.ix.alac_bits
    }
}

impl PcmRead for AlacReader {
    fn format(&self) -> PcmFormat {
        self.ix.format
    }
    fn data_len(&self) -> u64 {
        self.ix.total_frames() * self.ix.format.block_align() as u64
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        while self.pending_pos == self.pending.len() {
            if self.next >= self.ix.packets.len() {
                return Ok(0);
            }
            self.decode_next()?;
        }
        let n = (self.pending.len() - self.pending_pos).min(buf.len());
        buf[..n].copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + n]);
        self.pending_pos += n;
        Ok(n)
    }
}

// ---------------------------------------------------------------- writer

/// Encodes PCM to an ALAC `.m4a` as it arrives.
pub struct AlacWriter {
    path: PathBuf,
    out: BufWriter<File>,
    format: PcmFormat,
    encoder: alac_encoder::AlacEncoder,
    input: alac_encoder::FormatDescription,
    /// PCM waiting to fill a packet.
    buf: Vec<u8>,
    /// One packet of PCM in ALAC's channel order (3 or more channels).
    reorder: Vec<u8>,
    packet: Vec<u8>,
    /// Size and sample frames of every packet written.
    sizes: Vec<u32>,
    last_frames: u32,
    /// Where the 16-byte `wide` + `mdat` header starts.
    mdat_at: u64,
    /// Bytes of audio written into `mdat`.
    mdat_len: u64,
}

impl AlacWriter {
    /// Start an ALAC file. ALAC holds 16-, 24- and 32-bit integer audio
    /// with 1 to 8 channels; anything else is refused before writing.
    pub fn create(path: &Path, format: PcmFormat) -> Result<Self> {
        if format.float || !matches!(format.bits_per_sample, 16 | 24 | 32) || !(1..=8).contains(&format.channels) {
            return Err(Error::format(
                path,
                format!("Apple Lossless holds 16-, 24- or 32-bit audio with 1 to 8 channels (input is {format})"),
            ));
        }
        let bits = format.bits_per_sample as u32;
        let rate = format.sample_rate as f64;
        let ch = format.channels as u32;
        let output = alac_encoder::FormatDescription::alac_with_bit_depth(rate, FRAMES_PER_PACKET, ch, bits);
        let input = alac_encoder::FormatDescription::pcm_with_bit_depth(rate, ch, bits);
        let packet = vec![0u8; output.max_packet_size()];
        let encoder = alac_encoder::AlacEncoder::new(&output);

        let mut out = BufWriter::with_capacity(1 << 20, File::create(path).at(path)?);
        let ftyp = atom(b"ftyp", &[b"M4A ".as_slice(), &0u32.to_be_bytes(), b"M4A ", b"mp42", b"isom"].concat());
        out.write_all(&ftyp).at(path)?;
        let mdat_at = ftyp.len() as u64;
        // Placeholder header; see finish().
        out.write_all(&[0u8; 16]).at(path)?;
        Ok(AlacWriter {
            path: path.into(),
            out,
            format,
            encoder,
            input,
            buf: Vec::new(),
            reorder: Vec::new(),
            packet,
            sizes: Vec::new(),
            last_frames: FRAMES_PER_PACKET,
            mdat_at,
            mdat_len: 0,
        })
    }

    /// Encode `self.buf[from..from + len]` (at most one packet's worth of
    /// PCM) and write it.
    fn encode(&mut self, from: usize, len: usize) -> Result<()> {
        let pcm = &self.buf[from..from + len];
        let ch = self.format.channels as usize;
        let n = if ch <= 2 {
            self.encoder.encode(&self.input, pcm, &mut self.packet)
        } else {
            // From WAV channel order to ALAC's (see WAV_FROM_ALAC).
            let bps = self.format.bytes_per_sample() as usize;
            let map = wav_from_alac(self.format.channels);
            self.reorder.clear();
            for frame in pcm.chunks_exact(ch * bps) {
                for &from in map {
                    self.reorder.extend_from_slice(&frame[from * bps..(from + 1) * bps]);
                }
            }
            self.encoder.encode(&self.input, &self.reorder, &mut self.packet)
        };
        self.out.write_all(&self.packet[..n]).at(&self.path)?;
        self.sizes.push(n as u32);
        self.last_frames = (len / self.format.block_align() as usize) as u32;
        self.mdat_len += n as u64;
        Ok(())
    }
}

impl PcmWrite for AlacWriter {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        let packet_bytes = FRAMES_PER_PACKET as usize * self.format.block_align() as usize;
        self.buf.extend_from_slice(data);
        // Encode every whole packet where it lies, then keep only the
        // part-packet left over: one move per write, however long.
        let mut done = 0;
        while self.buf.len() - done >= packet_bytes {
            self.encode(done, packet_bytes)?;
            done += packet_bytes;
        }
        if done > 0 {
            self.buf.drain(..done);
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        let block = self.format.block_align() as usize;
        if !self.buf.len().is_multiple_of(block) {
            return Err(Error::format(&self.path, "PCM data ended in the middle of a sample frame"));
        }
        if !self.buf.is_empty() {
            let len = self.buf.len();
            self.encode(0, len)?;
        }
        let frames = self.sizes.len().saturating_sub(1) as u64 * FRAMES_PER_PACKET as u64
            + if self.sizes.is_empty() { 0 } else { self.last_frames as u64 };
        let data_start = self.mdat_at + 16;
        let moov = moov(self.format, &self.encoder.magic_cookie(), &self.sizes, self.last_frames, frames, data_start);
        self.out.write_all(&moov).at(&self.path)?;
        // Fill in the mdat header: a 32-bit size after an 8-byte `wide`
        // atom, or a 64-bit size covering both when the audio passes 4 GB.
        let mut hdr = Vec::with_capacity(16);
        let mdat_size = self.mdat_len + 8;
        if mdat_size <= u32::MAX as u64 {
            hdr.extend_from_slice(&8u32.to_be_bytes());
            hdr.extend_from_slice(b"wide");
            hdr.extend_from_slice(&(mdat_size as u32).to_be_bytes());
            hdr.extend_from_slice(b"mdat");
        } else {
            hdr.extend_from_slice(&1u32.to_be_bytes());
            hdr.extend_from_slice(b"mdat");
            hdr.extend_from_slice(&(self.mdat_len + 16).to_be_bytes());
        }
        self.out.seek(SeekFrom::Start(self.mdat_at)).at(&self.path)?;
        self.out.write_all(&hdr).at(&self.path)?;
        self.out.flush().at(&self.path)?;
        Ok(())
    }
}

/// An atom: 32-bit size, type, contents.
fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(body.len() + 8);
    v.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

/// A "full" atom: version and flags, then contents.
fn full_atom(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(body.len() + 4);
    b.extend_from_slice(&((version as u32) << 24 | flags).to_be_bytes());
    b.extend_from_slice(body);
    atom(kind, &b)
}

/// The identity transformation matrix used by `mvhd` and `tkhd`.
const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn matrix() -> Vec<u8> {
    MATRIX.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// Times and duration: 32-bit fields (version 0) unless a value needs 64.
fn times(v1: bool, timescale: Option<u32>, duration: u64, track_id: Option<u32>) -> Vec<u8> {
    let mut b = Vec::new();
    let w = |b: &mut Vec<u8>, x: u64| {
        if v1 {
            b.extend_from_slice(&x.to_be_bytes())
        } else {
            b.extend_from_slice(&(x as u32).to_be_bytes())
        }
    };
    w(&mut b, 0); // creation time
    w(&mut b, 0); // modification time
    if let Some(ts) = timescale {
        b.extend_from_slice(&ts.to_be_bytes());
    }
    if let Some(id) = track_id {
        b.extend_from_slice(&id.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes()); // reserved
    }
    w(&mut b, duration);
    b
}

/// The `moov` atom for one ALAC track whose packets start at `data_start`
/// and follow each other with no gaps.
fn moov(format: PcmFormat, cookie: &[u8], sizes: &[u32], last_frames: u32, frames: u64, data_start: u64) -> Vec<u8> {
    let rate = format.sample_rate;
    let v1 = frames > u32::MAX as u64;
    let ver = v1 as u8;

    // mvhd and tkhd: duration in the movie timescale (the sample rate).
    let mut mvhd = times(v1, Some(rate), frames, None);
    mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    mvhd.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
    mvhd.extend_from_slice(&[0u8; 10]);
    mvhd.extend_from_slice(&matrix());
    mvhd.extend_from_slice(&[0u8; 24]);
    mvhd.extend_from_slice(&2u32.to_be_bytes()); // next track ID
    let mvhd = full_atom(b"mvhd", ver, 0, &mvhd);

    let mut tkhd = times(v1, None, frames, Some(1));
    tkhd.extend_from_slice(&[0u8; 8]);
    tkhd.extend_from_slice(&0u16.to_be_bytes()); // layer
    tkhd.extend_from_slice(&0u16.to_be_bytes()); // alternate group
    tkhd.extend_from_slice(&0x0100u16.to_be_bytes()); // volume
    tkhd.extend_from_slice(&[0u8; 2]);
    tkhd.extend_from_slice(&matrix());
    tkhd.extend_from_slice(&[0u8; 8]); // width, height
    let tkhd = full_atom(b"tkhd", ver, 7, &tkhd); // enabled, in movie, in preview

    let mut mdhd = times(v1, Some(rate), frames, None);
    mdhd.extend_from_slice(&0x55C4u16.to_be_bytes()); // language "und"
    mdhd.extend_from_slice(&0u16.to_be_bytes());
    let mdhd = full_atom(b"mdhd", ver, 0, &mdhd);

    let mut hdlr = vec![0u8; 4];
    hdlr.extend_from_slice(b"soun");
    hdlr.extend_from_slice(&[0u8; 12]);
    hdlr.extend_from_slice(b"SoundHandler\0");
    let hdlr = full_atom(b"hdlr", 0, 0, &hdlr);

    // The sample entry. The 16.16 sample rate field cannot hold rates over
    // 65535 Hz; players take the rate from the ALAC configuration then.
    let mut entry = vec![0u8; 6];
    entry.extend_from_slice(&1u16.to_be_bytes()); // data reference index
    entry.extend_from_slice(&[0u8; 8]); // version, revision, vendor
    entry.extend_from_slice(&format.channels.to_be_bytes());
    entry.extend_from_slice(&format.bits_per_sample.to_be_bytes());
    entry.extend_from_slice(&[0u8; 4]); // compression ID, packet size
    let rate16 = if rate <= 0xFFFF { rate << 16 } else { 0 };
    entry.extend_from_slice(&rate16.to_be_bytes());
    entry.extend_from_slice(&full_atom(b"alac", 0, 0, cookie));
    let mut stsd = 1u32.to_be_bytes().to_vec();
    stsd.extend_from_slice(&atom(b"alac", &entry));
    let stsd = full_atom(b"stsd", 0, 0, &stsd);

    // stts: full packets, then the last one if it is shorter.
    let n = sizes.len() as u32;
    let mut runs: Vec<(u32, u32)> = Vec::new();
    if n > 0 {
        if last_frames == FRAMES_PER_PACKET {
            runs.push((n, FRAMES_PER_PACKET));
        } else {
            if n > 1 {
                runs.push((n - 1, FRAMES_PER_PACKET));
            }
            runs.push((1, last_frames));
        }
    }
    let mut stts = (runs.len() as u32).to_be_bytes().to_vec();
    for (c, d) in &runs {
        stts.extend_from_slice(&c.to_be_bytes());
        stts.extend_from_slice(&d.to_be_bytes());
    }
    let stts = full_atom(b"stts", 0, 0, &stts);

    // Chunks of up to 64 packets, back to back in mdat.
    const PER_CHUNK: usize = 64;
    let mut offsets = Vec::new();
    let mut at = data_start;
    for chunk in sizes.chunks(PER_CHUNK) {
        offsets.push(at);
        at += chunk.iter().map(|&s| s as u64).sum::<u64>();
    }
    let mut stsc_runs = Vec::new();
    if !sizes.is_empty() {
        let full = sizes.len() / PER_CHUNK;
        let rest = sizes.len() % PER_CHUNK;
        if full > 0 {
            stsc_runs.push((1u32, PER_CHUNK as u32));
        }
        if rest > 0 {
            stsc_runs.push((full as u32 + 1, rest as u32));
        }
    }
    let mut stsc = (stsc_runs.len() as u32).to_be_bytes().to_vec();
    for (first, per) in &stsc_runs {
        stsc.extend_from_slice(&first.to_be_bytes());
        stsc.extend_from_slice(&per.to_be_bytes());
        stsc.extend_from_slice(&1u32.to_be_bytes());
    }
    let stsc = full_atom(b"stsc", 0, 0, &stsc);

    let mut stsz = 0u32.to_be_bytes().to_vec();
    stsz.extend_from_slice(&n.to_be_bytes());
    for s in sizes {
        stsz.extend_from_slice(&s.to_be_bytes());
    }
    let stsz = full_atom(b"stsz", 0, 0, &stsz);

    let stco = if offsets.last().is_some_and(|&o| o > u32::MAX as u64) {
        let mut b = (offsets.len() as u32).to_be_bytes().to_vec();
        offsets.iter().for_each(|o| b.extend_from_slice(&o.to_be_bytes()));
        full_atom(b"co64", 0, 0, &b)
    } else {
        let mut b = (offsets.len() as u32).to_be_bytes().to_vec();
        offsets.iter().for_each(|&o| b.extend_from_slice(&(o as u32).to_be_bytes()));
        full_atom(b"stco", 0, 0, &b)
    };

    let stbl = atom(b"stbl", &[stsd, stts, stsc, stsz, stco].concat());
    let smhd = full_atom(b"smhd", 0, 0, &[0u8; 4]);
    let dref = full_atom(b"dref", 0, 0, &[1u32.to_be_bytes().to_vec(), full_atom(b"url ", 0, 1, &[])].concat());
    let dinf = atom(b"dinf", &dref);
    let minf = atom(b"minf", &[smhd, dinf, stbl].concat());
    let mdia = atom(b"mdia", &[mdhd, hdlr, minf].concat());
    let trak = atom(b"trak", &[tkhd, mdia].concat());
    atom(b"moov", &[mvhd, trak].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{PcmRead, PcmWrite};

    #[test]
    fn atoms_parse_back() {
        let a = [atom(b"abcd", b"xyz"), atom(b"efgh", &[])].concat();
        let v = atoms_in(&a);
        assert_eq!(v.len(), 2);
        assert_eq!(&v[0].0, b"abcd");
        assert_eq!(v[0].1, b"xyz");
        assert_eq!(&v[1].0, b"efgh");
    }

    /// The sample tables of a track, with `chunks` chunk offsets and the
    /// sample-to-chunk `runs` given, and no packets.
    fn tables(chunks: usize, runs: &[(u32, u32)]) -> (Vec<u8>, Vec<u8>) {
        let mut cookie = vec![0u8; 24];
        cookie[0..4].copy_from_slice(&4096u32.to_be_bytes());
        cookie[5] = 16;
        cookie[9] = 2;
        cookie[20..24].copy_from_slice(&44100u32.to_be_bytes());
        let mut entry = vec![0u8; 28];
        entry.extend_from_slice(&full_atom(b"alac", 0, 0, &cookie));
        let stsz = full_atom(b"stsz", 0, 0, &[1u32.to_be_bytes(), 0u32.to_be_bytes()].concat());
        let mut stco = (chunks as u32).to_be_bytes().to_vec();
        stco.resize(4 + chunks * 4, 0);
        let mut stsc = (runs.len() as u32).to_be_bytes().to_vec();
        for (first, per) in runs {
            stsc.extend_from_slice(&[first.to_be_bytes(), per.to_be_bytes(), 1u32.to_be_bytes()].concat());
        }
        let stts = full_atom(b"stts", 0, 0, &0u32.to_be_bytes());
        let stbl = [stsz, full_atom(b"stco", 0, 0, &stco), full_atom(b"stsc", 0, 0, &stsc), stts].concat();
        (entry, stbl)
    }

    #[test]
    fn crafted_sample_to_chunk_tables_are_read_in_one_pass() {
        let path = Path::new("crafted.m4a");
        // 200,000 chunks and as many runs: matching each chunk to its run
        // from scratch took hours.
        let mut runs = vec![(1, 0)];
        runs.resize(200_000, (u32::MAX, 0));
        let (entry, stbl) = tables(200_000, &runs);
        let t = std::time::Instant::now();
        let _ = index_from_track(path, &entry, &stbl, 1 << 20);
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
        // Runs must start at increasing chunks, as the format says.
        let (entry, stbl) = tables(10, &[(5, 1), (2, 1)]);
        let e = index_from_track(path, &entry, &stbl, 1 << 20).err().unwrap().to_string();
        assert!(e.contains("out of order"), "{e}");
    }

    #[test]
    fn truncated_atom_stops_the_walk() {
        let mut a = atom(b"abcd", b"xyz");
        a[3] = 200; // claims more than there is
        assert!(atoms_in(&a).is_empty());
    }

    /// Deterministic noise with some tone, `frames` long.
    fn pcm(format: PcmFormat, frames: usize) -> Vec<u8> {
        let mut x = 0x1234_5678u32;
        let bps = format.bytes_per_sample() as usize;
        let mut out = Vec::new();
        for i in 0..frames * format.channels as usize {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let tone = ((i as f64 * 0.01).sin() * 8000.0) as i32;
            let v = tone + (x as i32 >> 22);
            let v = v << (8 * (bps - 2));
            out.extend_from_slice(&v.to_le_bytes()[..bps]);
        }
        out
    }

    fn write(path: &Path, format: PcmFormat, data: &[u8]) {
        let mut w: Box<dyn PcmWrite> = Box::new(AlacWriter::create(path, format).unwrap());
        // Odd-sized writes, splitting frames, as callers may.
        for chunk in data.chunks(10_007) {
            w.write(chunk).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn seeking_lands_on_the_right_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.m4a");
        let format = PcmFormat::int(48000, 2, 24);
        let frames = 3 * FRAMES_PER_PACKET as usize + 1234;
        let data = pcm(format, frames);
        write(&path, format, &data);
        let mut r = AlacReader::open(&path).unwrap();
        assert_eq!(r.data_len(), data.len() as u64);
        let align = format.block_align() as usize;
        for frame in [0usize, 1, 4095, 4096, 4097, 9000, frames - 1] {
            r.seek_frame(frame as u64).unwrap();
            let mut buf = vec![0u8; align * 300];
            let n = crate::audio::read_full(&mut r, &mut buf).unwrap();
            let want = &data[frame * align..(frame * align + buf.len()).min(data.len())];
            assert_eq!(&buf[..n], want, "seek to {frame}");
        }
        r.seek_frame(frames as u64 + 5).unwrap();
        assert_eq!(r.read(&mut [0u8; 16]).unwrap(), 0);
    }

    #[test]
    fn empty_and_tiny_files_work() {
        let dir = tempfile::tempdir().unwrap();
        let format = PcmFormat::int(44100, 1, 16);
        for frames in [0usize, 1, 4096] {
            let path = dir.path().join(format!("t{frames}.m4a"));
            let data = pcm(format, frames);
            write(&path, format, &data);
            let mut r = AlacReader::open(&path).unwrap();
            let mut buf = vec![0u8; data.len() + 8];
            let n = crate::audio::read_full(&mut r, &mut buf).unwrap();
            assert_eq!(&buf[..n], &data[..], "{frames} frames");
        }
    }

    #[test]
    fn eight_bit_and_float_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.m4a");
        assert!(AlacWriter::create(&p, PcmFormat::int(44100, 2, 8)).is_err());
        assert!(AlacWriter::create(&p, PcmFormat::float(44100, 2, 32)).is_err());
        assert!(AlacWriter::create(&p, PcmFormat::int(44100, 9, 16)).is_err());
    }

    #[test]
    fn aac_m4a_is_called_lossy() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("aac.m4a");
        let entry = atom(b"mp4a", &[0u8; 28]);
        let stsd = full_atom(b"stsd", 0, 0, &[1u32.to_be_bytes().to_vec(), entry].concat());
        let stbl = atom(b"stbl", &stsd);
        let moov = atom(b"moov", &atom(b"trak", &atom(b"mdia", &atom(b"minf", &stbl))));
        let ftyp = atom(b"ftyp", b"M4A \0\0\0\0");
        std::fs::write(&p, [ftyp, moov].concat()).unwrap();
        let e = crate::audio::detect(&p).unwrap_err().to_string();
        assert!(e.contains("lossy"), "{e}");
    }

    #[test]
    fn one_big_write_and_packet_sized_writes_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let format = PcmFormat::int(44100, 2, 16);
        let data = pcm(format, 5 * FRAMES_PER_PACKET as usize + 77);
        let packet = FRAMES_PER_PACKET as usize * format.block_align() as usize;
        for (name, size) in [("whole", data.len()), ("packets", packet), ("packet+1", packet + 1)] {
            let path = dir.path().join(format!("{name}.m4a"));
            let mut w: Box<dyn PcmWrite> = Box::new(AlacWriter::create(&path, format).unwrap());
            for chunk in data.chunks(size) {
                w.write(chunk).unwrap();
            }
            w.finish().unwrap();
            let mut r = AlacReader::open(&path).unwrap();
            let mut buf = vec![0u8; data.len() + 8];
            let n = crate::audio::read_full(&mut r, &mut buf).unwrap();
            assert_eq!(&buf[..n], &data[..], "{name}");
        }
    }

    /// Noise doesn't compress, so every packet is an escape (raw) packet.
    /// A last packet of 4095 frames also carries its 32-bit sample count,
    /// which once ran past the packet buffer and panicked (mono, and the
    /// 3-, 5- and 7-channel layouts, which have mono elements).
    #[test]
    fn incompressible_audio_with_a_long_last_packet_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        for (channels, bits) in [(1u16, 16u16), (1, 24), (1, 32), (2, 16), (3, 16), (5, 24), (7, 16)] {
            let format = PcmFormat::int(44100, channels, bits);
            let bps = (bits / 8) as usize;
            let frames = FRAMES_PER_PACKET as usize + 4095;
            let mut x: u32 = 0x9E37_79B9;
            let mut data = Vec::with_capacity(frames * channels as usize * bps);
            for _ in 0..frames * channels as usize {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                data.extend_from_slice(&x.to_le_bytes()[..bps]);
            }
            let path = dir.path().join(format!("noise-{channels}-{bits}.m4a"));
            write(&path, format, &data);
            let mut r = AlacReader::open(&path).unwrap();
            let mut buf = vec![0u8; data.len() + 8];
            let n = crate::audio::read_full(&mut r, &mut buf).unwrap();
            assert_eq!(&buf[..n], &data[..], "{channels} ch, {bits} bits");
        }
    }

    /// The partial last packet carries a 32-bit sample count. In an element
    /// after the first it can start on a 32-bit word boundary, where the
    /// `alac` crate's bit reader once shifted by 32 (a panic in debug
    /// builds, a wrong count in release ones). Only 3 or more channels
    /// have a later element that can land there, so try many lengths.
    #[test]
    fn multichannel_files_with_any_last_packet_length_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut x: u32 = 0x2545_F491;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for channels in 3u16..=8 {
            for bits in [16u16, 24, 32] {
                let format = PcmFormat::int(44100, channels, bits);
                for i in 0..12 {
                    let frames = 1 + (next() % (2 * FRAMES_PER_PACKET)) as usize;
                    let data = pcm(format, frames);
                    let path = dir.path().join(format!("m-{channels}-{bits}-{i}.m4a"));
                    write(&path, format, &data);
                    let mut r = AlacReader::open(&path).unwrap();
                    let mut buf = vec![0u8; data.len() + 8];
                    let n = crate::audio::read_full(&mut r, &mut buf)
                        .unwrap_or_else(|e| panic!("{channels} ch, {bits} bits, {frames} frames: {e}"));
                    assert_eq!(&buf[..n], &data[..], "{channels} ch, {bits} bits, {frames} frames");
                }
            }
        }
    }

    /// A small valid ALAC file with the `stsz` table's fixed size and
    /// packet count overwritten; padded to `pad_to` bytes.
    fn with_stsz(dir: &Path, fixed: u32, count: u32, pad_to: u64) -> PathBuf {
        let path = dir.join(format!("stsz-{fixed}-{count}.m4a"));
        let format = PcmFormat::int(44100, 2, 16);
        write(&path, format, &pcm(format, 3 * FRAMES_PER_PACKET as usize));
        let mut b = std::fs::read(&path).unwrap();
        let at = b.windows(4).position(|w| w == b"stsz").unwrap();
        b[at + 8..at + 12].copy_from_slice(&fixed.to_be_bytes());
        b[at + 12..at + 16].copy_from_slice(&count.to_be_bytes());
        std::fs::write(&path, b).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        if pad_to > f.metadata().unwrap().len() {
            f.set_len(pad_to).unwrap();
        }
        path
    }

    #[test]
    fn packet_count_is_checked_before_allocating() {
        let dir = tempfile::tempdir().unwrap();
        let len = std::fs::metadata(with_stsz(dir.path(), 0, 3, 0)).unwrap().len();
        // One size for all: count x size must fit in the file, not just count.
        let e = read_index(&with_stsz(dir.path(), 1000, len as u32 / 2, 0)).unwrap_err().to_string();
        assert!(e.contains("more packets than the file can hold"), "{e}");
        // A size each: the sizes must fit in the table.
        let e = read_index(&with_stsz(dir.path(), 0, len as u32 / 2, 0)).unwrap_err().to_string();
        assert!(e.contains("more packets than the file can hold"), "{e}");
        // Even when the file is big enough, a count past MAX_PACKETS is refused
        // (a sparse 17 MB file, padded after moov).
        let big = MAX_PACKETS + (1 << 20);
        let e = read_index(&with_stsz(dir.path(), 1, MAX_PACKETS as u32 + 1, big)).unwrap_err().to_string();
        assert!(e.contains("implausibly many packets"), "{e}");
        // Under the cap, a too-large count fails the cross-check, not the allocator.
        let e = read_index(&with_stsz(dir.path(), 1, 1 << 20, big)).unwrap_err().to_string();
        assert!(e.contains("disagree on the number of packets"), "{e}");
    }

    #[test]
    fn be32_refuses_short_input() {
        assert_eq!(be32(&[0, 0, 1], 0), None);
        assert_eq!(be32(&[0, 0, 0, 0, 7], 1), Some(7));
    }
}
