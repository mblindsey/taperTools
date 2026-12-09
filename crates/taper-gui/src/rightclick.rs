//! Right-click menus: running the job a file manager's menu item asked for,
//! and the Tools tab section that adds or removes the menus.
//!
//! The menus themselves are written by [`taper_core::integrate`]. Each item
//! starts this app as `tapertools --action ID [--gather] -- FILES...`; the
//! app adds the files to the Files tab, switches to the tab that shows the
//! job's results and starts the job, so its log is in front of the user.

use std::path::PathBuf;

use eframe::egui;
use taper_core::checksum::{self, ChecksumKind, Status};
use taper_core::flac::VerifyOutcome;
use taper_core::integrate::{self, CHECKSUM_EXTENSIONS};
use taper_core::ops::{self, OutputSpec};
use taper_core::util::expand_inputs;
use taper_core::{audio, tags, OutputFormat};

use crate::help::HelpExt;
use crate::{each, s, write_folder_checksums, write_folder_checksums_kind, App, Reporter, Tab};

/// A menu item's request, from the command line.
pub struct MenuLaunch {
    pub action: &'static integrate::MenuAction,
    pub paths: Vec<PathBuf>,
}

/// What the command line asks for.
pub enum Launch {
    /// Plain paths: open them (the usual double-click or drop on the icon).
    Paths(Vec<PathBuf>),
    /// A right-click menu item.
    Menu(MenuLaunch),
    /// Another start of the same menu item took these files: quit quietly.
    Quit,
}

/// Reads `--action ID [--gather] [--] PATHS...`, or plain paths. With
/// `--gather` (Explorer, which starts the app once per file) the separate
/// starts are collected into one (see [`integrate::gather`]).
pub fn parse_args(args: Vec<std::ffi::OsString>) -> Launch {
    if !matches!(args.first(), Some(a) if a == "--action") {
        return Launch::Paths(args.into_iter().map(PathBuf::from).collect());
    }
    let mut rest = args.into_iter().skip(1);
    let id = rest.next().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
    let mut gather = false;
    let mut paths = Vec::new();
    let mut options_done = false;
    for a in rest {
        if !options_done && a == "--gather" {
            gather = true;
        } else if !options_done && a == "--" {
            options_done = true;
        } else {
            paths.push(menu_path(a, cfg!(windows)));
        }
    }
    let Some(action) = integrate::action(&id) else {
        // An item from a newer version: just open the files.
        return Launch::Paths(paths);
    };
    if gather {
        match integrate::gather(action.id, paths) {
            Some(all) => paths = all,
            None => return Launch::Quit,
        }
    }
    Launch::Menu(MenuLaunch { action, paths })
}

/// A path from a menu item's command line. Explorer gives a drive as `D:\`,
/// and the command quotes it (`"%1"`), so Windows' own argument splitting
/// reads the `\"` at the end as an escaped quote: the program gets `D:"`.
/// No Windows name can hold `"`, so a trailing one is the lost backslash.
fn menu_path(a: std::ffi::OsString, windows: bool) -> PathBuf {
    match a.to_str() {
        Some(s) if windows && s.ends_with('"') => PathBuf::from(format!("{}\\", &s[..s.len() - 1])),
        _ => PathBuf::from(a),
    }
}

/// Files and folders to the audio files in them.
fn audio_in(paths: &[PathBuf]) -> Vec<PathBuf> {
    expand_inputs(paths, audio::AUDIO_EXTENSIONS, false)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| audio::detect(p).is_ok())
        .collect()
}

/// Decodes each file in full and checks its stored MD5 (Tools › Test files).
pub(crate) fn test_files(r: &Reporter, files: &[PathBuf]) -> bool {
    each(r, files, |f| match audio::test_file(f).map_err(s)? {
        VerifyOutcome::Ok => Ok("passed".into()),
        VerifyOutcome::NoMd5 => Ok("decoded cleanly (no stored MD5)".into()),
        VerifyOutcome::Md5Mismatch => Err("audio MD5 does not match".into()),
        VerifyOutcome::Lossy => Ok("decoded cleanly, but lossy: a hybrid WavPack without its .wvc".into()),
    })
}

