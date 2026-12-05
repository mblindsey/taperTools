//! Audio plugins (VST3 and CLAP, plus Audio Units on macOS) as effects in
//! the processing chain. Plugins run offline: as fast as the computer
//! allows, in blocks, with their latency compensated so track lengths don't
//! change.
//!
//! VST2 isn't supported: Steinberg no longer licenses its SDK. VST3 has been
//! MIT licensed since version 3.8; CLAP is MIT licensed.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

pub mod vst3;

/// Plugin standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Format {
    Vst3,
    Clap,
    AudioUnit,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Vst3 => "VST3",
            Format::Clap => "CLAP",
            Format::AudioUnit => "AU",
        }
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One effect plugin found on disk.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginInfo {
    pub format: Format,
    /// Bundle or library path (for Audio Units, the component path).
    pub path: PathBuf,
    /// Class ID (VST3, as hex), plugin ID (CLAP) or type/subtype/maker (AU).
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub category: String,
}

impl std::fmt::Display for PluginInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.vendor.is_empty() {
            write!(f, "{} ({})", self.name, self.format)
        } else {
            write!(f, "{} by {} ({})", self.name, self.vendor, self.format)
        }
    }
}

/// A plugin parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub unit: String,
    /// Default, normalized 0..1.
    pub default: f64,
    /// Number of steps for stepped (switch/list) parameters; 0 = continuous.
    pub steps: i32,
    pub read_only: bool,
    pub hidden: bool,
    pub bypass: bool,
}

/// A loaded plugin instance.
pub trait Plugin: Send {
    fn info(&self) -> &PluginInfo;
    fn params(&self) -> Vec<ParamInfo>;
    /// Normalized value (0..1).
    fn param(&self, id: u32) -> f64;
    fn set_param(&mut self, id: u32, normalized: f64);
    /// How the plugin shows a value, e.g. "-6.0 dB".
    fn param_text(&self, id: u32, normalized: f64) -> String;
    /// Prepare to process `channels` channels at `rate`. Call before `process`.
    fn activate(&mut self, rate: f64, channels: usize, max_block: usize) -> Result<()>;
    /// Process one block of planar audio, `input[c].len()` frames per channel
    /// (at most `max_block`).
    fn process(&mut self, input: &[Vec<f32>], output: &mut [Vec<f32>], frames: usize) -> Result<()>;
    /// Delay the plugin adds, in frames (valid after `activate`).
    fn latency(&self) -> u32;
    fn deactivate(&mut self);
    /// The plugin's complete settings, as an opaque blob.
    fn save_state(&mut self) -> Result<Vec<u8>>;
    fn load_state(&mut self, state: &[u8]) -> Result<()>;
}

/// Where plugins live on this system, plus `TAPERTOOLS_PLUGIN_PATH`
/// (and the standard `VST3_PATH` / `CLAP_PATH`), separated like `PATH`.
pub fn default_dirs(format: Format) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let env_paths = |name: &str| -> Vec<PathBuf> {
        std::env::var_os(name).map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
    };
    v.extend(env_paths("TAPERTOOLS_PLUGIN_PATH"));
    let home = dirs::home_dir().unwrap_or_default();
    match format {
        Format::Vst3 => {
            v.extend(env_paths("VST3_PATH"));
            if cfg!(target_os = "macos") {
                v.push(home.join("Library/Audio/Plug-Ins/VST3"));
                v.push("/Library/Audio/Plug-Ins/VST3".into());
            } else if cfg!(windows) {
                if let Some(c) = std::env::var_os("CommonProgramFiles") {
                    v.push(PathBuf::from(c).join("VST3"));
                }
                if let Some(l) = std::env::var_os("LOCALAPPDATA") {
                    v.push(PathBuf::from(l).join("Programs/Common/VST3"));
                }
            } else {
                v.push(home.join(".vst3"));
                v.push("/usr/lib/vst3".into());
                v.push("/usr/local/lib/vst3".into());
            }
        }
        Format::Clap => {
            v.extend(env_paths("CLAP_PATH"));
            if cfg!(target_os = "macos") {
                v.push(home.join("Library/Audio/Plug-Ins/CLAP"));
                v.push("/Library/Audio/Plug-Ins/CLAP".into());
            } else if cfg!(windows) {
                if let Some(c) = std::env::var_os("CommonProgramFiles") {
                    v.push(PathBuf::from(c).join("CLAP"));
                }
                if let Some(l) = std::env::var_os("LOCALAPPDATA") {
                    v.push(PathBuf::from(l).join("Programs/Common/CLAP"));
                }
            } else {
                v.push(home.join(".clap"));
                v.push("/usr/lib/clap".into());
                v.push("/usr/local/lib/clap".into());
            }
        }
        Format::AudioUnit => {
            v.push(home.join("Library/Audio/Plug-Ins/Components"));
            v.push("/Library/Audio/Plug-Ins/Components".into());
        }
    }
    v
}

