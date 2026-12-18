//! The demo videos' pictures: the real app, driven headlessly through a
//! script in `docs/video/scripts/`, on generated, made-up shows.
//!
//! `docs/video/make_video.py` runs [`video_frames`] once per script, with
//! `TAPERBENCH_VIDEO_SCRIPT` naming the script and `TAPERBENCH_VIDEO_OUT`
//! the folder for its frames. The script's `capture` list is a series of
//! steps, each a table whose first key says what it does:
//!
//! | Step | What it does |
//! | --- | --- |
//! | `app = {}` | A fresh app window, 1600 × 900 points at 1.2 pixels a point (1920 × 1080); `theme = "light"` or another [`crate::theme::Choice`] name |
//! | `fixture = "name"` | Makes a generated file set and adds it to the Files tab (see [`fixture`]) |
//! | `preset = "name"` | Sets up state that would take many clicks (see [`preset`]) |
//! | `click = "label"` | Clicks the topmost widget with that label (`dx = -14`: that far from its left edge, such as a header's arrow) |
//! | `press = "label"` | Clicks the button with that label |
//! | `click_at = [x, y]` | Clicks that point, in points (on the waveform, say) |
//! | `open = "label"` | Clicks the box named after the label to its left (a list or text box), not the label |
//! | `section = "tools.convert"` | Opens a Tools section by its help id, closing the others |
//! | `type = "text", beside = "label"` | Types into the text box beside that label (`below = true`: the box under it), or `into = "label"`: the box with that label |
//! | `key = "S"` | Presses a key (`ctrl = true` for Cmd/Ctrl) |
//! | `size = [w, h]` | Resizes the window, in points |
//! | `scroll = "label"` | Scrolls until that widget shows |
//! | `wait = true` | Waits for a running job to finish |
//! | `settle = true` | Waits for the Editor's background work (the waveform, Find gaps) |
//! | `shot = "name"` | Saves the window as `name.png`; `at = "label"` says where the pointer rests (or `at_button` for the button with that label, `at_start` for the first label starting so, `at_point = [x, y]`, or `at = "@"` where the last shot's was); `hover = true` keeps the app's own pointer and tooltip in the picture |
//!
//! Each shot's pointer goes in `shots.txt`: `name x y` in the picture's
//! pixels, `name x y drawn` when the picture already shows the pointer, or
//! `name - -` for none.

use super::*;

/// Every file under `dir`.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// A number in a script, written with or without a decimal point.
fn number(v: &toml::Value) -> f32 {
    v.as_float().or(v.as_integer().map(|i| i as f64)).expect("a number") as f32
}

/// Points to pixels.
const PPP: f32 = 1.2;

/// The step names [`Run::step`] knows (the table above).
const STEPS: &[&str] = &[
    "app", "fixture", "preset", "click", "click_at", "open", "press", "section", "type", "key", "size", "scroll",
    "wait", "settle", "shot",
];
/// The themes `app = { theme = … }` takes ([`video_app`]).
const THEMES: &[&str] = &["light", "dark", "silver-deck", "studio-console"];
/// The file sets [`fixture`] makes.
const FIXTURES: &[&str] = &[
    "parts",
    "show",
    "w64",
    "mp3",
    "old-trade",
    "numbered",
    "polywav",
    "shn",
    "dsf",
    "matrix",
    "lean",
    "clipped",
    "download",
    "sbe",
    "untagged",
    "messy",
    "dat-transfer",
    "two-discs",
];
/// The set-ups [`preset`] offers.
const PRESETS: &[&str] = &[
    "cedar-hollow",
    "editor-show",
    "trims",
    "render-folder",
    "upload-folder",
    "render-format",
    "pane",
    "profile",
    "photos",
    "recorder",
    "long-show",
    "setlist",
    "untitled",
    "open-project",
    "copy-dest",
    "iso-folder",
    "tick",
    "tags-cover",
    "info-folder",
    "disc-folder",
    "demo-drive",
    "demo-burner",
    "fix-folder",
    "fixed-files",
    "format",
    "open-format-list",
];

/// The folder the capture writes its generated files in, under the
/// system's temporary folder: `taperbench-video/<name>`. Only folders
/// under `taperbench-video` are ever cleared, never another program's
/// `Music` or `Shows`. The path shows on screen, so it's short and fixed.
fn video_scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join("taperbench-video").join(name)
}

struct Run {
    out: PathBuf,
    /// Where the last shot's pointer rested, in points.
    last: Option<egui::Pos2>,
    shots: String,
    /// Where the generated files go: a short path, as it shows on screen.
    dir: PathBuf,
    h: Option<Harness<'static, App>>,
}

fn video_app(theme: Option<&str>) -> Harness<'static, App> {
    isolate_settings();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_pixels_per_point(PPP)
        .with_max_steps(16)
        .build_eframe(|_cc| App::new());
    h.state_mut().settings.path = None;
    if let Some(t) = theme {
        assert!(THEMES.contains(&t), "theme {t} isn't in THEMES");
        h.state_mut().appearance.choice = match t {
            "light" => crate::theme::Choice::Light,
            "dark" => crate::theme::Choice::Dark,
            "silver-deck" => crate::theme::Choice::SilverDeck,
            "studio-console" => crate::theme::Choice::StudioConsole,
            other => panic!("no theme {other}"),
        };
    }
    h.run();
    h
}

/// The topmost widget with this label (a tab, rather than its page's
/// heading), or else showing it as its value (a list with no label of its
/// own, such as Render's Presets).
fn topmost(h: &Harness<'static, App>, label: &str) -> egui::Rect {
    h.query_all_by_label(label)
        .chain(h.query_all_by_value(label))
        .map(|n| n.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap_or_else(|| panic!("no widget labelled {label}"))
}

fn starting(h: &Harness<'static, App>, label: &str) -> egui::Pos2 {
    let node = h
        .query_all_by_label_contains(label)
        .find(|n| {
            // A plain label keeps its text as its value.
            let a = n.accesskit_node();
            let text = if a.role() == egui::accesskit::Role::Label { a.value() } else { a.label() };
            text.is_some_and(|l| l.starts_with(label))
        })
        .unwrap_or_else(|| panic!("no widget labelled {label}…"));
    egui::pos2(node.rect().left() + 12.0, node.rect().center().y)
}

/// Where the text box beside (or under) the topmost label with this text
/// is (the profile's Notes, above the show's), scrolled into view.
fn beside(h: &mut Harness<'static, App>, label: &str, below: bool) -> egui::Pos2 {
    let find = |h: &Harness<'static, App>| {
        h.query_all_by_role_and_label(egui::accesskit::Role::Label, label)
            .map(|n| n.rect())
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("no label {label}"))
    };
    // Scrolled into view first, when it's off the screen.
    let r = find(h);
    if r.top() < 40.0 || r.bottom() > h.ctx.content_rect().bottom() - 40.0 {
        h.query_all_by_role_and_label(egui::accesskit::Role::Label, label)
            .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .unwrap()
            .scroll_to_me();
        h.run();
    }
    let r = find(h);
    // The box beside the label, or under it.
    if below {
        egui::pos2(r.left() + 40.0, r.bottom() + 14.0)
    } else {
        egui::pos2(r.right() + 120.0, r.center().y)
    }
}

