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
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;

use super::{App, Tab};

/// The app's settings and profiles live in a folder of the tests' own, so a
/// developer's saved settings never change what a test sees.
fn isolate_settings() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("taperbench-gui-tests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test thread reads the environment.
        unsafe { std::env::set_var("TAPERBENCH_CONFIG_DIR", &dir) };
        unsafe { std::env::remove_var("TAPERBENCH_TAB") };
        unsafe { std::env::remove_var("TAPERBENCH_DEMO_DRIVE") };
    });
}

/// The app in a window the size the guide's screenshots use.
fn app() -> Harness<'static, App> {
    isolate_settings();
    // Every control a person can use must have a name a screen reader
    // can read (WCAG 4.1.2): egui_kittest fails the test for any that
    // hasn't, each time the app settles and before every screenshot.
    // Tall tabs (Show info at 3200 px) can take a few more frames than
    // egui_kittest's default of 4 to settle their layout, more on Windows'
    // fonts, so `run` gets some headroom before it calls that a failure.
    let mut h =
        Harness::builder().with_size(egui::vec2(1360.0, 900.0)).with_max_steps(16).build_eframe(|_cc| App::new());
    // Tests run side by side: none may save settings (or a theme picked
    // from the menu) that another one reads.
    h.state_mut().settings.path = None;
    h.state_mut().appearance.path = None;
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

/// Clicks the button named `label` (where a heading has the same name,
/// such as Render's main button).
fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_role_and_label(egui::accesskit::Role::Button, label).click();
    h.run_steps(3);
}

// ---------------------------------------------------------------- tests

/// Each tab opens and draws, and looks as it did.
#[test]
fn every_tab_draws() {
    let mut h = app();
    for (label, tab, shot) in [
        ("1 Files", Tab::Files, "tab_files"),
        ("2 Show info", Tab::Show, "tab_show_info"),
        ("3 Editor", Tab::Editor, "tab_editor"),
        ("4 Render", Tab::Render, "tab_render"),
        ("5 Upload", Tab::Upload, "tab_upload"),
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
        ("1 Files", "light_files"),
        ("2 Show info", "light_show_info"),
        ("3 Editor", "light_editor"),
        ("4 Render", "light_render"),
        ("5 Upload", "light_upload"),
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

/// The Editor with a recording in `choice`, compared with `shot`.
fn editor_in_theme(choice: crate::theme::Choice, shot: &str) {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 5, 4);
    let mut h = app();
    h.state_mut().appearance.choice = choice;
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "3 Editor");
    for _ in 0..200 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.hover_at(egui::pos2(1350.0, 820.0));
    h.run();
    snapshot(&mut h, shot);
}

/// Makes the guide's picture of the retro themes, `themes-retro.png`: the
/// Editor's lanes and mixer in each, side by side in menu order. Run by
/// hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_theme_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_theme_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 5, 4);
    let (w, h, gap) = (424u32, 540u32, 8u32);
    let n = crate::theme::Choice::RETRO.len() as u32;
    let mut sheet = image::RgbaImage::from_pixel(w * n + gap * (n - 1), h, image::Rgba([255, 255, 255, 255]));
    for (i, choice) in crate::theme::Choice::RETRO.into_iter().enumerate() {
        let mut hs = app();
        hs.state_mut().appearance.choice = choice;
        add_files(&mut hs, std::slice::from_ref(&f));
        click(&mut hs, "3 Editor");
        for _ in 0..200 {
            hs.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        hs.hover_at(egui::pos2(1350.0, 820.0));
        hs.run();
        let img = hs.render().unwrap();
        // The lanes (from the overview strip) down to the mixer's foot.
        let crop = image::imageops::crop_imm(&img, 388, 225, w, h).to_image();
        image::imageops::replace(&mut sheet, &crop, i64::from(i as u32 * (w + gap)), 0);
    }
    let sheet =
        image::imageops::resize(&sheet, sheet.width() * 3 / 5, h * 3 / 5, image::imageops::FilterType::Lanczos3);
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    sheet.save(images.join("themes-retro.png")).unwrap();
}

/// In the light theme the Editor's lanes and the mixer stay dark, like a
/// mixing desk; a retro theme paints them in its own colours.
#[test]
fn editor_in_light_mode() {
    editor_in_theme(crate::theme::Choice::Light, "light_editor_recording");
}

/// High contrast: picked from the Theme menu, dark underneath, and the
/// Show info tab and the Editor draw in it.
#[test]
fn high_contrast_theme() {
    let mut h = app();
    click(&mut h, "Theme");
    click(&mut h, "High contrast");
    h.run();
    assert_eq!(h.state().appearance.choice, crate::theme::Choice::HighContrast);
    assert_eq!(h.ctx.theme(), egui::Theme::Dark);
    assert_eq!(h.ctx.global_style().visuals.panel_fill, egui::Color32::BLACK);
    click(&mut h, "2 Show info");
    h.hover_at(egui::pos2(1350.0, 820.0));
    h.run();
    snapshot(&mut h, "high_contrast_show_info");
}

/// The Editor in High contrast.
#[test]
fn editor_in_high_contrast() {
    editor_in_theme(crate::theme::Choice::HighContrast, "high_contrast_editor");
}

/// The guide's High contrast picture, `high-contrast.png`: the Editor.
/// `cargo test -p taper-gui docs_high_contrast_picture -- --ignored`.
#[test]
#[ignore]
fn docs_high_contrast_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    h.state_mut().appearance.choice = crate::theme::Choice::HighContrast;
    h.set_size(egui::vec2(1360.0, 900.0));
    click(&mut h, "3 Editor");
    for _ in 0..200 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    // The keyboard focus on Play, to show the 3-pixel ring.
    h.get_by_label("Play").focus();
    h.hover_at(egui::pos2(1350.0, 820.0));
    h.run();
    picture(&mut h, "high-contrast.png", None);
}

/// Adding files that are already in the list leaves them out, even when
/// they're reached another way; a different file with the same name as one
/// in the list is added, with a warning.
#[test]
fn files_already_listed_are_not_added_twice_and_same_names_are_warned_about() {
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("copies");
    std::fs::create_dir(&other).unwrap();
    let files: Vec<PathBuf> =
        ["MixPre-002_3_Ch1", "MixPre-002_4_Ch2"].iter().map(|n| dir.path().join(format!("{n}.wav"))).collect();
    for (i, f) in files.iter().enumerate() {
        cd_wav(f, 44100, 3 + i as u32);
    }
    let mut h = app();
    add_files(&mut h, &files);
    assert_eq!(h.state().files.len(), 2);

    // The same two again (still ticked in the file dialog), one of them
    // spelled another way, with a new file: only the new one is added.
    let stereo = dir.path().join("MixPre-002.wav");
    cd_wav(&stereo, 44100, 9);
    let roundabout = other.join("..").join(files[1].file_name().unwrap());
    add_files(&mut h, &[files[0].clone(), roundabout, stereo]);
    assert_eq!(h.state().files.len(), 3);
    assert!(h.state().status.contains("2 were already in the list"), "{}", h.state().status);
    assert!(!h.state().log.iter().any(|l| l.starts_with("Warning")));

    // A copy in another folder has the same name but is another file: it's
    // added, and the status line and the log say so.
    let copy = other.join(files[0].file_name().unwrap());
    std::fs::copy(&files[0], &copy).unwrap();
    add_files(&mut h, &[copy]);
    assert_eq!(h.state().files.len(), 4);
    assert!(h.state().status.starts_with("Same name as a file already in the list"), "{}", h.state().status);
    assert!(h.state().status.ends_with("MixPre-002_3_Ch1.wav"), "{}", h.state().status);
    assert!(h.state().log.iter().any(|l| l.starts_with("Warning: Same name")));
}

/// Many tracks in a short window squeeze every lane below a full row of
/// controls: each lane header keeps its controls, smaller, rather than
/// going blank.
#[test]
fn squeezed_lanes_keep_their_controls() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (1..=6).map(|n| dir.path().join(format!("Ch{n}.wav"))).collect();
    for f in &files {
        songs_wav(f, 1, &[20, 20]);
    }
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 760.0));
    open_in_editor(&mut h, &files[0]);
    h.state_mut().editor.set_recording(crate::editor::Recording {
        layout: files.iter().map(|f| vec![f.clone()]).collect(),
        channels: None,
    });
    run_until(&mut h, "the tracks", |a| a.process.tracks.len() == 6);
    // Every lane is shorter than a full row of controls (28 px) here.
    let lanes: Vec<f32> = h.get_all_by_label("Mute").map(|m| m.rect().height()).collect();
    assert_eq!(lanes.len(), 12, "a Mute in each lane header and each mixer strip");
    assert!(lanes.iter().any(|&hgt| hgt < crate::typography::TARGET), "{lanes:?}");
    assert!(lanes.iter().all(|&hgt| hgt >= crate::mixer::LANE_ROW_MIN), "{lanes:?}");
    assert_eq!(h.get_all_by_label("FX").count(), 13, "a track FX in each header and strip, and the master's");
}

/// A matrix show's tracks set up from their right-click menu, as a taper
/// would: a stereo file split into L and R and joined again, tracks picked
/// with Ctrl/Cmd-click and grouped to share one FX chain, and made mono.
#[test]
fn tracks_are_split_joined_grouped_and_made_mono_from_their_menu() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = ["SBD", "Cardioids"].iter().map(|n| dir.path().join(format!("{n}.wav"))).collect();
    for (i, f) in files.iter().enumerate() {
        cd_wav(f, 44100 * 3, 7 + i as u32);
    }
    let mut h = app();
    add_files(&mut h, &files[..1]);
    click(&mut h, "3 Editor");
    // The two files side by side, as one recording.
    h.state_mut().editor.set_recording(crate::editor::Recording {
        layout: files.iter().map(|f| vec![f.clone()]).collect(),
        channels: None,
    });
    run_until(&mut h, "the tracks", |a| a.process.tracks.len() == 2);
    // Each stereo file is one stereo track, named after the file.
    let p = &h.state().process;
    assert_eq!(p.labels, ["SBD", "Cardioids"]);
    assert_eq!((p.tracks[1].channel, p.tracks[1].right), (2, Some(3)));
    assert!(!p.mixer_on);

    // Right-click the cardioids' name: split them into L and R.
    h.get_by_label("Cardioids").click_secondary();
    h.run();
    assert_eq!(h.state().process.selected, [1].into());
    assert!(h.get_by_label("Join into one stereo track").accesskit_node().is_disabled());
    click(&mut h, "Split into L and R tracks");
    let p = &h.state().process;
    assert!(p.mixer_on);
    assert_eq!(p.labels, ["SBD", "Cardioids L", "Cardioids R"]);
    assert_eq!(p.tracks.iter().map(|t| t.channel).collect::<Vec<_>>(), [0, 2, 3]);
    assert_eq!(p.selected, [1, 2].into());

    // Both picked: one FX group for the two.
    h.get_by_label("Cardioids R").click_secondary();
    h.run();
    click(&mut h, "Group: share one FX chain");
    let p = &h.state().process;
    assert_eq!(p.groups.len(), 1);
    assert_eq!((p.tracks[1].group, p.tracks[2].group, p.tracks[0].group), (Some(0), Some(0), None));
    // Either one's FX button opens the group's chain: it still says FX,
    // in the group's colour, and a screen reader hears the group's name.
    assert_eq!(h.get_all_by_label("FX, Group 1").count(), 4, "two lane headers and two mixer strips");
    h.get_all_by_label("FX, Group 1").next().unwrap().click();
    h.run();
    assert_eq!(h.state().process.fx_open, Some(crate::processing::FxTarget::Group(0)));
    h.state_mut().process.fx_open = None;
    h.run();

    // Pick the soundboard alone, then add a cardioid with Ctrl/Cmd: the
    // soundboard is stereo, so they can't be joined.
    h.get_by_label("SBD").click();
    h.run();
    assert_eq!(h.state().process.selected, [0].into());
    h.get_by_label("Cardioids L").click_modifiers(egui::Modifiers::COMMAND);
    h.run();
    assert_eq!(h.state().process.selected, [0, 1].into());
    h.get_by_label("SBD").click_secondary();
    h.run();
    assert!(h.get_by_label("Join into one stereo track").accesskit_node().is_disabled());
    click(&mut h, "Make mono");
    let p = &h.state().process;
    assert!(p.tracks[0].mono && p.tracks[1].mono && !p.tracks[2].mono);

    // Mono tracks say so after their names.
    assert!(h.query_by_label("SBD · mono").is_some());

    // The cardioids joined again: one stereo track, still in the group.
    h.get_by_label("Cardioids L · mono").click();
    h.run();
    h.get_by_label("Cardioids R").click_modifiers(egui::Modifiers::COMMAND);
    h.run();
    h.get_by_label("Cardioids R").click_secondary();
    h.run();
    click(&mut h, "Join into one stereo track");
    let p = &h.state().process;
    assert_eq!(p.labels, ["SBD", "Cardioids"]);
    assert_eq!((p.tracks[1].channel, p.tracks[1].right, p.tracks[1].group), (2, Some(3), Some(0)));
    assert!(crate::tracks::fit(&p.tracks, 4));
}

#[test]
fn editor_in_silver_deck() {
    editor_in_theme(crate::theme::Choice::SilverDeck, "retro_silver_deck");
}

#[test]
fn editor_in_studio_console() {
    editor_in_theme(crate::theme::Choice::StudioConsole, "retro_studio_console");
}

#[test]
fn editor_in_deck_lcd() {
    editor_in_theme(crate::theme::Choice::DeckLcd, "retro_deck_lcd");
}

#[test]
fn editor_in_media_player() {
    editor_in_theme(crate::theme::Choice::MediaPlayer, "retro_media_player");
}

#[test]
fn editor_in_phosphor() {
    editor_in_theme(crate::theme::Choice::Phosphor, "retro_phosphor");
}

/// A retro theme picked from the Theme menu is used and saved, and going
/// back to Dark puts egui's own dark look back.
#[test]
fn theme_menu_picks_a_retro_theme() {
    let mut h = app();
    let standard_dark = h.ctx.style_of(egui::Theme::Dark).visuals.panel_fill;
    click(&mut h, "Theme");
    click(&mut h, "Phosphor Green");
    h.run();
    assert_eq!(h.state().appearance.choice, crate::theme::Choice::Phosphor);
    assert_eq!(h.ctx.theme(), egui::Theme::Dark);
    let phosphor = crate::theme::retro(crate::theme::Choice::Phosphor).unwrap();
    assert_eq!(h.ctx.style_of(egui::Theme::Dark).visuals.panel_fill, phosphor.look.panel);
    assert_eq!(crate::theme::desk(), phosphor.desk);
    click(&mut h, "Theme");
    click(&mut h, "Dark");
    h.run();
    assert_eq!(h.ctx.style_of(egui::Theme::Dark).visuals.panel_fill, standard_dark);
    assert!(crate::theme::desk().standard);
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

/// Help › About TaperBench opens the About window, its notices open and
/// close, and Escape closes it.
#[test]
fn about_window_opens_from_the_help_menu() {
    let mut h = app();
    h.state_mut().about.build = fixed_build();
    click(&mut h, "Help");
    click(&mut h, "About TaperBench");
    assert!(h.state().about.open, "About didn't open");
    h.get_by_label("Version 0.1.9");
    h.get_by_label("Build 1e09173 · macOS, Apple Silicon");
    click(&mut h, "Privacy");
    click(&mut h, "No warranty, and sharing responsibly");
    h.hover_at(egui::pos2(1340.0, 820.0));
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
    h.hover_at(egui::pos2(1340.0, 820.0));
    h.run();
    // The window's edges, from what's inside it.
    let left = h.get_by_label("Source code on GitHub").rect().left() - 14.0;
    let top = h.get_by_label("About TaperBench").rect().top() - 14.0;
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
        "Download from archive.org",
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
    for name in ["tb2024-05-04d1t01.wav", "tb2024-05-04d1t02.wav"] {
        assert!(h.query_all_by_value(name).next().is_some(), "{name} isn't listed");
    }
    // Each file's tick box is named for its file, for a screen reader.
    h.get_by_label("Select tb2024-05-04d1t01.wav");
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
    click(&mut h, "Create, one per folder");
    let log = finish_job(&mut h);
    let md5 = dir.path().join(format!("{}.md5", dir.path().file_name().unwrap().to_string_lossy()));
    assert!(md5.exists(), "{log}");
    click(&mut h, "Test files (decode + MD5)");
    let log = finish_job(&mut h);
    assert!(!log.contains("FAILED"), "{log}");
    // Checking the .md5 the files' folder holds: it passes, and says so in
    // the section as well as the log.
    click(&mut h, "These files' folders");
    let log = finish_job(&mut h);
    assert!(log.contains("1 file listed in"), "{log}");
    assert!(log.contains(": all match."), "{log}");
    assert_eq!(crate::verify::summary(&h.state().verify.results), (1, 1, 0), "{log}");
    h.run();
    h.get_by_label("1 file checked: all match their checksums");
    // A damaged copy fails, with the file named in the list.
    let mut bytes = std::fs::read(&f).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&f, bytes).unwrap();
    click(&mut h, "These files' folders");
    let log = finish_job(&mut h);
    assert!(log.contains("FAILED  one.wav: doesn't match"), "{log}");
    h.run();
    h.get_by_label("1 file checked: 1 failed");
    h.get_by_label("FAILED");
}

/// A checksum file dropped on the window is checked at once, with the
/// results in Tools › Checksums and checks.
#[test]
fn dropped_checksum_file_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("one.wav");
    cd_wav(&f, 44100, 3);
    let sums = dir.path().join("show.md5");
    let text = taper_core::checksum::create(taper_core::checksum::ChecksumKind::Md5, &[f], &sums, |_| {}).unwrap();
    std::fs::write(&sums, text).unwrap();
    /// A file dropped from the desktop, as the windowing layer hands it over.
    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    let mut h = app();
    h.input_mut().dropped_files.push(std::sync::Arc::new(Dropped(sums)));
    h.step();
    assert!(h.state().tab == Tab::Tools);
    let log = finish_job(&mut h);
    assert!(log.contains("1 file listed in show.md5: all match."), "{log}");
    h.get_by_label("show.md5: 1 of 1 OK");
}