/// Find bundles/files with extension `ext` under `dirs` (up to 3 levels).
fn find_bundles(dirs: &[PathBuf], ext: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, ext: &str, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                out.push(p);
            } else if p.is_dir() && depth < 3 {
                walk(&p, ext, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for d in dirs {
        walk(d, ext, 0, &mut out);
    }
    out.dedup();
    out
}

/// List the effect plugins installed on this computer (and in `extra`
/// folders or bundle paths). Plugins that fail to load are skipped and
/// reported in the second list.
pub fn scan(extra: &[PathBuf]) -> (Vec<PluginInfo>, Vec<(PathBuf, String)>) {
    let mut found = Vec::new();
    let mut failed = Vec::new();
    let mut vst3_dirs: Vec<PathBuf> = extra.to_vec();
    vst3_dirs.extend(default_dirs(Format::Vst3));
    let mut bundles: Vec<PathBuf> = extra.iter().filter(|p| has_ext(p, "vst3")).cloned().collect();
    bundles.extend(find_bundles(&vst3_dirs, "vst3"));
    dedup_paths(&mut bundles);
    for b in bundles {
        match vst3::list(&b) {
            Ok(list) => found.extend(list),
            Err(e) => failed.push((b, e.to_string())),
        }
    }
    (found, failed)
}

fn has_ext(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn dedup_paths(v: &mut Vec<PathBuf>) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
}

/// Find a plugin by name (case-insensitive, whole or unique prefix), ID, or
/// bundle path.
pub fn find(query: &str, extra: &[PathBuf]) -> Result<PluginInfo> {
    let as_path = PathBuf::from(query);
    let mut extra = extra.to_vec();
    if as_path.exists() {
        extra.push(as_path.clone());
    }
    let (list, _) = scan(&extra);
    if as_path.exists() {
        let canon = std::fs::canonicalize(&as_path).unwrap_or(as_path);
        let hits: Vec<&PluginInfo> =
            list.iter().filter(|p| std::fs::canonicalize(&p.path).is_ok_and(|c| c == canon)).collect();
        if let Some(p) = hits.first() {
            return Ok((*p).clone());
        }
    }
    let q = query.to_lowercase();
    if let Some(p) = list.iter().find(|p| p.name.to_lowercase() == q || p.id.to_lowercase() == q) {
        return Ok(p.clone());
    }
    let pre: Vec<&PluginInfo> = list.iter().filter(|p| p.name.to_lowercase().starts_with(&q)).collect();
    match pre.len() {
        1 => Ok(pre[0].clone()),
        0 => Err(Error::msg(format!("no plugin called {query:?} (see `taper plugins list`)"))),
        _ => Err(Error::msg(format!(
            "{query:?} matches {}; be more specific",
            pre.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
        ))),
    }
}

/// Load a plugin instance.
pub fn load(info: &PluginInfo) -> Result<Box<dyn Plugin>> {
    match info.format {
        Format::Vst3 => Ok(Box::new(vst3::Vst3Plugin::load(info)?)),
        f => Err(Error::msg(format!("{f} plugins aren't supported in this build yet"))),
    }
}

// ---------------------------------------------------------------- chain

/// A plugin in the processing chain with its settings.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PluginSlot {
    pub plugin: PluginInfo,
    /// Saved state from `save_state` (applied first).
    #[serde(default, with = "state_b64", skip_serializing_if = "Option::is_none")]
    pub state: Option<Vec<u8>>,
    /// Parameter values to set (normalized), applied after the state.
    #[serde(default)]
    pub params: Vec<(u32, f64)>,
    #[serde(default)]
    pub bypass: bool,
}

