//! VST3 hosting against a tiny gain plugin built from crates/test-plugin.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use taper_core::audio::{self, PcmWrite};
use taper_core::effects::{self, ProcessOptions};
use taper_core::ops::OutputSpec;
use taper_core::plugins::{self, PluginSlot};
use taper_core::wav::WavWriter;
use taper_core::PcmFormat;

/// Build the test plugin (once) and return a single-file .vst3 for it.
fn gain_plugin() -> PathBuf {
    static P: OnceLock<PathBuf> = OnceLock::new();
    P.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = root.join("target/test-plugin");
        let st = Command::new(env!("CARGO"))
            .args(["build", "--quiet", "--manifest-path"])
            .arg(root.join("crates/test-plugin/Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .status()
            .expect("cargo runs");
        assert!(st.success(), "test plugin build failed");
        let lib = if cfg!(windows) {
            "tapertools_test_plugin.dll"
        } else if cfg!(target_os = "macos") {
            "libtapertools_test_plugin.dylib"
        } else {
            "libtapertools_test_plugin.so"
        };
        let dir = target.join("bundle");
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("Gain.vst3");
        std::fs::copy(target.join("debug").join(lib), &out).unwrap();
        out
    })
    .clone()
}

fn write_float(path: &Path, ch: usize, frames: usize, f: impl Fn(usize, usize) -> f32) {
    let fmt = PcmFormat::float(48_000, ch as u16, 32);
    let mut data = Vec::new();
    for i in 0..frames {
        for c in 0..ch {
            data.extend_from_slice(&f(i, c).to_le_bytes());
        }
    }
    let mut w: Box<dyn PcmWrite> = Box::new(WavWriter::create(path, fmt).unwrap());
    w.write(&data).unwrap();
    w.finish().unwrap();
}

fn read_float(path: &Path) -> Vec<f32> {
    let mut r = audio::open(path).unwrap();
    let fmt = r.format();
    let mut out = vec![0u8; r.data_len() as usize];
    let n = audio::read_full(r.as_mut(), &mut out).unwrap();
    out.truncate(n);
    let mut v = Vec::new();
    taper_core::resample::pcm_to_f32(&fmt, &out, &mut v);
    v
}

#[test]
fn scan_load_params_state_and_process() {
    let bundle = gain_plugin();
    let (list, failed) = plugins::scan_in_process(std::slice::from_ref(&bundle));
    assert!(failed.is_empty(), "{failed:?}");
    let info = list.iter().find(|p| p.path == bundle).expect("gain plugin listed").clone();
    assert!(info.name.starts_with("Gain"), "{}", info.name);
    assert_eq!(plugins::find(bundle.to_str().unwrap(), &[]).unwrap(), info);

    let mut p = plugins::load(&info).unwrap();
    let params = p.params();
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name, "Gain");
    p.set_param(0, 0.25);
    assert_eq!(p.param(0), 0.25);
    let state = p.save_state().unwrap();
    drop(p);

    // In the chain: half the input... the plugin's gain is the normalized value.
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("in.wav");
    write_float(&f, 2, 10_000, |i, c| ((i % 100) as f32 / 100.0) * if c == 0 { 1.0 } else { -1.0 });
    let mut slot = PluginSlot::new(info.clone());
    slot.params.push((0, 0.5));
    let opts = ProcessOptions { plugins: vec![slot.clone()], ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let res =
        effects::process(std::slice::from_ref(&f), &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(()))
            .unwrap();
    let a = read_float(&f);
    let b = read_float(&res[0].output);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert!((x * 0.5 - y).abs() < 1e-6, "{x} {y}");
    }
    // Bypassed: untouched.
    slot.bypass = true;
    let opts = ProcessOptions { plugins: vec![slot], ..Default::default() };
    let res =
        effects::process(std::slice::from_ref(&f), &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(()))
            .unwrap();
    assert_eq!(read_float(&res[0].output), a);
    let _ = state;
}

