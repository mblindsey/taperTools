//! VST3, CLAP and VST2 hosting against a tiny gain plugin built from
//! crates/test-plugin (one library that is a VST3, a CLAP and a VST2
//! plugin), and, on macOS, Audio Unit hosting against Apple's own effects.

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
    test_plugin_as("Gain.vst3")
}

/// The same library as a single-file .clap.
fn clap_plugin() -> PathBuf {
    test_plugin_as("Gain.clap")
}

/// The same library as a VST2 plugin, named as this system names them.
fn vst2_plugin() -> PathBuf {
    test_plugin_as(if cfg!(windows) {
        "Gain.dll"
    } else if cfg!(target_os = "macos") {
        "Gain.vst"
    } else {
        "Gain.so"
    })
}

fn test_plugin_as(name: &str) -> PathBuf {
    let built = built_test_plugin();
    let out = built.parent().unwrap().join("bundle").join(name);
    static COPY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = COPY.lock().unwrap_or_else(|e| e.into_inner());
    if !out.exists() {
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        std::fs::copy(&built, &out).unwrap();
    }
    out
}

/// Build the test plugin (once) and return the library cargo made.
fn built_test_plugin() -> PathBuf {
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
            "taperbench_test_plugin.dll"
        } else if cfg!(target_os = "macos") {
            "libtaperbench_test_plugin.dylib"
        } else {
            "libtaperbench_test_plugin.so"
        };
        // A fresh copy for this run's bundles (the build may have changed).
        let _ = std::fs::remove_dir_all(target.join("debug/bundle"));
        target.join("debug").join(lib)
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
    assert_eq!(params.len(), 2);
    assert_eq!(params[0].name, "Gain");
    assert!(params[1].name == "Lookahead" && params[1].hidden);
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

