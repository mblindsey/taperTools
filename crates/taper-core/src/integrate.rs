//! Right-click menus in the system's file manager: Finder Quick Actions on
//! macOS, an Explorer submenu on Windows, and actions for the common Linux
//! file managers (GNOME Files, Nemo, Caja and Dolphin).
//!
//! Each menu item starts the desktop app with `--action ID` and the chosen
//! files and folders, and the app runs that job and shows its log (see
//! [`ACTIONS`]). Everything is installed for the current user only, in the
//! places each file manager reads, and nothing outside them is touched:
//!
//! | System | What is written |
//! | --- | --- |
//! | macOS | `~/Library/Services/TaperBench - NAME.workflow` (Automator Quick Actions) |
//! | Windows | `HKEY_CURRENT_USER\Software\Classes`: a TaperBench submenu on audio files, checksum files, folders and drives |
//! | Linux | GNOME Files and Caja scripts, Nemo actions, a Dolphin service menu |
//!
//! The content of every file is worked out by pure functions ([`plan`]), so
//! the tests check it on any system; only [`install`], [`uninstall`] and
//! [`status`] touch the disk (and on Windows, run `reg.exe`).
//!
//! Explorer starts a command once per selected file. [`gather`] collects
//! those separate starts into one list, so twelve selected files give one
//! window and one job rather than twelve.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::audio::AUDIO_EXTENSIONS;
use crate::error::{Error, Result};

/// What a menu item can be used on, besides folders (every item takes
/// folders, and works on the audio or checksum files inside them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Targets {
    /// Audio files TaperBench reads losslessly.
    Audio,
    /// Checksum files (`.md5`, `.ffp`, `.st5`, `.sfv`).
    Checksums,
    /// Only folders, and discs (a mounted disc is a folder to Finder and
    /// Linux file managers, and a drive to Explorer).
    Folders,
}

/// One item of the right-click menu.
#[derive(Clone, Copy, Debug)]
pub struct MenuAction {
    /// The value of the app's `--action` option.
    pub id: &'static str,
    /// The menu item's text.
    pub label: &'static str,
    /// One line on what it does, for tooltips and status output.
    pub help: &'static str,
    pub targets: Targets,
}

/// The menu, in order. The desktop app runs each one (see the app's
/// `rightclick` module); the ids are part of the installed menus, so never
/// rename one: add a new id instead.
pub const ACTIONS: &[MenuAction] = &[
    MenuAction {
        id: "open",
        label: "Open in TaperBench",
        help: "Adds the files (or the audio in the folders) to the Files tab.",
        targets: Targets::Audio,
    },
    MenuAction {
        id: "len",
        label: "Show lengths and problems",
        help: "Lengths, sector boundary errors and other problems, like shntool len.",
        targets: Targets::Audio,
    },
    MenuAction {
        id: "test",
        label: "Test audio files",
        help: "Decodes every file in full and checks its stored MD5.",
        targets: Targets::Audio,
    },
    MenuAction {
        id: "verify",
        label: "Verify checksums",
        help: "Checks the files listed in .md5, .ffp, .st5 and .sfv files.",
        targets: Targets::Checksums,
    },
    MenuAction {
        id: "flac",
        label: "Encode to FLAC (with .ffp)",
        help: "Writes a FLAC copy of each file next to it, plus an .ffp per folder.",
        targets: Targets::Audio,
    },
    MenuAction {
        id: "checksums",
        label: "Make .ffp and .md5",
        help: "Writes an .ffp (FLAC files) and an .md5 for each folder.",
        targets: Targets::Audio,
    },
    MenuAction {
        id: "import",
        label: "Import from disc",
        help: "Opens Tools > Import from disc with this disc or folder, ready to copy and check its shows.",
        targets: Targets::Folders,
    },
];

/// The checksum file extensions [`Targets::Checksums`] covers.
pub const CHECKSUM_EXTENSIONS: &[&str] = &["md5", "ffp", "st5", "sfv"];

/// Looks up a menu item by its `--action` id.
pub fn action(id: &str) -> Option<&'static MenuAction> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// The desktop app's own command line for a menu item: `--action ID`, then
/// `--gather` where the file manager starts it once per file (Windows),
/// then `--` so a file named like an option is still a file.
pub fn app_args(action: &str, gather: bool) -> Vec<String> {
    let mut v = vec!["--action".to_string(), action.to_string()];
    if gather {
        v.push("--gather".into());
    }
    v.push("--".into());
    v
}

/// A file to write, as [`plan`] works it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    pub path: PathBuf,
    pub contents: Vec<u8>,
    /// Scripts and Dolphin service menus must be executable.
    pub executable: bool,
}

/// Which system's menus a [`Plan`] is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    MacOs,
    Windows,
    Linux,
}

impl System {
    /// The system this program runs on.
    pub fn current() -> System {
        if cfg!(target_os = "macos") {
            System::MacOs
        } else if cfg!(windows) {
            System::Windows
        } else {
            System::Linux
        }
    }
}