/// Makes the guide's picture of a checksum check
/// (`docs/src/images/tools-verify-checksums.png`): a show's .ffp with one
/// damaged and one missing track. Run by hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_verify_picture -- --ignored`.
#[test]
#[ignore]
fn docs_verify_picture() {
    use taper_core::checksum::{self, ChecksumKind};
    let dir = tempfile::tempdir().unwrap();
    let show = dir.path().join("eb1987-11-20.flac16");
    std::fs::create_dir_all(&show).unwrap();
    let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
    let mut flacs = Vec::new();
    for i in 1..=6 {
        let wav = dir.path().join(format!("t{i}.wav"));
        cd_wav(&wav, 44100 * 2, i);
        let flac = show.join(format!("eb1987-11-20d1t0{i}.flac"));
        ops::convert(&wav, &flac, &spec).unwrap();
        flacs.push(flac);
    }
    let ffp = show.join("eb1987-11-20.flac16.ffp");
    std::fs::write(&ffp, checksum::create(ChecksumKind::Ffp, &flacs, &ffp, |_| {}).unwrap()).unwrap();
    let md5 = show.join("eb1987-11-20.flac16.md5");
    std::fs::write(&md5, checksum::create(ChecksumKind::Md5, &flacs, &md5, |_| {}).unwrap()).unwrap();
    // Track 4 is a different take; track 6 never finished downloading.
    std::fs::copy(&flacs[0], &flacs[3]).unwrap();
    std::fs::remove_file(&flacs[5]).unwrap();
    let mut h = app();
    add_files(&mut h, &flacs[..5]);
    click(&mut h, "Tools");
    click(&mut h, "Checksums and checks");
    click(&mut h, "These files' folders");
    finish_job(&mut h);
    // Both lists open, for the picture.
    for name in ["eb1987-11-20.flac16.ffp: 4 of 6 OK", "eb1987-11-20.flac16.md5: 4 of 6 OK"] {
        let _ = h.get_by_label(name);
    }
    // Park the pointer where it highlights nothing.
    h.hover_at(egui::pos2(1300.0, 500.0));
    h.run();
    let img = h.render().unwrap();
    // The section, from its header to the end of the second list.
    let crop = image::imageops::crop_imm(&img, 0, 100, 700, 508).to_image();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    crop.save(images.join("tools-verify-checksums.png")).unwrap();
}

/// Makes the picture of Tools › shntool functions running len by disc
/// (`docs/src/images/tools-shntool-len-by-disc.png`, in the guide and the
/// README): a two-disc show, a subtotal per disc and the total in the log.
/// Run by hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_shntool_picture -- --ignored`.
#[test]
#[ignore]
fn docs_shntool_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut wavs = Vec::new();
    for (i, (disc, track, secs)) in [(1, 1, 94), (1, 2, 109), (2, 1, 101), (2, 2, 116)].into_iter().enumerate() {
        let wav = dir.path().join(format!("eb1987-11-20d{disc}t0{track}.wav"));
        cd_wav(&wav, 44100 * secs, i as u32 + 1);
        wavs.push(wav);
    }
    let mut h = app();
    add_files(&mut h, &wavs);
    click(&mut h, "Tools");
    click(&mut h, "shntool functions (len, info, join, split, cmp, cue, trim, pad, strip)");
    click(&mut h, "len by disc");
    click(&mut h, "Run len");
    finish_job(&mut h);
    // Move the pointer out of the window, so the picture has none.
    h.hover_at(egui::pos2(-50.0, -50.0));
    h.run();
    let img = h.render().unwrap();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    img.save(images.join("tools-shntool-len-by-disc.png")).unwrap();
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
        name: "TaperBench demo burner".into(),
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
    click(&mut h, "3 Editor");
    // Let the waveform's peaks be read in the background.
    for _ in 0..200 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run();
    assert!(h.state().tab == Tab::Editor);
}

/// Zooming and moving the waveform without a mouse wheel: a right- or
/// middle-drag moves the view and leaves the playhead where it was, Page
/// Up / Page Down move a screen, + zooms around the playhead and F fits.
#[test]
fn editor_zooms_and_pans_without_a_wheel() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 60, 5);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "3 Editor");
    run_until(&mut h, "the recording to open", |a| a.editor.source_format().is_some());
    let view = |h: &Harness<'static, App>| h.state().editor.view();
    let (start, fpp, rect) = view(&h);
    let fit_fpp = fpp;
    assert_eq!(start, 0.0, "opens fitted");

    // Click a third of the way in, then zoom in: the playhead stays put on
    // the screen, rather than the view zooming into the middle.
    let at = egui::pos2(rect.left() + rect.width() / 3.0, rect.center().y);
    h.event(egui::Event::PointerMoved(at));
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    let playhead = h.state().editor.playhead() as f64;
    assert!((playhead - (at.x - rect.left()) as f64 * fpp).abs() < fpp * 2.0, "the click placed the playhead");
    for _ in 0..3 {
        h.key_press(egui::Key::Plus);
        h.run();
    }
    let (start, zoomed, _) = view(&h);
    assert!((zoomed - fpp / 8.0).abs() < 1e-6, "three zooms in: {zoomed} vs {fpp}");
    let x = ((playhead - start) / zoomed) as f32;
    assert!((x - (at.x - rect.left())).abs() < 2.0, "zoomed around the playhead: {x}");

    // Right-drag and middle-drag 200 px to the left: the view moves 200 px
    // later in time, and the playhead stays where it was.
    for button in [egui::PointerButton::Secondary, egui::PointerButton::Middle] {
        let (before, fpp, _) = view(&h);
        let from = egui::pos2(rect.center().x + 100.0, rect.center().y);
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button, pressed: true, modifiers: egui::Modifiers::NONE });
        h.run();
        for step in 1..=10 {
            h.event(egui::Event::PointerMoved(from - egui::vec2(20.0 * step as f32, 0.0)));
            h.run();
        }
        let to = from - egui::vec2(200.0, 0.0);
        h.event(egui::Event::PointerButton { pos: to, button, pressed: false, modifiers: egui::Modifiers::NONE });
        h.run();
        let (after, _, _) = view(&h);
        // egui notices a drag a few pixels in, so allow for those.
        let moved = (after - before) / fpp;
        assert!((190.0..=200.5).contains(&moved), "{button:?}: moved {moved} px");
        assert_eq!(h.state().editor.playhead() as f64, playhead, "{button:?} moved the playhead");
    }

    // Page Down / Page Up: most of a screen on, then back.
    let (before, fpp, rect) = view(&h);
    h.key_press(egui::Key::PageDown);
    h.run();
    let (after, _, _) = view(&h);
    assert!(((after - before) / fpp - rect.width() as f64 * 0.9).abs() < 1.0, "Page Down");
    h.key_press(egui::Key::PageUp);
    h.run();
    assert!((view(&h).0 - before).abs() < 1.0, "Page Up");

    // F fits the whole show again.
    h.key_press(egui::Key::F);
    h.run();
    let (start, fitted, _) = view(&h);
    assert_eq!((start, fitted), (0.0, fit_fpp), "F fits");
}

/// The Render tab shows only the settings that apply to the format: FLAC
/// then MP3 for the same show hides .ffp, bit depth and dither (they don't
/// show ticked or take effect), and going back to FLAC brings them back as
/// they were.
#[test]
fn render_shows_only_what_applies_to_the_format() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 5, 7);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "3 Editor");
    run_until(&mut h, "the recording to open", |a| a.editor.source_format().is_some());
    {
        let r = &mut h.state_mut().render;
        r.bits = "16".into();
        r.dither = taper_core::dsp::Dither::Shaped;
        r.ffp = true;
    }
    click(&mut h, "4 Render");
    // A label and the control it names both carry its text.
    let shown = |h: &Harness<'static, App>, label: &str| h.query_all_by_label(label).next().is_some();
    for l in [".ffp", "Bit depth", "Dither", "Sample rate", "FLAC level", "Write tags from Show info"] {
        assert!(shown(&h, l), "FLAC: {l} missing");
    }
    assert!(!shown(&h, "MP3 mode"));
    let formats = [(OutputFormat::Mp3, true), (OutputFormat::Opus, false), (OutputFormat::Shn, true)];
    for (format, rate) in formats {
        h.state_mut().render.format = format;
        h.run();
        assert!(!shown(&h, ".ffp"), "{format:?}");
        assert_eq!(shown(&h, "Sample rate"), rate, "{format:?}");
        let lossy = format.is_lossy();
        assert_eq!(shown(&h, "Bit depth"), !lossy, "{format:?}");
        assert_eq!(shown(&h, "Dither"), !lossy, "{format:?}");
        assert_eq!(shown(&h, "Write tags from Show info"), format.holds_tags(), "{format:?}");
        if lossy {
            // Nothing is rounded off before the encoder.
            let saved = taper_core::project::RenderSettings::from(&h.state().render);
            assert_eq!(saved.dither(), taper_core::dsp::Dither::None);
            assert!(saved.sample().unwrap().is_some_and(|s| s.float));
        }
    }
    h.state_mut().render.format = OutputFormat::Flac;
    h.run();
    assert!(shown(&h, ".ffp") && shown(&h, "Bit depth") && shown(&h, "Dither"));
    let r = &h.state().render;
    assert!(r.ffp && r.bits == "16" && r.dither == taper_core::dsp::Dither::Shaped);
}

/// Render › Only the tracks I pick: ticking two of four tracks writes just
/// those two, named and numbered as in the whole show. Afterwards the
/// tracks just written hold back another render as a note, while a file
/// the app didn't write is still an error.
#[test]
fn render_only_the_tracks_picked() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 4, 9);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "3 Editor");
    run_until(&mut h, "the recording to open", |a| a.editor.source_format().is_some());
    {
        let s = h.state_mut();
        s.editor.marks = ["Tuning", "Bertha", "Jack Straw", "Loser"]
            .iter()
            .enumerate()
            .map(|(i, t)| taper_core::project::Mark {
                frame: i as u64 * 44100,
                title: (*t).into(),
                ..Default::default()
            })
            .collect();
        s.show.artist = "The Band".into();
        s.show.date = "2024-05-04".into();
        s.render.out_dir = Some(dir.path().join("out"));
    }
    click(&mut h, "4 Render");
    click(&mut h, "Only the tracks I pick");
    assert!(h.query_by_label("0 of 4 picked").is_some());
    // Nothing picked: Render can't start, and says why.
    assert!(h.state().render_problem().is_some_and(|p| p.starts_with("No tracks picked")));
    click(&mut h, "02  Bertha");
    click(&mut h, "04  Loser");
    assert!(h.query_by_label("2 of 4 picked").is_some());
    press(&mut h, "Render");
    // The pre-render check found things (no venue, no photos).
    press(&mut h, "Render anyway");
    let log = finish_job(&mut h);
    let mut made: Vec<String> = std::fs::read_dir(dir.path().join("out"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".flac"))
        .collect();
    made.sort();
    assert_eq!(made, ["band2024-05-04t02.flac", "band2024-05-04t04.flac"], "{log}");
    // The tracks just written stand in the way of rendering them again, but
    // that is the render having worked, so it reads as a note, not an error.
    let p = h.state().render_problem().unwrap();
    assert!(p.starts_with("Rendered: band2024-05-04t02.flac"), "{p}");
    assert!(h.state().blocked_by_own_render());
    // All of them again with one click.
    click(&mut h, "All");
    assert!(h.query_by_label("4 of 4 picked").is_some());
    // A track file this app didn't write is still caught, as an error.
    std::fs::write(dir.path().join("out/band2024-05-04t01.flac"), b"someone else's").unwrap();
    let p = h.state().render_problem().unwrap();
    assert!(p.starts_with("band2024-05-04t01.flac is already in the output folder"), "{p}");
    assert!(!h.state().blocked_by_own_render());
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
    click(h, "3 Editor");
    run_until(h, "the recording to open", |a| a.editor.source_format().is_some());
    // Wait for the waveform too: while its peaks are read in the
    // background they ask for a repaint every 150 ms, and on a slow runner
    // a later `run` can then exceed its step limit.
    let start = Instant::now();
    while !h.state().editor.settled() {
        assert!(start.elapsed() < Duration::from_secs(600), "timed out waiting for the waveform");
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run();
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
    show.lineage = "SD card > Audacity > TaperBench > FLAC".into();
    show.taper = "Sam Okafor".into();
    show.transfer = "Sam Okafor".into();
    show.mic_location = "FOB, DFC, 7 ft high".into();
    show.format_recorded = "WAV (BWF), 24-bit / 48 kHz, stereo".into();
    show.format_seeded = "FLAC (level 8), 16-bit / 44.1 kHz, stereo".into();
    show.notes = "Rain on the roof during Saltwater.".into();
    show.style.discs = true;
    click(h, "2 Show info");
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

/// A set picked by hand has a ↺ beside it only where giving it back to the
/// setlist would change a set: picks that repeat the setlist's set (or,
/// with no setlist, the set before them) have none.
#[test]
fn reset_shows_only_where_it_changes_a_set() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    // No setlist: every split's set is picked by hand, and only the first
    // track of each set has something to give back.
    let resets = |h: &Harness<'static, App>| -> Vec<String> {
        h.query_all_by_label_contains("Back to the setlist")
            .map(|n| n.accesskit_node().label().unwrap_or_default())
            .collect()
    };
    assert_eq!(resets(&h), ["Back to the setlist: Set 2", "Back to the setlist: Set 1", "Back to the setlist: Set 2"],);
    // A setlist with one heading, Set 1, over every song: tracks 1-5's
    // picks are the setlist's own, so only tracks 6-11 (picked as Set 2 and
    // the encore) can go back to Set 1.
    let songs: Vec<String> = h.state().editor.marks.iter().map(|m| m.title.clone()).collect();
    h.state_mut().show.setlist_text = format!("Set 1\n{}", songs.join("\n"));
    h.run();
    assert_eq!(resets(&h), vec!["Back to the setlist: Set 1"; 6]);
}

/// A hand-edited info file keeps the lines the taper changed, while the
/// Recorded @ and Seeded @ lines they left alone follow the settings.
#[test]
fn hand_edits_keep_up_with_the_render_format() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    let s = h.state_mut();
    s.show.format_seeded.clear();
    s.show.format_recorded.clear();
    let text = s.info_preview();
    let seeded = text.lines().find(|l| l.starts_with("Seeded @ FLAC (level 8)")).expect("seeded line").to_string();
    let recorded = text.lines().find(|l| l.starts_with("Recorded @ ")).expect("recorded line").to_string();
    s.show.info_base = text.clone();
    s.show.info_text = Some(text.replace(&recorded, "Recorded @ my own words"));
    s.render.format = taper_core::format::OutputFormat::Mp3;
    h.run();
    let s = h.state_mut();
    let edited = s.show.info_text.clone().unwrap();
    assert!(edited.contains("Recorded @ my own words"), "{edited}");
    assert!(!edited.contains(&seeded), "{edited}");
    assert!(edited.contains("Seeded @ MP3 (LAME V0 VBR, ~245 kbps)"), "{edited}");
    assert!(edited.contains("- Converted from WAV to MP3"), "the seed notes follow too: {edited}");
    let now = s.info_preview();
    assert_eq!(s.show.info_base, now, "nothing else looks changed under the edits");
}

/// Makes the guide's Show info and Render pictures from a made-up show, into
/// `docs/src/images/`. Run by hand on Linux, then look at them:
/// `cargo test -p taper-gui docs_show_info_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_show_info_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    // The app installs these when it starts (main.rs); the harness doesn't.
    egui_extras::install_image_loaders(&h.ctx);
    made_up_show(&mut h, dir.path());
    click(&mut h, "Suggest discs");
    // Park the pointer where it highlights nothing.
    h.hover_at(egui::pos2(1270.0, 3190.0));
    h.run();
    // The heading, not the box named after it.
    let top = |h: &Harness<'static, App>, label: &str| {
        h.query_all_by_label(label).map(|n| n.rect().top() as u32).min().unwrap()
    };
    let details_end = top(&h, "Photos") - 12;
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
    crop("show-info-preview.png", 0, preview, 900, 715);

    // City typed another way, with archive.org's form offered under it.
    h.state_mut().show.city = "Millbrook, Vermont".into();
    h.run();
    let (venue, album) = (top(&h, "Venue") - 6, top(&h, "Album title") - 6);
    let img = h.render().unwrap();
    image::imageops::crop_imm(&img, 0, venue, 900, album - venue)
        .to_image()
        .save(images.join("show-info-city.png"))
        .unwrap();
    h.state_mut().show.city = "Millbrook, VT".into();

    // The Render tab, with the show's etree names and set numbers, and
    // three photos from the show.
    let photos: Vec<PathBuf> = ["poster.jpg", "IMG_2041.jpg", "ticket.png"]
        .iter()
        .map(|n| {
            let p = dir.path().join(n);
            image::RgbImage::from_pixel(64, 48, image::Rgb([90, 60, 120])).save(&p).unwrap();
            p
        })
        .collect();
    let s = h.state_mut();
    s.show.cover = Some(photos[0].clone());
    s.show.photos = photos[1..].to_vec();
    s.render.save_in = Some(PathBuf::from("/home/sam/Music/Shows"));
    s.render.naming.set_numbers = true;
    click(&mut h, "4 Render");
    h.set_size(egui::vec2(1280.0, 850.0));
    // Parked on an empty spot, so no tooltip covers the Render button.
    h.hover_at(egui::pos2(1100.0, 640.0));
    h.run();
    // The whole window: the tab, the log, and the status bar with the
    // Render button and where the tracks go.
    h.render().unwrap().save(images.join("render-tab.png")).unwrap();

    // The same show as MP3: no bit depth, dither or .ffp.
    h.state_mut().render.format = taper_core::OutputFormat::Mp3;
    h.run();
    h.render().unwrap().save(images.join("render-tab-mp3.png")).unwrap();

    // Only some tracks: Night Ferry and Barn Owl, again.
    let s = h.state_mut();
    s.render.format = taper_core::OutputFormat::Flac;
    s.render.pick = true;
    let starts: Vec<u64> = s.editor.marks.iter().map(|m| m.frame).collect();
    s.render.picked.extend([starts[2], starts[6]]);
    h.run();
    let from = top(&h, "What gets rendered") - 4;
    let to = top(&h, "File format") - 8;
    let img = h.render().unwrap();
    image::imageops::crop_imm(&img, 0, from, 900, to - from).to_image().save(images.join("render-pick.png")).unwrap();
}

/// A sources file with a made-up fan site for the made-up show's band.
fn made_up_sources() {
    let text = "# Made-up sites for the made-up band.

[Fieldstone Archive]
artists = The Fieldstone Ramblers
site = https://fieldstone.example.org
kind = link
show page = https://fieldstone.example.org/shows/{yyyy}-{mm}-{dd}
notes = run by the band's fan club

[Grange Hall Tapes]
site = https://grangetapes.example.org
kind = link
search page = https://grangetapes.example.org/search?q={artist}+{date}
";
    taper_core::setlists::user::save_text(text).unwrap();
}