/// Clicks the text box at `at` and types `text` over what's there, as a
/// person would.
fn type_into(h: &mut Harness<'static, App>, at: egui::Pos2, text: &str) {
    h.drag_at(at);
    h.run();
    h.drop_at(at);
    h.run();
    // Replace what's there.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    for c in text.chars() {
        if c == ' ' {
            h.key_press(egui::Key::Space);
        }
        h.event(egui::Event::Text(c.to_string()));
        h.run();
    }
}

fn click_at(h: &mut Harness<'static, App>, pos: egui::Pos2) {
    h.hover_at(pos);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_steps(3);
}

fn settle(h: &mut Harness<'static, App>) {
    let start = Instant::now();
    while !h.state().editor.settled() {
        assert!(start.elapsed() < Duration::from_secs(600), "timed out waiting for the waveform");
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run();
}

impl Run {
    fn h(&mut self) -> &mut Harness<'static, App> {
        self.h.as_mut().expect("the script's first step is app = {}")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn shot(&mut self, step: &toml::Table, name: &str) {
        let h = self.h.as_mut().unwrap();
        let p = if let Some("@") = step.get("at").and_then(|v| v.as_str()) {
            self.last
        } else if let Some(l) = step.get("at").and_then(|v| v.as_str()) {
            Some(topmost(h, l).center())
        } else if let Some(l) = step.get("at_button").and_then(|v| v.as_str()) {
            Some(h.get_by_role_and_label(egui::accesskit::Role::Button, l).rect().center())
        } else if let Some(l) = step.get("at_start").and_then(|v| v.as_str()) {
            Some(starting(h, l))
        } else {
            step.get("at_point").and_then(|v| v.as_array()).map(|a| egui::pos2(number(&a[0]), number(&a[1])))
        };
        self.last = p.or(self.last);
        let drawn = step.get("hover").and_then(|v| v.as_bool()).unwrap_or(false);
        match (p, drawn) {
            (Some(p), true) => {
                h.hover_at(p);
                h.run();
                // Tooltips wait for the pointer to rest.
                std::thread::sleep(Duration::from_millis(800));
                h.hover_at(p);
                h.run();
            }
            _ => {
                h.event(egui::Event::PointerGone);
                h.run();
            }
        }
        let img = h.render().unwrap();
        img.save(self.out.join(format!("{name}.png"))).unwrap();
        self.shots += &match p {
            Some(p) => {
                format!("{name} {} {}{}\n", (p.x * PPP).round(), (p.y * PPP).round(), if drawn { " drawn" } else { "" })
            }
            None => format!("{name} - -\n"),
        };
    }

    fn step(&mut self, step: &toml::Table) {
        let s = |k: &str| step.get(k).and_then(|v| v.as_str());
        if step.contains_key("app") {
            self.h = Some(video_app(s("theme")));
        } else if let Some(name) = s("fixture") {
            let files = fixture(self, name);
            if !files.is_empty() {
                add_files(self.h(), &files);
            }
        } else if let Some(name) = s("preset") {
            preset(self, name, step);
        } else if let Some(label) = s("click") {
            let r = topmost(self.h(), label);
            // `dx`: that far right of the widget's left edge instead of its
            // middle (a negative one clicks a header's arrow).
            let p = match step.get("dx") {
                Some(dx) => egui::pos2(r.left() + number(dx), r.center().y),
                None => r.center(),
            };
            click_at(self.h(), p);
        } else if let Some(a) = step.get("click_at").and_then(|v| v.as_array()) {
            let p = egui::pos2(number(&a[0]), number(&a[1]));
            click_at(self.h(), p);
        } else if let Some(label) = s("open") {
            // A box named after the label to its left: the rightmost of the two.
            let h = self.h();
            let pos = h
                .query_all_by_label(label)
                .map(|n| n.rect())
                .max_by(|a, b| a.left().total_cmp(&b.left()))
                .unwrap_or_else(|| panic!("no widget labelled {label}"))
                .center();
            click_at(h, pos);
        } else if let Some(label) = s("press") {
            press(self.h(), label);
        } else if let Some(id) = s("section") {
            self.h().state_mut().open_section = Some(id.to_string());
            self.h().run();
        } else if let Some(text) = s("type") {
            let at = if let Some(into) = s("into") {
                topmost(self.h(), into).center()
            } else {
                let label = s("beside").expect("type needs beside or into");
                let below = step.get("below").and_then(|v| v.as_bool()).unwrap_or(false);
                beside(self.h(), label, below)
            };
            type_into(self.h(), at, text);
        } else if let Some(key) = s("key") {
            let key = egui::Key::from_name(key).unwrap_or_else(|| panic!("no key {key}"));
            let modifiers = if step.get("ctrl").and_then(|v| v.as_bool()).unwrap_or(false) {
                egui::Modifiers::COMMAND
            } else {
                egui::Modifiers::NONE
            };
            let h = self.h();
            h.key_press_modifiers(modifiers, key);
            h.run();
        } else if let Some(a) = step.get("size").and_then(|v| v.as_array()) {
            let size = egui::vec2(number(&a[0]), number(&a[1]));
            let h = self.h();
            h.set_size(size);
            h.run();
        } else if let Some(label) = s("scroll") {
            let h = self.h();
            h.query_all_by_label(label)
                .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
                .unwrap_or_else(|| panic!("no widget labelled {label}"))
                .scroll_to_me();
            h.run();
        } else if step.contains_key("wait") {
            finish_job(self.h());
        } else if step.contains_key("settle") {
            let h = self.h();
            let start = Instant::now();
            while !h.state().editor.settled() {
                assert!(start.elapsed() < Duration::from_secs(600), "timed out waiting for the Editor");
                h.step();
                std::thread::sleep(Duration::from_millis(20));
            }
            h.run();
        } else if let Some(name) = s("shot") {
            self.shot(step, name);
        } else {
            panic!("a step this driver doesn't know: {step:?}");
        }
    }
}

/// The made-up show every video uses.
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

/// The show's four songs, in seconds, and their titles.
const SONGS: [u32; 4] = [44, 38, 41, 33];
const TITLES: [&str; 4] = ["Lantern Road", "Copper Kettle", "Night Ferry", "Last Bus Home"];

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

/// The show's recording: its four songs as one stereo WAV, made once.
fn show_wav(r: &Run) -> PathBuf {
    let f = r.path("260614_cedar-hollow.wav");
    if !f.exists() {
        // As the recorder wrote it: the take's date, start time and timecode.
        let tmp = r.path("songs.wav");
        songs_wav(&tmp, 2, &SONGS);
        let pcm = read_pcm(&tmp);
        std::fs::remove_file(&tmp).unwrap();
        let rate = 44100;
        let meta = taper_core::bwf::RecorderMeta {
            sample_rate: rate,
            bext: Some(taper_core::bwf::Bext {
                originator: "FIELD-2".into(),
                originator_reference: "F2-260614-001".into(),
                origination_date: "2026-06-14".into(),
                origination_time: "20:31:12".into(),
                time_reference: 73_872 * rate as u64,
                coding_history: "A=PCM,F=44100,W=16,M=stereo,T=FIELD-2".into(),
                ..Default::default()
            }),
            ixml: None,
            markers: Vec::new(),
            other: Vec::new(),
        };
        let spec =
            OutputSpec { format: OutputFormat::Wav, keep_meta: taper_core::bwf::KeepMeta::All, ..Default::default() };
        ops::write_audio_meta(&f, &spec, taper_core::PcmFormat::CD, None, Some(&meta), |w| w.write(&pcm)).unwrap();
    }
    f
}

/// The show's songs as one mono source sent to both sides of a stereo
/// WAV at these gains.
fn stereo_from_mono(r: &Run, path: &Path, left: f32, right: f32) {
    let tmp = r.path("mono.wav");
    songs_wav(&tmp, 1, &SONGS);
    let pcm = read_pcm(&tmp);
    std::fs::remove_file(&tmp).unwrap();
    let mut data = Vec::with_capacity(pcm.len() * 2);
    for s in pcm.chunks_exact(2) {
        let v = i16::from_le_bytes([s[0], s[1]]) as f32;
        data.extend_from_slice(&((v * left) as i16).to_le_bytes());
        data.extend_from_slice(&((v * right) as i16).to_le_bytes());
    }
    let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
    ops::write_audio(path, &spec, taper_core::PcmFormat::CD, None, |w| w.write(&data)).unwrap();
}

/// A stereo DSD64 file (DSF), `seconds` long, of a soft 440 Hz tone: a
/// first-order sigma-delta modulator, enough for a file TaperBench reads.
fn dsf(path: &Path, seconds: u32) {
    let rate = 2_822_400u32;
    let samples = rate as u64 * seconds as u64;
    let bytes = (samples / 8) as usize;
    let mut chan = vec![0u8; bytes];
    let (mut acc, mut fb) = (0.0f64, 0.0f64);
    for n in 0..samples as usize {
        let x = 0.25 * (2.0 * std::f64::consts::PI * 440.0 * n as f64 / rate as f64).sin();
        acc += x - fb;
        fb = if acc >= 0.0 { 1.0 } else { -1.0 };
        if fb > 0.0 {
            chan[n / 8] |= 0x80 >> (n % 8);
        }
    }
    // Blocks of 4096 bytes per channel, least significant bit first.
    let block = 4096usize;
    let per = bytes.div_ceil(block) * block;
    let mut data = Vec::with_capacity(per * 2);
    for g in 0..per / block {
        for _ in 0..2 {
            data.extend((0..block).map(|i| chan.get(g * block + i).copied().unwrap_or(0).reverse_bits()));
        }
    }
    let mut v = Vec::new();
    v.extend_from_slice(b"DSD ");
    v.extend_from_slice(&28u64.to_le_bytes());
    v.extend_from_slice(&(28 + 52 + 12 + data.len() as u64).to_le_bytes());
    v.extend_from_slice(&0u64.to_le_bytes());
    v.extend_from_slice(b"fmt ");
    v.extend_from_slice(&52u64.to_le_bytes());
    for x in [1u32, 0, 2, 2, rate, 1] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&samples.to_le_bytes());
    v.extend_from_slice(&(block as u32).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(12 + data.len() as u64).to_le_bytes());
    v.extend_from_slice(&data);
    std::fs::write(path, v).unwrap();
}