mod state_b64 {
    use serde::{Deserialize, Deserializer, Serializer};

    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(b: &[u8]) -> String {
        let mut s = String::new();
        for c in b.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    pub fn decode(s: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let vals: Vec<u32> = s
            .bytes()
            .filter(|&c| c != b'=' && !c.is_ascii_whitespace())
            .map(|c| T.iter().position(|&t| t == c).map(|p| p as u32))
            .collect::<Option<_>>()?;
        for c in vals.chunks(4) {
            let n = c.iter().enumerate().fold(0u32, |n, (i, v)| n | v << (18 - 6 * i));
            for i in 0..c.len().saturating_sub(1) {
                out.push((n >> (16 - 8 * i)) as u8);
            }
        }
        Some(out)
    }

    pub fn serialize<S: Serializer>(v: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(b) => s.serialize_str(&encode(b)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
        let s: Option<String> = Option::deserialize(d)?;
        match s {
            Some(s) => decode(&s).map(Some).ok_or_else(|| serde::de::Error::custom("bad base64")),
            None => Ok(None),
        }
    }
}

pub use state_b64::{decode as base64_decode, encode as base64_encode};

impl PluginSlot {
    pub fn new(plugin: PluginInfo) -> PluginSlot {
        PluginSlot { plugin, state: None, params: Vec::new(), bypass: false }
    }

    /// Load the plugin and apply this slot's state and parameters.
    pub fn instantiate(&self) -> Result<Box<dyn Plugin>> {
        let mut p = load(&self.plugin)?;
        if let Some(s) = &self.state {
            p.load_state(s)?;
        }
        for &(id, v) in &self.params {
            p.set_param(id, v);
        }
        Ok(p)
    }
}

/// Runs interleaved audio through a list of plugins, compensating latency:
/// output is the same length as input, aligned with it.
pub struct Chain {
    plugins: Vec<Box<dyn Plugin>>,
    channels: usize,
    block: usize,
    /// Frames still to drop from the start (total latency).
    skip: u64,
    latency: u64,
    planar_in: Vec<Vec<f32>>,
    planar_out: Vec<Vec<f32>>,
}

impl Chain {
    pub fn new(slots: &[PluginSlot], rate: f64, channels: usize) -> Result<Chain> {
        let block = 2048;
        let mut plugins = Vec::new();
        let mut latency = 0u64;
        for s in slots.iter().filter(|s| !s.bypass) {
            let mut p = s.instantiate()?;
            p.activate(rate, channels, block).map_err(|e| Error::msg(format!("{}: {e}", s.plugin.name)))?;
            latency += p.latency() as u64;
            plugins.push(p);
        }
        Ok(Chain {
            plugins,
            channels,
            block,
            skip: latency,
            latency,
            planar_in: vec![vec![0.0; block]; channels],
            planar_out: vec![vec![0.0; block]; channels],
        })
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    fn run_block(&mut self, interleaved: &[f32], out: &mut Vec<f32>) -> Result<()> {
        let ch = self.channels;
        let frames = interleaved.len() / ch;
        for (i, f) in interleaved.chunks_exact(ch).enumerate() {
            for (buf, &v) in self.planar_in.iter_mut().zip(f) {
                buf[i] = v;
            }
        }
        for p in &mut self.plugins {
            for c in 0..ch {
                self.planar_out[c][..frames].fill(0.0);
            }
            p.process(&self.planar_in, &mut self.planar_out, frames)?;
            std::mem::swap(&mut self.planar_in, &mut self.planar_out);
        }
        let start = (self.skip.min(frames as u64)) as usize;
        self.skip -= start as u64;
        for i in start..frames {
            for c in 0..ch {
                out.push(self.planar_in[c][i]);
            }
        }
        Ok(())
    }

    /// Process a chunk in place (the first chunks come out shorter while
    /// latency is skipped).
    pub fn process(&mut self, buf: &mut Vec<f32>) -> Result<()> {
        if self.plugins.is_empty() {
            return Ok(());
        }
        let input = std::mem::take(buf);
        for blk in input.chunks(self.block * self.channels) {
            self.run_block(blk, buf)?;
        }
        Ok(())
    }

    /// Push silence through to get back the frames held by latency.
    pub fn finish(&mut self, buf: &mut Vec<f32>) -> Result<()> {
        let mut left = self.latency;
        let silence = vec![0f32; self.block * self.channels];
        while left > 0 && !self.plugins.is_empty() {
            let n = left.min(self.block as u64) as usize;
            self.run_block(&silence[..n * self.channels], buf)?;
            left -= n as u64;
        }
        Ok(())
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        for p in &mut self.plugins {
            p.deactivate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip() {
        for n in 0..20 {
            let v: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&v)).unwrap(), v);
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
    }
}
