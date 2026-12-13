//! The demo videos' pictures: the real app, driven headlessly through a
//! script in `docs/video/scripts/`, on generated, made-up shows.
//!
//! `docs/video/make_video.py` runs [`video_frames`] once per script, with
//! `TAPERTOOLS_VIDEO_SCRIPT` naming the script and `TAPERTOOLS_VIDEO_OUT`
//! the folder for its frames. The script's `capture` list is a series of
//! steps, each a table whose first key says what it does:
//!
//! | Step | What it does |
//! | --- | --- |
//! | `app = {}` | A fresh app window, 1600 × 900 points at 1.2 pixels a point (1920 × 1080); `theme = "light"` or another [`crate::theme::Choice`] name |
//! | `fixture = "name"` | Makes a generated file set and adds it to the Files tab (see [`fixture`]) |
//! | `preset = "name"` | Sets up state that would take many clicks (see [`preset`]) |
//! | `click = "label"` | Clicks the topmost widget with that label |
//! | `press = "label"` | Clicks the button with that label |
//! | `section = "tools.convert"` | Opens a Tools section by its help id, closing the others |
//! | `type = "text", beside = "label"` | Types into the text box beside that label |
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

/// Points to pixels.
const PPP: f32 = 1.2;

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
/// heading).
fn topmost(h: &Harness<'static, App>, label: &str) -> egui::Rect {
    h.query_all_by_label(label)
        .map(|n| n.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap_or_else(|| panic!("no widget labelled {label}"))
}

fn starting(h: &Harness<'static, App>, label: &str) -> egui::Pos2 {
    let node = h
        .query_all_by_label_contains(label)
        .find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(label)))
        .unwrap_or_else(|| panic!("no widget labelled {label}…"));
    egui::pos2(node.rect().left() + 12.0, node.rect().center().y)
}

/// Types into the text box beside the topmost label with this text (the
/// profile's Notes, above the show's), as a person would.
fn type_into(h: &mut Harness<'static, App>, label: &str, text: &str) {
    let r = h
        .query_all_by_role_and_label(egui::accesskit::Role::Label, label)
        .map(|n| n.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap_or_else(|| panic!("no label {label}"));
    let at = egui::pos2(r.right() + 120.0, r.center().y);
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
        } else if let Some(a) = step.get("at_point").and_then(|v| v.as_array()) {
            Some(egui::pos2(a[0].as_float().unwrap() as f32, a[1].as_float().unwrap() as f32))
        } else {
            None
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
            let p = topmost(self.h(), label).center();
            click_at(self.h(), p);
        } else if let Some(label) = s("press") {
            press(self.h(), label);
        } else if let Some(id) = s("section") {
            let id: &'static str = Box::leak(id.to_string().into_boxed_str());
            self.h().state_mut().open_section = Some(id);
            self.h().run();
        } else if let Some(text) = s("type") {
            let label = s("beside").expect("type needs beside");
            type_into(self.h(), label, text);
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
            let size = egui::vec2(a[0].as_float().unwrap() as f32, a[1].as_float().unwrap() as f32);
            let h = self.h();
            h.set_size(size);
            h.run();
        } else if let Some(label) = s("scroll") {
            let h = self.h();
            h.get_by_label(label).scroll_to_me();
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
    show.lineage = "SD card > TaperTools > FLAC".into();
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
        songs_wav(&f, 2, &SONGS);
    }
    f
}

/// Generated files, added to the Files tab:
///
/// - `parts`: a recorder's two part files, the first stopped just under
///   2 GiB, so they're recognised as one recording;
/// - `show`: the show's four songs as one stereo WAV;
/// - `w64`, `mp3`: a song as Wave64 and as MP3;
/// - `old-trade`: CD tracks from an old trade: one off a sector boundary,
///   one under four seconds, one cut off;
/// - `numbered`: three files whose names sort differently by text and by
///   number.
fn fixture(r: &mut Run, name: &str) -> Vec<PathBuf> {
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
        other => panic!("no fixture {other}"),
    }
}

/// State that would take many clicks:
///
/// - `cedar-hollow`: Show info filled in with the made-up show;
/// - `editor-show`: the show's recording open in the Editor, split and
///   titled (adds the `show` fixture); `split = false` leaves it unsplit;
/// - `trims`: the Editor's head and tail trims and fades;
/// - `render-folder`: Render's save folder set to a made-up home folder;
/// - `upload-folder`: a rendered, tagged show folder chosen on Upload;
/// - `format`: Convert's output format (`value = "opus"`);
/// - `open-format-list`: opens Convert's format list.
fn preset(r: &mut Run, name: &str, step: &toml::Table) {
    match name {
        "cedar-hollow" => {
            cedar_hollow(r.h().state_mut());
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
            let shows = std::env::temp_dir().join("Shows");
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

/// Saves the frames of the demo video whose script `TAPERTOOLS_VIDEO_SCRIPT`
/// names into `TAPERTOOLS_VIDEO_OUT`. `docs/video/make_video.py` runs it.
#[test]
#[ignore]
fn video_frames() {
    let script = PathBuf::from(std::env::var("TAPERTOOLS_VIDEO_SCRIPT").expect("set TAPERTOOLS_VIDEO_SCRIPT"));
    let out = PathBuf::from(std::env::var("TAPERTOOLS_VIDEO_OUT").expect("set TAPERTOOLS_VIDEO_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let text = std::fs::read_to_string(&script).unwrap();
    let doc: toml::Table = toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", script.display()));
    let steps = doc.get("capture").and_then(|v| v.as_array()).expect("the script has a capture list");
    let music = std::env::temp_dir().join("Music");
    let _ = std::fs::remove_dir_all(&music);
    std::fs::create_dir_all(&music).unwrap();
    let mut r = Run { out: out.clone(), last: None, shots: String::new(), dir: music, h: None };
    for step in steps {
        r.step(step.as_table().expect("each capture step is a table"));
    }
    std::fs::write(out.join("shots.txt"), &r.shots).unwrap();
}