/// What a made-up four-input field recorder writes into a take: `bext`,
/// iXML (frame rate and input names) and two marks.
fn field_meta(rate: u32) -> taper_core::bwf::RecorderMeta {
    use taper_core::bwf::{Bext, Marker, RecorderMeta};
    RecorderMeta {
        sample_rate: rate,
        bext: Some(Bext {
            description: "zSPEED=29.970ND\nzTAKE=004\nzNOTE=Grange Hall".into(),
            originator: "FIELD-4".into(),
            originator_reference: "F4-260614-004".into(),
            origination_date: "2026-06-14".into(),
            origination_time: "20:31:12".into(),
            time_reference: 73_872 * rate as u64,
            coding_history: "A=PCM,F=48000,W=24,M=4ch,T=FIELD-4".into(),
            ..Default::default()
        }),
        ixml: Some(
            "<BWFXML><PROJECT>Grange Hall</PROJECT><TAKE>4</TAKE><SPEED><TIMECODE_RATE>30000/1001</TIMECODE_RATE>\
             <TIMECODE_FLAG>NDF</TIMECODE_FLAG></SPEED><TRACK_LIST><TRACK_COUNT>4</TRACK_COUNT>\
             <TRACK><CHANNEL_INDEX>1</CHANNEL_INDEX><NAME>ORTF L</NAME></TRACK>\
             <TRACK><CHANNEL_INDEX>2</CHANNEL_INDEX><NAME>ORTF R</NAME></TRACK>\
             <TRACK><CHANNEL_INDEX>3</CHANNEL_INDEX><NAME>Board</NAME></TRACK>\
             <TRACK><CHANNEL_INDEX>4</CHANNEL_INDEX><NAME>Input 4</NAME></TRACK></TRACK_LIST></BWFXML>"
                .into(),
        ),
        markers: vec![
            Marker { frame: 30 * rate as u64, length: 0, label: "Mark01".into(), note: String::new() },
            Marker { frame: 44 * rate as u64, length: 0, label: "Mark02".into(), note: String::new() },
        ],
        other: Vec::new(),
    }
}

/// A made-up four-input recorder's polywav: two mics, a soundboard feed
/// and an input with nothing plugged in, with the `bext`, iXML (frame rate
/// and input names) and marks a field recorder writes.
fn polywav(r: &Run) -> PathBuf {
    let tmp = r.path("four.wav");
    songs_wav(&tmp, 4, &[30, 26]);
    let pcm = read_pcm(&tmp);
    std::fs::remove_file(&tmp).unwrap();
    // 16-bit samples to 24-bit, each input at its own level.
    let gain = [1.0f32, 0.92, 0.45, 0.0004];
    let mut data = Vec::with_capacity(pcm.len() / 2 * 3);
    for (i, s) in pcm.chunks_exact(2).enumerate() {
        let v = (i16::from_le_bytes([s[0], s[1]]) as f32 * gain[i % 4] * 256.0) as i32;
        data.extend_from_slice(&v.to_le_bytes()[..3]);
    }
    let rate = 48000;
    let meta = field_meta(rate);
    let fmt = taper_core::PcmFormat { sample_rate: rate, channels: 4, bits_per_sample: 24, float: false };
    let spec =
        OutputSpec { format: OutputFormat::Wav, keep_meta: taper_core::bwf::KeepMeta::All, ..Default::default() };
    let path = r.path("260614_203112_4ch.WAV");
    ops::write_audio_meta(&path, &spec, fmt, None, Some(&meta), |w| w.write(&data)).unwrap();
    path
}

