//! Shared helpers for the end-to-end feature tests: run the real `taper`
//! program, and make small test recordings on the fly so no audio files
//! need to live in the repository.
//!
//! Every generated sample comes from integer arithmetic only (no `sin`, no
//! floating point), so a fixture is the same, byte for byte, on every
//! platform. That is what lets `golden.rs` compare the outputs' checksums
//! against ones saved in the repository.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use md5::{Digest, Md5};

/// Runs `taper` in `cwd` with its settings kept in a folder of its own, so
/// a developer's saved profiles and offsets never change a test. Returns
/// whether it succeeded and everything it printed.
pub fn taper(args: &[&str], cwd: &Path) -> (bool, String) {
    taper_with(args, cwd, &[])
}

/// [`taper`] with extra environment variables.
pub fn taper_with(args: &[&str], cwd: &Path, env: &[(&str, &Path)]) -> (bool, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_taper"));
    cmd.args(args).current_dir(cwd).env("TAPERTOOLS_CONFIG_DIR", cwd.join(".taper-config"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

/// Runs `taper` and fails the test, showing its output, if it fails.
#[track_caller]
pub fn ok(args: &[&str], cwd: &Path) -> String {
    let (ok, out) = taper(args, cwd);
    assert!(ok, "taper {} failed:\n{out}", args.join(" "));
    out
}

/// The shape of a test recording.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
}

impl Shape {
    pub const CD: Shape = Shape { rate: 44100, channels: 2, bits: 16 };
    pub const fn new(rate: u32, channels: u16, bits: u16) -> Shape {
        Shape { rate, channels, bits }
    }
    pub fn block_align(&self) -> usize {
        self.channels as usize * (self.bits as usize / 8)
    }
}

/// One stretch of a test recording.
#[derive(Clone, Copy, Debug)]
pub enum Part {
    /// "Music": a few triangle waves per channel plus a little noise, at
    /// about a third of full scale, so the lossless encoders have real
    /// work to do.
    Music(u32),
    /// Digital silence (all zeros), this many frames.
    Silence(u32),
    /// Quiet noise between songs (crowd), this many frames.
    Crowd(u32),
}

/// Little-endian PCM for `parts` in `shape`. `seed` varies the content.
pub fn pcm(shape: Shape, parts: &[Part], seed: u32) -> Vec<u8> {
    let bytes = shape.bits as usize / 8;
    let full: i64 = 1 << (shape.bits - 1);
    let mut rng = seed.wrapping_mul(2_654_435_761).wrapping_add(0x9E37_79B9);
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng
    };
    let mut out = Vec::new();
    let mut t: i64 = 0;
    for part in parts {
        let (frames, kind) = match *part {
            Part::Music(n) => (n, 0),
            Part::Silence(n) => (n, 1),
            Part::Crowd(n) => (n, 2),
        };
        for _ in 0..frames {
            for c in 0..shape.channels as i64 {
                let v: i64 = match kind {
                    0 => {
                        // Triangle waves at periods that differ per channel.
                        let tri = |period: i64| {
                            let p = (t + c * 17) % period;
                            let half = period / 2;
                            (if p < half { p } else { period - p }) * 2 * 1000 / half - 1000
                        };
                        let mix = tri(101 + c * 7) * 5 + tri(53 + c * 3) * 3 + tri(1999) * 2;
                        let noise = (next() % 201) as i64 - 100;
                        (mix * full / 30_000) + noise * full / 20_000
                    }
                    1 => 0,
                    _ => ((next() % 2001) as i64 - 1000) * full / 100_000,
                };
                let v = v.clamp(-full, full - 1);
                if bytes == 1 {
                    out.push((v + 128) as u8);
                } else {
                    out.extend_from_slice(&v.to_le_bytes()[..bytes]);
                }
            }
            t += 1;
        }
    }
    out
}

fn chunk(v: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    v.extend_from_slice(id);
    v.extend_from_slice(&(body.len() as u32).to_le_bytes());
    v.extend_from_slice(body);
    if body.len() % 2 == 1 {
        v.push(0);
    }
}

/// A WAV file of `data` (little-endian PCM) in `shape`. With `bwf`, it gets
/// a Broadcast WAV `bext` chunk the way a field recorder writes one: a
/// description, an originator, a date, a time and a timecode reference.
pub fn write_wav(path: &Path, shape: Shape, data: &[u8], bwf: bool) {
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&shape.channels.to_le_bytes());
    fmt.extend_from_slice(&shape.rate.to_le_bytes());
    fmt.extend_from_slice(&(shape.rate * shape.block_align() as u32).to_le_bytes());
    fmt.extend_from_slice(&(shape.block_align() as u16).to_le_bytes());
    fmt.extend_from_slice(&shape.bits.to_le_bytes());
    let mut body = b"WAVE".to_vec();
    if bwf {
        let mut bext = Vec::new();
        let field = |v: &mut Vec<u8>, s: &str, len: usize| {
            let mut b = s.as_bytes().to_vec();
            b.resize(len, 0);
            v.extend(b);
        };
        field(&mut bext, "sTAPE01 Test Band, made-up venue", 256);
        field(&mut bext, "TAPERTOOLS-TEST", 32);
        field(&mut bext, "FIXTURE", 32);
        field(&mut bext, "2024-05-04", 10);
        field(&mut bext, "20:15:00", 8);
        // Time reference: 20:15:00 at this rate, in samples since midnight.
        let tref = (20 * 3600 + 15 * 60) as u64 * shape.rate as u64;
        bext.extend_from_slice(&tref.to_le_bytes());
        bext.extend_from_slice(&1u16.to_le_bytes());
        bext.resize(602, 0);
        chunk(&mut body, b"bext", &bext);
    }
    chunk(&mut body, b"fmt ", &fmt);
    chunk(&mut body, b"data", data);
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&(body.len() as u32).to_le_bytes());
    file.extend(body);
    std::fs::write(path, file).unwrap();
}