/// Your own setlist sources: the show's page opens from Show info's one
/// Search in your browser menu, with the etree tracker's search, and the
/// sources file is edited as a list.
#[test]
fn my_setlist_sources() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_sources();
    made_up_show(&mut h, dir.path());
    let links = taper_core::setlists::browser_links(
        &h.state().show.sources.file,
        "The Fieldstone Ramblers",
        taper_core::naming::ShowDate::parse("2024-08-17"),
    );
    assert_eq!(
        links.iter().map(|l| (l.name.as_str(), l.url.as_str())).collect::<Vec<_>>(),
        [
            ("bt.etree.org", "https://bt.etree.org/index.php?searchzzzz=24-08-17&cat=0&incldead=1"),
            ("Fieldstone Archive", "https://fieldstone.example.org/shows/2024-08-17"),
            ("Grange Hall Tapes", "https://grangetapes.example.org/search?q=The%20Fieldstone%20Ramblers+2024-08-17"),
        ]
    );
    // One menu beside the lookup holds them all.
    click(&mut h, "Search in your browser");
    assert!(h.query_by_label("Fieldstone Archive").is_some());
    assert!(h.query_by_label("bt.etree.org").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    click(&mut h, "My setlist sources");
    click(&mut h, "Add a source");
    assert_eq!(h.state().show.sources.file.sources.len(), 3);
}

/// A torrent's description pasted into the songs box is read into songs
/// under their sets, with its footnotes added to Notes.
#[test]
fn pasted_setlist_is_read() {
    let mut h = app();
    click(&mut h, "2 Show info");
    h.state_mut().show.setlist_text = "The Fieldstone Ramblers\n2024-08-17\nGrange Hall\n\n\
        Source: Schoeps > DAT\n\nDisc 1\nSet 1:\nd1t01 - Lantern Road\nd1t02 - Copper Kettle ->\n\
        d1t03 - Night Ferry *\nE: Last Bus Home\n\n* with Pat on fiddle\n"
        .into();
    h.run();
    // Below the fold: scroll to it as a person would.
    h.get_by_label("Read pasted setlist").scroll_to_me();
    h.run();
    click(&mut h, "Read pasted setlist");
    let show = &h.state().show;
    assert_eq!(show.setlist_text, "Set 1:\nLantern Road\nCopper Kettle >\nNight Ferry *\nEncore:\nLast Bus Home");
    assert_eq!(show.notes, "* with Pat on fiddle");
    assert_eq!(show.date, "2024-08-17");
    assert!(show.setlist_note.starts_with("Read 4 songs"), "{}", show.setlist_note);
}

/// Makes the guide's pictures of your own setlist sources and of Search in
/// your browser, into
/// `docs/src/images/`. Run by hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_my_sources_picture -- --ignored`.
#[test]
#[ignore]
fn docs_my_sources_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    // A folder like a taper's own, where the machine allows it.
    let home = Path::new("/home/sam/Documents/TaperBench");
    let folder = if std::fs::create_dir_all(home).is_ok() { home.to_path_buf() } else { dir.path().join("TaperBench") };
    taper_core::setlists::user::set_folder(Some(&folder)).unwrap();
    made_up_sources();
    made_up_show(&mut h, dir.path());
    h.state_mut().show.setlist_text = "Set 1:\nLantern Road\nCopper Kettle >\nNight Ferry".into();
    click(&mut h, "My setlist sources");
    click(&mut h, "Fieldstone Archive");
    h.hover_at(egui::pos2(1270.0, 3190.0));
    h.run();
    let top = |h: &Harness<'static, App>, label: &str| h.get_by_label(label).rect().top() as u32;
    let start = top(&h, "Look up the setlist") - 40;
    let end = top(&h, "Grange Hall Tapes") + 20;
    let img = h.render().unwrap();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    image::imageops::crop_imm(&img, 0, start, 1000, end - start)
        .to_image()
        .save(images.join("show-info-my-sources.png"))
        .unwrap();
    // Search in your browser, open: the etree tracker's search and the
    // band's own link sources.
    click(&mut h, "My setlist sources");
    h.get_by_label("Search in your browser").scroll_to_me();
    h.run();
    click(&mut h, "Search in your browser");
    // The pointer out of the picture, so it doesn't hide the menu's name.
    let menu = h.get_by_label("Search in your browser").rect();
    h.hover_at(egui::pos2(1200.0, menu.top()));
    h.run();
    let start = top(&h, "Look up the setlist") - 36;
    let end = top(&h, "Grange Hall Tapes") + 26;
    let img = h.render().unwrap();
    image::imageops::crop_imm(&img, 0, start, 900, end - start)
        .to_image()
        .save(images.join("show-info-browser.png"))
        .unwrap();
    taper_core::setlists::user::set_folder(None).unwrap();
}

/// The split list deletes a split with the trash can at the end of its
/// row, and shows each track's set.
#[test]
fn split_list_deletes_with_the_trash_can() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    h.set_size(egui::vec2(1360.0, 900.0));
    click(&mut h, "3 Editor");
    h.run();
    // Every row but the first has one; the first track can't be deleted.
    let n = h.query_all_by_label("Delete this split").count();
    assert_eq!(n, 10);
    h.query_all_by_label("Delete this split").next().unwrap().click();
    h.run_steps(3);
    let titles: Vec<String> = h.state().editor.marks.iter().map(|m| m.title.clone()).collect();
    assert_eq!(titles.len(), 10, "{titles:?}");
    assert_eq!(titles[0], "Lantern Road");
    assert_eq!(titles[1], "Night Ferry", "split 2 joined the first track");
    // Undo brings it back.
    h.state_mut().editor.undo();
    assert_eq!(h.state().editor.marks.len(), 11);
}

/// Alt+arrows go from split to split, Cmd/Ctrl+arrows and Home/End to the
/// show's start and end (the trims), and plain arrows still nudge.
#[test]
fn keys_jump_between_splits() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    h.set_size(egui::vec2(1360.0, 900.0));
    click(&mut h, "3 Editor");
    h.run();
    let at = |h: &Harness<'static, App>| h.state().editor.cursor_in_track().map(|(i, s)| (i, s.round() as u64));
    let press = |h: &mut Harness<'static, App>, m: egui::Modifiers, k: egui::Key| {
        h.key_press_modifiers(m, k);
        h.run_steps(2);
    };
    use egui::{Key, Modifiers};
    assert_eq!(at(&h), Some((0, 0)));
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    assert_eq!(at(&h), Some((1, 0)), "Alt+Right goes to split 2");
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    assert_eq!(at(&h), Some((2, 0)));
    press(&mut h, Modifiers::ALT, Key::ArrowLeft);
    assert_eq!(at(&h), Some((1, 0)), "Alt+Left goes back one");
    // Shift+Right still moves the selected split (the one jumped to) a second.
    let before = h.state().editor.marks[1].frame;
    press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    assert_eq!(h.state().editor.marks[1].frame, before + 8000, "(the show is at 8 kHz)");
    // Trimmed, the start is the trim, and the first stop.
    let secs = |h: &Harness<'static, App>| h.state().editor.playhead() / 8000;
    h.state_mut().editor.trim.start = 30 * 8000;
    press(&mut h, Modifiers::COMMAND, Key::ArrowRight);
    assert_eq!(secs(&h), 124 * 60, "Cmd+Right goes to the end");
    press(&mut h, Modifiers::COMMAND, Key::ArrowLeft);
    assert_eq!(secs(&h), 30, "Cmd+Left goes to the start trim");
    press(&mut h, Modifiers::NONE, Key::End);
    press(&mut h, Modifiers::NONE, Key::Home);
    assert_eq!(secs(&h), 30, "Home goes to the start trim");
    press(&mut h, Modifiers::NONE, Key::Home);
    assert_eq!(secs(&h), 0, "Home again goes to the recording's start");
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    assert_eq!(secs(&h), 30, "the first track starts at the trim");
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    assert_eq!(at(&h), Some((1, 0)));
}

/// Deleting false splits leaves the names after them one split off:
/// Keep names in order moves them back down, and deleting two splits in a
/// row is put right with one click. Then clicking a split's name and a song
/// under Not on a split yet names that split, even over a name it had.
#[test]
fn deleted_splits_keep_names_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    h.set_size(egui::vec2(1360.0, 900.0));
    h.state_mut().show.setlist_text = [
        "Lantern Road",
        "Copper Kettle >",
        "Night Ferry",
        "Saltwater",
        "Hollow Pines > Lantern Road (reprise)",
        "Ridgeline",
        "Barn Owl >",
        "Long Division >",
        "Night Ferry",
        "Fieldstone",
        "Last Bus Home",
    ]
    .join("\n");
    // Tall enough for the split list to show the rows it deletes.
    h.set_size(egui::vec2(1360.0, 1100.0));
    click(&mut h, "3 Editor");
    h.run();
    let titles =
        |h: &Harness<'static, App>| -> Vec<String> { h.state().editor.marks.iter().map(|m| m.title.clone()).collect() };
    assert!(h.query_by_label("Keep names in order").is_none());
    // Splits 2 and 3 were false starts, inside the first song.
    for _ in 0..2 {
        h.query_all_by_label("Delete this split").next().unwrap().click();
        h.run_steps(3);
    }
    assert_eq!(titles(&h)[..3], ["Lantern Road", "Saltwater", "Hollow Pines > Lantern Road (reprise)"]);
    click(&mut h, "Keep names in order");
    let t = titles(&h);
    assert_eq!(t.len(), 9);
    assert_eq!(t[..4], ["Lantern Road", "Copper Kettle >", "Night Ferry", "Saltwater"]);
    assert_eq!(t[8], "Night Ferry");
    assert!(h.query_by_label_contains("2 names fell off").is_some());
    // Done: the offer goes, and the two names that fell off are songs to
    // place again.
    assert!(h.query_by_label("Keep names in order").is_none());
    assert!(h.query_by_label("Fieldstone").is_some());
    // Undo takes it back.
    h.state_mut().editor.undo();
    h.run();
    assert_eq!(titles(&h)[1], "Saltwater");

    // Click split 2's name, then a song: split 2 gets it, the name it had
    // goes back with the songs, and split 3 is next.
    h.get_all_by_value("Saltwater")
        .find(|n| n.accesskit_node().role() == egui::accesskit::Role::TextInput)
        .unwrap()
        .focus();
    h.run_steps(3);
    click(&mut h, "Copper Kettle >");
    let t = titles(&h);
    assert_eq!(t[1], "Copper Kettle >");
    assert!(h.query_by_label("Saltwater").is_some(), "Saltwater is back under Not on a split yet");
    click(&mut h, "Night Ferry");
    assert_eq!(titles(&h)[2], "Night Ferry");
    // Each is its own undo.
    h.state_mut().editor.undo();
    assert_eq!(titles(&h)[1..3], ["Copper Kettle >", "Hollow Pines > Lantern Road (reprise)"]);
}

/// A WAV of songs (seconds each) at 44.1 kHz, 16-bit: noise that swells
/// in and dies away at each end, so the waveform looks like music with
/// quiet gaps between the songs.
fn songs_wav(path: &Path, channels: u16, songs: &[u32]) {
    let rate = 44100usize;
    let mut data = Vec::new();
    let mut x: u32 = 0x1234_5678;
    for (k, &secs) in songs.iter().enumerate() {
        let n = secs as usize * rate;
        for i in 0..n {
            // 1.5 s of near silence at each end, then 2 s to swell in.
            let edge = i.min(n - i) as f32 / rate as f32;
            let ramp = ((edge - 1.5) / 2.0).clamp(0.0, 1.0);
            let swell = 0.7 + 0.3 * (i as f32 / rate as f32 * 0.9 + k as f32).sin();
            let env = 0.01 + 0.99 * ramp * swell;
            for c in 0..channels {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let v = ((x >> 16) as i16 as f32 / 32768.0) * env * (1.0 - 0.12 * c as f32) * 16000.0;
                data.extend_from_slice(&(v as i16).to_le_bytes());
            }
        }
    }
    let fmt = taper_core::PcmFormat { sample_rate: 44100, channels, bits_per_sample: 16, float: false };
    let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
    ops::write_audio(path, &spec, fmt, None, |w| w.write(&data)).unwrap();
}

/// Opens a recording in the Editor and waits for its waveform.
fn open_in_editor(h: &mut Harness<'static, App>, f: &Path) {
    let s = h.state_mut();
    s.layout.set_open(&crate::panes::PROCESSING, false);
    s.layout.set_open(&crate::panes::LOG, false);
    add_files(h, &[f.to_path_buf()]);
    click(h, "3 Editor");
    // The clip scan of a long show takes a while in a debug build.
    let start = Instant::now();
    while !h.state().editor.settled() {
        assert!(start.elapsed() < Duration::from_secs(600), "timed out waiting for the waveform");
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run();
    click(h, "Fit");
}

/// Splits at the start of each song (seconds), with these titles.
fn marks(songs: &[u32], titles: &[&str]) -> Vec<taper_core::project::Mark> {
    let mut at = 0u64;
    songs
        .iter()
        .zip(titles)
        .map(|(secs, title)| {
            let m = taper_core::project::Mark { frame: at, title: (*title).into(), ..Default::default() };
            at += *secs as u64 * 44100;
            m
        })
        .collect()
}

/// Saves the window, or part of it, as a picture for the guide.
fn picture(h: &mut Harness<'static, App>, name: &str, part: Option<egui::Rect>) {
    let img = h.render().unwrap();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    let img = match part {
        Some(r) => {
            image::imageops::crop_imm(&img, r.left() as u32, r.top() as u32, r.width() as u32, r.height() as u32)
                .to_image()
        }
        None => img,
    };
    img.save(images.join(name)).unwrap();
}

/// Export markers… lists every format, and the markers hold the splits
/// and, while there are some, the suggested splits not yet answered.
#[test]
fn export_markers_lists_the_formats_and_takes_suggestions() {
    let dir = tempfile::tempdir().unwrap();
    let songs = [70, 50, 65];
    let f = dir.path().join("show.wav");
    songs_wav(&f, 2, &songs);
    let mut h = app();
    open_in_editor(&mut h, &f);
    h.state_mut().editor.marks = marks(&songs, &["One", "", "Three"]);
    h.run();
    click(&mut h, "Export markers…");
    for format in taper_core::markers::MarkerFormat::ALL {
        h.get_by_label(format.label());
    }
    // No suggestions yet, so no box for them.
    assert!(h.query_by_label("Include the suggested splits").is_none());
    let ed = &h.state().editor;
    let m = ed.markers(Some("Show".into()), "Band", &[], false).unwrap();
    let names: Vec<String> = (0..m.tracks.len()).map(|i| m.name(i)).collect();
    assert_eq!(names, ["One", "Track 02", "Three"]);
    assert_eq!(m.file.as_deref(), Some("show.wav"));
    let text = String::from_utf8(m.write(taper_core::markers::MarkerFormat::Audacity)).unwrap();
    assert!(text.starts_with("0.000000\t70.000000\tOne\n"), "{text}");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);

    // Find gaps on a show with no splits: the suggestions go in when asked.
    h.state_mut().editor.marks = marks(&songs[..1], &[""]);
    click(&mut h, "Find gaps");
    run_until(&mut h, "the suggested splits", |a| a.editor.suggestion_count() > 0);
    click(&mut h, "Export markers…");
    h.get_by_label("Include the suggested splits");
    let ed = &h.state().editor;
    let n = ed.suggestion_count();
    let m = ed.markers(None, "", &[], true).unwrap();
    assert_eq!(m.tracks.len(), n + 1);
    assert!(m.tracks[1..].iter().all(|t| t.suggested) && !m.tracks[0].suggested);
    assert_eq!(ed.markers(None, "", &[], false).unwrap().tracks.len(), 1);
}

/// A set break cut out between two splits, then the recording split into
/// two shows (an opener and a headliner) through the Editor's buttons:
/// each show's folder gets its part of the audio, sample for sample, and a
/// project that opens with its own splits.
#[test]
fn a_set_break_is_cut_out_and_two_bands_become_two_shows() {
    let dir = tempfile::tempdir().unwrap();
    let songs = [6, 5, 4, 6, 5];
    let f = dir.path().join("night.wav");
    songs_wav(&f, 2, &songs);
    let mut h = app();
    open_in_editor(&mut h, &f);
    let s = 44100u64;
    h.state_mut().editor.marks = marks(&songs, &["Opener 1", "Opener 2", "", "Headliner 1", "Headliner 2"]);
    h.state_mut().show.date = "2026-11-04".into();
    // The changeover (11 s to 15 s): the playhead in it, B's button.
    h.state_mut().editor.set_playhead(13 * s);
    h.run();
    click(&mut h, "Cut set break (B)");
    let cut: Vec<(u64, Option<u64>)> = h.state().editor.marks.iter().map(|m| (m.frame, m.cut_from)).collect();
    assert_eq!(cut, [(0, None), (6 * s, None), (15 * s, Some(11 * s)), (21 * s, None)]);
    assert_eq!(h.state().project(None).planned_tracks().len(), 4, "the set break is no track");
    // Split into shows at the set break: the split after it is picked.
    h.state_mut().editor.set_playhead(15 * s);
    h.run();
    click(&mut h, "Split into shows…");
    let form = h.state().divide.clone().expect("the window is open");
    assert_eq!(form.picked(), [2]);
    assert_eq!(form.parts.len(), 2);
    assert_eq!(form.parts[0].date, "2026-11-04", "the date starts as Show info's");
    // A festival stage: every split at once, a show for each act.
    click(&mut h, "Every split");
    let every = h.state().divide.clone().unwrap();
    assert_eq!(every.picked(), [1, 2, 3]);
    assert_eq!(every.parts.len(), 4);
    {
        let f = h.state_mut().divide.as_mut().unwrap();
        f.at = form.at.clone();
        f.parts.truncate(2);
    }
    h.run();
    {
        let a = h.state_mut();
        let form = a.divide.as_mut().unwrap();
        form.parts[0].band = "Grateful Dead".into();
        form.parts[1].band = "Hollow Pines".into();
        form.parent = dir.path().to_path_buf();
        a.refresh_folder_names();
    }
    h.run();
    let names: Vec<String> = h.state().divide.as_ref().unwrap().parts.iter().map(|p| p.folder.clone()).collect();
    assert_eq!(names, ["gd2026-11-04", "hp2026-11-04"], "named the way Render names show folders");
    click(&mut h, "Split into 2 shows");
    let log = finish_job(&mut h);
    assert!(log.contains("2 shows saved"), "{log}");
    let projects = h.state().divided.clone().expect("it offers to open one").projects;
    assert_eq!(projects.len(), 2);
    // Sample for sample: the opener up to the set break, the headliner after it.
    let pcm = |p: &Path| {
        let mut r = taper_core::audio::open(p).unwrap();
        let mut v = vec![0u8; r.data_len() as usize];
        let n = taper_core::audio::read_full(r.as_mut(), &mut v).unwrap();
        v.truncate(n);
        v
    };
    let all = pcm(&f);
    let b = 4usize;
    assert_eq!(pcm(&dir.path().join("gd2026-11-04/gd2026-11-04.wav")), all[..11 * 44100 * b]);
    assert_eq!(pcm(&dir.path().join("hp2026-11-04/hp2026-11-04.wav")), all[15 * 44100 * b..]);
    // Open the headliner's: its own recording, band and splits.
    let hp = projects.iter().find(|p| p.to_string_lossy().contains("Hollow Pines")).unwrap().clone();
    let k = projects.iter().position(|p| *p == hp).unwrap();
    h.query_all_by_label("Open").nth(k).unwrap().click();
    h.run();
    let a = h.state();
    assert!(a.divided.is_none());
    assert_eq!(a.show.artist, "Hollow Pines");
    assert_eq!(a.editor.recording().first(), Some(&dir.path().join("hp2026-11-04/hp2026-11-04.wav")));
    let frames: Vec<u64> = a.editor.marks.iter().map(|m| m.frame).collect();
    assert_eq!(frames, [0, 6 * s]);
    assert_eq!(a.editor.marks[0].title, "Headliner 1");
}

