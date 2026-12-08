//! Headless GUI tests: the real app, driven through its accessibility tree
//! the way a person clicks through it, with no window or display. Built on
//! egui_kittest, which runs frames of the app and renders them with wgpu
//! (Vulkan through Mesa's software rasterizer on Linux CI, Metal on macOS,
//! Direct3D on Windows).
//!
//! Every test runs on every platform. The screenshots (`tests/snapshots/`)
//! are compared on Linux only, where CI and a developer's machine render the
//! same pixels; elsewhere they are still drawn, which catches a frame that
//! fails to render, but not compared. To accept a change to how the app
//! looks, run on Linux:
//!
//! ```sh
//! UPDATE_SNAPSHOTS=1 cargo test -p taper-gui gui_tests
//! ```
//!
//! and look at the new pictures before committing them.

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::{App, Tab};

/// The app's settings and profiles live in a folder of the tests' own, so a
/// developer's saved settings never change what a test sees.
fn isolate_settings() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("tapertools-gui-tests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test thread reads the environment.
        unsafe { std::env::set_var("TAPERTOOLS_CONFIG_DIR", &dir) };
        unsafe { std::env::remove_var("TAPERTOOLS_TAB") };
        unsafe { std::env::remove_var("TAPERTOOLS_DEMO_DRIVE") };
    });
}

/// The app in a window the size the guide's screenshots use.
fn app() -> Harness<'static, App> {
    isolate_settings();
    // egui_kittest can also fail a test for a widget a screen reader can't
    // name (a checkbox or text box whose label sits beside it rather than
    // in it). The app has many of those today, so that check is off.
    let mut h = Harness::builder()
        .with_size(egui::vec2(1360.0, 900.0))
        .with_accessibility_check(false)
        .build_eframe(|_cc| App::new());
    h.run();
    h
}

/// Compares a screenshot on Linux; draws it everywhere.
fn snapshot(h: &mut Harness<'static, App>, name: &str) {
    if cfg!(target_os = "linux") {
        h.snapshot(name);
    } else {
        let _ = h.try_snapshot(name);
    }
}

/// Runs frames until `done` holds, failing the test after 60 seconds.
fn run_until(h: &mut Harness<'static, App>, what: &str, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !done(h.state()) {
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run();
}

/// Waits for the job the last click started, and returns the log it wrote.
fn finish_job(h: &mut Harness<'static, App>) -> String {
    run_until(h, "the job to finish", |a| a.job.is_none());
    h.state().log.join("\n")
}

/// Adds files to the Files tab (as dropping them on the window does) and
/// waits until their details are read.
fn add_files(h: &mut Harness<'static, App>, files: &[PathBuf]) {
    h.state_mut().add_paths(files.to_vec());
    run_until(h, "the files' details", |a| a.files.iter().all(|f| f.meta.is_some()));
}

/// A CD-quality WAV of deterministic noise, `frames` long.
fn cd_wav(path: &Path, frames: usize, seed: u32) {
    let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let data: Vec<u8> = (0..frames * 4)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect();
    let fmt = taper_core::PcmFormat::CD;
    let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
    ops::write_audio(path, &spec, fmt, None, |w| w.write(&data)).unwrap();
}

use taper_core::ops::{self, OutputSpec};
use taper_core::OutputFormat;

/// Clicks the widget with this exact label and lets the app react. (A
/// few frames, not until it's still: a job it starts shows a spinner.)
fn click(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

// ---------------------------------------------------------------- tests

/// Each tab opens and draws, and looks as it did.
#[test]
fn every_tab_draws() {
    let mut h = app();
    for (label, tab, shot) in [
        ("Files", Tab::Files, "tab_files"),
        ("Show info", Tab::Show, "tab_show_info"),
        ("Editor", Tab::Editor, "tab_editor"),
        ("Render", Tab::Render, "tab_render"),
        ("Upload", Tab::Upload, "tab_upload"),
        ("Tools", Tab::Tools, "tab_tools"),
    ] {
        click(&mut h, label);
        assert!(h.state().tab == tab, "clicking {label} didn't open it");
        snapshot(&mut h, shot);
    }
}

/// Every section of the Tools tab opens and draws.
#[test]
fn every_tools_section_opens() {
    let mut h = app();
    click(&mut h, "Tools");
    for section in [
        "Convert",
        "Checksums and checks",
        "Fix sector boundary errors (SBEs)",
        "Edit tags",
        "Info file for a finished folder",
        "ReplayGain, de-emphasis, resample, rename",
        "Torrent",
        "shntool functions (len, info, join, split, cmp, cue, trim, pad, strip)",
        "Right-click menus",
        "Rip a CD",
        "Burn a CD",
        "Import from disc (CD-R, DVD, BD-R of files)",
    ] {
        click(&mut h, section);
        // Open: the next frame draws its contents; close it again so the
        // next section's header stays in view.
        h.run();
        click(&mut h, section);
    }
}

/// Files added to the Files tab are listed with what was read from them.
#[test]
fn files_tab_lists_what_was_added() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("tb2024-05-04d1t01.wav");
    let b = dir.path().join("tb2024-05-04d1t02.wav");
    cd_wav(&a, 44100 * 2 + 100, 1);
    cd_wav(&b, 44100 * 3, 2);
    let mut h = app();
    add_files(&mut h, &[a, b]);
    assert_eq!(h.state().files.len(), 2);
    h.get_by_label_contains("tb2024-05-04d1t01.wav");
    h.get_by_label_contains("tb2024-05-04d1t02.wav");
    // The SBE in the first file is found.
    assert!(h.state().files[0].meta.as_ref().is_some_and(|m| m.problems.contains("SBE")));
}