/// Everything installing the menus writes, and everything removing them
/// deletes.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub files: Vec<PlannedFile>,
    /// Folders TaperBench owns outright (removed with everything in them),
    /// and single files, both deleted on uninstall. Installing removes them
    /// first, so a menu item dropped in a newer version doesn't linger.
    pub owned: Vec<PathBuf>,
    /// Windows only: a `.reg` file to import (UTF-16, as `reg import` and
    /// Regedit expect for non-ASCII paths), and one that deletes the keys.
    pub reg_install: Option<Vec<u8>>,
    pub reg_uninstall: Option<Vec<u8>>,
}

/// Works out the menus for `system`, with `app` the desktop app's
/// executable (on macOS the binary inside `TaperBench.app`) and `home` the
/// user's home folder.
pub fn plan(system: System, app: &Path, home: &Path) -> Plan {
    let mut plan = match system {
        System::MacOs => plan_macos(app, home),
        System::Windows => plan_windows(app),
        System::Linux => plan_linux(app, home),
    };
    // Up to 0.1.21 the app was called TaperTools, and its menus were laid
    // out the same way under that name: remove those too, so installing
    // doesn't leave a second, old set behind.
    let legacy: Vec<PathBuf> = plan.owned.iter().map(|p| PathBuf::from(legacy_name(&p.to_string_lossy()))).collect();
    plan.owned.extend(legacy);
    plan
}

/// `s` with the app's name as it was up to 0.1.21.
fn legacy_name(s: &str) -> String {
    s.replace("TaperBench", "TaperTools").replace("taperbench", "tapertools")
}

// ---------------------------------------------------------------- macOS

/// Prefix of the Quick Action bundles, which is also how they show in
/// Finder's menu ("TaperBench - Verify checksums").
const MAC_PREFIX: &str = "TaperBench - ";

fn plan_macos(app: &Path, home: &Path) -> Plan {
    let services = home.join("Library/Services");
    let mut plan = Plan::default();
    for a in ACTIONS {
        let bundle = services.join(format!("{MAC_PREFIX}{}.workflow", a.label));
        let title = format!("{MAC_PREFIX}{}", a.label);
        // Run in the background so the Quick Action finishes at once (no
        // spinning gear in the menu bar while the app is open).
        let script = format!(
            "{} {} \"$@\" >/dev/null 2>&1 &\n",
            sh_quote(&app.to_string_lossy()),
            app_args(a.id, false).join(" ")
        );
        plan.files.push(PlannedFile {
            path: bundle.join("Contents/Info.plist"),
            contents: mac_info_plist(&title, a.targets).into_bytes(),
            executable: false,
        });
        plan.files.push(PlannedFile {
            path: bundle.join("Contents/document.wflow"),
            contents: mac_workflow(&script, a.id).into_bytes(),
            executable: false,
        });
        plan.owned.push(bundle);
    }
    plan
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The service's `Info.plist`: its menu title, Finder only, and the file
/// types it shows for. `public.audio` covers the audio formats macOS knows;
/// folders are `public.folder`; checksum files are plain text to macOS.
fn mac_info_plist(title: &str, targets: Targets) -> String {
    let types: &[&str] = match targets {
        Targets::Audio => &["public.audio", "public.folder"],
        Targets::Checksums => &["public.plain-text", "public.data", "public.folder"],
        Targets::Folders => &["public.folder", "public.volume"],
    };
    let types: String = types.iter().map(|t| format!("\t\t\t\t<string>{t}</string>\n")).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>NSServices</key>
	<array>
		<dict>
			<key>NSBackgroundColorName</key>
			<string>background</string>
			<key>NSIconName</key>
			<string>NSActionTemplate</string>
			<key>NSMenuItem</key>
			<dict>
				<key>default</key>
				<string>{title}</string>
			</dict>
			<key>NSMessage</key>
			<string>runWorkflowAsService</string>
			<key>NSRequiredContext</key>
			<dict>
				<key>NSApplicationIdentifier</key>
				<string>com.apple.finder</string>
			</dict>
			<key>NSSendFileTypes</key>
			<array>
{types}			</array>
		</dict>
	</array>
</dict>
</plist>
"#,
        title = xml_escape(title),
    )
}