/// A VST3 plugin whose latency depends on a parameter (a lookahead
/// setting): the processor only gets the parameter with audio, so the host
/// must deliver it and restart the plugin before reading the latency, or the
/// output comes out late (review item P14).
#[test]
fn vst3_latency_set_by_a_parameter_is_made_up_for() {
    let bundle = gain_plugin();
    let (list, _) = plugins::scan_in_process(std::slice::from_ref(&bundle));
    let info = list.iter().find(|p| p.path == bundle).expect("gain plugin listed").clone();

    let mut p = plugins::load(&info).unwrap();
    p.set_param(1, 1.0);
    p.activate(48_000.0, 2, 1024).unwrap();
    assert_eq!(p.latency(), 100, "the lookahead's latency, read after activation");
    p.deactivate();
    drop(p);

    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("in.wav");
    write_float(&f, 2, 10_000, |i, c| ((i % 100) as f32 / 100.0) * if c == 0 { 1.0 } else { -1.0 });
    let mut slot = PluginSlot::new(info);
    slot.params.push((1, 1.0));
    let opts = ProcessOptions { plugins: vec![slot], ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let res =
        effects::process(std::slice::from_ref(&f), &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(()))
            .unwrap();
    // Unity gain, 100 frames late inside the plugin, lined up again.
    assert_eq!(read_float(&res[0].output), read_float(&f));

    // Live playback: a plugin taken back from the pool with the setting
    // changed reports its new latency too.
    use taper_core::plugins::PluginPool;
    use taper_core::preview::Preview;
    let fmt = PcmFormat::float(48_000, 2, 32);
    let mut pool = PluginPool::default();
    let live = |slot: &PluginSlot, pool: &mut PluginPool| {
        let opts = ProcessOptions { plugins: vec![slot.clone()], ..Default::default() };
        Preview::new_live(fmt, &opts, 48_000, pool).unwrap()
    };
    let mut slot = opts.plugins[0].clone();
    slot.params = vec![(1, 0.0)];
    let mut p = live(&slot, &mut pool);
    assert_eq!(p.latency(), 0);
    p.release(&mut pool);
    slot.params = vec![(1, 1.0)];
    let mut p = live(&slot, &mut pool);
    assert!(pool.is_empty(), "the plugin was reused");
    assert_eq!(p.latency(), 100);
    p.release(&mut pool);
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
fn a_stereo_tracks_plugins_get_its_left_and_right() {
    use taper_core::effects::{Mixer, Track};
    let bundle = gain_plugin();
    let (list, _) = plugins::scan_in_process(std::slice::from_ref(&bundle));
    let info = list.iter().find(|p| p.path == bundle).expect("gain plugin listed").clone();
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("in.wav");
    write_float(&f, 2, 50_000, |i, c| ((i % 100) as f32 / 100.0 - 0.5) * if c == 0 { 1.0 } else { -0.5 });
    let mut slot = PluginSlot::new(info);
    slot.params.push((0, 0.5));
    // One plugin on a stereo track halves both sides, each on its own side
    // (a mono track's plugin would hear its one channel on both).
    let mut both = Track::stereo(0, 1);
    both.plugins.push(slot);
    let opts = ProcessOptions { mixer: Some(Mixer { tracks: vec![both], mono: false }), ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let res =
        effects::process(std::slice::from_ref(&f), &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(()))
            .unwrap();
    let a = read_float(&f);
    let b = read_float(&res[0].output);
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert!((x * 0.5 - y).abs() < 1e-6, "sample {i}: {} {y}", x * 0.5);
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
    // A slot that leaves the gain alone doesn't get an instance whose gain
    // was set: it sounds as a freshly loaded one does (as a render would).
    let mut left = Track::new(0);
    let mut plain = slot.clone();
    plain.params.clear();
    left.plugins.push(plain.clone());
    let mut fresh_pool = PluginPool::default();
    let mut fresh = Preview::new_live(fmt, &opts(&left, &plain), 48_000, &mut fresh_pool).unwrap();
    let want = run(&mut fresh);
    fresh.release(&mut fresh_pool);
    let mut p = Preview::new_live(fmt, &opts(&left, &plain), 48_000, &mut pool).unwrap();
    assert_eq!(run(&mut p), want);
    p.release(&mut pool);
}

#[test]
fn clap_scan_params_state_and_process() {
    let file = clap_plugin();
    let (list, failed) = plugins::scan_in_process(std::slice::from_ref(&file));
    assert!(failed.is_empty(), "{failed:?}");
    let mine: Vec<_> = list.iter().filter(|p| p.path == file).collect();
    // The instrument in the same file is left out.
    let names: Vec<&str> = mine.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Gain (CLAP)", "Delayed Gain (CLAP)"]);
    assert!(mine.iter().all(|p| p.format == plugins::Format::Clap && p.vendor == "TaperBench tests"));
    let gain = mine[0].clone();
    let delayed = mine[1].clone();
    assert_eq!(plugins::find(file.to_str().unwrap(), &[]).unwrap(), gain);

    // Parameters are 0..1 here and 0..2 in the plugin.
    let mut p = plugins::load(&gain).unwrap();
    let params = p.params();
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name, "Gain");
    assert_eq!(params[0].default, 0.5);
    assert_eq!(p.param(0), 0.5);
    p.set_param(0, 0.25);
    assert_eq!(p.param(0), 0.25);
    assert_eq!(p.param_text(0, 0.25), "0.50x");
    let state = p.save_state().unwrap();
    drop(p);
    let mut p = plugins::load(&gain).unwrap();
    assert_eq!(p.param(0), 0.5);
    p.load_state(&state).unwrap();
    assert_eq!(p.param(0), 0.25);
    drop(p);

    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("in.wav");
    write_float(&f, 2, 10_000, |i, c| ((i % 100) as f32 / 100.0) * if c == 0 { 1.0 } else { -1.0 });
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let run = |slots: Vec<PluginSlot>| {
        let opts = ProcessOptions { plugins: slots, ..Default::default() };
        let res = effects::process(
            std::slice::from_ref(&f),
            &opts,
            |_| Ok(spec.clone()),
            |f, s| s.path_for(f, ""),
            |_| Ok(()),
        )
        .unwrap();
        read_float(&res[0].output)
    };
    let a = read_float(&f);
    // Saved settings (gain 0.5), as a project restores them.
    let mut slot = PluginSlot::new(gain.clone());
    slot.state = Some(state);
    let b = run(vec![slot]);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert!((x * 0.5 - y).abs() < 1e-6, "{x} {y}");
    }
    // 100 frames of latency, made up for: unity gain gives the input back,
    // the same length and lined up.
    let c = run(vec![PluginSlot::new(delayed.clone())]);
    assert_eq!(a, c);
    // Both in a chain, the latency plugin first.
    let mut half = PluginSlot::new(gain);
    half.params.push((0, 0.25));
    let d = run(vec![PluginSlot::new(delayed), half]);
    assert_eq!(a.len(), d.len());
    for (x, y) in a.iter().zip(&d) {
        assert!((x * 0.5 - y).abs() < 1e-6, "{x} {y}");
    }
}

/// VST2: listed with its name, maker and kind; parameters with their text;
/// settings saved and restored; and in the chain, its gain applied and the
/// latency it reports only once audio has run made up for.
#[test]
fn vst2_scan_params_state_and_process() {
    let file = vst2_plugin();
    let (list, failed) = plugins::scan_in_process(std::slice::from_ref(&file));
    assert!(failed.is_empty(), "{failed:?}");
    let mine: Vec<_> = list.iter().filter(|p| p.path == file).collect();
    assert_eq!(mine.len(), 1, "{list:?}");
    let info = mine[0].clone();
    assert_eq!(info.name, "Gain (VST2)");
    assert_eq!(info.vendor, "TaperBench tests");
    assert_eq!(info.format, plugins::Format::Vst2);
    assert_eq!(info.id, "5454676E", "TTgn");
    assert_eq!(plugins::find(file.to_str().unwrap(), &[]).unwrap(), info);

    let mut p = plugins::load(&info).unwrap();
    let params = p.params();
    assert_eq!(params.len(), 1);
    assert_eq!((params[0].name.as_str(), params[0].unit.as_str(), params[0].default), ("Gain", "x", 0.5));
    assert_eq!(p.param_text(0, 0.5), "1.00 x");
    p.set_param(0, 0.25);
    assert_eq!(p.param(0), 0.25);
    assert_eq!(p.param_text(0, 0.25), "0.50 x");
    let state = p.save_state().unwrap();
    assert!(p.ui().is_none(), "no window of its own");
    drop(p);
    let mut p = plugins::load(&info).unwrap();
    assert_eq!(p.param(0), 0.5);
    p.load_state(&state).unwrap();
    assert_eq!(p.param(0), 0.25);
    assert!(p.load_state(b"not ours").is_err());
    // Settings from a project (someone else's): saved as TaperBench saves
    // them (a header, the kind, then the program and each value), but a
    // block of data for a plugin that doesn't keep one is refused, and
    // values out of range or not numbers are kept to 0..1 or left out.
    let header = &state[..state.len() - 9];
    let with = |kind: u8, value: f32| [header, &[kind], &0i32.to_le_bytes(), &value.to_le_bytes()].concat();
    assert!(p.load_state(&with(1, 0.0)).is_err(), "not a plugin that keeps a block");
    p.load_state(&with(2, f32::NAN)).unwrap();
    assert_eq!(p.param(0), 0.25);
    p.load_state(&with(2, 5.0)).unwrap();
    assert_eq!(p.param(0), 1.0);
    drop(p);

    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("in.wav");
    write_float(&f, 2, 10_000, |i, c| ((i % 100) as f32 / 100.0) * if c == 0 { 1.0 } else { -1.0 });
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let run = |slots: Vec<PluginSlot>| {
        let opts = ProcessOptions { plugins: slots, ..Default::default() };
        let res = effects::process(
            std::slice::from_ref(&f),
            &opts,
            |_| Ok(spec.clone()),
            |f, s| s.path_for(f, ""),
            |_| Ok(()),
        )
        .unwrap();
        read_float(&res[0].output)
    };
    let a = read_float(&f);
    // Unity gain: the input back, the same length and lined up, though the
    // plugin delays it 100 samples.
    assert_eq!(a, run(vec![PluginSlot::new(info.clone())]));
    // Saved settings (gain 0.5), as a project restores them.
    let mut slot = PluginSlot::new(info.clone());
    slot.state = Some(state);
    let b = run(vec![slot]);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert!((x * 0.5 - y).abs() < 1e-6, "{x} {y}");
    }
    // A project from someone else naming parameters and a program the
    // plugin doesn't have: left out, not passed to a plugin that would use
    // them unchecked (the test plugin aborts on them, as such plugins can
    // crash). Parameter 0 still applies.
    let mut slot = PluginSlot::new(info.clone());
    let mut odd = b"TTv2\x02".to_vec();
    odd.extend_from_slice(&7i32.to_le_bytes());
    for v in [0.25f32, 0.9, 0.9] {
        odd.extend_from_slice(&v.to_le_bytes());
    }
    slot.state = Some(odd);
    slot.params = vec![(5, 0.3), (u32::MAX, 0.3)];
    let c = run(vec![slot]);
    for (x, y) in a.iter().zip(&c) {
        assert!((x * 0.5 - y).abs() < 1e-6, "{x} {y}");
    }
    let p = plugins::load(&info).unwrap();
    assert_eq!(p.param(9), 0.0);
    assert_eq!(p.param_text(9, 0.0), "0.000");
    drop(p);
    // A mono file through the stereo plugin comes back mono.
    let m = dir.path().join("mono.wav");
    write_float(&m, 1, 5_000, |i, _| (i % 50) as f32 / 50.0);
    let opts = ProcessOptions { plugins: vec![PluginSlot::new(info)], ..Default::default() };
    let res =
        effects::process(std::slice::from_ref(&m), &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(()))
            .unwrap();
    assert_eq!(read_float(&res[0].output), read_float(&m));
}