/// Makes the guide's pictures of a set break cut out and of Split into
/// shows, into `docs/src/images/`. Run by hand on Linux, then look at them:
/// `cargo test -p taper-gui docs_set_break_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_set_break_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let songs = [48, 52, 46, 70, 55, 50, 58];
    let f = dir.path().join("2026-11-04 night.wav");
    songs_wav(&f, 2, &songs);
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 768.0));
    open_in_editor(&mut h, &f);
    let s = h.state_mut();
    s.editor.marks =
        marks(&songs, &["Lantern Road", "Cold Creek", "Paper Moon", "", "Harbor Lights", "Old Mill Waltz", "Ferryman"]);
    s.show.artist = "The Hollow Pines".into();
    s.show.date = "2026-11-04".into();
    s.show.venue = "Granary Hall".into();
    let at = (48 + 52 + 46 + 30) * 44100;
    s.editor.set_playhead(at);
    h.run();
    click(&mut h, "Cut set break (B)");
    h.state_mut().editor.set_playhead(0);
    h.hover_at(egui::pos2(900.0, 700.0));
    h.run();
    h.event(egui::Event::PointerGone);
    h.run();
    picture(&mut h, "editor-set-break.png", None);

    // Split into shows at the end of the set break: an opener and the
    // headliner.
    h.state_mut().editor.set_playhead((48 + 52 + 46 + 70) * 44100);
    h.run();
    click(&mut h, "Split into shows…");
    {
        let a = h.state_mut();
        let form = a.divide.as_mut().unwrap();
        form.parts[0].band = "Lantern Road Band".into();
        form.parts[1].band = "The Hollow Pines".into();
        form.parent = PathBuf::from("/Users/taper/Shows");
        a.refresh_folder_names();
    }
    h.run();
    picture(&mut h, "editor-split-into-shows.png", None);
}

/// Made-up plugins from made-up makers, of several kinds, for the plugin
/// list's tests and pictures. They're never loaded.
fn made_up_plugins() -> Vec<taper_core::plugins::PluginInfo> {
    use taper_core::plugins::{Format, PluginInfo};
    [
        ("Clearwater EQ", "Riverbend Audio", "Fx|EQ", Format::Vst3),
        ("Riverbend Comp", "Riverbend Audio", "Fx|Dynamics", Format::Vst3),
        ("Riverbend Master Limiter", "Riverbend Audio", "Fx|Dynamics|Mastering", Format::Vst3),
        ("Hall Verb", "Lantern Sound", "audio-effect|reverb|stereo", Format::Clap),
        ("Tape Echo", "Lantern Sound", "audio-effect|delay", Format::Clap),
        ("Room Tone", "Lantern Sound", "Fx", Format::AudioUnit),
        ("De-Hiss", "Quiet Room Labs", "Fx|Restoration", Format::Vst3),
        ("Declick", "Quiet Room Labs", "Fx|Restoration", Format::Vst3),
        ("Loudness Meter", "Quiet Room Labs", "Fx|Analyzer", Format::Vst3),
        ("Shelf EQ", "", "audio-effect|equalizer", Format::Clap),
    ]
    .into_iter()
    .map(|(name, vendor, category, format)| PluginInfo {
        format,
        path: PathBuf::new(),
        id: name.to_lowercase(),
        name: name.into(),
        vendor: vendor.into(),
        category: category.into(),
    })
    .collect()
}

/// The Editor with the made-up plugins found, and the master chain's
/// plugin list open.
fn plugin_list_open() -> Harness<'static, App> {
    let mut h = app();
    click(&mut h, "3 Editor");
    let s = h.state_mut();
    s.process.available = made_up_plugins();
    s.process.scanned = true;
    h.run();
    h.get_by_value("Clearwater EQ by Riverbend Audio (VST3)").click();
    h.run_steps(4);
    h
}

/// The plugin list narrows as you type: by name, by maker, by kind, and
/// Enter picks the first one left.
#[test]
fn plugin_list_narrows_as_you_type() {
    let mut h = plugin_list_open();
    let shown = |h: &Harness<'static, App>| -> Vec<String> {
        made_up_plugins().iter().map(|p| p.to_string()).filter(|t| h.query_all_by_label(t).count() > 0).collect()
    };
    assert_eq!(shown(&h).len(), 10, "everything, before typing");
    // Grouped by kind: a plugin of two kinds is under both.
    assert_eq!(h.query_all_by_label("Riverbend Master Limiter by Riverbend Audio (VST3)").count(), 2);
    assert!(h.query_by_label("Other effects").is_some(), "Room Tone reports no kind");

    h.event(egui::Event::Text("river".into()));
    h.run_steps(3);
    let s = shown(&h);
    assert!(s.len() == 3 && s.iter().all(|t| t.contains("Riverbend")), "{s:?}");
    assert!(h.query_by_label("3 of 10 plugins").is_some());

    // More letters, fewer plugins.
    h.event(egui::Event::Text("bend master".into()));
    h.run_steps(3);
    assert_eq!(shown(&h), ["Riverbend Master Limiter by Riverbend Audio (VST3)"]);

    // A kind the plugins report themselves.
    for _ in 0.."riverbend master".len() {
        h.key_press(egui::Key::Backspace);
    }
    h.event(egui::Event::Text("restoration".into()));
    h.run_steps(3);
    assert_eq!(shown(&h).len(), 2, "{:?}", shown(&h));

    // Enter picks the first one shown, and closes the list.
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_value("De-Hiss by Quiet Room Labs (VST3)").is_some(), "picked");
    assert!(h.query_by_label("Declick by Quiet Room Labs (VST3)").is_none(), "the list closed");
}

/// Makes the guide's plugin list pictures (`docs/src/images/plugin-list-*.png`
/// and `plugin-folders.png`). Run by hand on Linux, then look at them:
/// `cargo test -p taper-gui docs_plugin_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_plugin_pictures() {
    let park = |h: &mut Harness<'static, App>| {
        h.event(egui::Event::PointerGone);
        h.run();
    };
    // The whole list, grouped by kind.
    let mut h = plugin_list_open();
    park(&mut h);
    let at = h.get_by_value("Clearwater EQ by Riverbend Audio (VST3)").rect().min;
    let part = egui::Rect::from_min_size(at - egui::vec2(110.0, 30.0), egui::vec2(370.0, 485.0));
    picture(&mut h, "plugin-list-kinds.png", Some(part));
    // Searching by maker, grouped by maker.
    h.get_by_label("maker").click();
    h.run_steps(3);
    h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().focus();
    h.run_steps(2);
    h.event(egui::Event::Text("lantern".into()));
    h.run_steps(4);
    park(&mut h);
    picture(&mut h, "plugin-list-search.png", Some(egui::Rect::from_min_size(part.min, egui::vec2(370.0, 240.0))));

    // Plugin folders, with one of your own, in a made-up home folder.
    // SAFETY: this test is run by itself (it's ignored otherwise).
    unsafe { std::env::set_var("HOME", "/home/taper") };
    let mine = std::env::temp_dir().join("Taper Plugins");
    std::fs::create_dir_all(&mine).unwrap();
    taper_core::plugins::add_user_dir(&mine).unwrap();
    let mut h = app();
    click(&mut h, "3 Editor");
    h.state_mut().process.scanned = true;
    h.run();
    click(&mut h, "Plugin folders");
    park(&mut h);
    let at = h.get_by_label("Plugin folders").rect().min;
    picture(
        &mut h,
        "plugin-folders.png",
        Some(egui::Rect::from_min_size(at - egui::vec2(30.0, 62.0), egui::vec2(470.0, 340.0))),
    );
    taper_core::plugins::remove_user_dir(&mine).unwrap();
}

/// Makes the guide's Editor pictures that show the split list, into
/// `docs/src/images/`. Run by hand on Linux, then look at them:
/// `cargo test -p taper-gui docs_editor_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_editor_pictures() {
    let dir = tempfile::tempdir().unwrap();
    // Where the pointer highlights nothing: the empty end of the mixer, or
    // of the log when the mixer is closed.
    let park = |h: &mut Harness<'static, App>| {
        h.hover_at(egui::pos2(900.0, 700.0));
        h.run();
        h.event(egui::Event::PointerGone);
        h.run();
    };

    // A four-channel show: the lanes, the mixer and the split list.
    let songs = [65, 59, 62, 54];
    let f = dir.path().join("show-4ch.wav");
    songs_wav(&f, 4, &songs);
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 768.0));
    open_in_editor(&mut h, &f);
    let s = h.state_mut();
    s.editor.marks = marks(&songs, &["Opening Jam", "Cold Rain Waltz", "Highway Song", "Long Way Home"]);
    s.show.artist = "The Band".into();
    s.show.date = "2024-08-17".into();
    s.show.venue = "Riverside Hall".into();
    s.show.setlist_text = "Set 1:\nOpening Jam\nCold Rain Waltz\nHighway Song\nEncore:\nLong Way Home".into();
    s.process.labels = (1..=4).map(|i| format!("Ch {i}")).collect();
    s.editor.trim.start = 44100 * 26 / 5;
    s.editor.trim.end = Some(44100 * 236);
    s.process.fade_in_on = true;
    s.process.fade_out_on = true;
    h.run();
    park(&mut h);
    picture(&mut h, "taperbench-editor.png", None);
    let s = h.state_mut();
    s.process.mixer_on = true;
    s.process.tracks[1].mute = true;
    h.run();
    park(&mut h);
    picture(&mut h, "editor-lanes-and-mixer.png", None);

    // The mixer dock dragged as short as it goes, with names too long for
    // their strips: the buttons and names stay put, the faders shrink.
    let s = h.state_mut();
    s.process.labels = ["Schoeps MK4 left", "Schoeps MK4 right", "Soundboard L", "Soundboard R"]
        .iter()
        .map(|n| n.to_string())
        .collect();
    s.layout.saved.sizes.insert(crate::panes::MIXER.name.into(), 0.0);
    h.run();
    park(&mut h);
    let top = h.query_all_by_label("Mixer").map(|n| n.rect().top()).fold(0.0, f32::max) - 10.0;
    let right = h.get_by_label("4 Soundboard R").rect().right() + 12.0;
    let bottom = h.get_by_label("MASTER").rect().bottom() + 8.0;
    picture(
        &mut h,
        "editor-mixer-squeezed.png",
        Some(egui::Rect::from_min_max(egui::pos2(0.0, top), egui::pos2(right, bottom))),
    );
    let s = h.state_mut();
    s.process.labels = (1..=4).map(|i| format!("Ch {i}")).collect();
    s.layout.saved.sizes.remove(crate::panes::MIXER.name);
    h.run();

    // The line between the first two lanes, with its tooltip.
    h.state_mut().process.tracks[1].mute = false;
    let lanes_top = h.get_by_label("Ch 1").rect().top() - 8.0;
    let lane_h = h.get_by_label("Ch 2").rect().top() - h.get_by_label("Ch 1").rect().top();
    h.hover_at(egui::pos2(150.0, lanes_top + lane_h));
    h.run_steps(30);
    picture(&mut h, "editor-resize-lanes.png", None);

    // A track's FX chain: two CLAP plugins (the second switched off) and
    // a VST3 one, from the test plugin.
    let plugs = test_plugins();
    let s = h.state_mut();
    s.process.tracks[0].plugins = plugs
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, plugin)| taper_core::plugins::PluginSlot { plugin, state: None, params: Vec::new(), bypass: i == 1 })
        .collect();
    s.process.fx_open = Some(crate::processing::FxTarget::Track(0));
    h.run();
    park(&mut h);
    let chain = h.get_by_label("Chain on").rect();
    picture(
        &mut h,
        "editor-fx-chain.png",
        Some(egui::Rect::from_min_size(chain.min - egui::vec2(8.0, 8.0), egui::vec2(545.0, 320.0))),
    );

    // Suggested splits: Find gaps on a two-channel show, nothing named yet.
    let songs = [70, 50, 65, 55];
    let f = dir.path().join("show.wav");
    songs_wav(&f, 2, &songs);
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 768.0));
    open_in_editor(&mut h, &f);
    click(&mut h, "Find gaps");
    run_until(&mut h, "the suggested splits", |a| a.editor.suggestion_count() > 0);
    park(&mut h);
    picture(&mut h, "editor-suggested-splits.png", None);

    // Export markers…: the formats, with the suggestions not yet answered.
    click(&mut h, "Export markers…");
    park(&mut h);
    h.run_steps(5);
    let menu = h.get_by_label("Include the suggested splits").rect().union(h.get_by_label("Spreadsheet (.csv)").rect());
    let button = h.get_by_label("Export markers…").rect();
    picture(
        &mut h,
        "editor-export-markers.png",
        Some(egui::Rect::from_min_max(
            egui::pos2(menu.left().min(button.left()) - 16.0, button.top() - 12.0),
            egui::pos2(menu.right().max(button.right()) + 24.0, menu.bottom() + 16.0),
        )),
    );
    h.key_press(egui::Key::Escape);
    h.run_steps(3);

    // The recorder's marks, offered as suggested splits.
    let songs = [8, 12, 10];
    let f = dir.path().join("250714_007.WAV");
    songs_wav(&f, 2, &songs);
    add_markers(&f, &[(8 * 44100, "Mark01"), (20 * 44100, "Mark02")]);
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 768.0));
    open_in_editor(&mut h, &f);
    h.state_mut().layout.set_open(&crate::panes::MIXER, false);
    h.state_mut().show.date = "2025-07-14".into();
    h.run();
    h.get_by_label_contains("Recorder marks").click();
    h.run();
    park(&mut h);
    picture(&mut h, "editor-recorder-marks.png", None);

    // Trims and fades: the head and tail trimmed, the show's fades and
    // each track's own, with the pointer on track 2's fade-in square.
    let songs = [11, 8, 11];
    let f = dir.path().join("fades.wav");
    songs_wav(&f, 2, &songs);
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 768.0));
    open_in_editor(&mut h, &f);
    let s = h.state_mut();
    s.layout.set_open(&crate::panes::SPLITS, false);
    let mut m = marks(&songs, &["One", "Two", "Three"]);
    m[0].fade_out = 0.8;
    m[1].fade_in = 1.0;
    m[1].fade_out = 0.3;
    m[2].fade_in = 0.5;
    let split2 = m[1].frame;
    s.editor.marks = m;
    s.editor.trim.start = 44100 * 6 / 5;
    s.editor.trim.end = Some(44100 * 29);
    s.process.fade_in_on = true;
    s.process.fade_in = 2.5;
    s.process.fade_out_on = true;
    s.process.fade_out = 3.0;
    h.run();
    click(&mut h, "Fit");
    let at = h.state().editor.fade_in_square(split2 + 44100);
    h.hover_at(at);
    h.run_steps(5);
    picture(
        &mut h,
        "editor-fades-and-trims.png",
        Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360.0, 512.0))),
    );

    // Names from the setlist, and the split list on its own: sets from
    // the setlist (grey) and one picked by hand.
    let songs = [6, 9, 9, 8, 9, 9, 9, 31];
    let f = dir.path().join("hp2024-09-20.wav");
    songs_wav(&f, 2, &songs);
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 900.0));
    open_in_editor(&mut h, &f);
    let s = h.state_mut();
    s.layout.set_open(&crate::panes::MIXER, false);
    s.layout.set_open(&crate::panes::LOG, true);
    s.editor.marks = marks(
        &songs,
        &[
            "Intro",
            "Lantern Road",
            "Cold Creek",
            "Story",
            "Paper Moon >",
            "Wildflower Reel",
            "Harbor Lights",
            "Old Mill Waltz",
        ],
    );
    s.show.artist = "The Hollow Pines".into();
    s.show.date = "2024-09-20".into();
    s.show.venue = "Granary Hall".into();
    s.show.setlist_text = [
        "Set 1:",
        "Lantern Road",
        "Cold Creek",
        "Paper Moon >",
        "Wildflower Reel",
        "Set 2:",
        "Harbor Lights",
        "Old Mill Waltz",
        "Ferryman >",
        "Long Way Home",
        "Sweet Tupelo Rain",
        "Copper Kettle",
        "Ridgeline >",
        "Ridgeline Reprise",
        "Encore:",
        "Morning Train",
        "Goodnight Hollow",
    ]
    .join("\n");
    h.run();
    h.hover_at(egui::pos2(1100.0, 860.0));
    h.run();
    h.event(egui::Event::PointerGone);
    h.run();
    picture(&mut h, "editor-split-names.png", None);
    // The split list: the second set really started with Wildflower Reel.
    let shown: Vec<Option<String>> = {
        let a = h.state();
        let planned = a.editor.planned_tracks();
        a.show.info(None, &planned, Default::default()).tracks.into_iter().map(|t| t.set).collect()
    };
    taper_core::project::pick_set(&mut h.state_mut().editor.marks, &shown, 5, "Set 2");
    h.run();
    h.hover_at(egui::pos2(1100.0, 860.0));
    h.run();
    h.event(egui::Event::PointerGone);
    h.run();
    let top = h.get_by_label("Splits: the tracks Render will write").rect().top() - 6.0;
    let left = h.get_by_label("Splits: the tracks Render will write").rect().left() - 6.0;
    let bottom = h.get_all_by_label("Delete this split").last().unwrap().rect().bottom() + 8.0;
    picture(
        &mut h,
        "editor-split-list.png",
        Some(egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(1360.0, bottom))),
    );

    // Two false splits deleted: the names after them are one split early,
    // and Keep names in order is offered beside the message.
    let s = h.state_mut();
    s.editor.marks = marks(
        &[6, 3, 3, 9, 9, 9, 9, 31],
        &[
            "Intro",
            "Lantern Road",
            "Cold Creek",
            "Paper Moon >",
            "Wildflower Reel",
            "Harbor Lights",
            "Old Mill Waltz",
            "Ferryman >",
        ],
    );
    h.run();
    for _ in 0..2 {
        h.get_all_by_label("Delete this split").nth(1).unwrap().click();
        h.run_steps(3);
    }
    h.event(egui::Event::PointerGone);
    h.run();
    let top = h.get_by_label("Splits: the tracks Render will write").rect().top() - 6.0;
    let bottom = h.get_all_by_label("Delete this split").last().unwrap().rect().bottom() + 8.0;
    picture(
        &mut h,
        "editor-keep-names.png",
        Some(egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(1360.0, bottom))),
    );
}