/// A one-action Automator workflow: "Run Shell Script" with the selected
/// files passed as arguments (`inputMethod` 1).
fn mac_workflow(script: &str, id: &str) -> String {
    // Fixed ids per action, so reinstalling writes identical files.
    let uuid = |n: u8| {
        let mut h: u32 = 0x811c_9dc5;
        for b in id.bytes().chain([n]) {
            h = (h ^ b as u32).wrapping_mul(0x0100_0193);
        }
        format!("{h:08X}-5E1F-4C2B-9D3A-0000000000{n:02X}")
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AMApplicationBuild</key>
	<string>523</string>
	<key>AMApplicationVersion</key>
	<string>2.10</string>
	<key>AMDocumentVersion</key>
	<string>2</string>
	<key>actions</key>
	<array>
		<dict>
			<key>action</key>
			<dict>
				<key>AMAccepts</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Optional</key>
					<true/>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>AMActionVersion</key>
				<string>2.0.3</string>
				<key>AMApplication</key>
				<array>
					<string>Automator</string>
				</array>
				<key>AMParameterProperties</key>
				<dict>
					<key>COMMAND_STRING</key>
					<dict/>
					<key>CheckedForUserDefaultShell</key>
					<dict/>
					<key>inputMethod</key>
					<dict/>
					<key>shell</key>
					<dict/>
					<key>source</key>
					<dict/>
				</dict>
				<key>AMProvides</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>ActionBundlePath</key>
				<string>/System/Library/Automator/Run Shell Script.action</string>
				<key>ActionName</key>
				<string>Run Shell Script</string>
				<key>ActionParameters</key>
				<dict>
					<key>COMMAND_STRING</key>
					<string>{script}</string>
					<key>CheckedForUserDefaultShell</key>
					<true/>
					<key>inputMethod</key>
					<integer>1</integer>
					<key>shell</key>
					<string>/bin/sh</string>
					<key>source</key>
					<string></string>
				</dict>
				<key>BundleIdentifier</key>
				<string>com.apple.RunShellScript</string>
				<key>CFBundleVersion</key>
				<string>2.0.3</string>
				<key>CanShowSelectedItemsWhenRun</key>
				<false/>
				<key>CanShowWhenRun</key>
				<true/>
				<key>Category</key>
				<array>
					<string>AMCategoryUtilities</string>
				</array>
				<key>Class Name</key>
				<string>RunShellScriptAction</string>
				<key>InputUUID</key>
				<string>{input}</string>
				<key>Keywords</key>
				<array>
					<string>Shell</string>
					<string>Script</string>
				</array>
				<key>OutputUUID</key>
				<string>{output}</string>
				<key>UUID</key>
				<string>{action}</string>
				<key>UnlocalizedApplications</key>
				<array>
					<string>Automator</string>
				</array>
				<key>arguments</key>
				<dict/>
				<key>isViewVisible</key>
				<integer>1</integer>
				<key>location</key>
				<string>309.000000:253.000000</string>
			</dict>
			<key>isViewVisible</key>
			<integer>1</integer>
		</dict>
	</array>
	<key>connectors</key>
	<dict/>
	<key>workflowMetaData</key>
	<dict>
		<key>applicationBundleIDsByPath</key>
		<dict/>
		<key>applicationPaths</key>
		<array/>
		<key>inputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject</string>
		<key>outputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>presentationMode</key>
		<integer>15</integer>
		<key>processesInput</key>
		<false/>
		<key>serviceInputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject</string>
		<key>serviceOutputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>serviceProcessesInput</key>
		<false/>
		<key>systemImageName</key>
		<string>NSActionTemplate</string>
		<key>useAutomaticInputType</key>
		<false/>
		<key>workflowTypeIdentifier</key>
		<string>com.apple.Automator.servicesMenu</string>
	</dict>
</dict>
</plist>
"#,
        script = xml_escape(script),
        input = uuid(1),
        output = uuid(2),
        action = uuid(3),
    )
}

/// Quotes `s` for a POSIX shell.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

// ---------------------------------------------------------------- Windows

/// Registry key (under `HKEY_CURRENT_USER\Software\Classes`) holding each
/// submenu's items; file types point at it with `ExtendedSubCommandsKey`.
const WIN_MENU_AUDIO: &str = "TaperBench.AudioMenu";
const WIN_MENU_CHECKSUMS: &str = "TaperBench.ChecksumMenu";
const WIN_MENU_FOLDER: &str = "TaperBench.FolderMenu";
const WIN_MENU_DRIVE: &str = "TaperBench.DriveMenu";
/// The verb added to each file type and to folders.
const WIN_VERB: &str = "TaperBench";

fn win_targets() -> Vec<(String, &'static str)> {
    let mut v: Vec<(String, &str)> =
        AUDIO_EXTENSIONS.iter().map(|e| (format!("SystemFileAssociations\\.{e}"), WIN_MENU_AUDIO)).collect();
    v.extend(CHECKSUM_EXTENSIONS.iter().map(|e| (format!("SystemFileAssociations\\.{e}"), WIN_MENU_CHECKSUMS)));
    v.push(("Directory".into(), WIN_MENU_FOLDER));
    // A disc in its drive is a drive to Explorer, not a folder.
    v.push(("Drive".into(), WIN_MENU_DRIVE));
    v
}