#[test]
fn clap_live_changes_reach_a_running_plugin() {
    use taper_core::effects::{Mixer, Track};
    use taper_core::plugins::PluginPool;
    use taper_core::preview::Preview;
    let file = clap_plugin();
    let (list, _) = plugins::scan_in_process(std::slice::from_ref(&file));
    let info = list.iter().find(|p| p.path == file && p.name == "Gain (CLAP)").expect("listed").clone();
    let fmt = PcmFormat::float(48_000, 2, 32);
    let input: Vec<f32> = (0..4096).flat_map(|i| [(i % 50) as f32 / 100.0, -0.25]).collect();
    let mut slot = PluginSlot::new(info);
    slot.params.push((0, 0.25));
    let opts = |slot: &PluginSlot| ProcessOptions {
        mixer: Some(Mixer { tracks: vec![Track::new(0), Track::new(1)], mono: false }),
        plugins: vec![slot.clone()],
        ..Default::default()
    };
    let mut pool = PluginPool::default();
    let mut p = Preview::new_live(fmt, &opts(&slot), 48_000, &mut pool).unwrap();
    let mut out = Vec::new();
    p.process(&input, &mut out).unwrap();
    for (x, y) in input.iter().zip(&out) {
        assert!((x * 0.5 - y).abs() < 1e-6, "{x} {y}");
    }
    // Changed while it runs: the change goes with the next block.
    p.release(&mut pool);
    slot.params = vec![(0, 1.0)];
    let mut p = Preview::new_live(fmt, &opts(&slot), 48_000, &mut pool).unwrap();
    assert!(pool.is_empty(), "the running plugin was reused");
    let mut out = Vec::new();
    p.process(&input, &mut out).unwrap();
    for (x, y) in input.iter().zip(&out) {
        assert!((x * 2.0 - y).abs() < 1e-6, "{x} {y}");
    }
    p.release(&mut pool);
}