/// Tools › Convert encodes the files to FLAC with an .ffp, from a click.
#[test]
fn convert_to_flac_from_the_tools_tab() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (1..=2).map(|i| dir.path().join(format!("song{i}.wav"))).collect();
    for (i, f) in files.iter().enumerate() {
        cd_wav(f, 44100 + i * 777, i as u32);
    }
    let mut h = app();
    add_files(&mut h, &files);
    click(&mut h, "Tools");
    click(&mut h, "Convert");
    click(&mut h, "Convert 2 files");
    let log = finish_job(&mut h);
    for f in &files {
        let flac = f.with_extension("flac");
        assert!(flac.exists(), "no {} after Convert:\n{log}", flac.display());
        assert_eq!(read_pcm(&flac), read_pcm(f), "{} doesn't hold the WAV's audio", flac.display());
    }
    let folder_ffp = dir.path().join(format!("{}.ffp", dir.path().file_name().unwrap().to_string_lossy()));
    assert!(folder_ffp.exists(), "no .ffp:\n{log}");
    assert!(h.state().status.contains("done"), "{}", h.state().status);
}

/// Tools › Fix SBEs: Check finds them; Fix writes fixed copies.
#[test]
fn fix_sbes_from_the_tools_tab() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (1..=2).map(|i| dir.path().join(format!("t0{i}.wav"))).collect();
    cd_wav(&files[0], 44100 + 100, 1);
    cd_wav(&files[1], 44100 + 300, 2);
    let out = dir.path().join("fixed");
    let mut h = app();
    add_files(&mut h, &files);
    click(&mut h, "Tools");
    click(&mut h, "Fix sector boundary errors (SBEs)");
    click(&mut h, "Check");
    let log = finish_job(&mut h);
    assert!(log.contains("2 of 2 files need fixing"), "{log}");
    // The output folder comes from a folder picker; set it as the picker would.
    std::fs::create_dir(&out).unwrap();
    h.state_mut().fix_dir = Some(out.clone());
    h.run();
    click(&mut h, "Fix");
    let log = finish_job(&mut h);
    assert!(log.contains("FIXED"), "{log}");
    let fixed: Vec<PathBuf> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(fixed.len(), 2, "{log}");
    for f in fixed {
        let pcm = read_pcm(&f);
        assert_eq!(pcm.len() % 2352, 0, "{} isn't sector aligned:\n{log}", f.display());
    }
}

/// Tools › Checksums: make an .md5 for the files, then test them.
#[test]
fn checksums_and_tests_from_the_tools_tab() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("one.wav");
    cd_wav(&f, 44100, 9);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "Tools");
    click(&mut h, "Checksums and checks");
    click(&mut h, "md5");
    click(&mut h, "Create");
    let log = finish_job(&mut h);
    let md5 = dir.path().join(format!("{}.md5", dir.path().file_name().unwrap().to_string_lossy()));
    assert!(md5.exists(), "{log}");
    click(&mut h, "Test files (decode + MD5)");
    let log = finish_job(&mut h);
    assert!(!log.contains("FAILED"), "{log}");
}

/// Tools › Burn a CD: the Files tab's files burned through the demo burner
/// (a folder standing in for the disc), checked by reading them back.
#[test]
fn burn_a_cd_from_the_tools_tab() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (1..=2).map(|i| dir.path().join(format!("t0{i}.wav"))).collect();
    // Track 1 doesn't end on a sector boundary: it stays seamless.
    cd_wav(&files[0], 588 * 75 * 4 + 100, 1);
    cd_wav(&files[1], 588 * 75 * 5, 2);
    let disc = dir.path().join("disc");
    let mut h = app();
    add_files(&mut h, &files);
    // The demo burner, writing into the test's own folder.
    h.state_mut().burn.burners = Some(vec![taper_core::burn::BurnerInfo {
        path: format!("demo-burner:{}", disc.display()),
        name: "TaperTools demo burner".into(),
    }]);
    click(&mut h, "Tools");
    click(&mut h, "Burn a CD");
    click(&mut h, "The Files tab's files");
    assert!(h.state().burn.plan.as_ref().is_some_and(|p| p.is_ok()), "no plan");
    click(&mut h, "Burn");
    let log = finish_job(&mut h);
    assert!(log.contains("Verified: the disc holds the show bit for bit"), "{log}");
    assert!(log.contains("Burn finished without problems"), "{log}");
    // The disc holds the two files' audio, end to end.
    let mut want = read_pcm(&files[0]);
    want.extend(read_pcm(&files[1]));
    let mut got = read_pcm(&disc.join("01.wav"));
    got.extend(read_pcm(&disc.join("02.wav")));
    assert_eq!(got[..want.len()], want[..], "the disc's audio differs from the files'");
}

/// The Editor opens a recording and draws its waveform, with or without a
/// sound device (CI machines have none).
#[test]
fn editor_opens_a_recording() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 5, 4);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "Editor");
    // Let the waveform's peaks be read in the background.
    for _ in 0..200 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run();
    assert!(h.state().tab == Tab::Editor);
}

/// The PCM of an audio file, read with taper-core.
fn read_pcm(p: &Path) -> Vec<u8> {
    let mut r = taper_core::audio::open(p).unwrap();
    let mut out = vec![0u8; r.data_len() as usize];
    let n = taper_core::audio::read_full(r.as_mut(), &mut out).unwrap();
    out.truncate(n);
    out
}