/// Checks every file listed in each checksum file (Tools › Verify checksum
/// files).
pub(crate) fn verify_checksum_files(r: &Reporter, list: &[PathBuf]) -> bool {
    let mut ok = true;
    for (i, c) in list.iter().enumerate() {
        if r.cancelled() {
            r.line("Stopped.");
            return false;
        }
        match checksum::verify(c, |_| {}) {
            Ok(lines) => {
                for l in lines {
                    let st = match l.status {
                        Status::Ok => "OK     ",
                        Status::Mismatch { .. } => "FAILED ",
                        Status::Missing => "FAILED  missing",
                        Status::Error(_) => "FAILED  error",
                    };
                    if l.status != Status::Ok {
                        ok = false;
                    }
                    r.line(format!("{st} {}", l.name));
                }
            }
            Err(e) => {
                ok = false;
                r.line(format!("FAILED  {}: {e}", c.display()));
            }
        }
        r.progress(i + 1, list.len());
    }
    ok
}

impl App {
    /// Runs a right-click menu item: the files go into the Files list, and
    /// the job starts with its log showing.
    pub(crate) fn run_menu_launch(&mut self, ctx: &egui::Context, l: MenuLaunch) {
        let MenuLaunch { action, paths } = l;
        match action.id {
            "import" => {
                // Copying needs a destination, so this opens the section
                // with the disc chosen rather than starting at once.
                self.tab = Tab::Tools;
                self.open_section = Some("tools.import");
                match paths.into_iter().find(|p| p.is_dir()) {
                    Some(p) => self.import_from(p),
                    None => self.status = "Choose a disc or folder to import".into(),
                }
            }
            "verify" => {
                let mut list = expand_inputs(&paths, CHECKSUM_EXTENSIONS, false).unwrap_or_default();
                list.retain(|p| ChecksumKind::from_extension(p).is_some());
                self.tab = Tab::Tools;
                if list.is_empty() {
                    self.status = "No .md5, .ffp, .st5 or .sfv files there".into();
                    return;
                }
                self.start(ctx, action.label, move |r| verify_checksum_files(&r, &list));
            }
            _ => {
                self.add_paths(paths.clone());
                let files = audio_in(&paths);
                if action.id == "open" {
                    self.tab = Tab::Files;
                    return;
                }
                self.tab = Tab::Tools;
                if files.is_empty() {
                    self.status = "No audio files there".into();
                    return;
                }
                match action.id {
                    "len" => self.start(ctx, action.label, move |r| {
                        let rows = ops::len_rows(&files);
                        for line in ops::format_len_report(&rows, ops::LenReport::Files).lines() {
                            r.line(line);
                        }
                        rows.iter().all(|(_, x)| x.is_ok())
                    }),
                    "test" => self.start(ctx, action.label, move |r| test_files(&r, &files)),
                    "flac" => self.start(ctx, action.label, move |r| {
                        // FLAC copies next to the originals; FLAC files are
                        // left alone, and existing copies are never replaced.
                        let spec = OutputSpec { format: OutputFormat::Flac, ..Default::default() };
                        let todo: Vec<PathBuf> =
                            files.iter().filter(|f| !taper_core::util::has_ext(f, &["flac"])).cloned().collect();
                        if todo.is_empty() {
                            r.line("Nothing to do: these are FLAC files already.");
                            return true;
                        }
                        let mut written = Vec::new();
                        let ok = each(&r, &todo, |f| {
                            let dest = spec.path_for(f, "");
                            ops::convert(f, &dest, &spec).map_err(s)?;
                            let _ = tags::copy(f, &dest);
                            written.push(dest.clone());
                            Ok(format!("-> {}", dest.display()))
                        });
                        write_folder_checksums(&r, &written, true, false);
                        ok
                    }),
                    _ => self.start(ctx, action.label, move |r| {
                        let a = write_folder_checksums_kind(&r, &files, ChecksumKind::Ffp);
                        a & write_folder_checksums_kind(&r, &files, ChecksumKind::Md5)
                    }),
                }
            }
        }
    }