/// Generated files, added to the Files tab:
///
/// - `parts`: a recorder's two part files, the first stopped just under
///   2 GiB, so they're recognised as one recording;
/// - `show`: the show's four songs as one stereo broadcast WAV;
/// - `w64`, `mp3`: a song as Wave64 and as MP3;
/// - `old-trade`: CD tracks from an old trade: one off a sector boundary,
///   one under four seconds, one cut off;
/// - `numbered`: three files whose names sort differently by text and by
///   number;
/// - `clipped`: two songs, the second clipped three times;
/// - `shn`: an old trade's four tracks in Shorten;
/// - `dsf`: a short DSD64 file, as a Korg MR writes;
/// - `matrix`: the show as an audience pair and a soundboard feed;
/// - `lean`: the show leaning left (the right side 6 dB down);
/// - `download`: a FLAC show with its .ffp and .md5, one track retagged,
///   one damaged and one missing, plus a FLAC made from an MP3;
/// - `sbe`: five CD tracks, two off a sector boundary, added out of order;
/// - `untagged`: an old FLAC show folder, plain names, song titles but the
///   show's details only in the first file's tags, with its .ffp and .md5;
/// - `messy`: an old trade's FLACs with mixed-up names;
/// - `dat-transfer`: a 48 kHz, 24-bit transfer with a DC offset and a click;
/// - `two-discs`: a two-disc show as CD tracks, and a FLAC of the first;
/// - `polywav`: a four-input recorder's take, with the recorder's
///   details (see [`polywav`]).
fn fixture(r: &mut Run, name: &str) -> Vec<PathBuf> {
    assert!(FIXTURES.contains(&name), "fixture {name} isn't in FIXTURES");
    match name {
        "parts" => {
            let card = r.path("SD card");
            std::fs::create_dir_all(&card).unwrap();
            let parts = vec![card.join("260614_203112.WAV"), card.join("260614_203112_2.WAV")];
            part_wav(&parts[0], (2u64 << 30) - 3_000_000);
            part_wav(&parts[1], 288_000 * 60 * 23);
            parts
        }
        "show" => vec![show_wav(r)],
        "w64" | "mp3" => {
            let one = r.path("one.wav");
            songs_wav(&one, 2, &[20]);
            let pcm = read_pcm(&one);
            let fmt = taper_core::PcmFormat { sample_rate: 44100, channels: 2, bits_per_sample: 16, float: false };
            let (path, format) = if name == "w64" {
                (r.path("260614_cedar-hollow.w64"), OutputFormat::W64)
            } else {
                (r.path("lantern-road.mp3"), OutputFormat::Mp3)
            };
            let spec = OutputSpec { format, ..Default::default() };
            ops::write_audio(&path, &spec, fmt, None, |w| w.write(&pcm)).unwrap();
            vec![path]
        }
        "old-trade" => {
            let dir = r.path("chb1996-04-12.shnf");
            std::fs::create_dir_all(&dir).unwrap();
            let t1 = dir.join("chb96-04-12d1t01.wav");
            let t2 = dir.join("chb96-04-12d1t02.wav");
            let t3 = dir.join("chb96-04-12d1t03.wav");
            let t4 = dir.join("chb96-04-12d1t04.wav");
            cd_wav(&t1, 588 * 75 * 6, 1); // fine
            cd_wav(&t2, 588 * 75 * 5 + 300, 2); // off a sector boundary
            cd_wav(&t3, 588 * 75 * 2, 3); // under four seconds
            cd_wav(&t4, 588 * 75 * 6, 4);
            // Cut off: the header promises more than the file holds.
            let len = std::fs::metadata(&t4).unwrap().len();
            let f = std::fs::OpenOptions::new().write(true).open(&t4).unwrap();
            f.set_len(len - 588 * 4 * 75).unwrap();
            vec![t1, t2, t3, t4]
        }
        "numbered" => {
            let dir = r.path("set 2");
            std::fs::create_dir_all(&dir).unwrap();
            let files: Vec<PathBuf> =
                ["track 10.wav", "track 2.wav", "track 1.wav"].iter().map(|n| dir.join(n)).collect();
            for (i, f) in files.iter().enumerate() {
                cd_wav(f, 44100 * 3, 10 + i as u32);
            }
            files
        }
        "polywav" => vec![polywav(r)],
        "shn" => {
            // An old trade in Shorten, as it came off a CD-R.
            let dir = r.path("chb1996-04-12.shnf");
            std::fs::create_dir_all(&dir).unwrap();
            let spec = OutputSpec { format: OutputFormat::Shn, ..Default::default() };
            (1..=4)
                .map(|i| {
                    let wav = r.path("track.wav");
                    cd_wav(&wav, 588 * 75 * (5 + i), i as u32);
                    let pcm = read_pcm(&wav);
                    std::fs::remove_file(&wav).unwrap();
                    let shn = dir.join(format!("chb96-04-12d1t0{i}.shn"));
                    ops::write_audio(&shn, &spec, taper_core::PcmFormat::CD, None, |w| w.write(&pcm)).unwrap();
                    shn
                })
                .collect()
        }
        "dsf" => {
            let f = r.path("260614_korg-mr.dsf");
            dsf(&f, 4);
            vec![f]
        }
        "matrix" => {
            // An audience pair and a soundboard feed of the same songs.
            let dir = r.path("matrix");
            std::fs::create_dir_all(&dir).unwrap();
            let aud = dir.join("260614_aud.wav");
            songs_wav(&aud, 2, &SONGS);
            let sbd = dir.join("260614_sbd.wav");
            stereo_from_mono(r, &sbd, 0.8, 0.8);
            vec![aud, sbd]
        }
        "lean" => {
            let f = r.path("260614_leans-left.wav");
            stereo_from_mono(r, &f, 1.0, 0.5);
            vec![f]
        }

        "clipped" => {
            // Two songs, the second with a few bursts held at full scale.
            let path = r.path("260614_cedar-hollow_loud.wav");
            let tmp = r.path("loud.wav");
            songs_wav(&tmp, 2, &[20, 24]);
            let mut pcm = read_pcm(&tmp);
            std::fs::remove_file(&tmp).unwrap();
            for burst in [26.0f64, 31.5, 37.25] {
                let start = (burst * 44100.0) as usize * 4;
                for frame in pcm[start..start + 12 * 4].chunks_exact_mut(2) {
                    frame.copy_from_slice(&i16::MAX.to_le_bytes());
                }
            }
            let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
            ops::write_audio(&path, &spec, taper_core::PcmFormat::CD, None, |w| w.write(&pcm)).unwrap();
            vec![path]
        }
        "download" => {
            // A show as it came down: six FLACs with the .ffp and .md5 made
            // when it was shared, then track 2 retagged, track 4 damaged
            // in copying and track 6 never downloaded; and one FLAC made
            // from an MP3, beside it.
            use taper_core::checksum::{self, ChecksumKind};
            let show = r.path("chb2026-06-14.flac16");
            std::fs::create_dir_all(&show).unwrap();
            let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
            let mut flacs = Vec::new();
            for i in 1..=6u32 {
                let wav = r.path("t.wav");
                cd_wav(&wav, 44100 * (8 + i as usize), i);
                let flac = show.join(format!("chb2026-06-14t0{i}.flac"));
                ops::convert(&wav, &flac, &spec).unwrap();
                std::fs::remove_file(&wav).unwrap();
                flacs.push(flac);
            }
            for kind in [ChecksumKind::Ffp, ChecksumKind::Md5] {
                let sums = show.join(format!("chb2026-06-14.flac16.{}", format!("{kind:?}").to_lowercase()));
                std::fs::write(&sums, checksum::create(kind, &flacs, &sums, |_| {}).unwrap()).unwrap();
            }
            let retag = taper_core::tags::TagSet { comment: Some("fixed the venue".into()), ..Default::default() };
            taper_core::tags::write(&flacs[1], &retag, taper_core::tags::WriteMode::Merge).unwrap();
            let mut bytes = std::fs::read(&flacs[3]).unwrap();
            let mid = bytes.len() / 2;
            for b in &mut bytes[mid..mid + 64] {
                *b ^= 0x5a;
            }
            std::fs::write(&flacs[3], bytes).unwrap();
            std::fs::remove_file(&flacs[5]).unwrap();
            flacs.truncate(5);
            // A 128 kbps MP3 decoded and saved as FLAC: its brick wall stays.
            let wav = r.path("t.wav");
            songs_wav(&wav, 2, &[12]);
            let mp3 = r.path("t.mp3");
            let mut lossy = OutputSpec { format: OutputFormat::Mp3, ..Default::default() };
            lossy.write.lossy.mp3 = taper_core::lossy::Mp3Mode::Cbr(128);
            ops::convert(&wav, &mp3, &lossy).unwrap();
            // Decoded as a 16-bit listening WAV, then its samples taken.
            let listen = OutputSpec::default().convert_path(&mp3);
            ops::convert(&mp3, &listen, &OutputSpec::default()).unwrap();
            let mut rd = taper_core::audio::open_source(&listen, &Default::default()).unwrap();
            let mut pcm = vec![0u8; rd.data_len() as usize];
            let n = taper_core::audio::read_full(rd.as_mut(), &mut pcm).unwrap();
            pcm.truncate(n);
            let fake = show.join("chb2026-06-14t07.flac");
            ops::write_audio(&fake, &spec, taper_core::PcmFormat::CD, None, |w| w.write(&pcm)).unwrap();
            for f in [wav, mp3, listen] {
                std::fs::remove_file(f).unwrap();
            }
            flacs.push(fake);
            flacs
        }
        "sbe" => {
            // CD tracks cut elsewhere: two end off a sector boundary, and
            // they're added out of order.
            let dir = r.path("chb1998-08-02");
            std::fs::create_dir_all(&dir).unwrap();
            let lens = [588 * 75 * 7, 588 * 75 * 6 + 211, 588 * 75 * 8, 588 * 75 * 5 + 437, 588 * 75 * 6];
            let files: Vec<PathBuf> = (1..=5).map(|i| dir.join(format!("chb98-08-02d1t0{i}.wav"))).collect();
            for (i, f) in files.iter().enumerate() {
                cd_wav(f, lens[i], 20 + i as u32);
            }
            [0, 2, 1, 3, 4].iter().map(|&i| files[i].clone()).collect()
        }
        "untagged" => {
            // A show folder from before TaperBench: plain names, song
            // titles in the tags but the show's details only in the first
            // file's, with its .ffp and .md5.
            use taper_core::checksum::{self, ChecksumKind};
            let dir = r.path("chb2005-10-01");
            std::fs::create_dir_all(&dir).unwrap();
            let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
            let files: Vec<PathBuf> = (1..=5u32)
                .map(|i| {
                    let wav = r.path("t.wav");
                    cd_wav(&wav, 588 * 75 * (8 + i as usize), 40 + i);
                    let flac = dir.join(format!("Track 0{i}.flac"));
                    ops::convert(&wav, &flac, &spec).unwrap();
                    std::fs::remove_file(&wav).unwrap();
                    flac
                })
                .collect();
            let titles = ["Lantern Road", "Copper Kettle", "Night Ferry", "Hollow Pines", "Last Bus Home"];
            for (i, f) in files.iter().enumerate() {
                let mut t = taper_core::tags::TagSet { title: Some(titles[i].into()), ..Default::default() };
                if i == 0 {
                    t.artist = Some("The Cedar Hollow Band".into());
                    t.date = Some("2005-10-01".into());
                }
                taper_core::tags::write(f, &t, taper_core::tags::WriteMode::Merge).unwrap();
            }
            for kind in [ChecksumKind::Ffp, ChecksumKind::Md5] {
                let sums = dir.join(format!("chb2005-10-01.{}", format!("{kind:?}").to_lowercase()));
                std::fs::write(&sums, checksum::create(kind, &files, &sums, |_| {}).unwrap()).unwrap();
            }
            files
        }
        "messy" => {
            // An old trade's names, each file tagged with its track number.
            let dir = r.path("cedar hollow 10-01-05");
            std::fs::create_dir_all(&dir).unwrap();
            let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
            ["Track 01.flac", "show part 2.flac", "untitled.flac", "Track04 (encore).flac"]
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let wav = r.path("t.wav");
                    cd_wav(&wav, 44100 * 6, 60 + i as u32);
                    let flac = dir.join(name);
                    ops::convert(&wav, &flac, &spec).unwrap();
                    std::fs::remove_file(&wav).unwrap();
                    let t = taper_core::tags::TagSet { track: Some(i as u32 + 1), ..Default::default() };
                    taper_core::tags::write(&flac, &t, taper_core::tags::WriteMode::Merge).unwrap();
                    flac
                })
                .collect()
        }
        "dat-transfer" => {
            // A 48 kHz, 24-bit transfer with a DC offset on the left channel
            // and a click at 0:12.345.
            let tmp = r.path("t.wav");
            songs_wav(&tmp, 2, &[20]);
            let pcm = read_pcm(&tmp);
            std::fs::remove_file(&tmp).unwrap();
            let click = (12.345 * 48000.0) as usize;
            let mut data = Vec::with_capacity(pcm.len() / 2 * 3);
            for (i, s) in pcm.chunks_exact(2).enumerate() {
                let mut v = i16::from_le_bytes([s[0], s[1]]) as i32 * 256;
                if i % 2 == 0 {
                    v += 60_000;
                }
                if (click * 2..click * 2 + 6).contains(&i) {
                    v = 7_500_000;
                }
                data.extend_from_slice(&v.to_le_bytes()[..3]);
            }
            let fmt = taper_core::PcmFormat { sample_rate: 48000, channels: 2, bits_per_sample: 24, float: false };
            let path = r.path("1994-03-19_dat-transfer.wav");
            let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
            ops::write_audio(&path, &spec, fmt, None, |w| w.write(&data)).unwrap();
            vec![path]
        }
        "two-discs" => {
            // A two-disc show as CD tracks, and a FLAC made from the first.
            let dir = r.path("chb2005-10-01.wav");
            std::fs::create_dir_all(&dir).unwrap();
            let mut files = Vec::new();
            for (i, (disc, track, secs)) in [(1, 1, 94), (1, 2, 109), (2, 1, 101), (2, 2, 116)].into_iter().enumerate()
            {
                let wav = dir.join(format!("chb2005-10-01d{disc}t0{track}.wav"));
                cd_wav(&wav, 44100 * secs, 80 + i as u32);
                files.push(wav);
            }
            let flac = dir.join("chb2005-10-01d1t01.flac");
            let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
            ops::convert(&files[0], &flac, &spec).unwrap();
            files.push(flac);
            files
        }
        other => panic!("no fixture {other}"),
    }
}