/// Apple's own Audio Unit effects come with every Mac, so the AU host is
/// tested against AUDelay.
#[cfg(target_os = "macos")]
#[test]
fn audio_units_from_macos() {
    let (list, failed) = plugins::scan_in_process(&[]);
    assert!(!failed.iter().any(|(p, _)| p == Path::new(plugins::AUDIO_UNITS)), "{failed:?}");
    let delay = list
        .iter()
        .find(|p| p.format == plugins::Format::AudioUnit && p.id == "aufx:dely:appl")
        .unwrap_or_else(|| panic!("AUDelay listed: {list:?}"))
        .clone();
    assert_eq!(delay.name, "AUDelay");
    assert_eq!(delay.vendor, "Apple");

    let mut p = plugins::load(&delay).unwrap();
    let params = p.params();
    assert!(!params.is_empty());
    let id = params.iter().find(|p| !p.read_only).expect("a parameter to set").id;
    p.set_param(id, 0.25);
    assert!((p.param(id) - 0.25).abs() < 1e-4, "{}", p.param(id));
    assert!(!p.param_text(id, 0.25).is_empty());
    let state = p.save_state().unwrap();
    drop(p);
    let mut p = plugins::load(&delay).unwrap();
    p.load_state(&state).unwrap();
    assert!((p.param(id) - 0.25).abs() < 1e-4, "{}", p.param(id));
    drop(p);

    // Through the chain: the same length out, and not silence.
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("in.wav");
    write_float(&f, 2, 48_000, |i, _| if i % 4800 < 100 { 0.5 } else { 0.0 });
    let opts = ProcessOptions { plugins: vec![PluginSlot::new(delay)], ..Default::default() };
    let spec = OutputSpec { dir: Some(dir.path().join("out")), overwrite: true, ..Default::default() };
    let res =
        effects::process(std::slice::from_ref(&f), &opts, |_| Ok(spec.clone()), |f, s| s.path_for(f, ""), |_| Ok(()))
            .unwrap();
    let a = read_float(&f);
    let b = read_float(&res[0].output);
    assert_eq!(a.len(), b.len());
    assert!(b.iter().all(|v| v.is_finite()));
    assert!(b.iter().any(|v| v.abs() > 0.01));

    // An ID macOS doesn't have is refused, not guessed at.
    let mut fake = list.iter().find(|p| p.format == plugins::Format::AudioUnit).unwrap().clone();
    fake.id = "aufx:zzzz:zzzz".into();
    let e = plugins::load(&fake).map(|_| ()).unwrap_err().to_string();
    assert!(e.contains("isn't installed"), "{e}");
}