/// A `.reg` string value: backslashes and quotes escaped.
fn reg_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The text of the `.reg` files: install (keys and values) or uninstall
/// (each key removed with `[-KEY]`).
pub fn windows_reg_text(app: &Path, install: bool) -> String {
    let root = "HKEY_CURRENT_USER\\Software\\Classes";
    let mut out = String::from("Windows Registry Editor Version 5.00\r\n\r\n");
    let menus: [(&str, &[Targets]); 4] = [
        (WIN_MENU_AUDIO, &[Targets::Audio]),
        (WIN_MENU_CHECKSUMS, &[Targets::Checksums]),
        (WIN_MENU_FOLDER, &[Targets::Audio, Targets::Checksums, Targets::Folders]),
        (WIN_MENU_DRIVE, &[Targets::Audio, Targets::Checksums, Targets::Folders]),
    ];
    for (menu, kinds) in menus {
        if !install {
            out.push_str(&format!("[-{root}\\{menu}]\r\n\r\n"));
            continue;
        }
        for (i, a) in ACTIONS.iter().filter(|a| kinds.contains(&a.targets)).enumerate() {
            // Numbered so Explorer keeps the menu's order.
            let key = format!("{root}\\{menu}\\shell\\{:02}{}", i + 1, a.id);
            out.push_str(&format!("[{key}]\r\n@={}\r\n\"MultiSelectModel\"=\"Player\"\r\n\r\n", reg_str(a.label)));
            let cmd = format!("\"{}\" {} \"%1\"", app.display(), app_args(a.id, true).join(" "));
            out.push_str(&format!("[{key}\\command]\r\n@={}\r\n\r\n", reg_str(&cmd)));
        }
    }
    for (target, menu) in win_targets() {
        let key = format!("{root}\\{target}\\shell\\{WIN_VERB}");
        if install {
            out.push_str(&format!(
                "[{key}]\r\n\"MUIVerb\"=\"TaperBench\"\r\n\"Icon\"={}\r\n\"ExtendedSubCommandsKey\"={}\r\n\r\n",
                reg_str(&format!("{},0", app.display())),
                reg_str(menu)
            ));
        } else {
            out.push_str(&format!("[-{key}]\r\n\r\n"));
        }
    }
    out
}

/// UTF-16LE with a byte-order mark, as Regedit writes `.reg` files.
fn utf16_bom(s: &str) -> Vec<u8> {
    let mut v = vec![0xFF, 0xFE];
    for u in s.encode_utf16() {
        v.extend(u.to_le_bytes());
    }
    v
}

fn plan_windows(app: &Path) -> Plan {
    let un = windows_reg_text(app, false);
    // Also delete the keys of versions called TaperTools (see `plan`).
    let header = "Windows Registry Editor Version 5.00\r\n\r\n";
    let legacy = legacy_name(un.strip_prefix(header).unwrap_or(&un));
    Plan {
        reg_install: Some(utf16_bom(&windows_reg_text(app, true))),
        reg_uninstall: Some(utf16_bom(&format!("{un}{legacy}"))),
        ..Default::default()
    }
}

// ---------------------------------------------------------------- Linux

/// Linux file managers' MIME types for each kind of item (Dolphin).
fn linux_mime(t: Targets) -> &'static str {
    match t {
        // `audio/*` covers WAV, FLAC, WavPack, APE, TTA, Shorten, Wave64, CAF and AU.
        Targets::Audio => "audio/*;inode/directory;",
        // Checksum files have no MIME type of their own: most are plain text.
        Targets::Checksums => "text/plain;application/octet-stream;inode/directory;",
        Targets::Folders => "inode/directory;",
    }
}

/// Nemo's list of extensions (`dir` = folders).
fn nemo_extensions(t: Targets) -> String {
    let exts: &[&str] = match t {
        Targets::Audio => AUDIO_EXTENSIONS,
        Targets::Checksums => CHECKSUM_EXTENSIONS,
        Targets::Folders => &[],
    };
    let mut s: String = exts.iter().map(|e| format!("{e};")).collect();
    s.push_str("dir;");
    s
}

/// Quotes a path for an `Exec=` line (Desktop Entry spec): in double
/// quotes, with `"`, `` ` ``, `$` and `\` escaped.
fn exec_quote(p: &Path) -> String {
    let mut s = String::from("\"");
    for c in p.to_string_lossy().chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    // `%` is a field code in Exec lines; a literal one is written `%%`.
    s.replace('%', "%%")
}