/// State that would take many clicks:
///
/// - `cedar-hollow`: Show info filled in with the made-up show (`date`
///   for another night);
/// - `editor-show`: the show's recording open in the Editor, split and
///   titled (adds the `show` fixture); `split = false` leaves it unsplit;
/// - `trims`: the Editor's head and tail trims and fades;
/// - `render-folder`: Render's save folder set to a made-up home folder;
/// - `upload-folder`: a rendered, tagged show folder chosen on Upload;
/// - `format`: Convert's output format (`value = "opus"`);
/// - `render-format`: Render's output format (`value = "wav"`);
/// - `pane`: a pane's size in points (`name = "files-recording", size =
///   560`), or `closed = true` (names in `panes.rs`);
/// - `profile`: a saved, default taper profile, chosen for the show
///   (`chosen = false` leaves it unchosen; a second `profile` chooses it);
/// - `photos`: a made-up poster as the cover, and two more photos;
/// - `recorder`: Show info's From the recorder, as a field recorder writes it;
/// - `long-show`: a made-up two-set show, 2 hours long, split and filled in;
/// - `setlist`: text in Show info's songs box, as if pasted (`value`);
/// - `untitled`: the Editor's splits without names or sets;
/// - `open-project`: opens the project a render saved in the made-up music
///   folder;
/// - `copy-dest`: Upload's Copy into folder, a made-up NAS share;
/// - `iso-folder`: the polywav panel's ISO folder, in the made-up music
///   folder;
/// - `tick`: ticks files on the Files tab by their place (`files = [0, 2]`);
/// - `tags-cover`: a made-up poster as Edit tags' album art;
/// - `info-folder`: Info file for a finished folder's show folder (the
///   `untagged` fixture's);
/// - `disc-folder`: a made-up DVD-R of files chosen in Import from disc;
/// - `demo-drive`: a made-up CD-R in the demo drive, offset set;
/// - `demo-burner`: the demo burner, writing into the music folder;
/// - `fix-folder`: Fix SBEs' output folder, in the made-up music folder;
/// - `fixed-files`: the Files list replaced by what Fix SBEs wrote;
/// - `open-format-list`: opens Convert's format list.
fn preset(r: &mut Run, name: &str, step: &toml::Table) {
    assert!(PRESETS.contains(&name), "preset {name} isn't in PRESETS");
    match name {
        "cedar-hollow" => {
            cedar_hollow(r.h().state_mut());
            if let Some(d) = step.get("date").and_then(|v| v.as_str()) {
                r.h().state_mut().show.date = d.into();
            }
            r.h().run();
        }
        "editor-show" => {
            let f = show_wav(r);
            let h = r.h();
            add_files(h, std::slice::from_ref(&f));
            click(h, "3 Editor");
            settle(h);
            if step.get("split").and_then(|v| v.as_bool()).unwrap_or(true) {
                let s = h.state_mut();
                s.editor.marks = marks(&SONGS, &TITLES);
                for (i, m) in s.editor.marks.iter_mut().enumerate() {
                    m.set = if i < 3 { "Set 1" } else { "Encore" }.into();
                }
            }
            h.run();
        }
        "trims" => {
            let s = r.h().state_mut();
            s.editor.trim.start = 44100 * 3 / 2;
            s.editor.trim.end = Some(44100 * (SONGS.iter().sum::<u32>() as u64 - 1));
            s.process.fade_in_on = true;
            s.process.fade_out_on = true;
            r.h().run();
        }
        "render-folder" => {
            r.h().state_mut().render.save_in = Some(PathBuf::from("/Users/sam/Music/Shows"));
            r.h().run();
        }
        "upload-folder" => {
            // A short path, as it shows on screen.
            let shows = video_scratch("Shows");
            let _ = std::fs::remove_dir_all(&shows);
            let folder = shows.join("chb2026-06-14.aud.okafor.flac16");
            std::fs::create_dir_all(&folder).unwrap();
            for (i, title) in TITLES[..2].iter().enumerate() {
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
            std::fs::write(folder.join("chb2026-06-14.txt"), "The Cedar Hollow Band\n2026-06-14\nGrange Hall\n")
                .unwrap();
            let s = r.h().state_mut();
            s.upload.keys_loaded = true;
            s.upload.folder = Some(folder);
            r.h().run();
        }
        "render-format" => {
            let v = step.get("value").and_then(|v| v.as_str()).unwrap();
            let f = taper_core::project::FORMATS
                .into_iter()
                .find(|f| f.label().eq_ignore_ascii_case(v))
                .unwrap_or_else(|| panic!("no format {v}"));
            r.h().state_mut().render.format = f;
            r.h().run();
        }
        "pane" => {
            let name = step.get("name").and_then(|v| v.as_str()).expect("the pane's name");
            let saved = &mut r.h().state_mut().layout.saved;
            if step.get("closed").and_then(|v| v.as_bool()).unwrap_or(false) {
                saved.closed.insert(name.into());
            } else if let Some(size) = step.get("size").and_then(|v| v.as_integer()) {
                saved.sizes.insert(name.into(), size as f32);
            }
            r.h().run();
        }
        "profile" => {
            let s = r.h().state_mut();
            s.store.profiles.retain(|p| p.name != "Schoeps rig");
            s.store.profiles.push(taper_core::profile::Profile {
                name: "Schoeps rig".into(),
                taper: Some("Sam Okafor".into()),
                source: Some("Schoeps CMC6/MK4 (ORTF, FOB) > Sound Devices MixPre-6 II".into()),
                lineage: Some("MixPre-6 II > SD card > TaperBench > FLAC".into()),
                folder_tags: vec!["aud".into(), "schoeps".into()],
                ..Default::default()
            });
            s.store.default = Some("Schoeps rig".into());
            if step.get("chosen").and_then(|v| v.as_bool()).unwrap_or(true) {
                s.selected_profile = Some("Schoeps rig".into());
                s.apply_profile_layout();
            }
            r.h().run();
        }
        "photos" => {
            let picture = |path: PathBuf, w: u32, h: u32, tint: [u32; 3]| {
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
            let poster = picture(r.path("poster.jpg"), 600, 600, [40, 20, 90]);
            let stage = picture(r.path("IMG_2041.jpg"), 800, 600, [20, 70, 120]);
            let ticket = picture(r.path("ticket.png"), 600, 300, [150, 110, 40]);
            let h = r.h();
            egui_extras::install_image_loaders(&h.ctx);
            h.state_mut().show.cover = Some(poster);
            h.state_mut().show.photos = vec![stage, ticket];
            // The pictures are read in the background.
            for _ in 0..60 {
                h.step();
                std::thread::sleep(Duration::from_millis(10));
            }
            h.run();
        }
        "recorder" => {
            r.h().state_mut().show.recorder = Some(field_meta(48000));
            r.h().run();
        }
        "long-show" => {
            let dir = r.dir.clone();
            made_up_show(r.h(), &dir);
        }
        "setlist" => {
            let v = step.get("value").and_then(|v| v.as_str()).expect("the setlist text");
            r.h().state_mut().show.setlist_text = v.into();
            r.h().run();
        }
        "untitled" => {
            let s = r.h().state_mut();
            for m in &mut s.editor.marks {
                m.title.clear();
                m.set.clear();
            }
            r.h().run();
        }
        "open-project" => {
            // The project Render saved with the tracks, as Open project…
            // would pick it.
            let found = walk(&r.dir).into_iter().find(|p| p.extension().is_some_and(|e| e == "ttproj"));
            let path = found.expect("a rendered project");
            let h = r.h();
            let ctx = h.ctx.clone();
            h.state_mut().open_project(&path, &ctx);
            h.run();
        }
        "copy-dest" => {
            // A made-up NAS share, in the made-up music folder.
            let d = r.path("NAS/Shows");
            std::fs::create_dir_all(&d).unwrap();
            r.h().state_mut().upload.dest = Some(d);
            r.h().run();
        }
        "iso-folder" => {
            let d = r.path("ISO tracks");
            r.h().state_mut().poly.iso_dir = Some(d);
            r.h().run();
        }
        "tick" => {
            // Ticks these files on the Files tab, by their place in the list.
            let picks: Vec<usize> = step
                .get("files")
                .and_then(|v| v.as_array())
                .expect("files = [0, 2]")
                .iter()
                .map(|v| v.as_integer().unwrap() as usize)
                .collect();
            let h = r.h();
            for (i, f) in h.state_mut().files.iter_mut().enumerate() {
                f.selected = picks.contains(&i);
            }
            h.run();
        }
        "tags-cover" => {
            preset(r, "photos", step);
            let h = r.h();
            let cover = h.state_mut().show.cover.take();
            h.state_mut().tags.cover = cover;
            h.run();
        }
        "info-folder" => {
            let d = r.path("chb2005-10-01");
            r.h().state_mut().info.folder = Some(d);
            r.h().run();
        }
        "disc-folder" => {
            // A DVD-R of files, as a folder: an SHN show with its .md5,
            // one name shortened as an old ISO disc does, and a FLAC show
            // with its .ffp.
            use taper_core::checksum::{self, ChecksumKind};
            let disc = r.path("DVD-R");
            let shn = disc.join("chb1996-04-12.shnf");
            let flac = disc.join("chb2001-07-04.flac16");
            std::fs::create_dir_all(&shn).unwrap();
            std::fs::create_dir_all(&flac).unwrap();
            let make = |dir: &Path, name: String, format, seed| {
                let wav = r.path("t.wav");
                cd_wav(&wav, 588 * 75 * 6, seed);
                let out = dir.join(name);
                ops::convert(&wav, &out, &OutputSpec { format, ..Default::default() }).unwrap();
                std::fs::remove_file(&wav).unwrap();
                out
            };
            let shns: Vec<PathBuf> =
                (1..=4).map(|i| make(&shn, format!("chb96-04-12d1t0{i}.shn"), OutputFormat::Shn, 90 + i)).collect();
            let flacs: Vec<PathBuf> =
                (1..=3).map(|i| make(&flac, format!("chb2001-07-04t0{i}.flac"), OutputFormat::Flac, 95 + i)).collect();
            let md5 = shn.join("chb1996-04-12.md5");
            std::fs::write(&md5, checksum::create(ChecksumKind::Md5, &shns, &md5, |_| {}).unwrap()).unwrap();
            let ffp = flac.join("chb2001-07-04.ffp");
            std::fs::write(&ffp, checksum::create(ChecksumKind::Ffp, &flacs, &ffp, |_| {}).unwrap()).unwrap();
            std::fs::rename(&shns[2], shn.join("CHB96-~3.SHN")).unwrap();
            let dest = r.path("Imported");
            let h = r.h();
            h.state_mut().store.import_dest = Some(dest);
            h.state_mut().import_from(disc);
            h.run();
        }
        "demo-drive" => {
            // A made-up CD-R in the demo drive (a folder of tracks and the
            // disc's CD-Text), with the drive's read offset set.
            let disc = r.path("CD-R");
            std::fs::create_dir_all(&disc).unwrap();
            let titles = ["Copper Kettle", "Night Ferry", "Lantern Road", "Hollow Pines", "Goodnight Grange"];
            for (i, secs) in [5u32, 7, 4, 9, 6].into_iter().enumerate() {
                let frames = secs as usize * 44100;
                let (f1, f2) = (220.0 * (i + 2) as f64, 331.0 + 40.0 * i as f64);
                let data: Vec<u8> = (0..frames)
                    .flat_map(|n| {
                        let t = n as f64 / 44100.0;
                        let v =
                            0.3 * (std::f64::consts::TAU * f1 * t).sin() + 0.2 * (std::f64::consts::TAU * f2 * t).sin();
                        let s = ((v * 32767.0) as i16).to_le_bytes();
                        [s[0], s[1], s[0], s[1]]
                    })
                    .collect();
                let spec = OutputSpec { format: OutputFormat::Wav, ..Default::default() };
                let path = disc.join(format!("{:02}.wav", i + 1));
                ops::write_audio(&path, &spec, taper_core::PcmFormat::CD, None, |w| w.write(&data)).unwrap();
            }
            let mut cue =
                "PERFORMER \"The Cedar Hollow Band\"\nTITLE \"1999-08-14 Grange Hall\"\nMEDIUM CD-R\n".to_string();
            for (i, t) in titles.iter().enumerate() {
                cue.push_str(&format!("TRACK {:02} AUDIO\nTITLE \"{t}\"\n", i + 1));
            }
            std::fs::write(disc.join("disc.cue"), cue).unwrap();
            // For this process, not in the environment, which other
            // threads may be reading.
            taper_core::rip::set_demo_folder(Some(disc));
            let out = r.path("CD rips");
            let h = r.h();
            let name = "TaperBench demo drive".to_string();
            let s = h.state_mut();
            s.cd.drives = Some(vec![taper_core::rip::DriveInfo { path: "demo:".into(), name: name.clone() }]);
            s.cd.offset_for = name.clone();
            s.cd.offset = 6;
            s.store.drive_offsets.insert(name, 6);
            s.cd.out_dir = Some(out);
            h.run();
        }
        "demo-burner" => {
            let disc = r.path("burned CD-R");
            let h = r.h();
            h.state_mut().burn.burners = Some(vec![taper_core::burn::BurnerInfo {
                path: format!("demo-burner:{}", disc.display()),
                name: "TaperBench demo burner".into(),
            }]);
            h.run();
        }
        "fix-folder" => {
            let d = r.path("fixed");
            r.h().state_mut().fix_dir = Some(d);
            r.h().run();
        }
        "fixed-files" => {
            let d = r.h().state().fix_dir.clone().expect("a fix-folder first");
            let mut files = walk(&d);
            files.sort();
            let h = r.h();
            h.state_mut().files.clear();
            add_files(h, &files);
        }
        "format" => {
            let v = step.get("value").and_then(|v| v.as_str()).unwrap();
            let f = taper_core::project::FORMATS
                .into_iter()
                .find(|f| f.label().eq_ignore_ascii_case(v))
                .unwrap_or_else(|| panic!("no format {v}"));
            r.h().state_mut().convert.format = f;
            r.h().run();
        }
        "open-format-list" => {
            // The box to the right of its label (both are named "Output
            // format").
            let h = r.h();
            let pos = h
                .query_all_by_label("Output format")
                .map(|n| n.rect())
                .max_by(|a, b| a.left().total_cmp(&b.left()))
                .unwrap()
                .center();
            click_at(h, pos);
        }
        other => panic!("no preset {other}"),
    }
}

/// Saves the frames of the demo video whose script `TAPERBENCH_VIDEO_SCRIPT`
/// names into `TAPERBENCH_VIDEO_OUT`. `docs/video/make_video.py` runs it.
#[test]
#[ignore]
fn video_frames() {
    let script = PathBuf::from(std::env::var("TAPERBENCH_VIDEO_SCRIPT").expect("set TAPERBENCH_VIDEO_SCRIPT"));
    let out = PathBuf::from(std::env::var("TAPERBENCH_VIDEO_OUT").expect("set TAPERBENCH_VIDEO_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let text = std::fs::read_to_string(&script).unwrap();
    let doc: toml::Table = toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", script.display()));
    let steps = doc.get("capture").and_then(|v| v.as_array()).expect("the script has a capture list");
    let music = video_scratch("Music");
    let _ = std::fs::remove_dir_all(&music);
    std::fs::create_dir_all(&music).unwrap();
    let mut r = Run { out: out.clone(), last: None, shots: String::new(), dir: music, h: None };
    for step in steps {
        r.step(step.as_table().expect("each capture step is a table"));
    }
    std::fs::write(out.join("shots.txt"), &r.shots).unwrap();
}

#[test]
fn scratch_folders_are_taperbench_own() {
    for name in ["Music", "Shows"] {
        let p = video_scratch(name);
        assert!(p.starts_with(std::env::temp_dir().join("taperbench-video")), "{}", p.display());
        assert!(p.ends_with(name));
    }
}

/// Every video script is checked without starting the app, on every pull
/// request (docs-only ones too): it parses, has its cards' words, uses
/// only steps, fixtures, presets and themes the driver knows, and each
/// beat says something and shows only pictures the script makes. Renamed
/// labels are found only by running `video_frames` (make_video.py).
#[test]
fn video_scripts_are_well_formed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut scripts: Vec<_> = std::fs::read_dir(root.join("docs/video/scripts"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    scripts.sort();
    assert!(scripts.len() >= 30, "found only {} scripts", scripts.len());
    for path in &scripts {
        let at = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(path).unwrap();
        let doc: toml::Table = toml::from_str(&text).unwrap_or_else(|e| panic!("{at}: {e}"));
        for k in ["title", "subtitle", "next", "guide"] {
            assert!(doc.get(k).and_then(|v| v.as_str()).is_some_and(|v| !v.trim().is_empty()), "{at}: no {k}");
        }
        let mut pictures = vec!["title".to_string(), "end".to_string()];
        let steps = doc.get("capture").and_then(|v| v.as_array()).unwrap_or_else(|| panic!("{at}: no capture"));
        for step in steps {
            let step = step.as_table().unwrap_or_else(|| panic!("{at}: a capture step isn't a table: {step}"));
            assert!(STEPS.iter().any(|k| step.contains_key(*k)), "{at}: a step the driver doesn't know: {step:?}");
            let s = |k: &str| step.get(k).and_then(|v| v.as_str());
            if let Some(f) = s("fixture") {
                assert!(FIXTURES.contains(&f), "{at}: no fixture {f}");
            }
            if let Some(p) = s("preset") {
                assert!(PRESETS.contains(&p), "{at}: no preset {p}");
            }
            if let Some(app) = step.get("app") {
                let theme = app.as_table().and_then(|t| t.get("theme")).and_then(|v| v.as_str());
                assert!(theme.is_none_or(|t| THEMES.contains(&t)), "{at}: no theme {theme:?}");
                if let Some(t) = s("theme") {
                    assert!(THEMES.contains(&t), "{at}: no theme {t}");
                }
            }
            if let Some(name) = s("shot") {
                pictures.push(name.to_string());
            }
        }
        for page in doc.get("page").and_then(|v| v.as_array()).into_iter().flatten() {
            let page = page.as_table().unwrap_or_else(|| panic!("{at}: a [[page]] isn't a table"));
            let name = page.get("name").and_then(|v| v.as_str()).unwrap_or_else(|| panic!("{at}: a page has no name"));
            let source =
                page.get("source").and_then(|v| v.as_str()).unwrap_or_else(|| panic!("{at}: {name} has no source"));
            let file = match source.strip_suffix(".html") {
                Some(stem) => root.join("docs/src").join(format!("{stem}.md")),
                None => root.join(source),
            };
            assert!(file.is_file(), "{at}: page {name}'s source {source} isn't there ({})", file.display());
            pictures.push(name.to_string());
        }
        let beats = doc.get("beat").and_then(|v| v.as_array()).unwrap_or_else(|| panic!("{at}: no [[beat]]s"));
        let mut chapters = 0;
        for (i, beat) in beats.iter().enumerate() {
            let n = i + 1;
            let say = beat.get("say").and_then(|v| v.as_str()).unwrap_or_default();
            assert!(!say.trim().is_empty(), "{at}: beat {n} says nothing");
            // The captions are WebVTT too, where these would need escaping.
            for bad in ["&", "<", ">", "-->"] {
                assert!(!say.contains(bad), "{at}: beat {n} says {bad:?}");
            }
            let show =
                beat.get("show").and_then(|v| v.as_array()).unwrap_or_else(|| panic!("{at}: beat {n} shows nothing"));
            assert!(!show.is_empty(), "{at}: beat {n} shows nothing");
            for pic in show {
                let pic = pic.as_str().unwrap_or_else(|| panic!("{at}: beat {n}: {pic} isn't a name"));
                let pic = pic.trim_end_matches('!');
                assert!(pictures.iter().any(|p| p == pic), "{at}: beat {n} shows {pic}, which the script doesn't make");
            }
            if beat.get("chapter").is_some() {
                chapters += 1;
            } else {
                assert!(i > 0, "{at}: the first beat has no chapter (YouTube needs one at 0:00)");
            }
        }
        assert!(chapters >= 3, "{at}: {chapters} chapters; YouTube needs at least three");
    }
}