/// Writes a test recording and returns its PCM.
pub fn recording(path: &Path, shape: Shape, parts: &[Part], seed: u32, bwf: bool) -> Vec<u8> {
    let data = pcm(shape, parts, seed);
    write_wav(path, shape, &data, bwf);
    data
}

/// The PCM in a WAV file (the `data` chunk), however its header is laid out.
pub fn wav_pcm(path: &Path) -> Vec<u8> {
    let b = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(&b[..4], b"RIFF", "{} is not a WAV file", path.display());
    let mut i = 12;
    while i + 8 <= b.len() {
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        if &b[i..i + 4] == b"data" {
            return b[i + 8..(i + 8 + len).min(b.len())].to_vec();
        }
        i += 8 + len + (len & 1);
    }
    panic!("{} has no data chunk", path.display());
}

/// A file's MD5, as hex.
pub fn md5_file(path: &Path) -> String {
    hex(&Md5::digest(std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))))
}

pub fn md5_bytes(b: &[u8]) -> String {
    hex(&Md5::digest(b))
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// The files in `dir` with extension `ext`, in name order.
pub fn files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
        .collect();
    v.sort();
    v
}

/// The one subfolder of `dir` (a show or disc folder a command made).
pub fn only_subdir(dir: &Path) -> PathBuf {
    let dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir() && !p.file_name().unwrap().to_string_lossy().starts_with('.'))
        .collect();
    assert_eq!(dirs.len(), 1, "expected one folder in {}: {dirs:?}", dir.display());
    dirs[0].clone()
}

/// Whether an external program can be run (`prog ARG` starts at all).
pub fn have(prog: &str, arg: &str) -> bool {
    Command::new(prog).arg(arg).output().is_ok()
}

/// Whether the reference-tool tests must not skip a missing tool. CI sets
/// `TAPERTOOLS_REQUIRE_REFERENCE_TOOLS=1` where it installs them, so a
/// broken install fails loudly instead of silently testing nothing.
pub fn require_reference_tools() -> bool {
    std::env::var_os("TAPERTOOLS_REQUIRE_REFERENCE_TOOLS").is_some_and(|v| v == "1")
}

/// Runs an external program in `cwd`, failing the test if it fails.
#[track_caller]
pub fn run(prog: &str, args: &[&str], cwd: &Path) -> String {
    let out = Command::new(prog).args(args).current_dir(cwd).output().unwrap_or_else(|e| panic!("{prog}: {e}"));
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{prog} {} failed:\n{text}", args.join(" "));
    text
}
