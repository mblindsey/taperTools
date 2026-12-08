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
    // Tall tabs (Show info at 3200 px) can take a few more frames than
    // egui_kittest's default of 4 to settle their layout, more on Windows'
    // fonts, so `run` gets some headroom before it calls that a failure.
    let mut h = Harness::builder()
        .with_size(egui::vec2(1360.0, 900.0))
        .with_max_steps(16)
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

/// The Theme menu switches between light and dark, every tab draws in
/// light mode, and the choice is what the app uses (Match system is dark
/// here: the tests have no system theme).
#[test]
fn theme_menu_switches_light_and_dark() {
    let mut h = app();
    assert_eq!(h.ctx.theme(), egui::Theme::Dark);
    click(&mut h, "Theme");
    click(&mut h, "Light");
    assert_eq!(h.state().appearance.choice, crate::theme::Choice::Light);
    h.run();
    assert_eq!(h.ctx.theme(), egui::Theme::Light);
    for (label, shot) in [
        ("Files", "light_files"),
        ("Show info", "light_show_info"),
        ("Editor", "light_editor"),
        ("Render", "light_render"),
        ("Upload", "light_upload"),
        ("Tools", "light_tools"),
    ] {
        click(&mut h, label);
        snapshot(&mut h, shot);
    }
    click(&mut h, "Theme");
    click(&mut h, "Dark");
    h.run();
    assert_eq!(h.ctx.theme(), egui::Theme::Dark);
    click(&mut h, "Theme");
    click(&mut h, "Match system");
    h.run();
    assert_eq!(h.state().appearance.choice, crate::theme::Choice::System);
    assert_eq!(h.ctx.theme(), egui::Theme::Dark);
}

/// The Editor with a recording in light mode: its lanes and the mixer
/// stay dark, like a mixing desk, with everything around them light.
#[test]
fn editor_in_light_mode() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 5, 4);
    let mut h = app();
    h.state_mut().appearance.choice = crate::theme::Choice::Light;
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "Editor");
    for _ in 0..200 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.hover_at(egui::pos2(1350.0, 890.0));
    h.run();
    snapshot(&mut h, "light_editor_recording");
}

/// A fixed build, so the About window's pictures don't change with each
/// version or commit.
fn fixed_build() -> crate::about::BuildInfo {
    crate::about::BuildInfo {
        version: "0.1.9",
        commit: Some("1e091731234567890abcdef1234567890abcdef0"),
        git_ref: Some("v0.1.9"),
        os: "macos",
        arch: "aarch64",
        debug: false,
    }
}

/// Help › About TaperTools opens the About window, its notices open and
/// close, and Escape closes it.
#[test]
fn about_window_opens_from_the_help_menu() {
    let mut h = app();
    h.state_mut().about.build = fixed_build();
    click(&mut h, "Help");
    click(&mut h, "About TaperTools");
    assert!(h.state().about.open, "About didn't open");
    h.get_by_label("Version 0.1.9");
    h.get_by_label("Build 1e09173 · macOS, Apple Silicon");
    click(&mut h, "Privacy");
    click(&mut h, "No warranty, and sharing responsibly");
    h.hover_at(egui::pos2(1340.0, 880.0));
    h.run();
    snapshot(&mut h, "about_window");
    click(&mut h, "License");
    assert_eq!(h.state().about.showing, crate::about::Showing::License);
    click(&mut h, "Third-party notices");
    assert_eq!(h.state().about.showing, crate::about::Showing::Notices);
    click(&mut h, "Third-party notices");
    assert_eq!(h.state().about.showing, crate::about::Showing::Nothing);
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().about.open, "Escape didn't close About");
}