#[test]
fn track_plugins_run_on_their_own_track() {
    use taper_core::effects::{Mixer, Track};
    let bundle = gain_plugin();
    let (list, _) = plugins::scan_in_process(std::slice::from_ref(&bundle));
    let info = list.iter().find(|p| p.path == bundle).expect("gain plugin listed").clone();
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("in.wav");
    // Longer than one plugin block, so the chain runs several times.
    write_float(&f, 2, 50_000, |i, c| ((i % 100) as f32 / 100.0 - 0.5) * if c == 0 { 1.0 } else { 0.5 });
    let mut slot = PluginSlot::new(info);
    slot.params.push((0, 0.5));
    let mut left = Track::new(0);
    left.plugins.push(slot);
    let mixer = Mixer { tracks: vec![left.clone(), Track::new(1)], mono: false };
    let opts = ProcessOptions { mixer: Some(mixer), ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let run = |opts: &ProcessOptions| {
        let res = effects::process(
            std::slice::from_ref(&f),
            opts,
            |_| Ok(spec.clone()),
            |f, s| s.path_for(f, ""),
            |_| Ok(()),
        )
        .unwrap();
        read_float(&res[0].output)
    };
    let a = read_float(&f);
    let b = run(&opts);
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        // Left goes through the plugin at half gain; right is untouched.
        let want = if i % 2 == 0 { x * 0.5 } else { *x };
        assert!((want - y).abs() < 1e-6, "sample {i}: {want} {y}");
    }
    // The track's chain switched off: the plain split, which is the input.
    left.fx_bypass = true;
    let opts =
        ProcessOptions { mixer: Some(Mixer { tracks: vec![left, Track::new(1)], mono: false }), ..Default::default() };
    let c = run(&opts);
    for (x, y) in a.iter().zip(&c) {
        assert!((x - y).abs() < 1e-6, "{x} {y}");
    }
}

#[test]
fn live_preview_keeps_plugins_loaded_between_changes() {
    use taper_core::effects::{Mixer, Track};
    use taper_core::plugins::PluginPool;
    use taper_core::preview::Preview;
    let bundle = gain_plugin();
    let (list, _) = plugins::scan_in_process(std::slice::from_ref(&bundle));
    let info = list.iter().find(|p| p.path == bundle).expect("gain plugin listed").clone();
    let fmt = PcmFormat::float(48_000, 2, 32);
    let input: Vec<f32> = (0..4096).flat_map(|i| [(i % 50) as f32 / 100.0, -0.25]).collect();
    let run = |p: &mut Preview| {
        let mut out = Vec::new();
        p.process(&input, &mut out).unwrap();
        assert_eq!(out.len(), input.len());
        out
    };
    // Half gain on the left track and half again on the master.
    let mut slot = PluginSlot::new(info);
    slot.params.push((0, 0.5));
    let mut left = Track::new(0);
    left.plugins.push(slot.clone());
    let opts = |left: &Track, master: &PluginSlot| ProcessOptions {
        mixer: Some(Mixer { tracks: vec![left.clone(), Track::new(1)], mono: false }),
        plugins: vec![master.clone()],
        ..Default::default()
    };
    let mut pool = PluginPool::default();
    let mut p = Preview::new_live(fmt, &opts(&left, &slot), 48_000, &mut pool).unwrap();
    assert_eq!(p.latency(), 0);
    let out = run(&mut p);
    for (i, (x, y)) in input.iter().zip(&out).enumerate() {
        let want = if i % 2 == 0 { x * 0.25 } else { x * 0.5 };
        assert!((want - y).abs() < 1e-6, "sample {i}: {want} {y}");
    }
    // A settings change: the same two plugins come back from the pool.
    p.release(&mut pool);
    assert_eq!(pool.len(), 2);
    left.plugins[0].params = vec![(0, 1.0)];
    let mut p = Preview::new_live(fmt, &opts(&left, &slot), 48_000, &mut pool).unwrap();
    assert!(pool.is_empty(), "both plugins reused");
    let out = run(&mut p);
    for (i, (x, y)) in input.iter().zip(&out).enumerate() {
        let want = x * 0.5;
        assert!((want - y).abs() < 1e-6, "sample {i}: {want} {y}");
    }
    // The track's chain switched off: still loaded, not heard.
    p.release(&mut pool);
    left.fx_bypass = true;
    let mut master_off = slot.clone();
    master_off.bypass = true;
    let mut p = Preview::new_live(fmt, &opts(&left, &master_off), 48_000, &mut pool).unwrap();
    assert!(pool.is_empty(), "switched-off plugins stay in the chain");
    let out = run(&mut p);
    for (x, y) in input.iter().zip(&out) {
        assert!((x - y).abs() < 1e-6, "{x} {y}");
    }
    p.release(&mut pool);
}