/// Makes the guide's picture of a matrix show's tracks
/// (`docs/src/images/editor-track-groups.png`): three stereo sources, the
/// cardioids and the omnis split into L and R and each pair in an FX
/// group, and the soundboard picked with the tracks' right-click menu
/// open. Run by hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_track_groups_picture -- --ignored`.
#[test]
#[ignore]
fn docs_track_groups_picture() {
    let dir = tempfile::tempdir().unwrap();
    let songs = [65, 59, 62, 54];
    let files: Vec<PathBuf> =
        ["SBD", "Cardioids", "Omnis"].iter().map(|n| dir.path().join(format!("{n}.wav"))).collect();
    for f in &files {
        songs_wav(f, 2, &songs);
    }
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 900.0));
    open_in_editor(&mut h, &files[0]);
    h.state_mut().editor.set_recording(crate::editor::Recording {
        layout: files.iter().map(|f| vec![f.clone()]).collect(),
        channels: None,
    });
    let start = Instant::now();
    while !h.state().editor.settled() || h.state().process.tracks.len() != 3 {
        assert!(start.elapsed() < Duration::from_secs(600), "timed out waiting for the waveform");
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run();
    click(&mut h, "Fit");
    // A plugin in each group's chain, only listed (nothing plays, so
    // nothing loads it).
    let plugin = |name: &str| {
        taper_core::plugins::PluginSlot::new(taper_core::plugins::PluginInfo {
            format: taper_core::plugins::Format::Clap,
            path: dir.path().join(format!("{name}.clap")),
            id: format!("example.{name}"),
            name: name.into(),
            vendor: String::new(),
            category: String::new(),
        })
    };
    let s = h.state_mut();
    s.editor.marks = marks(&songs, &["Opening Jam", "Cold Rain Waltz", "Highway Song", "Long Way Home"]);
    s.show.artist = "The Band".into();
    s.show.date = "2024-08-17".into();
    s.show.venue = "Riverside Hall".into();
    s.process.selected = [1, 2].into();
    crate::tracks::apply(&mut s.process, crate::tracks::TrackOp::Split, 6);
    for (pick, name, fx) in [([1, 2], "Cardioids", "EQ"), ([3, 4], "Omnis", "Compressor")] {
        s.process.selected = pick.into();
        crate::tracks::apply(&mut s.process, crate::tracks::TrackOp::Group, 6);
        let g = s.process.groups.len() - 1;
        s.process.groups[g].name = name.into();
        s.process.groups[g].plugins = vec![plugin(fx)];
    }
    s.process.selected.clear();
    s.editor.message.clear();
    h.run();
    // Right-clicked in the empty corner of the soundboard's header, so the
    // menu opens over the waveform and leaves the other headers in view.
    let head = h.get_by_label("1+2").rect();
    let at = head.left_top() + egui::vec2(150.0, 62.0);
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
    h.hover_at(h.get_by_label("Split into L and R tracks").rect().center());
    h.run();
    picture(&mut h, "editor-track-groups.png", None);
}

/// Adds the recorder's marks to a WAV: a `cue ` chunk with a label for
/// each, as field recorders write them.
fn add_markers(path: &Path, marks: &[(u32, &str)]) {
    let mut wav = std::fs::read(path).unwrap();
    let chunk = |out: &mut Vec<u8>, id: &[u8], body: &[u8]| {
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
    };
    let mut cue = (marks.len() as u32).to_le_bytes().to_vec();
    let mut adtl = b"adtl".to_vec();
    for (i, (frame, label)) in marks.iter().enumerate() {
        let id = i as u32 + 1;
        cue.extend_from_slice(&id.to_le_bytes());
        cue.extend_from_slice(&frame.to_le_bytes());
        cue.extend_from_slice(b"data");
        cue.extend_from_slice(&[0; 8]);
        cue.extend_from_slice(&frame.to_le_bytes());
        let mut l = id.to_le_bytes().to_vec();
        l.extend_from_slice(label.as_bytes());
        l.push(0);
        chunk(&mut adtl, b"labl", &l);
    }
    chunk(&mut wav, b"cue ", &cue);
    chunk(&mut wav, b"LIST", &adtl);
    let riff = (wav.len() - 8) as u32;
    wav[4..8].copy_from_slice(&riff.to_le_bytes());
    std::fs::write(path, wav).unwrap();
}

/// The test plugin, built and listed: Gain (CLAP), Delayed Gain (CLAP)
/// and Gain (vst3-rs example plugin).
fn test_plugins() -> Vec<taper_core::plugins::PluginInfo> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = root.join("target/test-plugin");
    let st = std::process::Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--manifest-path"])
        .arg(root.join("crates/test-plugin/Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .status()
        .unwrap();
    assert!(st.success(), "test plugin build failed");
    let lib = if cfg!(windows) {
        "taperbench_test_plugin.dll"
    } else if cfg!(target_os = "macos") {
        "libtaperbench_test_plugin.dylib"
    } else {
        "libtaperbench_test_plugin.so"
    };
    let bundle = target.join("debug/docs-bundle");
    std::fs::create_dir_all(&bundle).unwrap();
    let files: Vec<PathBuf> = ["Gain.clap", "Gain.vst3"]
        .iter()
        .map(|name| {
            let out = bundle.join(name);
            std::fs::copy(target.join("debug").join(lib), &out).unwrap();
            out
        })
        .collect();
    let (mut list, failed) = taper_core::plugins::scan_in_process(&files);
    assert!(failed.is_empty(), "{failed:?}");
    list.retain(|p| files.contains(&p.path));
    // The two CLAP ones first, then the VST3 one.
    list.sort_by_key(|p| (p.path.extension().is_some_and(|e| e == "vst3"), p.name.starts_with("Delayed")));
    list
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
    let name = "TaperBench demo drive".to_string();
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

/// A rendered show folder for the Upload tab: two short FLAC tracks and an
/// info file, with Show info filled in for The Hollow Pines.
fn upload_show(h: &mut Harness<'static, App>, dir: &Path, folder: &str) -> PathBuf {
    let folder = dir.join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    for (i, name) in ["hp2024-09-20t01.flac", "hp2024-09-20t02.flac"].iter().enumerate() {
        let data = vec![(i as u8).wrapping_mul(37); 44100 * 4 * 2];
        let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
        ops::write_audio(&folder.join(name), &spec, taper_core::PcmFormat::CD, None, |w| w.write(&data)).unwrap();
    }
    std::fs::write(folder.join("hp2024-09-20.txt"), "The Hollow Pines\n2024-09-20\nGranary Hall\n").unwrap();
    let s = h.state_mut();
    s.tab = Tab::Upload;
    s.upload.folder = Some(folder.clone());
    s.upload.keys = taper_core::upload::lma::Keys { access: "test-access".into(), secret: "test-secret".into() };
    // Leave the system keychain alone.
    s.upload.keys_loaded = true;
    let show = &mut s.show;
    show.artist = "The Hollow Pines".into();
    show.date = "2024-09-20".into();
    show.venue = "Granary Hall".into();
    show.city = "Brattleboro, VT".into();
    show.source = "Schoeps MK4 > Sound Devices MixPre-6".into();
    show.lineage = "MixPre-6 > WAV > TaperBench > FLAC".into();
    show.taper = "Jo Rivers".into();
    show.setlist_text = "Set 1:\nCold Creek\nGranary Stomp".into();
    h.run();
    folder
}

/// As if Find the band had found the band's LMA collection with these
/// policy notes.
fn found_on_lma(h: &mut Harness<'static, App>, rights: &str) {
    let s = h.state_mut();
    s.upload.lma_check = ("The Hollow Pines".into(), LmaCheck::OnLma("HollowPines".into()));
    s.upload.collection = "HollowPines".into();
    s.upload.abbr = "hp".into();
    s.upload.rights = rights.into();
    s.upload.band_note = "Found on the Live Music Archive: The Hollow Pines (collection HollowPines).".into();
    h.run();
}

fn upload_enabled(h: &Harness<'static, App>) -> bool {
    !h.get_by_role_and_label(egui::accesskit::Role::Button, "Upload").accesskit_node().is_disabled()
}

use taper_core::upload::lma::{Destination, LmaCheck};

/// The Upload tab keeps uploads within the rules: the rules are read
/// first, a band's NoSBD stops a soundboard, flags and listed dates must
/// be confirmed, and every statement is ticked before Upload works.
#[test]
fn uploads_follow_the_archives_and_the_bands_rules() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    // Tall enough for the whole archive.org section.
    h.set_size(egui::vec2(1360.0, 1300.0));
    h.state_mut().store.upload_rules_read = 0;
    upload_show(&mut h, dir.path(), "hp2024-09-20.aud.rivers.flac16");
    found_on_lma(&mut h, "Limited Flag: NoSBD + LimShows. Off limits: 2024-09-20 (live album).");
    h.get_by_label_contains("Read archive.org's rules at the top");
    assert!(!upload_enabled(&h));
    click(&mut h, "I've read these rules and will follow them");
    assert_eq!(h.state().store.upload_rules_read, taper_core::upload::policy::RULES_VERSION);
    h.run();
    assert!(h.query_by_label_contains("Read archive.org's rules at the top").is_none());

    // The flags are spelled out, and a listed date must be checked.
    h.get_by_label("NoSBD: no soundboard recordings");
    h.get_by_label("LimShows: some shows may not go up");
    h.get_by_label_contains("policy notes mention 2024-09-20");

    // A soundboard can't go up at all.
    h.state_mut().show.source = "SBD > Zoom F3".into();
    h.run();
    h.get_by_label_contains("policy notes say NoSBD");
    h.state_mut().show.source = "AUD: Schoeps MK4 > Sound Devices MixPre-6".into();
    h.run();
    assert!(h.query_by_label_contains("policy notes say NoSBD").is_none());

    // Nor a stream rip.
    h.state_mut().show.lineage = "nugs.net stream > Audacity > FLAC".into();
    h.run();
    h.get_by_label_contains("mentions \"nugs\"");
    h.state_mut().show.lineage = "MixPre-6 > WAV > TaperBench > FLAC".into();
    h.run();

    // Each statement must be ticked.
    let item = h.state().lma_item();
    let statements = item.confirmations();
    assert_eq!(statements.len(), 5, "{statements:?}");
    for (i, c) in statements.iter().enumerate() {
        assert!(!upload_enabled(&h), "upload allowed with {i} of {} ticked", statements.len());
        click(&mut h, c);
    }
    assert!(upload_enabled(&h), "{:?}", h.state().lma_item().problems());
}

/// Recordings of the show already on archive.org are listed, and the
/// uploader must confirm theirs isn't a copy of one.
#[test]
fn recordings_already_there_are_listed_and_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    // Tall enough for the whole archive.org section.
    h.set_size(egui::vec2(1360.0, 1300.0));
    h.state_mut().store.upload_rules_read = taper_core::upload::policy::RULES_VERSION;
    upload_show(&mut h, dir.path(), "hp2024-09-20.aud.rivers.flac16");
    found_on_lma(&mut h, "Audience tapes welcome.");
    h.get_by_label("No other recordings of this show on archive.org yet.");
    let base = h.state().lma_item().confirmations().len();
    let key = h.state().same_show_key().unwrap();
    h.state_mut().upload.same_show = Some((
        key,
        Ok(vec![taper_core::online::Recording {
            identifier: "hp2024-09-20.sbd.flac16".into(),
            source: "SBD > DAT".into(),
            taper: "Lee Marsh".into(),
        }]),
    ));
    h.run();
    h.get_by_label("Already on archive.org from this show (1)");
    assert!(!h.get_by_label("Check on archive.org").accesskit_node().is_disabled());
    h.get_by_label("hp2024-09-20.sbd.flac16");
    h.get_by_label_contains("taper: Lee Marsh");
    let statements = h.state().lma_item().confirmations();
    assert_eq!(statements.len(), base + 1);
    let update_enabled =
        |h: &Harness<'static, App>| !h.get_by_label("Update details on archive.org").accesskit_node().is_disabled();
    for c in &statements {
        assert!(!upload_enabled(&h));
        assert!(!update_enabled(&h), "details can't change without the confirmations");
        click(&mut h, c);
    }
    assert!(upload_enabled(&h), "{:?}", h.state().lma_item().problems());
    assert!(update_enabled(&h));
}

/// Only a collection named like the band is used; the closest one needs
/// the person's word. The look-up decides where the show goes.
#[test]
fn find_the_band_uses_only_the_bands_own_collection() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    h.state_mut().store.upload_rules_read = taper_core::upload::policy::RULES_VERSION;
    upload_show(&mut h, dir.path(), "hp2024-09-20.aud.rivers.flac16");
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok(Some(taper_core::online::LmaBand {
        collection: "HollowPinesTrio".into(),
        title: "Hollow Pines Trio".into(),
        abbreviation: Some("hpt".into()),
        rights: "Limited Flag: LimUp".into(),
    })))
    .unwrap();
    h.state_mut().upload.band_rx = Some(rx);
    h.run();
    assert_eq!(h.state().upload.collection, "", "the closest collection isn't the band's");
    // No collection of its own: the show goes to the Taper's Section…
    assert_eq!(h.state().upload.destination, Destination::TapersSection);
    h.get_by_label("(the band has no Live Music Archive collection)");
    // …unless the closest one is the band under another name.
    click(&mut h, "Use Hollow Pines Trio: it's the same band");
    assert_eq!(h.state().upload.collection, "HollowPinesTrio");
    assert_eq!(h.state().upload.destination, Destination::Lma);
    h.get_by_label("(the band's collection, HollowPinesTrio)");
    h.get_by_label("LimUp: only some people may upload");

    // A band with an LMA collection can't go to the Taper's Section.
    h.state_mut().upload.destination = Destination::TapersSection;
    h.run();
    h.get_by_label_contains("already has a Live Music Archive collection (HollowPinesTrio)");
    // Without one, the policy link is optional.
    h.state_mut().upload.lma_check = ("The Hollow Pines".into(), LmaCheck::NotOnLma);
    h.run();
    assert!(h.query_by_label_contains("already has a Live Music Archive collection").is_none());
    assert!(!h.state().lma_item().problems().iter().any(|p| p.contains("polic")));
    h.state_mut().upload.policy_url = "https://hollowpines.example/taping".into();
    h.run();
    let notes = h.state().lma_item().metadata();
    assert!(notes.iter().any(|(k, v)| k == "notes" && v.contains("hollowpines.example/taping")));
}

/// Phone photos for Show photos: a JPEG of the stage and the made-up HEIC
/// photo the library's tests use (turned sideways, with a GPS position).
fn phone_photos(dir: &Path) -> (PathBuf, PathBuf) {
    let phone = dir.join("phone");
    std::fs::create_dir_all(&phone).unwrap();
    let jpg = phone.join("IMG_2041.JPG");
    image::RgbImage::from_fn(1600, 1200, |x, y| image::Rgb([(x / 7) as u8, 90, (y / 5) as u8])).save(&jpg).unwrap();
    let heic = phone.join("IMG_2042.HEIC");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../taper-core/tests/data/photos/rotated-gps.heic");
    std::fs::copy(fixture, &heic).unwrap();
    (jpg, heic)
}

/// Show photos: photos added on the Upload tab go into the show folder as
/// JPEGs named after it, the one picked for the player first, and the
/// archive.org section names the picture archive.org will show.
#[test]
fn show_photos_go_into_the_show_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    h.set_size(egui::vec2(1360.0, 1300.0));
    let folder = upload_show(&mut h, dir.path(), "hp2024-09-20.aud.rivers.flac16");
    let (jpg, heic) = phone_photos(dir.path());
    h.state_mut().add_upload_photos(vec![jpg, heic]);
    h.run();
    h.get_by_label("Remove where each photo was taken (its GPS position)");
    // Picks the HEIC for the player.
    h.get_all_by_label("Next to the player").nth(1).unwrap().click();
    h.run();
    assert_eq!(h.state().upload.photo_cover, Some(1));
    click(&mut h, "Put the photos in the show folder");
    let log = finish_job(&mut h);
    let base = "hp2024-09-20.aud.rivers.flac16";
    assert!(log.contains(&format!("OK      {base}_cover.jpg ← IMG_2042.HEIC (48 × 64")), "{log}");
    assert!(log.contains("location removed"), "{log}");
    assert!(log.contains(&format!("OK      {base}_photo01.jpg ← IMG_2041.JPG (1000 × 750")), "{log}");
    assert!(folder.join(format!("{base}_cover.jpg")).is_file());
    assert!(h.state().upload.photos.is_empty());
    h.run();
    h.get_by_label_contains(&format!("archive.org will show {base}_cover.jpg next to its player"));
}

/// Photos dropped with the recording (on the Files tab) join Show info's
/// photos, the first the cover; Make cover picks another, and the project
/// keeps them.
#[test]
fn photos_dropped_with_the_recording_join_show_info() {
    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    // A small JPEG, and the phone's HEIC (previewed on a thread of its own).
    let jpg = dir.path().join("IMG_2041.JPG");
    image::RgbImage::from_fn(160, 120, |x, y| image::Rgb([x as u8, 90, y as u8])).save(&jpg).unwrap();
    let heic = dir.path().join("IMG_2042.HEIC");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../taper-core/tests/data/photos/rotated-gps.heic");
    std::fs::copy(fixture, &heic).unwrap();
    let mut h = app();
    // The app installs these when it starts (main.rs); the harness doesn't.
    egui_extras::install_image_loaders(&h.ctx);
    let tab = h.state().tab;
    for p in [&jpg, &heic] {
        h.input_mut().dropped_files.push(std::sync::Arc::new(Dropped(p.clone())));
    }
    h.step();
    assert!(h.state().tab == tab, "the tab stays as it was");
    assert_eq!(h.state().show.cover.as_ref(), Some(&jpg));
    assert_eq!(h.state().show.photos, std::slice::from_ref(&heic));
    assert!(h.state().files.is_empty(), "photos aren't recording files");
    assert_eq!(h.state().status, "Added 2 photos to Show info › Photos");

    // Tall enough that Photos is on screen.
    h.set_size(egui::vec2(1360.0, 2400.0));
    click(&mut h, "2 Show info");
    h.run();
    h.get_by_label("Cover");
    h.get_by_label("Make cover").click();
    h.run();
    assert_eq!(h.state().show.cover.as_ref(), Some(&heic));
    assert_eq!(h.state().show.photos, std::slice::from_ref(&jpg));
    let saved = h.state().project(None);
    assert_eq!((saved.show.cover.as_ref(), saved.show.photos.as_slice()), (Some(&heic), [jpg].as_slice()));
    assert!(saved.render.photos, "Render writes them unless told not to");
}