fn plan_linux(app: &Path, home: &Path) -> Plan {
    let mut plan = Plan::default();
    let data = home.join(".local/share");
    // GNOME Files (Nautilus) and Caja: one script per item, in a TaperBench
    // folder that shows as a submenu of Scripts. The selection comes as the
    // script's arguments.
    for dir in [data.join("nautilus/scripts/TaperBench"), home.join(".config/caja/scripts/TaperBench")] {
        for a in ACTIONS {
            let script = format!(
                "#!/bin/sh\n# Added by TaperBench (Tools > Right-click menus, or `taper integrate`).\nexec {} {} \"$@\"\n",
                sh_quote(&app.to_string_lossy()),
                app_args(a.id, false).join(" ")
            );
            plan.files.push(PlannedFile { path: dir.join(a.label), contents: script.into_bytes(), executable: true });
        }
        plan.owned.push(dir);
    }
    // Nemo (Cinnamon): one action file per item.
    for a in ACTIONS {
        let path = data.join(format!("nemo/actions/taperbench-{}.nemo_action", a.id));
        let text = format!(
            "[Nemo Action]\nName=TaperBench: {}\nComment={}\nExec={} {} %F\nIcon-Name=audio-x-generic\nSelection=notnone\nExtensions={}\n",
            a.label,
            a.help,
            exec_quote(app),
            app_args(a.id, false).join(" "),
            nemo_extensions(a.targets)
        );
        plan.files.push(PlannedFile { path: path.clone(), contents: text.into_bytes(), executable: false });
        plan.owned.push(path);
    }
    // Dolphin (KDE): service menus, one file per kind of target so each
    // shows only where it applies, both in a TaperBench submenu.
    for (name, t) in [
        ("taperbench-audio", Targets::Audio),
        ("taperbench-checksums", Targets::Checksums),
        ("taperbench-folders", Targets::Folders),
    ] {
        let items: Vec<&MenuAction> = ACTIONS.iter().filter(|a| a.targets == t).collect();
        let mut text = format!(
            "[Desktop Entry]\nType=Service\nMimeType={}\nActions={}\nX-KDE-Submenu=TaperBench\nX-KDE-Priority=TopLevel\n",
            linux_mime(t),
            items.iter().map(|a| format!("tt_{};", a.id)).collect::<String>()
        );
        for a in items {
            text.push_str(&format!(
                "\n[Desktop Action tt_{}]\nName={}\nIcon=audio-x-generic\nExec={} {} %F\n",
                a.id,
                a.label,
                exec_quote(app),
                app_args(a.id, false).join(" ")
            ));
        }
        let path = data.join(format!("kio/servicemenus/{name}.desktop"));
        // Plasma 6 runs only service menus marked executable.
        plan.files.push(PlannedFile { path: path.clone(), contents: text.into_bytes(), executable: true });
        plan.owned.push(path);
    }
    plan
}

// ---------------------------------------------------------------- install

fn remove_owned(p: &Path) -> Result<()> {
    let r = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
    match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::msg(format!("{}: {e}", p.display()))),
        _ => Ok(()),
    }
}

/// Writes the files of `plan` (removing older ones first). Returns the
/// paths written, for the report.
pub fn write_plan(plan: &Plan) -> Result<Vec<PathBuf>> {
    for p in &plan.owned {
        remove_owned(p)?;
    }
    let mut written = Vec::new();
    for f in &plan.files {
        if let Some(dir) = f.path.parent() {
            fs::create_dir_all(dir).map_err(|e| Error::msg(format!("{}: {e}", dir.display())))?;
        }
        fs::write(&f.path, &f.contents).map_err(|e| Error::msg(format!("{}: {e}", f.path.display())))?;
        #[cfg(unix)]
        if f.executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&f.path, fs::Permissions::from_mode(0o755))
                .map_err(|e| Error::msg(format!("{}: {e}", f.path.display())))?;
        }
        written.push(f.path.clone());
    }
    Ok(written)
}