    /// Tools › Right-click menus: add or remove them, and say what's there.
    pub(crate) fn menus_section(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        let place = if cfg!(target_os = "macos") {
            "Finder's Quick Actions (right-click › Quick Actions)"
        } else if cfg!(windows) {
            "Explorer's right-click menu (on Windows 11, under Show more options)"
        } else {
            "GNOME Files and Caja (Scripts), Nemo and Dolphin"
        };
        ui.label(format!(
            "Adds a TaperTools menu to {place} for audio files, checksum files and folders. \
             Each item opens TaperTools and runs the job, with the results in the log. \
             Only your user account is changed."
        ));
        egui::Grid::new("menu_items").num_columns(2).spacing([16.0, 2.0]).show(ui, |ui| {
            for a in integrate::ACTIONS {
                ui.label(egui::RichText::new(a.label).strong());
                ui.label(a.help);
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        let status = self.menus_status.get_or_insert_with(integrate::status).clone();
        let installed = status != integrate::Status::NotInstalled;
        ui.horizontal(|ui| {
            ui.label(match &status {
                integrate::Status::NotInstalled => "Not installed.".to_string(),
                integrate::Status::Installed(Some(app)) => format!("Installed, starting {}.", app.display()),
                integrate::Status::Installed(None) => "Installed.".to_string(),
            })
            .help("tools.menus_status");
            let label = if installed { "Reinstall" } else { "Add right-click menus" };
            if ui.button(label).help("tools.menus_install").clicked() {
                self.status = match std::env::current_exe().map_err(s).and_then(|app| {
                    integrate::install(&app).map_err(s)?;
                    Ok(app)
                }) {
                    Ok(app) => format!("Right-click menus added; they start {}", app.display()),
                    Err(e) => format!("Couldn't add the right-click menus: {e}"),
                };
                self.menus_status = None;
            }
            if ui.add_enabled(installed, egui::Button::new("Remove")).help("tools.menus_remove").clicked() {
                self.status = match integrate::uninstall() {
                    Ok(()) => "Right-click menus removed".into(),
                    Err(e) => format!("Couldn't remove the right-click menus: {e}"),
                };
                self.menus_status = None;
            }
        });
        if cfg!(target_os = "macos") {
            ui.weak(
                "If TaperTools moves (say from Downloads to Applications), click Reinstall from the new place. \
                 Quick Actions can be switched off in System Settings › Privacy & Security › Extensions.",
            );
        } else {
            ui.weak("If TaperTools moves to another folder, click Reinstall from the new place.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn reads_a_menu_items_command_line() {
        match parse_args(os(&["--action", "verify", "--", "--gather", "a.md5"])) {
            Launch::Menu(m) => {
                assert_eq!(m.action.id, "verify");
                // After `--` everything is a file, even one named like an option.
                assert_eq!(m.paths, vec![PathBuf::from("--gather"), PathBuf::from("a.md5")]);
            }
            _ => panic!("expected a menu launch"),
        }
        match parse_args(os(&["show.flac", "x.ttproj"])) {
            Launch::Paths(p) => assert_eq!(p.len(), 2),
            _ => panic!("expected paths"),
        }
        // An unknown item opens the files.
        assert!(matches!(parse_args(os(&["--action", "later", "--", "a.wav"])), Launch::Paths(p) if p.len() == 1));
    }

    #[test]
    fn a_drive_from_explorer_keeps_its_backslash() {
        // `"D:\"` on the command line arrives as `D:"`.
        assert_eq!(menu_path(OsString::from("D:\""), true), PathBuf::from("D:\\"));
        assert_eq!(menu_path(OsString::from("C:\\Shows\\gd77"), true), PathBuf::from("C:\\Shows\\gd77"));
        // Elsewhere a name may end in a quote.
        assert_eq!(menu_path(OsString::from("odd\""), false), PathBuf::from("odd\""));
        if cfg!(windows) {
            match parse_args(os(&["--action", "import", "--", "E:\""])) {
                Launch::Menu(m) => assert_eq!(m.paths, vec![PathBuf::from("E:\\")]),
                _ => panic!("expected a menu launch"),
            }
        }
    }
}