/// Makes the guide's Show photos picture (`upload-photos.png`). Run by
/// hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_upload_photos_picture -- --ignored`.
#[test]
#[ignore]
fn docs_upload_photos_picture() {
    let dir = std::env::temp_dir().join("shot-photos");
    let _ = std::fs::remove_dir_all(&dir);
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    let mut h = app();
    h.set_size(egui::vec2(1280.0, 900.0));
    let (jpg, heic) = phone_photos(&dir);
    // One photo already in the folder, two more to add.
    let base = "hp2024-09-20.aud.rivers.flac16";
    let folder = dir.join(base);
    std::fs::create_dir_all(&folder).unwrap();
    let first = dir.join("phone/IMG_2039.JPG");
    std::fs::copy(&jpg, &first).unwrap();
    taper_core::upload::photos::add(&folder, base, &[first], Some(0), Default::default(), |_, _| {}, || true).unwrap();
    upload_show(&mut h, &dir, base);
    h.state_mut().add_upload_photos(vec![jpg, heic]);
    h.state_mut().upload.photo_cover = Some(1);
    h.run();
    h.hover_at(egui::pos2(1270.0, 820.0));
    h.run();
    let from = h.get_by_label("Show photos").rect().top() as u32 - 8;
    let end = h.get_by_label_contains("archive.org will show").rect().bottom() as u32 + 8;
    let img = h.render().unwrap();
    image::imageops::crop_imm(&img, 0, from, 1280, end - from)
        .to_image()
        .save(images.join("upload-photos.png"))
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Makes the guide's Upload pictures (`upload-lma.png`,
/// `upload-policy-notes.png`, `upload-tapers-section.png`) from a made-up
/// show. Run by hand on Linux, then look at them:
/// `cargo test -p taper-gui docs_upload_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_upload_pictures() {
    // A short folder name for the picture.
    let dir = std::env::temp_dir().join("shot");
    let _ = std::fs::remove_dir_all(&dir);
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    let mut h = app();
    h.set_size(egui::vec2(1280.0, 1300.0));
    h.state_mut().store.upload_rules_read = 0;
    upload_show(&mut h, &dir, "hp2024-09-20.aud.rivers.flac16");
    found_on_lma(
        &mut h,
        "Limited Flag: NoSBD / LimShows On May 4, 2006, the band gave permission for shows to be hosted at the \
         Archive: \"Audience tapes are fine, no soundboards please. Please don't post 2023-12-31: it's coming \
         out as a live album.\" Policy: audience taping is welcome from the taper section at all shows.",
    );
    // Another taper's recording of the show is already there.
    let key = h.state().same_show_key().unwrap();
    h.state_mut().upload.same_show = Some((
        key,
        Ok(vec![taper_core::online::Recording {
            identifier: "hp2024-09-20.aud.marsh.flac24".into(),
            source: "Neumann KM184 > Zoom F6".into(),
            taper: "Lee Marsh".into(),
        }]),
    ));
    h.run();
    h.hover_at(egui::pos2(1270.0, 1290.0));
    h.run();
    let top = |h: &Harness<'static, App>, label: &str| h.get_by_label(label).rect().top() as u32;
    // The tab's top, down past the rules to the band.
    let img = h.render().unwrap();
    let end = top(&h, "The item") - 8;
    image::imageops::crop_imm(&img, 0, 0, 1280, end).to_image().save(images.join("upload-lma.png")).unwrap();

    // The rules read: the policy notes and the confirmations.
    h.state_mut().store.upload_rules_read = taper_core::upload::policy::RULES_VERSION;
    h.state_mut().show.source = "SBD > Zoom F3".into();
    h.run();
    let c = h.state().lma_item().confirmations();
    click(&mut h, &c[0]);
    h.hover_at(egui::pos2(1270.0, 1290.0));
    h.run();
    let from = top(&h, "The band on the Live Music Archive") - 8;
    let item = top(&h, "The item") - 8;
    let confirm = top(&h, "Before uploading, confirm") - 8;
    let end = h.get_by_label("Check on archive.org").rect().bottom() as u32 + 8;
    let img = h.render().unwrap();
    // The band and its notes, then the confirmations, without the item's
    // details between them.
    let band = image::imageops::crop_imm(&img, 0, from, 1280, item - from).to_image();
    let tail = image::imageops::crop_imm(&img, 0, confirm, 1280, end - confirm).to_image();
    let mut out = image::RgbaImage::new(1280, band.height() + tail.height());
    image::imageops::replace(&mut out, &band, 0, 0);
    image::imageops::replace(&mut out, &tail, 0, band.height() as i64);
    out.save(images.join("upload-policy-notes.png")).unwrap();

    // The Taper's Section, with the band's taping policy and a subject of
    // the uploader's own.
    let s = h.state_mut();
    s.show.source = "Schoeps MK4 > Sound Devices MixPre-6".into();
    s.upload.destination = Destination::TapersSection;
    s.upload.lma_check = ("The Hollow Pines".into(), LmaCheck::NotOnLma);
    s.upload.band_note = "This band has no Live Music Archive collection, so the show goes to the Taper's \
                          Section, the LMA's place for taper-friendly bands without one."
        .into();
    s.upload.policy_url = "https://hollowpines.example/taping-policy".into();
    s.store.upload_subjects = "Team Kansasouri".into();
    s.upload.confirmed.clear();
    h.run();
    h.hover_at(egui::pos2(1270.0, 1290.0));
    h.run();
    let from = top(&h, "Check the band isn't on the Live Music Archive") - 8;
    let end = h.get_by_label("Check on archive.org").rect().bottom() as u32 + 8;
    let img = h.render().unwrap();
    image::imageops::crop_imm(&img, 0, from, 1280, end - from)
        .to_image()
        .save(images.join("upload-tapers-section.png"))
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs frames while a job runs (a spinner never settles) until `done`
/// holds, failing the test after 60 seconds.
fn step_until(h: &mut Harness<'static, App>, what: &str, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !done(h.state()) {
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run_steps(3);
}

/// Clicks, while a job runs.
fn click_busy(h: &mut Harness<'static, App>, label: &str) {
    h.get_all_by_label(label).next().unwrap().click();
    h.run_steps(3);
}

/// Starts a job that copies "bytes" until it's stopped: 10 MB of 1 GB every
/// 50 ms.
fn start_endless_job(h: &mut Harness<'static, App>, warn: bool) {
    let ctx = h.ctx.clone();
    h.state_mut().start(&ctx, "Copy", move |r| {
        if warn {
            r.stage("Writing");
            r.stop_warning(Some("Stopping now leaves the disc unusable."));
        }
        let mut done = 0;
        while !r.cancelled() {
            done = (done + 10_000_000).min(1_000_000_000);
            r.bytes(done, 1_000_000_000);
            std::thread::sleep(Duration::from_millis(50));
        }
        r.line("Stopped.");
        false
    });
}

/// A job's progress window pops up with sizes, speed and time left; Hide
/// tucks it into the bar above the log and Show progress brings it back;
/// Stop stops the job, and the log ends with how long it took.
#[test]
fn progress_window_shows_sizes_speed_and_time_left() {
    let mut h = app();
    start_endless_job(&mut h, false);
    step_until(&mut h, "the progress window", |a| {
        a.job.as_ref().is_some_and(|j| j.progress.rate(Instant::now()).is_some())
    });
    assert!(h.query_by_label("Hide").is_some(), "no progress window");
    assert!(h.query_by_label_contains("MB/s").is_some(), "no speed");
    assert!(h.query_by_label_contains("left)").is_some(), "no amount left");
    assert!(h.query_all_by_label_contains("about ").next().is_some(), "no time left");
    click_busy(&mut h, "Hide");
    assert!(h.query_by_label("Hide").is_none(), "Hide didn't hide the window");
    click_busy(&mut h, "Show progress");
    assert!(h.query_by_label("Hide").is_some(), "Show progress didn't bring the window back");
    click_busy(&mut h, "Stop");
    let log = finish_job(&mut h);
    assert!(log.contains("Took 0:0"), "{log}");
    assert!(log.contains("MB/s on average"), "{log}");
}

/// While Stop would do harm (a burn writing), it asks first.
#[test]
fn stop_asks_first_when_stopping_would_do_harm() {
    let mut h = app();
    start_endless_job(&mut h, true);
    step_until(&mut h, "the progress window", |a| {
        a.job
            .as_ref()
            .is_some_and(|j| j.stop_warning.is_some() && j.progress.elapsed(Instant::now()) > Duration::from_secs(2))
    });
    assert!(h.query_by_label("Writing").is_some(), "the window doesn't name the step");
    click_busy(&mut h, "Stop");
    assert!(h.query_by_label_contains("leaves the disc unusable").is_some(), "no warning");
    click_busy(&mut h, "Keep going");
    assert!(h.state().job.as_ref().is_some_and(|j| !j.stopping()), "Keep going stopped the job");
    click_busy(&mut h, "Stop");
    click_busy(&mut h, "Stop anyway");
    finish_job(&mut h);
}

/// Makes the guide's picture of the progress window
/// (`docs/src/images/progress-window.png`): a render 40 minutes into a
/// three-hour show. Run by hand on Linux, then look at it:
/// `cargo test -p taper-gui docs_progress_picture -- --ignored`.
#[test]
#[ignore]
fn docs_progress_picture() {
    let mut h = app();
    let ctx = h.ctx.clone();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    h.state_mut().start(&ctx, "Render", move |r| {
        let _ = rx.recv();
        let _ = r;
        true
    });
    // 95 seconds in, writing at a steady 42× real time.
    let now = Instant::now();
    let rate = 48_000u64;
    let total = 3 * 3600 * rate;
    let job = h.state_mut().job.as_mut().unwrap();
    let start = now - Duration::from_secs(95);
    job.progress = taper_core::progress::Tracker::new(start);
    job.progress.stage("Writing track 9 of 21");
    for s in 0..=95u64 {
        let t = start + Duration::from_secs(s);
        job.progress.update(t, taper_core::progress::Unit::Frames(48_000), s * 42 * rate, total);
    }
    h.run_steps(4);
    let win = h.get_by_label("Hide").rect();
    let top = h.get_by_label("Writing track 9 of 21").rect().top() - 44.0;
    let img = h.render().unwrap();
    let ppp = img.width() as f32 / 1360.0;
    let left = win.left() - 18.0;
    let (x, y) = ((left * ppp) as u32, (top * ppp) as u32);
    let w = 460.0 * ppp;
    let hgt = (win.bottom() + 16.0 - top) * ppp;
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    image::imageops::crop_imm(&img, x, y, w as u32, hgt as u32)
        .to_image()
        .save(images.join("progress-window.png"))
        .unwrap();
    let _ = tx.send(());
    finish_job(&mut h);
}

/// Types `text` into the box to the right of `label`, one key at a time,
/// as the keyboard sends it (a space is a Space key press and its text).
fn type_beside(h: &mut Harness<'static, App>, label: &str, text: &str) {
    // The label itself, not the box it names.
    let r = h.get_by_role_and_label(egui::accesskit::Role::Label, label).rect();
    let at = egui::pos2(r.right() + 120.0, r.center().y);
    h.drag_at(at);
    h.run();
    h.drop_at(at);
    h.run();
    for c in text.chars() {
        if c == ' ' {
            h.key_press(egui::Key::Space);
        }
        h.event(egui::Event::Text(c.to_string()));
        h.run();
    }
}

/// Spaces typed in Show info's boxes stay put, in the show's fields and in
/// Edit profiles, where the text used to be trimmed after every key so a
/// space at the end of a word vanished before the next word.
#[test]
fn show_info_boxes_take_spaces() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    h.state_mut().show.format_recorded.clear();
    h.run();
    type_beside(&mut h, "Recorded @", "WAV 24-bit 48 kHz");
    assert_eq!(h.state().show.format_recorded, "WAV 24-bit 48 kHz");

    click(&mut h, "Edit profiles");
    type_beside(&mut h, "Taper (name or handle)", "Sam Okafor ");
    assert_eq!(h.state().profile_edit.taper.as_deref(), Some("Sam Okafor "), "kept as typed");
    type_beside(&mut h, "Folder tags (e.g. aud,schoeps)", "aud, schoeps");
    assert_eq!(h.state().profile_edit.folder_tags, ["aud", "schoeps"]);
    assert_eq!(h.state().profile_edit.tidied().taper.as_deref(), Some("Sam Okafor"), "tidied when saved");
}

/// However short the mixer dock is dragged, and however small the window,
/// a strip's parts never cover each other: M/S/Ø stay above the track's
/// name, the name stays inside its strip (shortened with "…"), and the
/// fader and meter are what gets shorter. Below the shortest a strip can
/// be, the dock scrolls instead.
#[test]
fn mixer_strips_never_overlap_when_squeezed() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show-4ch.wav");
    songs_wav(&f, 4, &[6, 6]);
    let mut h = app();
    open_in_editor(&mut h, &f);
    let names = ["Schoeps MK4 left", "Schoeps MK4 right", "Soundboard L", "Soundboard R"];
    let s = h.state_mut();
    s.process.labels = names.iter().map(|n| n.to_string()).collect();
    s.process.mixer_on = true;
    for (w, hgt) in [(1360.0, 900.0), (1024.0, 640.0), (760.0, 480.0)] {
        h.set_size(egui::vec2(w, hgt));
        for dock in [40.0, 150.0, 180.0, 200.0, 260.0, 520.0] {
            h.state_mut().layout.saved.sizes.insert(crate::panes::MIXER.name.into(), dock);
            h.run();
            let at = format!("window {w}x{hgt}, dock {dock}");
            for (i, name) in names.iter().enumerate() {
                let plate = h.get_by_label(&format!("{} {name}", i + 1)).rect();
                assert!(
                    plate.width() <= crate::mixer::STRIP_W,
                    "{at}: name {name} is wider than its strip ({plate:?})"
                );
                for b in ["Mute", "Solo", "Invert polarity"] {
                    // This strip's button (the lane headers have them too).
                    let btn = h
                        .query_all_by_label(b)
                        .map(|n| n.rect())
                        .find(|r| {
                            r.center().x > plate.left() && r.center().x < plate.right() && r.top() > plate.top() - 200.0
                        })
                        .unwrap_or_else(|| {
                            let all: Vec<_> = h.query_all_by_label(b).map(|n| n.rect()).collect();
                            panic!("{at}: no {b} on {name}'s strip {plate:?}: {all:?}")
                        });
                    assert!(btn.bottom() <= plate.top(), "{at}: {b} covers {name} ({btn:?} over {plate:?})");
                }
            }
            let master = h.get_by_label("MASTER").rect();
            let mono = h.get_by_label("Mono").rect();
            assert!(mono.bottom() < master.top(), "{at}: Mono covers MASTER");
            if w == 1360.0 {
                // With room for the dock at its smallest, the whole strip
                // shows, name and all, without scrolling.
                assert!(master.bottom() <= hgt, "{at}: the strips' foot is cut off ({master:?})");
            }
        }
    }
}

/// Pictures of every tab, and the Editor with its panes at their
/// smallest, in the smallest window, for checking by eye that nothing
/// covers anything: `cargo test -p taper-gui audit_small -- --ignored`,
/// then look in `target/audit/`.
#[test]
#[ignore]
fn audit_small() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show-4ch.wav");
    songs_wav(&f, 4, &[6, 6]);
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/audit");
    std::fs::create_dir_all(&out).unwrap();
    let mut h = app();
    open_in_editor(&mut h, &f);
    let s = h.state_mut();
    s.process.labels = ["Schoeps MK4 left", "Schoeps MK4 right", "Soundboard L", "Soundboard R"]
        .iter()
        .map(|n| n.to_string())
        .collect();
    s.process.mixer_on = true;
    s.layout.set_open(&crate::panes::PROCESSING, true);
    s.layout.set_open(&crate::panes::LOG, true);
    for (w, hgt) in [(760.0, 480.0), (1024.0, 640.0)] {
        h.set_size(egui::vec2(w, hgt));
        for (tag, size) in [("min", 0.0), ("max", 2000.0)] {
            let s = h.state_mut();
            for p in [
                &crate::panes::MIXER,
                &crate::panes::PROCESSING,
                &crate::panes::SPLITS,
                &crate::panes::LOG,
                &crate::panes::FILES_RECORDING,
            ] {
                s.layout.saved.sizes.insert(p.name.into(), size);
            }
            for label in ["1 Files", "2 Show info", "3 Editor", "4 Render", "5 Upload", "Tools"] {
                click(&mut h, label);
                h.run();
                let img = h.render().unwrap();
                img.save(out.join(format!("{}-{w}x{hgt}-{tag}.png", label.replace(' ', "_")))).unwrap();
            }
        }
    }
}

/// A show's info file and a made-up show photo for the case inserts.
fn inserts_show(dir: &Path) -> (PathBuf, PathBuf) {
    let info = dir.join("hp2024-08-17.txt");
    std::fs::write(
        &info,
        "The Hollow Pines\n2024-08-17\nThe Bottleneck\nLawrence, KS\n\n\
         Source: Schoeps CMC6/MK4 > Sound Devices MixPre-6 II\n\
         Lineage: MixPre-6 II (24/48 WAV) > TaperBench > FLAC\nTaper: Sam Rivers\n\n\
         Disc 1 [52:44]\nSet 1:\n01. Intro [1:12]\n02. Ridgeline > [7:45]\n03. Carry the Lantern [6:02]\n\
         04. Night Ferry [9:31]\n05. Copper Sky > [11:20]\n06. Ridgeline (reprise) [4:44]\n07. Old Mill Road [8:12]\n\n\
         Disc 2 [57:41]\nSet 2:\n01. Northbound [10:11]\n02. The Long Way Around > [14:20]\n03. Drums > [6:30]\n\
         04. Harvest Moon Jam [12:40]\nEncore:\n05. Smoke Signals [7:56]\n06. Goodnight, Lawrence [6:24]\n\n\
         Total time: 1:50:25\n",
    )
    .unwrap();
    // Stage lights over a dark room.
    let photo = dir.join("stage.png");
    let img = image::RgbImage::from_fn(900, 600, |x, y| {
        let (fx, fy) = (x as f32 / 900.0, y as f32 / 600.0);
        let beam = |cx: f32| (1.0 - ((fx - cx - (fy - 0.1) * 0.3).abs() * 6.0)).max(0.0) * (1.0 - fy);
        let glow = beam(0.25) + beam(0.55) + beam(0.8);
        let stage = if fy > 0.78 { 0.25 } else { 0.0 };
        let r = 20.0 + 200.0 * glow + 60.0 * stage;
        let g = 12.0 + 120.0 * beam(0.55) + 40.0 * stage;
        let b = 40.0 + 180.0 * (beam(0.25) + beam(0.8)) + 20.0 * stage;
        image::Rgb([r.min(255.0) as u8, g.min(255.0) as u8, b.min(255.0) as u8])
    });
    img.save(&photo).unwrap();
    (info, photo)
}