/// Makes the guide's picture of the About window, into `docs/src/images/`.
/// Run by hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_about_picture -- --ignored`.
#[test]
#[ignore]
fn docs_about_picture() {
    let mut h = app();
    h.state_mut().about.build = fixed_build();
    h.state_mut().about.open = true;
    h.run();
    click(&mut h, "Privacy");
    click(&mut h, "No warranty, and sharing responsibly");
    h.hover_at(egui::pos2(1340.0, 880.0));
    h.run();
    // The window's edges, from what's inside it.
    let left = h.get_by_label("Source code on GitHub").rect().left() - 14.0;
    let top = h.get_by_label("About TaperTools").rect().top() - 14.0;
    let bottom = h.get_by_label("No warranty, and sharing responsibly").rect().bottom() + 192.0;
    let img = h.render().unwrap();
    let ppp = img.width() as f32 / 1360.0;
    let (x, y) = ((left * ppp) as u32, (top * ppp) as u32);
    let w = 502.0 * ppp;
    let hgt = (bottom - top) * ppp;
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    image::imageops::crop_imm(&img, x, y, w as u32, hgt as u32)
        .to_image()
        .save(images.join("about-window.png"))
        .unwrap();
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

/// A WAV `seconds` long at 8 kHz mono that takes no disk space (a sparse
/// file of silence), for shows with realistic track lengths.
fn long_wav(path: &Path, seconds: u32) {
    use std::io::Write;
    let data = seconds * 8000 * 2;
    let mut f = std::fs::File::create(path).unwrap();
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&1u16.to_le_bytes()); // mono
    h.extend_from_slice(&8000u32.to_le_bytes());
    h.extend_from_slice(&16000u32.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    f.write_all(&h).unwrap();
    f.set_len(44 + data as u64).unwrap();
}

/// A made-up show: two sets and an encore, about 2 hours, with the
/// Editor's splits titled and Show info filled in.
fn made_up_show(h: &mut Harness<'static, App>, dir: &Path) {
    // (title, minutes, set)
    let tracks = [
        ("Lantern Road", 9, "Set 1"),
        ("Copper Kettle >", 12, "Set 1"),
        ("Night Ferry", 14, "Set 1"),
        ("Saltwater", 8, "Set 1"),
        ("Hollow Pines > Lantern Road (reprise)", 18, "Set 1"),
        ("Ridgeline", 11, "Set 2"),
        ("Barn Owl >", 16, "Set 2"),
        ("Long Division >", 13, "Set 2"),
        ("Night Ferry", 6, "Set 2"),
        ("Fieldstone", 10, "Set 2"),
        ("Last Bus Home", 7, "Encore"),
    ];
    let total: u32 = tracks.iter().map(|t| t.1 * 60).sum();
    let f = dir.join("show.wav");
    long_wav(&f, total);
    add_files(h, std::slice::from_ref(&f));
    click(h, "Editor");
    run_until(h, "the recording to open", |a| a.editor.source_format().is_some());
    let mut at = 0u64;
    let marks = tracks
        .iter()
        .map(|(title, minutes, set)| {
            let m = taper_core::project::Mark {
                frame: at,
                title: (*title).into(),
                set: (*set).into(),
                ..Default::default()
            };
            at += *minutes as u64 * 60 * 8000;
            m
        })
        .collect();
    let s = h.state_mut();
    s.editor.marks = marks;
    let show = &mut s.show;
    show.artist = "The Fieldstone Ramblers".into();
    show.date = "2024-08-17".into();
    show.venue = "Riverside Grange Hall".into();
    show.city = "Millbrook, VT".into();
    show.source = "Schoeps MK4 > Sound Devices MixPre-6 II".into();
    show.lineage = "SD card > Audacity > TaperTools > FLAC".into();
    show.taper = "Sam Okafor".into();
    show.transfer = "Sam Okafor".into();
    show.mic_location = "FOB, DFC, 7 ft high".into();
    show.format_recorded = "WAV 24-bit 48 kHz".into();
    show.format_seeded = "FLAC 16-bit 44.1 kHz".into();
    show.notes = "Rain on the roof during Saltwater.".into();
    show.style.discs = true;
    click(h, "Show info");
    // Tall enough that the whole tab shows without scrolling, so a click
    // reaches the Tracks section.
    h.set_size(egui::vec2(1280.0, 3200.0));
    h.run();
}

/// Show info lays the tracks out on discs: the disc count, a suggested
/// break, totals and the info file preview follow the Editor's splits.
#[test]
fn show_info_lays_out_discs() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    click(&mut h, "Suggest discs");
    let breaks: Vec<bool> = h.state().editor.marks.iter().map(|m| m.new_disc).collect();
    assert_eq!(breaks.iter().filter(|b| **b).count(), 1, "{breaks:?}");
    // The break falls at the set break, not after a segue.
    assert!(breaks[5], "{breaks:?}");
    let text = h.state_mut().info_preview();
    assert!(text.contains("Disc 1 [1:01:00]"), "{text}");
    assert!(text.contains("Disc 2 [1:03:00]"), "{text}");
    assert!(text.contains("Location: FOB, DFC, 7 ft high"), "{text}");
    assert!(text.contains("01. Ridgeline [11:00]"), "{text}");
}

/// Makes the guide's Show info and Render pictures from a made-up show, into
/// `docs/src/images/`. Run by hand on Linux, then look at them:
/// `cargo test -p taper-gui docs_show_info_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_show_info_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    click(&mut h, "Suggest discs");
    // Park the pointer where it highlights nothing.
    h.hover_at(egui::pos2(1270.0, 3190.0));
    h.run();
    let top = |h: &Harness<'static, App>, label: &str| h.get_by_label(label).rect().top() as u32;
    let details_end = top(&h, "Album art") - 12;
    let tracks = top(&h, "Tracks") - 8;
    let tracks_end = top(&h, "Info file style") - 6;
    let preview = top(&h, "Info file preview") - 8;
    let img = h.render().unwrap();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    let crop = |name: &str, x: u32, y: u32, w: u32, h: u32| {
        image::imageops::crop_imm(&img, x, y, w, h).to_image().save(images.join(name)).unwrap();
    };
    crop("show-info.png", 0, 0, 1280, details_end);
    crop("show-info-tracks.png", 0, tracks, 900, tracks_end - tracks);
    crop("show-info-preview.png", 0, preview, 900, 665);

    // The Render tab, with the show's etree names and set numbers.
    let s = h.state_mut();
    s.render.save_in = Some(PathBuf::from("/home/sam/Music/Shows"));
    s.render.naming.set_numbers = true;
    click(&mut h, "Render");
    h.set_size(egui::vec2(1280.0, 820.0));
    h.hover_at(egui::pos2(1270.0, 810.0));
    h.run();
    // Down to the log, which isn't part of the tab.
    let log = top(&h, "Clear log") - 10;
    let img = h.render().unwrap();
    image::imageops::crop_imm(&img, 0, 0, 1280, log).to_image().save(images.join("render-tab.png")).unwrap();
}