/// Imports a `.reg` file with `reg import` (Windows).
fn reg_import(bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let (file, mut f) = crate::util::create_exclusive(&std::env::temp_dir(), "taperbench-menus-", ".reg")?;
    let written = f.write_all(bytes).and_then(|_| f.sync_all());
    drop(f);
    if let Err(e) = written {
        let _ = fs::remove_file(&file);
        return Err(Error::msg(format!("{}: {e}", file.display())));
    }
    let out = std::process::Command::new(reg_exe()).arg("import").arg(&file).output();
    let _ = fs::remove_file(&file);
    let out = out.map_err(|e| Error::msg(format!("couldn't run reg.exe: {e}")))?;
    if !out.status.success() {
        return Err(Error::msg(format!("reg import failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok(())
}

/// Windows' own reg.exe, by its full path (see [`crate::util::windows_dir`]).
fn reg_exe() -> PathBuf {
    crate::util::windows_dir().join("System32").join("reg.exe")
}

/// The user's home folder.
pub fn home() -> Result<PathBuf> {
    dirs::home_dir().ok_or_else(|| Error::msg("couldn't find your home folder"))
}

/// Adds the right-click menus for this system, pointing at the desktop app
/// `app`. Returns a line per thing written, for the report.
pub fn install(app: &Path) -> Result<Vec<String>> {
    if !app.is_file() {
        return Err(Error::msg(format!("{} isn't the TaperBench desktop app", app.display())));
    }
    let plan = plan(System::current(), app, &home()?);
    let mut report: Vec<String> = write_plan(&plan)?.iter().map(|p| p.display().to_string()).collect();
    if let Some(reg) = &plan.reg_install {
        // Clear older keys first so a removed item doesn't linger.
        if let Some(un) = &plan.reg_uninstall {
            reg_import(un)?;
        }
        reg_import(reg)?;
        report.push("HKEY_CURRENT_USER\\Software\\Classes (TaperBench submenu)".into());
    }
    refresh();
    Ok(report)
}

/// Removes the right-click menus [`install`] added.
pub fn uninstall() -> Result<()> {
    // The app's path doesn't matter for removal.
    let plan = plan(System::current(), Path::new("taperbench"), &home()?);
    for p in &plan.owned {
        remove_owned(p)?;
    }
    if let Some(un) = &plan.reg_uninstall {
        reg_import(un)?;
    }
    refresh();
    Ok(())
}

/// Asks the file manager to notice the change where it caches menus
/// (macOS's services list). Best effort.
fn refresh() {
    if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("/System/Library/CoreServices/pbs").arg("-update").output();
    }
}

/// Whether the menus are installed, and the app they start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    /// Installed; the app path, where it can be read back.
    Installed(Option<PathBuf>),
}

/// Checks whether the menus are installed.
pub fn status() -> Status {
    let Ok(home) = home() else { return Status::NotInstalled };
    match System::current() {
        System::Windows => {
            let key = format!("HKCU\\Software\\Classes\\{WIN_MENU_FOLDER}");
            match std::process::Command::new(reg_exe()).args(["query", &key]).output() {
                Ok(o) if o.status.success() => Status::Installed(None),
                _ => Status::NotInstalled,
            }
        }
        sys => {
            let plan = plan(sys, Path::new("taperbench"), &home);
            let first = plan.files.iter().find(|f| f.path.exists());
            match first {
                None => Status::NotInstalled,
                Some(f) => Status::Installed(app_in_file(&f.path)),
            }
        }
    }
}

/// Reads back the app path from an installed script or workflow.
fn app_in_file(p: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(p).ok()?;
    let line = text.lines().find(|l| l.contains("--action"))?;
    let start = line.find('\'')? + 1;
    let end = start + line[start..].find('\'')?;
    Some(PathBuf::from(&line[start..end]))
}

/// Where the desktop app most likely is, for `taper integrate install`
/// without `--app`: next to this program, then the usual install places.
pub fn find_app() -> Option<PathBuf> {
    let name = if cfg!(windows) { "taperbench.exe" } else { "taperbench" };
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        candidates.push(dir.join(name));
    }
    if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/Applications/TaperBench.app/Contents/MacOS/taperbench"));
        if let Ok(h) = home() {
            candidates.push(h.join("Applications/TaperBench.app/Contents/MacOS/taperbench"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

// ---------------------------------------------------------------- gather

/// Collects the files of separate starts of the same menu item into one
/// list. Explorer starts `taperbench --action len --gather -- FILE` once per
/// selected file, all at nearly the same moment.
///
/// Each start drops its file's path into a spool folder. The first one to
/// claim the folder's `leader` file waits until no more paths arrive (a
/// moment of quiet, at most a few seconds), takes them all and returns
/// `Some(list)`: that process opens the window. The others return `None`
/// once their path has been taken, and should exit quietly. A start whose
/// path is still there after the leader finished becomes the next leader,
/// so no file is lost if it arrived late.
pub fn gather(action: &str, paths: Vec<PathBuf>) -> Option<Vec<PathBuf>> {
    let spool = std::env::temp_dir().join(format!("taperbench-gather-{}", crate::util::safe_file_name(action, '_')));
    gather_in(&spool, paths, Duration::from_millis(400))
}

/// [`gather`], with the spool folder and the quiet time to wait for.
pub fn gather_in(spool: &Path, paths: Vec<PathBuf>, quiet: Duration) -> Option<Vec<PathBuf>> {
    if fs::create_dir_all(spool).is_err() {
        return Some(paths);
    }
    let Some(text) = paths.iter().map(|p| p.to_str()).collect::<Option<Vec<&str>>>().map(|v| v.join("\n")) else {
        // A name that isn't valid Unicode can't go through the spool file.
        return Some(paths);
    };
    // A unique name: the time (some systems only count microseconds), the
    // process, and a counter for starts within one process. Written under
    // another name and renamed, so the leader never reads half a file.
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stem = format!("{nanos:024}-{}-{n}", std::process::id());
    let (tmp, mine) = (spool.join(format!("{stem}.tmp")), spool.join(format!("{stem}.path")));
    if fs::write(&tmp, &text).is_err() || fs::rename(&tmp, &mine).is_err() {
        let _ = fs::remove_file(&tmp);
        return Some(paths);
    }
    let leader = spool.join("leader");
    let started = Instant::now();
    loop {
        // Taken by a leader: that process opens the window.
        if !mine.exists() {
            return None;
        }
        match fs::OpenOptions::new().write(true).create_new(true).open(&leader) {
            Ok(_) => {
                let list = collect_spool(spool, quiet);
                let _ = fs::remove_file(&leader);
                // Our own path may have gone to a leader just before we
                // claimed the folder; then there is nothing left to do.
                return if list.is_empty() { None } else { Some(list) };
            }
            Err(_) => {
                // A leader that crashed would block every later start.
                let stale = fs::metadata(&leader)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age > Duration::from_secs(30));
                if stale {
                    let _ = fs::remove_file(&leader);
                    continue;
                }
            }
        }
        if started.elapsed() > Duration::from_secs(15) {
            let _ = fs::remove_file(&mine);
            return Some(paths);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The leader's part: wait for `quiet` with no new paths, then read and
/// remove them all, oldest first.
fn collect_spool(spool: &Path, quiet: Duration) -> Vec<PathBuf> {
    let list = || -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(spool)
            .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "path")).collect())
            .unwrap_or_default();
        v.sort();
        v
    };
    let started = Instant::now();
    let (mut count, mut since) = (list().len(), Instant::now());
    while since.elapsed() < quiet && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
        let n = list().len();
        if n != count {
            (count, since) = (n, Instant::now());
        }
    }
    let mut out = Vec::new();
    for f in list() {
        if let Ok(text) = fs::read_to_string(&f) {
            out.extend(text.lines().filter(|l| !l.is_empty()).map(PathBuf::from));
        }
        let _ = fs::remove_file(&f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_a_unique_id() {
        let mut ids: Vec<&str> = ACTIONS.iter().map(|a| a.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), ACTIONS.len());
        assert!(action("verify").is_some_and(|a| a.targets == Targets::Checksums));
        assert!(action("nope").is_none());
        assert!(action("import").is_some_and(|a| a.targets == Targets::Folders));
    }

    #[test]
    fn linux_plan_covers_each_file_manager() {
        let app = Path::new("/opt/Taper Bench/taperbench");
        let plan = plan(System::Linux, app, Path::new("/home/u"));
        let script = plan
            .files
            .iter()
            .find(|f| f.path == Path::new("/home/u/.local/share/nautilus/scripts/TaperBench/Verify checksums"))
            .unwrap();
        assert!(script.executable);
        let text = String::from_utf8(script.contents.clone()).unwrap();
        assert!(text.starts_with("#!/bin/sh\n"));
        assert!(text.contains("exec '/opt/Taper Bench/taperbench' --action verify -- \"$@\""), "{text}");
        assert!(plan.files.iter().any(|f| f.path.starts_with("/home/u/.config/caja/scripts/TaperBench")));
        let nemo = plan
            .files
            .iter()
            .find(|f| f.path.ends_with("nemo/actions/taperbench-flac.nemo_action"))
            .map(|f| String::from_utf8(f.contents.clone()).unwrap())
            .unwrap();
        assert!(nemo.contains("Exec=\"/opt/Taper Bench/taperbench\" --action flac -- %F\n"), "{nemo}");
        assert!(nemo
            .contains("Extensions=wav;wave;aif;aiff;aifc;flac;wv;ape;shn;tta;m4a;w64;au;snd;caf;dsf;dff;wsd;dir;\n"));
        let dolphin =
            plan.files.iter().find(|f| f.path.ends_with("kio/servicemenus/taperbench-checksums.desktop")).unwrap();
        assert!(dolphin.executable);
        let d = String::from_utf8(dolphin.contents.clone()).unwrap();
        assert!(d.contains("Actions=tt_verify;\n"), "{d}");
        let folders =
            plan.files.iter().find(|f| f.path.ends_with("kio/servicemenus/taperbench-folders.desktop")).unwrap();
        let d = String::from_utf8(folders.contents.clone()).unwrap();
        assert!(d.contains("MimeType=inode/directory;\nActions=tt_import;\n"), "{d}");
        let nemo = plan.files.iter().find(|f| f.path.ends_with("nemo/actions/taperbench-import.nemo_action")).unwrap();
        assert!(String::from_utf8(nemo.contents.clone()).unwrap().contains("Extensions=dir;\n"));
        assert!(d.contains("X-KDE-Submenu=TaperBench"));
        // Everything written is removed again on uninstall.
        for f in &plan.files {
            assert!(plan.owned.iter().any(|o| f.path.starts_with(o)), "{}", f.path.display());
        }
    }

    #[test]
    fn exec_lines_escape_special_characters() {
        assert_eq!(exec_quote(Path::new("/a/100% \"x\"/$b")), r#""/a/100%% \"x\"/\$b""#);
        assert_eq!(sh_quote("it's"), r#"'it'\''s'"#);
    }

    #[test]
    fn macos_plan_writes_a_quick_action_per_item() {
        let app = Path::new("/Applications/TaperBench.app/Contents/MacOS/taperbench");
        let plan = plan(System::MacOs, app, Path::new("/Users/u"));
        // Each Quick Action, and the same one under the old name TaperTools.
        assert_eq!(plan.owned.len(), 2 * ACTIONS.len());
        assert!(plan
            .owned
            .contains(&PathBuf::from("/Users/u/Library/Services/TaperTools - Test audio files.workflow")));
        let wf = plan
            .files
            .iter()
            .find(|f| f.path.ends_with("TaperBench - Test audio files.workflow/Contents/document.wflow"))
            .map(|f| String::from_utf8(f.contents.clone()).unwrap())
            .unwrap();
        assert!(wf.contains(
            "<string>'/Applications/TaperBench.app/Contents/MacOS/taperbench' --action test -- \"$@\" &gt;/dev/null 2&gt;&amp;1 &amp;\n</string>"
        ), "{wf}");
        assert!(wf.contains("<string>com.apple.Automator.servicesMenu</string>"));
        let info = plan
            .files
            .iter()
            .find(|f| f.path.ends_with("TaperBench - Verify checksums.workflow/Contents/Info.plist"))
            .map(|f| String::from_utf8(f.contents.clone()).unwrap())
            .unwrap();
        assert!(info.contains("<string>TaperBench - Verify checksums</string>"));
        assert!(info.contains("<string>public.folder</string>"));
        // The app path is read back for `status`.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("document.wflow");
        fs::write(&p, &wf).unwrap();
        assert_eq!(app_in_file(&p), Some(app.to_path_buf()));
    }

    #[test]
    fn windows_uninstall_also_removes_the_old_tapertools_keys() {
        let app = Path::new(r"C:\Program Files\TaperBench\taperbench.exe");
        let bytes = plan(System::Windows, app, Path::new("C:\\Users\\u")).reg_uninstall.unwrap();
        let units: Vec<u16> = bytes[2..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let un = String::from_utf16(&units).unwrap();
        assert_eq!(un.matches("Windows Registry Editor").count(), 1);
        assert!(un.contains("[-HKEY_CURRENT_USER\\Software\\Classes\\TaperBench.AudioMenu]"));
        assert!(un.contains("[-HKEY_CURRENT_USER\\Software\\Classes\\TaperTools.AudioMenu]"));
        assert!(un.contains("[-HKEY_CURRENT_USER\\Software\\Classes\\Directory\\shell\\TaperTools]"));
    }

    #[test]
    fn windows_reg_file_adds_and_removes_the_submenu() {
        let app = Path::new(r"C:\Program Files\TaperBench\taperbench.exe");
        let text = windows_reg_text(app, true);
        assert!(text.starts_with("Windows Registry Editor Version 5.00\r\n"));
        assert!(text.contains(
            "[HKEY_CURRENT_USER\\Software\\Classes\\SystemFileAssociations\\.flac\\shell\\TaperBench]\r\n\"MUIVerb\"=\"TaperBench\"\r\n"
        ));
        assert!(text.contains("\"ExtendedSubCommandsKey\"=\"TaperBench.ChecksumMenu\""));
        assert!(text.contains(
            "[HKEY_CURRENT_USER\\Software\\Classes\\TaperBench.AudioMenu\\shell\\03test\\command]\r\n@=\"\\\"C:\\\\Program Files\\\\TaperBench\\\\taperbench.exe\\\" --action test --gather -- \\\"%1\\\"\"\r\n"
        ), "{text}");
        // The folder menu has every item; the checksum menu only Verify.
        assert_eq!(text.matches("TaperBench.FolderMenu\\shell\\").count(), ACTIONS.len() * 2);
        assert_eq!(text.matches("TaperBench.ChecksumMenu\\shell\\").count(), 2);
        let un = windows_reg_text(app, false);
        assert!(un.contains("[-HKEY_CURRENT_USER\\Software\\Classes\\TaperBench.AudioMenu]"));
        assert!(un.contains("[-HKEY_CURRENT_USER\\Software\\Classes\\Directory\\shell\\TaperBench]"));
        // A disc in its drive gets the menu too, as a drive.
        assert_eq!(text.matches("TaperBench.DriveMenu\\shell\\").count(), ACTIONS.len() * 2);
        assert!(text.contains("[HKEY_CURRENT_USER\\Software\\Classes\\Drive\\shell\\TaperBench]"));
        assert!(un.contains("[-HKEY_CURRENT_USER\\Software\\Classes\\Drive\\shell\\TaperBench]"));
        assert!(!un.contains("command"));
        let bytes = plan(System::Windows, app, Path::new("C:\\Users\\u")).reg_install.unwrap();
        assert_eq!(&bytes[..4], &[0xFF, 0xFE, b'W', 0]);
    }

    #[test]
    fn install_and_uninstall_write_and_remove_files() {
        let dir = tempfile::tempdir().unwrap();
        let plan = plan(System::Linux, Path::new("/usr/bin/taperbench"), dir.path());
        let written = write_plan(&plan).unwrap();
        assert_eq!(written.len(), plan.files.len());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = fs::metadata(&written[0]).unwrap().permissions().mode();
            assert_eq!(m & 0o111, 0o111);
        }
        assert_eq!(app_in_file(&written[0]), Some(PathBuf::from("/usr/bin/taperbench")));
        for p in &plan.owned {
            remove_owned(p).unwrap();
        }
        assert!(plan.files.iter().all(|f| !f.path.exists()));
        // Removing what isn't there is fine.
        remove_owned(&dir.path().join("missing")).unwrap();
    }

    #[test]
    fn separate_starts_are_gathered_into_one_list() {
        let dir = tempfile::tempdir().unwrap();
        let spool = dir.path().join("spool");
        let handles: Vec<_> = (0..6)
            .map(|i| {
                let spool = spool.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(i * 20));
                    gather_in(&spool, vec![PathBuf::from(format!("/f/{i}.flac"))], Duration::from_millis(300))
                })
            })
            .collect();
        let results: Vec<Option<Vec<PathBuf>>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let leaders: Vec<&Vec<PathBuf>> = results.iter().flatten().collect();
        let mut all: Vec<PathBuf> = leaders.iter().flat_map(|v| v.iter().cloned()).collect();
        all.sort();
        assert_eq!(all, (0..6).map(|i| PathBuf::from(format!("/f/{i}.flac"))).collect::<Vec<_>>());
        assert_eq!(leaders.len(), 1, "{results:?}");
        assert!(!spool.join("leader").exists());
    }
}