/// Print case inserts reads an info file, takes Show info's cover as
/// its front picture, and lays the inserts out for the preview.
#[test]
fn inserts_section_previews_a_show() {
    use crate::inserts::From;
    let dir = tempfile::tempdir().unwrap();
    let (info, photo) = inserts_show(dir.path());
    let mut h = app();
    // Tall enough to show the last Tools section open.
    h.set_size(egui::vec2(1360.0, 2000.0));
    h.state_mut().show.cover = Some(photo.clone());
    click(&mut h, "Tools");
    h.state_mut().open_section = Some("tools.inserts");
    h.run();
    h.state_mut().inserts.from = From::InfoFile(Some(info));
    h.run();
    let c = h.state().insert_content().unwrap();
    assert_eq!((c.artist.as_str(), c.tracks()), ("The Hollow Pines", 13));
    h.get_by_label("Save PDF…");
    assert_eq!(h.state().inserts.picture.as_deref(), Some(photo.as_path()));
    // Show info's setlist, before anything is split.
    let s = h.state_mut();
    s.inserts.from = From::ShowInfo;
    s.show.artist = "The Hollow Pines".into();
    s.show.setlist_text = "Set 1:\nIntro\nRidgeline >\nEncore:\nGoodnight".into();
    h.run();
    assert_eq!(h.state().insert_content().unwrap().tracks(), 3);
    // Every kind: three pages.
    h.state_mut().inserts.kinds = taper_core::inserts::Kind::ALL.to_vec();
    h.run();
    h.get_by_label("Page 3");
}

/// Makes the guide's picture of Print case inserts
/// (`docs/src/images/tools-inserts.png`) from a made-up show. Run by hand
/// on Linux, then look at it:
/// `cargo test -p taper-gui docs_inserts_picture -- --ignored`.
#[test]
#[ignore]
fn docs_inserts_picture() {
    use crate::inserts::From;
    let dir = std::env::temp_dir().join("shot");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (info, photo) = inserts_show(&dir);
    let mut h = app();
    h.set_size(egui::vec2(1280.0, 1480.0));
    h.state_mut().show.cover = Some(photo);
    click(&mut h, "Tools");
    h.state_mut().open_section = Some("tools.inserts");
    h.state_mut().inserts.from = From::InfoFile(Some(info));
    h.run();
    // Park the pointer where it highlights nothing.
    h.hover_at(egui::pos2(1275.0, 1475.0));
    h.run();
    let img = h.render().unwrap();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    img.save(images.join("tools-inserts.png")).unwrap();
}

/// Cmd+1 to Cmd+6 (Ctrl off a Mac) go to the tabs in order, and Tab moves
/// the keyboard focus onto a control, which the focus ring then marks.
#[test]
fn keys_go_to_tabs_and_tab_moves_the_focus() {
    let mut h = app();
    for (key, tab) in [
        (egui::Key::Num2, Tab::Show),
        (egui::Key::Num3, Tab::Editor),
        (egui::Key::Num4, Tab::Render),
        (egui::Key::Num5, Tab::Upload),
        (egui::Key::Num6, Tab::Tools),
        (egui::Key::Num1, Tab::Files),
    ] {
        h.key_press_modifiers(egui::Modifiers::COMMAND, key);
        h.run();
        assert!(h.state().tab == tab, "{key:?} didn't open its tab");
    }
    assert!(h.ctx.memory(|m| m.focused()).is_none());
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.ctx.memory(|m| m.focused()).is_some(), "Tab focused nothing");
}

/// Makes the guide's pictures of the Files tab (`files-tab.png`), the
/// Editor in the light theme (`editor-light.png`) and the keyboard focus
/// ring (`keyboard-focus.png`). Run by hand on Linux, then look at them:
/// `cargo test -p taper-gui docs_accessibility_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_accessibility_pictures() {
    let dir = tempfile::tempdir().unwrap();
    // A recorder's two parts of one set, as it names them.
    let parts: Vec<PathBuf> = (1..=2).map(|i| dir.path().join(format!("240504-201500_{i}.wav"))).collect();
    for (i, p) in parts.iter().enumerate() {
        cd_wav(p, 44100 * 210, i as u32 + 1);
    }
    let mut h = app();
    add_files(&mut h, &parts);
    h.state_mut().project_path = Some(dir.path().join("2024-05-04 Old Pine Ramblers.ttproj"));
    h.hover_at(egui::pos2(1350.0, 820.0));
    h.run();
    picture(&mut h, "files-tab.png", None);

    // The focus ring: Tab twice moves the focus onto the Show info tab.
    for _ in 0..2 {
        h.key_press(egui::Key::Tab);
        h.run();
    }
    picture(
        &mut h,
        "keyboard-focus.png",
        Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(680.0, 80.0))),
    );

    let mut h = app();
    h.state_mut().appearance.choice = crate::theme::Choice::Light;
    add_files(&mut h, std::slice::from_ref(&parts[0]));
    click(&mut h, "3 Editor");
    for _ in 0..200 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.hover_at(egui::pos2(1350.0, 820.0));
    h.run();
    picture(&mut h, "editor-light.png", None);
}

/// Cmd+, opens Settings; Cmd + and − change the text size by 10%, kept
/// between 100% and 200%, and Cmd 0 puts it back.
#[test]
fn settings_window_and_text_size_keys() {
    let mut h = app();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run();
    assert!(h.state().settings.open, "Cmd+, didn't open Settings");
    h.get_by_role_and_label(egui::accesskit::Role::Slider, "Text size");
    h.get_by_label("Reduce motion");
    h.get_by_label("Use this project's settings");
    snapshot(&mut h, "settings_window");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run();
    assert!(!h.state().settings.open, "Cmd+, didn't close Settings");
    click(&mut h, "Settings");
    assert!(h.state().settings.open, "the Settings button didn't open it");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().settings.open, "Escape didn't close Settings");

    let scale = |h: &Harness<'static, App>| h.state().settings.saved.text_scale;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
    h.run();
    assert!((scale(&h) - 1.1).abs() < 1e-4, "Cmd+ made it {}", scale(&h));
    assert!((h.ctx.zoom_factor() - 1.1).abs() < 1e-4);
    for _ in 0..15 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
        h.run();
    }
    assert!((scale(&h) - 2.0).abs() < 1e-4, "stopped at {}", scale(&h));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Minus);
    h.run();
    assert!((scale(&h) - 1.9).abs() < 1e-4);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num0);
    h.run();
    assert!((scale(&h) - 1.0).abs() < 1e-4);
    for _ in 0..3 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Minus);
        h.run();
    }
    assert!((scale(&h) - 1.0).abs() < 1e-4, "went below 100%");
}

/// "Use this project's settings" keeps the Render tab's choices for new
/// projects, and a new App starts from them; TaperBench's own puts the
/// defaults back.
#[test]
fn new_projects_start_from_the_saved_settings() {
    let mut h = app();
    h.state_mut().render.flac_level = 3;
    h.state_mut().arrange = taper_core::project::Arrange::Separate;
    h.state_mut().settings.open = true;
    h.run();
    click(&mut h, "Use this project's settings");
    let saved = h.state().settings.saved.new_project.clone();
    assert_eq!(saved.render.flac_level, 3);
    assert_eq!(saved.arrange, taper_core::project::Arrange::Separate);

    let mut fresh = app();
    fresh.state_mut().start_new_project(saved);
    assert_eq!(fresh.state().render.flac_level, 3);
    assert_eq!(fresh.state().arrange, taper_core::project::Arrange::Separate);

    click(&mut h, "TaperBench's own");
    assert!(h.state().settings.saved.new_project == crate::settings::NewProject::default());
}

/// The Settings window for the guide's Settings page:
/// `cargo test -p taper-gui docs_settings_picture -- --ignored`.
#[test]
#[ignore]
fn docs_settings_picture() {
    let mut h = app();
    h.state_mut().settings.open = true;
    for _ in 0..30 {
        h.step();
    }
    h.run();
    h.hover_at(egui::pos2(1340.0, 820.0));
    h.run();
    // The window and its shadow.
    let r = h.state().settings.rect.expect("the Settings window").expand(8.0);
    let img = h.render().unwrap();
    let ppp = img.width() as f32 / 1360.0;
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    image::imageops::crop_imm(
        &img,
        (r.left() * ppp) as u32,
        (r.top() * ppp) as u32,
        (r.width() * ppp) as u32,
        (r.height() * ppp) as u32,
    )
    .to_image()
    .save(images.join("settings-window.png"))
    .unwrap();
}

/// Turning on Check for updates automatically is saved; a newer release
/// found shows the line under the tabs, and Skip this version is kept.
#[test]
fn update_check_setting_and_notice() {
    let mut h = app();
    assert!(!h.state().settings.saved.check_updates, "off until turned on");
    h.state_mut().updates.notice =
        Some(taper_core::updates::Release { version: "9.9.9".into(), url: "https://example.com".into() });
    h.run();
    h.get_by_label("Not now");
    click(&mut h, "Skip this version");
    assert_eq!(h.state().settings.saved.skip_version, "9.9.9");
    assert!(h.state().updates.notice.is_none());
}

/// The line under the tabs when a newer TaperBench is out, for the guide's
/// Settings page: `cargo test -p taper-gui docs_update_notice_picture -- --ignored`.
#[test]
#[ignore]
fn docs_update_notice_picture() {
    let mut h = app();
    h.state_mut().updates.notice = Some(taper_core::updates::Release {
        version: "0.2.0".into(),
        url: "https://github.com/mblindsey/taperbench/releases".into(),
    });
    h.run();
    h.hover_at(egui::pos2(1340.0, 820.0));
    h.run();
    let bottom = h.get_by_label("Not now").rect().bottom() + 8.0;
    picture_rows(&mut h, "update-notice.png", 0.0, bottom);
}

/// Saves the whole window, or the part from `top` to `bottom` (the full
/// width), as a guide picture.
fn picture_rows(h: &mut Harness<'static, App>, name: &str, top: f32, bottom: f32) {
    let img = h.render().unwrap();
    let ppp = img.width() as f32 / h.ctx.content_rect().width();
    let (y, hgt) = ((top.max(0.0) * ppp) as u32, ((bottom - top.max(0.0)) * ppp) as u32);
    let hgt = hgt.min(img.height() - y);
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images");
    image::imageops::crop_imm(&img, 0, y, img.width(), hgt).to_image().save(images.join(name)).unwrap();
}

/// The status bar with Next: Show info, and the Upload tab's Send to, for
/// the guide: `cargo test -p taper-gui docs_workflow_pictures -- --ignored`.
#[test]
#[ignore]
fn docs_workflow_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("gd1977-05-08d1t01.wav");
    cd_wav(&f, 44100 * 5, 4);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    h.hover_at(egui::pos2(700.0, 500.0));
    h.run();
    let bar = h.get_by_role_and_label(egui::accesskit::Role::Button, "Next: Show info").rect();
    picture_rows(&mut h, "next-step.png", bar.top() - 10.0, 900.0);

    // Upload, with a rendered show folder chosen.
    let show = dir.path().join("gd1977-05-08.flac16");
    std::fs::create_dir_all(&show).unwrap();
    std::fs::write(show.join("gd1977-05-08.txt"), "Grateful Dead\n1977-05-08\n").unwrap();
    h.state_mut().upload.folder = Some(show);
    click(&mut h, "5 Upload");
    h.hover_at(egui::pos2(1350.0, 600.0));
    h.run();
    let from = h.get_by_label("Show photos").rect().top() - 8.0;
    let to = h.get_by_label("archive.org: Live Music Archive or Taper's Section").rect().bottom() + 8.0;
    picture_rows(&mut h, "upload-send-to.png", from, to);
}

/// Pictures that were once made by hand, made here so they follow the
/// app's look: Photos and From the recorder on Show info, and Tools ›
/// Right-click menus, Burn a CD and Import from disc.
/// `cargo test -p taper-gui docs_tools_and_show_pictures -- --ignored --test-threads=1`.
#[test]
#[ignore]
fn docs_tools_and_show_pictures() {
    use taper_core::bwf::{Bext, Marker, RecorderMeta};
    let dir = tempfile::tempdir().unwrap();
    let mut h = app();
    made_up_show(&mut h, dir.path());
    // A poster for the show as the cover, and two more made-up photos.
    let picture = |name: &str, w: u32, h: u32, tint: [u32; 3]| {
        let path = dir.path().join(name);
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([
                (tint[0] + x * 100 / w) as u8,
                (tint[1] + y * 100 / h) as u8,
                (tint[2] + (x + y) * 60 / (w + h)) as u8,
            ])
        });
        img.save(&path).unwrap();
        path
    };
    let poster = picture("poster.jpg", 600, 600, [40, 20, 90]);
    let stage = picture("IMG_2041.jpg", 800, 600, [20, 70, 120]);
    let ticket = picture("ticket.png", 600, 300, [150, 110, 40]);
    h.state_mut().show.cover = Some(poster);
    h.state_mut().show.photos = vec![stage, ticket];
    // The app installs these when it starts (main.rs); the harness doesn't.
    egui_extras::install_image_loaders(&h.ctx);
    // What a Zoom F6 writes into its takes.
    let rate = 48000;
    h.state_mut().show.recorder = Some(RecorderMeta {
        sample_rate: rate,
        bext: Some(Bext {
            description: "zSPEED=29.970DF\nzTAKE=007\nzNOTE=AKG 480 ORTF FOB".into(),
            originator: "ZOOM F6".into(),
            originator_reference: "F6-250714-007".into(),
            origination_date: "2025-07-14".into(),
            origination_time: "20:14:03".into(),
            time_reference: 3_496_464_000,
            coding_history: "A=PCM,F=48000,W=24,M=stereo,T=ZOOM F6".into(),
            ..Default::default()
        }),
        ixml: Some(
            "<BWFXML><PROJECT>Red Rocks</PROJECT><SCENE>Set 1</SCENE><TAKE>7</TAKE><TAPE>250714</TAPE>\
             <NOTE>AKG 480 ORTF FOB</NOTE><SPEED><TIMECODE_RATE>30000/1001</TIMECODE_RATE>\
             <TIMECODE_FLAG>DF</TIMECODE_FLAG></SPEED><TRACK_LIST><TRACK><CHANNEL_INDEX>1</CHANNEL_INDEX>\
             <NAME>ORTF L</NAME></TRACK><TRACK><CHANNEL_INDEX>2</CHANNEL_INDEX><NAME>ORTF R</NAME></TRACK>\
             </TRACK_LIST></BWFXML>"
                .into(),
        ),
        markers: vec![
            Marker { frame: 8 * rate as u64, length: 0, label: "Mark01".into(), note: String::new() },
            Marker { frame: 19 * rate as u64, length: 0, label: "Mark02".into(), note: String::new() },
        ],
        other: Vec::new(),
    });
    click(&mut h, "2 Show info");
    h.hover_at(egui::pos2(1350.0, 3190.0));
    // The poster is read in the background.
    for _ in 0..60 {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    h.run();
    let top = |h: &Harness<'static, App>, label: &str| {
        h.query_all_by_label(label).map(|n| n.rect().top()).fold(f32::MAX, f32::min)
    };
    let art = top(&h, "Photos") - 8.0;
    let rec = top(&h, "From the recorder") - 8.0;
    picture_rows(&mut h, "show-info-album-art.png", art, rec - 2.0);
    let end = h.get_by_label("Add to notes").rect().bottom() + 10.0;
    picture_rows(&mut h, "show-info-recorder.png", rec, end);

    // Tools › Right-click menus.
    let mut h = app();
    click(&mut h, "Tools");
    click(&mut h, "Right-click menus");
    h.hover_at(egui::pos2(1350.0, 820.0));
    h.run();
    let end = h.query_all_by_label("Rip a CD").map(|n| n.rect().top()).fold(f32::MAX, f32::min) - 4.0;
    picture_rows(&mut h, "tools-right-click-menus.png", 0.0, end);

    // Tools › Burn a CD: five tracks on the demo burner, burned and checked.
    let files: Vec<PathBuf> = (1..=5).map(|i| dir.path().join(format!("teb1987-11-20t0{i}.wav"))).collect();
    for (i, f) in files.iter().enumerate() {
        cd_wav(f, 588 * 75 * (4 + i), i as u32 + 1);
    }
    let disc = dir.path().join("disc");
    let mut h = app();
    // SAFETY: this test is run on its own, by hand (after app()).
    unsafe { std::env::set_var(taper_core::burn::DEMO_ENV, &disc) };
    add_files(&mut h, &files);
    h.state_mut().burn.burners =
        Some(vec![taper_core::burn::BurnerInfo { path: "demo-burner:".into(), name: "TaperBench demo burner".into() }]);
    click(&mut h, "Tools");
    click(&mut h, "Burn a CD");
    click(&mut h, "The Files tab's files");
    press(&mut h, "Burn");
    finish_job(&mut h);
    h.hover_at(egui::pos2(1350.0, 600.0));
    h.run();
    picture_rows(&mut h, "tools-burn-cd.png", 0.0, 900.0);

    // Tools › Import from disc: a disc of two shows, each with its
    // checksum file, read. At a made-up mount point, as a disc would be.
    let src = std::env::temp_dir().join("taperbench-docs").join("SHOWS_2001");
    let _ = std::fs::remove_dir_all(&src);
    for show in ["gd1977-05-08.shnf", "gd1977-05-09.shnf"] {
        let d = src.join(show);
        std::fs::create_dir_all(&d).unwrap();
        let files: Vec<PathBuf> = (1..=3).map(|t| d.join(format!("{}d1t0{t}.wav", &show[..12]))).collect();
        for (t, f) in files.iter().enumerate() {
            cd_wav(f, 588 * 75 * 2, t as u32 + 1);
        }
        let kind = taper_core::checksum::ChecksumKind::Md5;
        taper_core::checksum::create(kind, &files, &d.join(format!("{}.md5", &show[..12])), |_| {}).unwrap();
    }
    let mut h = app();
    h.state_mut().store.import_dest = Some(PathBuf::from("/home/taper/Music"));
    click(&mut h, "Tools");
    click(&mut h, "Import from disc (CD-R, DVD, BD-R of files)");
    h.state_mut().import_from(src.clone());
    h.run();
    finish_job(&mut h);
    h.hover_at(egui::pos2(1350.0, 600.0));
    h.run();
    picture_rows(&mut h, "tools-import-disc.png", 0.0, 900.0);
    let _ = std::fs::remove_dir_all(src.parent().unwrap());
}