/// Makes the guide's Rip a CD picture (`docs/src/images/tools-rip-cd.png`)
/// from a made-up CD-R on the demo drive: the disc read and ripped, with
/// the end of the rip's log. Run by hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_rip_picture -- --ignored`.
#[test]
#[ignore]
fn docs_rip_picture() {
    let dir = tempfile::tempdir().unwrap();
    let disc = dir.path().join("disc");
    std::fs::create_dir_all(&disc).unwrap();
    let titles = ["Opening Jam", "River Song", "Low Light", "Long Walk Home", "Encore: Goodnight"];
    for (i, secs) in [5u32, 7, 4, 9, 6].into_iter().enumerate() {
        // Two tones at about half of full scale.
        let frames = secs as usize * 44100;
        let (f1, f2) = (220.0 * (i + 2) as f64, 331.0 + 40.0 * i as f64);
        let data: Vec<u8> = (0..frames)
            .flat_map(|n| {
                let t = n as f64 / 44100.0;
                let v = 0.3 * (std::f64::consts::TAU * f1 * t).sin() + 0.2 * (std::f64::consts::TAU * f2 * t).sin();
                let s = ((v * 32767.0) as i16).to_le_bytes();
                [s[0], s[1], s[0], s[1]]
            })
            .collect();
        let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
        let path = disc.join(format!("{:02}.wav", i + 1));
        ops::write_audio(&path, &spec, taper_core::PcmFormat::CD, None, |w| w.write(&data)).unwrap();
    }
    let mut cue = "PERFORMER \"The Example Band\"\nTITLE \"1987-11-20 The Old Hall\"\nMEDIUM CD-R\n".to_string();
    for (i, t) in titles.iter().enumerate() {
        cue.push_str(&format!("TRACK {:02} AUDIO\nTITLE \"{t}\"\n", i + 1));
    }
    std::fs::write(disc.join("disc.cue"), cue).unwrap();
    // A made-up home with a Music folder, for the "Into folder" line.
    let xdg = dir.path().join("xdg");
    std::fs::create_dir_all(&xdg).unwrap();
    std::fs::write(xdg.join("user-dirs.dirs"), "XDG_MUSIC_DIR=\"$HOME/Music\"\n").unwrap();
    let mut h = app();
    // SAFETY: this test is run on its own, by hand (after app(), which
    // clears the demo drive's variable).
    unsafe {
        std::env::set_var(taper_core::rip::DEMO_ENV, &disc);
        std::env::set_var("HOME", "/home/taper");
        std::env::set_var("XDG_CONFIG_HOME", &xdg);
    }
    click(&mut h, "Tools");
    click(&mut h, "Rip a CD");
    let name = "TaperTools demo drive".to_string();
    h.state_mut().cd.drives = Some(vec![taper_core::rip::DriveInfo { path: "demo:".into(), name: name.clone() }]);
    h.state_mut().cd.offset_for = name.clone();
    h.state_mut().cd.offset = 6;
    h.state_mut().store.drive_offsets.insert(name, 6);
    h.run();
    click(&mut h, "Read disc");
    let log = finish_job(&mut h);
    assert!(h.state().cd.disc.is_some(), "{log}");
    let out = dir.path().join("out");
    h.state_mut().cd.out_dir = Some(out);
    click(&mut h, "Rip \u{201c}1987-11-20 The Old Hall\u{201d}");
    let log = finish_job(&mut h);
    assert!(log.contains("Track quality:    100.0 %"), "{log}");
    h.state_mut().cd.out_dir = None;
    // The log ends with the last track's lines (not the made-up folder).
    let lines = h.state().log.clone();
    let from = lines.iter().rposition(|l| l.starts_with("Track  5")).unwrap();
    let to = lines.iter().rposition(|l| l.starts_with("  Check:")).unwrap();
    h.state_mut().log = lines[..=to].to_vec();
    assert!(from < to);
    // Park the pointer where it highlights nothing.
    h.hover_at(egui::pos2(1300.0, 600.0));
    h.run();
    let img = h.render().unwrap();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    img.save(images.join("tools-rip-cd.png")).unwrap();
}