/// The tabs are numbered steps, the one you're on in bold, and each
/// step's main button at the bottom right goes to the next one; Render
/// and Upload's are greyed until they can run. Text is 14 px and buttons
/// at least 24 px tall.
#[test]
fn numbered_steps_and_their_main_buttons() {
    use egui::accesskit::Role;
    let mut h = app();
    for label in ["1 Files", "2 Show info", "3 Editor", "4 Render", "5 Upload", "Tools"] {
        h.get_by_label(label);
    }
    assert_eq!(h.ctx.global_style().text_styles[&egui::TextStyle::Body].size, crate::typography::BODY);
    for (button, then) in [("Next: Show info", Tab::Show), ("Next: Editor", Tab::Editor), ("Next: Render", Tab::Render)]
    {
        let r = h.get_by_role_and_label(Role::Button, button);
        assert!(r.rect().height() >= crate::typography::TARGET, "{button} is {:?}", r.rect());
        assert!(r.rect().right() > 1300.0, "{button} isn't at the right: {:?}", r.rect());
        press(&mut h, button);
        assert!(h.state().tab == then, "{button} didn't go on");
    }
    // Nothing to render yet, so Render waits.
    assert!(h.get_by_role_and_label(Role::Button, "Render").accesskit_node().is_disabled());
    assert!(h.query_all_by_label_contains("Nothing to render yet").next().is_some());
    // Upload: archive.org's section first; Send to shows another's.
    click(&mut h, "5 Upload");
    assert!(h.get_by_role_and_label(Role::Button, "Upload").accesskit_node().is_disabled());
    let dir = tempfile::tempdir().unwrap();
    h.state_mut().upload.folder = Some(dir.path().to_path_buf());
    h.run();
    h.get_by_label("archive.org: Live Music Archive or Taper's Section");
    click(&mut h, "A .torrent");
    assert!(h.query_by_label("archive.org: Live Music Archive or Taper's Section").is_none());
    h.get_by_label("Makes a .torrent of the show folder, next to it.");
    assert!(
        !h.get_by_role_and_label(Role::Button, "Upload").accesskit_node().is_disabled(),
        "a torrent needs only the folder"
    );
    // Tools isn't a step: no main button.
    click(&mut h, "Tools");
    assert!(h.query_all_by_label_contains("Next:").next().is_none());
}

/// Render first checks the show: what it finds goes to the log as
/// WARNING: and TIP: lines, and a pop-up asks before rendering. A
/// one-click fix moves the splits to CD sector boundaries; Go back renders
/// nothing; Don't show this again turns the pop-up off for next time.
#[test]
fn render_checks_the_show_first() {
    use egui::accesskit::Role;
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 4, 9);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "3 Editor");
    run_until(&mut h, "the recording to open", |a| a.editor.source_format().is_some());
    {
        let s = h.state_mut();
        s.editor.snap = false;
        s.editor.marks = [0u64, 44100 + 100]
            .iter()
            .map(|&frame| taper_core::project::Mark { frame, ..Default::default() })
            .collect();
        s.show.artist = "The Band".into();
        s.show.date = "2024-05-04".into();
        s.render.out_dir = Some(dir.path().join("out"));
    }
    click(&mut h, "4 Render");
    run_until(&mut h, "the clipping check", |a| a.editor.clip_summary().is_some());
    let found = h.state().pre_render_check();
    let lines: Vec<String> = found.iter().map(|f| f.line()).collect();
    assert!(lines.iter().any(|l| l.starts_with("WARNING: The show has no venue")), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("WARNING: 1 split is not on a CD sector boundary")), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("WARNING: The folder name \"out\"")), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("TIP: The show has no photos")), "{lines:?}");
    assert!(found.windows(2).all(|w| w[0].severity <= w[1].severity), "not in order of severity");

    press(&mut h, "Render");
    assert!(h.state().precheck.findings.is_some(), "no pop-up");
    assert!(h.state().log.iter().any(|l| l.starts_with("WARNING: ")));
    h.get_by_label_contains("The pre-render check found 3 warnings and 1 tip");
    press(&mut h, "Snap splits to CD frames");
    assert_eq!(h.state().editor.marks[1].frame, 44100, "the split didn't move to the sector boundary");
    assert!(h.state().pre_render_check().iter().all(|f| !f.text.contains("sector")));
    press(&mut h, "Go back");
    assert!(h.state().precheck.findings.is_none() && h.state().job.is_none(), "Go back rendered");

    // Again, turning the pop-up off and rendering anyway.
    press(&mut h, "Render");
    click(&mut h, "Don't show this again");
    press(&mut h, "Render anyway");
    assert!(!h.state().settings.saved.render_popup);
    finish_job(&mut h);
    assert!(dir.path().join("out").is_dir(), "Render anyway didn't render");
    // With the pop-up off, the findings still go to the log.
    h.state_mut().log.clear();
    h.state_mut().render.overwrite = true;
    h.run();
    press(&mut h, "Render");
    assert!(h.state().precheck.findings.is_none(), "the pop-up is off");
    assert!(h.state().log.iter().any(|l| l.starts_with("TIP: ")));
    finish_job(&mut h);
    let _ = h.get_by_role_and_label(Role::Button, "Render");
}

/// The pre-render check's window, for the guide:
/// `cargo test -p taper-gui docs_pre_render_check_picture -- --ignored`.
#[test]
#[ignore]
fn docs_pre_render_check_picture() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    cd_wav(&f, 44100 * 4, 9);
    let mut h = app();
    add_files(&mut h, std::slice::from_ref(&f));
    click(&mut h, "3 Editor");
    run_until(&mut h, "the recording to open", |a| a.editor.source_format().is_some());
    {
        let s = h.state_mut();
        s.editor.snap = false;
        s.editor.marks = [0u64, 44100 + 100]
            .iter()
            .map(|&frame| taper_core::project::Mark { frame, ..Default::default() })
            .collect();
        s.show.artist = "The Band".into();
        s.show.date = "2024-05-04".into();
        s.render.out_dir = Some(PathBuf::from("/home/taper/Music/Shows/out"));
    }
    click(&mut h, "4 Render");
    run_until(&mut h, "the clipping check", |a| a.editor.clip_summary().is_some());
    press(&mut h, "Render");
    h.hover_at(egui::pos2(1100.0, 700.0));
    h.run();
    h.render()
        .unwrap()
        .save(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/images/pre-render-check.png"))
        .unwrap();
}

// ------------------------------------------------------------ demo videos

/// Where [`video_overview_frames`] saves its frames, and what it saves.
struct VideoShots {
    dir: PathBuf,
    /// One line per shot: `name x y` (where the pointer rests, in the
    /// picture's pixels), `name x y drawn` when the picture already shows
    /// the pointer there, or `name - -` for no pointer.
    list: String,
}

/// The demo videos' window: 1600 × 900 points at 1.2 pixels a point, so
/// each frame is exactly 1920 × 1080.
fn video_app() -> Harness<'static, App> {
    isolate_settings();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_pixels_per_point(1.2)
        .with_max_steps(16)
        .build_eframe(|_cc| App::new());
    h.state_mut().settings.path = None;
    h.run();
    h
}

impl VideoShots {
    /// Points at the widget with this label (hovering it, so it lights up
    /// as under a real pointer), then saves the window as `name`. Where
    /// several have the label (a tab and its page's heading), the topmost.
    fn at(&mut self, h: &mut Harness<'static, App>, name: &str, label: &str) {
        let p = h
            .query_all_by_label(label)
            .map(|n| n.rect())
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("no widget labelled {label}"))
            .center();
        self.at_point(h, name, Some(p));
    }

    /// The same, for the first widget whose label starts with `label`.
    fn at_start(&mut self, h: &mut Harness<'static, App>, name: &str, label: &str) {
        let node = h
            .query_all_by_label_contains(label)
            .find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(label)))
            .unwrap_or_else(|| panic!("no widget labelled {label}…"));
        let p = egui::pos2(node.rect().left() + 12.0, node.rect().center().y);
        self.at_point(h, name, Some(p));
    }

    /// Saves the window as `name`, with the pointer to be drawn at `p`
    /// later, by `make_video.py`, so it can glide there. The window is
    /// saved with no pointer in it: nothing lit up, no tooltip.
    fn at_point(&mut self, h: &mut Harness<'static, App>, name: &str, p: Option<egui::Pos2>) {
        h.event(egui::Event::PointerGone);
        h.run();
        self.save(h, name, p, false);
    }

    /// Hovers `p` until its tooltip shows, then saves the window as `name`.
    fn hover(&mut self, h: &mut Harness<'static, App>, name: &str, p: egui::Pos2) {
        h.hover_at(p);
        h.run();
        // Tooltips wait for the pointer to rest.
        std::thread::sleep(Duration::from_millis(800));
        h.hover_at(p);
        h.run();
        // The window is saved with the app's own pointer in it.
        self.save(h, name, Some(p), true);
    }

    fn save(&mut self, h: &mut Harness<'static, App>, name: &str, p: Option<egui::Pos2>, drawn: bool) {
        let img = h.render().unwrap();
        img.save(self.dir.join(format!("{name}.png"))).unwrap();
        let ppp = 1.2;
        match p {
            Some(p) => {
                self.list += &format!(
                    "{name} {} {}{}\n",
                    (p.x * ppp).round(),
                    (p.y * ppp).round(),
                    if drawn { " drawn" } else { "" }
                )
            }
            None => self.list += &format!("{name} - -\n"),
        }
    }
}

/// A sparse 24-bit / 48 kHz stereo WAV of `data` bytes of silence, as a
/// recorder's part file: takes no disk space, however big it says it is.
fn part_wav(path: &Path, data: u64) {
    use std::io::Write;
    let data = data / 6 * 6;
    let mut f = std::fs::File::create(path).unwrap();
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&2u16.to_le_bytes()); // stereo
    h.extend_from_slice(&48000u32.to_le_bytes());
    h.extend_from_slice(&(48000u32 * 6).to_le_bytes());
    h.extend_from_slice(&6u16.to_le_bytes());
    h.extend_from_slice(&24u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(data as u32).to_le_bytes());
    f.write_all(&h).unwrap();
    f.set_len(44 + data).unwrap();
}

/// The demo show's details: made up, as every video's are.
fn cedar_hollow(s: &mut App) {
    let show = &mut s.show;
    show.artist = "The Cedar Hollow Band".into();
    show.date = "2026-06-14".into();
    show.venue = "Grange Hall".into();
    show.city = "Millbrook, VT".into();
    show.source = "Schoeps MK4 > Sound Devices MixPre-6 II".into();
    show.lineage = "SD card > TaperBench > FLAC".into();
    show.taper = "Sam Okafor".into();
    show.setlist_text = "Set 1:\nLantern Road\nCopper Kettle\nNight Ferry\nEncore:\nLast Bus Home".into();
    show.notes = "Rain on the roof during Night Ferry.".into();
}

/// Saves the frames of the overview demo video (`docs/video/overview.toml`)
/// from the real app and a generated, made-up show, into
/// `$TAPERBENCH_VIDEO_OUT`, with `shots.txt` saying where the pointer is in
/// each. `docs/video/make_video.py` runs this, then adds the narration.
/// By hand: `TAPERBENCH_VIDEO_OUT=/tmp/frames cargo test -p taper-gui
/// video_overview_frames -- --ignored`.
#[test]
#[ignore]
fn video_overview_frames() {
    let out = PathBuf::from(std::env::var("TAPERBENCH_VIDEO_OUT").expect("set TAPERBENCH_VIDEO_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let mut v = VideoShots { dir: out.clone(), list: String::new() };
    let dir = tempfile::tempdir().unwrap();

    // Files: a recorder's two parts, the first stopped just under 2 GiB.
    let card = dir.path().join("SD card");
    std::fs::create_dir_all(&card).unwrap();
    let parts = [card.join("260614_203112.WAV"), card.join("260614_203112_2.WAV")];
    part_wav(&parts[0], (2u64 << 30) - 3_000_000);
    part_wav(&parts[1], 288_000 * 60 * 23);
    let mut h = video_app();
    v.at_point(&mut h, "start", None);
    add_files(&mut h, &parts);
    v.at(&mut h, "files", "260614_203112.WAV");
    v.at_start(&mut h, "files-join", "Join only the files");

    // Show info, Editor, Render and Upload: a short recording of four
    // songs, split and titled.
    let songs = [44, 38, 41, 33];
    let f = dir.path().join("260614_cedar-hollow.wav");
    songs_wav(&f, 2, &songs);
    let mut h = video_app();
    open_in_editor(&mut h, &f);
    let s = h.state_mut();
    s.editor.marks = marks(&songs, &["Lantern Road", "Copper Kettle", "Night Ferry", "Last Bus Home"]);
    s.editor.marks[3].set = "Encore".into();
    cedar_hollow(s);
    s.render.save_in = Some(PathBuf::from("/Users/sam/Music/Shows"));
    s.upload.keys_loaded = true;
    h.run();
    click(&mut h, "2 Show info");
    v.at(&mut h, "showinfo", "2 Show info");
    click(&mut h, "3 Editor");
    v.at(&mut h, "editor", "3 Editor");
    v.at_start(&mut h, "editor-splits", "Add split");
    click(&mut h, "4 Render");
    v.at(&mut h, "render", "4 Render");
    // A rendered show folder to share.
    // (A short path, as it shows on screen.)
    let shows = std::env::temp_dir().join("Shows");
    let _ = std::fs::remove_dir_all(&shows);
    let folder = shows.join("chb2026-06-14.aud.okafor.flac16");
    std::fs::create_dir_all(&folder).unwrap();
    for (i, title) in ["Lantern Road", "Copper Kettle"].iter().enumerate() {
        let data = vec![(i as u8).wrapping_mul(37); 44100 * 4 * 2];
        let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
        let name = folder.join(format!("chb2026-06-14t0{}.flac", i + 1));
        ops::write_audio(&name, &spec, taper_core::PcmFormat::CD, None, |w| w.write(&data)).unwrap();
        let tags = taper_core::tags::TagSet {
            title: Some((*title).into()),
            artist: Some("The Cedar Hollow Band".into()),
            album: Some("2026-06-14 Grange Hall, Millbrook, VT".into()),
            date: Some("2026-06-14".into()),
            track: Some(i as u32 + 1),
            ..Default::default()
        };
        taper_core::tags::write(&name, &tags, taper_core::tags::WriteMode::Merge).unwrap();
    }
    std::fs::write(folder.join("chb2026-06-14.txt"), "The Cedar Hollow Band\n2026-06-14\nGrange Hall\n").unwrap();
    h.state_mut().upload.folder = Some(folder);
    click(&mut h, "5 Upload");
    v.at(&mut h, "upload", "5 Upload");

    // Tools › Convert, with the new formats: a Wave64 file, then an MP3,
    // which can't become FLAC.
    let w64 = dir.path().join("260614_cedar-hollow.w64");
    let mp3 = dir.path().join("lantern-road.mp3");
    let one_song = dir.path().join("one.wav");
    songs_wav(&one_song, 2, &[20]);
    let pcm = read_pcm(&one_song);
    let fmt = taper_core::PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
    for (path, format) in [(&w64, OutputFormat::W64), (&mp3, OutputFormat::Mp3)] {
        let spec = OutputSpec { format, ..Default::default() };
        ops::write_audio(path, &spec, fmt, None, |w| w.write(&pcm)).unwrap();
    }
    let mut h = video_app();
    add_files(&mut h, std::slice::from_ref(&w64));
    click(&mut h, "Tools");
    h.state_mut().open_section = Some("tools.convert");
    h.run();
    v.at(&mut h, "tools", "Tools");
    v.at(&mut h, "convert", "Output format");
    add_files(&mut h, std::slice::from_ref(&mp3));
    click(&mut h, "1 Files");
    v.at(&mut h, "files-mp3", "lantern-road.mp3");
    h.state_mut().convert.format = OutputFormat::Opus;
    click(&mut h, "Tools");
    // Open the format list: the box to the right of its label (both are
    // named "Output format").
    let pos = h
        .query_all_by_label("Output format")
        .map(|n| n.rect())
        .max_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap()
        .center();
    h.hover_at(pos);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let flac = h
        .query_all_by_label("FLAC")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("FLAC in the format list")
        .rect()
        .center();
    v.hover(&mut h, "convert-flac-why", flac);

    std::fs::write(out.join("shots.txt"), v.list).unwrap();
}

/// The Editor's drawn controls can be read and used without a mouse: the
/// waveform reads as the playhead and takes the Editor's keys once Tab
/// reaches it; faders and pan knobs read their value and move with the
/// arrow keys; meters read their peaks; each strip is a group named after
/// its track; and new log lines are read out from the status line.
#[test]
fn screen_readers_can_read_and_move_the_editor() {
    use egui::accesskit::Role;
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("show.wav");
    songs_wav(&f, 2, &[6, 6]);
    let mut h = app();
    open_in_editor(&mut h, &f);
    h.state_mut().process.labels = vec!["Stage".into()];
    h.run();

    let wave = h.get_by_role_and_label(Role::Slider, "Waveform");
    assert_eq!(wave.value().as_deref(), Some("playhead at 0:00.00 of 0:12.00, in track 01 of 1"));
    wave.focus();
    h.run();
    // The Editor's keys work with the focus on the waveform: one CD frame on.
    h.key_press(egui::Key::ArrowRight);
    h.run();
    let at = h.state().editor.playhead();
    assert!(at > 0, "the arrow key moved the playhead");
    assert!(h.get_by_label("Waveform").value().unwrap().starts_with("playhead at 0:00.01"));

    // A fader: arrows move it a dB at a time, and don't move the playhead.
    let fader = h.get_by_role_and_label(Role::Slider, "Fader");
    assert_eq!(fader.value().as_deref(), Some("+0.0 dB"));
    fader.focus();
    h.run();
    h.key_press(egui::Key::ArrowUp);
    h.key_press(egui::Key::ArrowUp);
    h.run();
    assert_eq!(h.state().process.tracks[0].gain_db, 2.0);
    assert_eq!(h.get_by_label("Fader").value().as_deref(), Some("+2.0 dB"));
    assert_eq!(h.state().editor.playhead(), at);
    h.key_press(egui::Key::Home);
    h.run();
    assert_eq!(h.state().process.tracks[0].gain_db, 0.0);

    // A stereo track's knob is its balance, in steps of 5%.
    let knobs: Vec<_> = h.query_all_by_label("Balance").collect();
    assert_eq!(knobs.len(), 2, "the lane header's and the strip's");
    knobs[1].focus();
    h.run();
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().process.tracks[0].pan, Some(-0.05));
    assert_eq!(h.query_all_by_label("Balance").nth(1).unwrap().value().as_deref(), Some("left 5"));

    // Meters, and the strips as groups named after their tracks.
    assert_eq!(h.get_by_role_and_label(Role::Meter, "Level").value().as_deref(), Some("silent"));
    assert_eq!(
        h.get_by_role_and_label(Role::Meter, "Master level").value().as_deref(),
        Some("highest peak left silent, right silent, no clips")
    );
    h.get_by_role_and_label(Role::Group, "Strip 1+2 Stage");
    h.get_by_role_and_label(Role::Group, "Track 1+2 Stage");
    h.get_by_role_and_label(Role::Group, "Master strip");

    // The split list names each row's controls by its track.
    h.get_by_label("Track 01, starts at 0:00.00, 0:12.00 long");
    h.get_by_label("Track 01 name");

    // New log lines are read out.
    h.state_mut().log.push("FAILED  01.flac: disk full".into());
    h.run();
    h.get_by_role_and_label(Role::Status, "FAILED  01.flac: disk full");
}
