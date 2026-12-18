use std::path::Path;
use std::process::Command;

fn taper(args: &[&str], cwd: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_taper")).args(args).current_dir(cwd).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn write_cd_wav(path: &Path, data_len: usize, seed: u8) {
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&44100u32.to_le_bytes());
    h.extend_from_slice(&176400u32.to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(data_len as u32).to_le_bytes());
    h.extend((0..data_len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)));
    std::fs::write(path, h).unwrap();
}

#[test]
fn encode_checksum_fix_workflow() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write_cd_wav(&d.join("show d1t01.wav"), 2352 * 100 + 4, 1);
    write_cd_wav(&d.join("show d1t02.wav"), 2352 * 80 + 8, 2);

    let (ok, out) = taper(&["fix", "--check", "."], d);
    assert!(!ok, "SBEs should be reported: {out}");
    assert!(out.contains("SBE"), "{out}");

    let (ok, out) = taper(&["fix", "-d", "fixed", "."], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["fix", "--check", "fixed"], d);
    assert!(ok, "{out}");

    let (ok, out) = taper(&["encode", "-d", "flac", "--ffp", "--md5", "fixed"], d);
    assert!(ok, "{out}");
    assert!(d.join("flac/flac.ffp").exists() && d.join("flac/flac.md5").exists(), "{out}");

    let (ok, out) = taper(&["test", "flac"], d);
    assert!(ok && out.contains("All files passed"), "{out}");

    let (ok, out) = taper(&["checksum", "verify", "flac/flac.ffp", "flac/flac.md5"], d);
    assert!(ok && out.contains("2 OK, 0 problem(s)"), "{out}");

    let (ok, out) = taper(&["checksum", "create", "-t", "st5", "flac"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["checksum", "verify", "flac"], d);
    assert!(ok, "{out}");

    let (ok, out) = taper(&["torrent", "create", "flac", "-t", "http://tracker.example/announce", "--private"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["torrent", "verify", "flac.torrent"], d);
    assert!(ok && out.contains("All files are complete"), "{out}");

    // Never overwrites the originals, even with --force.
    let (ok, out) = taper(&["fix", ".", "--suffix", "", "--force"], d);
    assert!(!ok && out.contains("also being read"), "{out}");
}

#[test]
fn tags_set_show_and_copy_on_convert() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write_cd_wav(&d.join("gd77 d1t01.wav"), 2352 * 30, 1);
    write_cd_wav(&d.join("gd77 d1t02.wav"), 2352 * 30, 2);
    let (ok, out) = taper(&["encode", "."], d);
    assert!(ok, "{out}");
    std::fs::write(d.join("titles.txt"), "Scarlet Begonias\nFire on the Mountain\n").unwrap();
    let (ok, out) = taper(
        &[
            "tags",
            "set",
            "gd77 d1t01.flac",
            "gd77 d1t02.flac",
            "--artist",
            "Grateful Dead",
            "--date",
            "1977-05-08",
            "--venue",
            "Barton Hall",
            "--titles",
            "titles.txt",
            "--number",
            "--field",
            "LINEAGE=SBD > Cassette",
        ],
        d,
    );
    assert!(ok, "{out}");
    let (ok, out) = taper(&["tags", "show", "gd77 d1t02.flac"], d);
    assert!(ok, "{out}");
    for want in ["Fire on the Mountain", "Grateful Dead", "2/2", "Barton Hall", "SBD > Cassette"] {
        assert!(out.contains(want), "missing {want}: {out}");
    }
    // Converting keeps the tags.
    let (ok, out) = taper(&["convert", "-f", "wv", "-d", "wv", "gd77 d1t02.flac"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["tags", "show", "wv/gd77 d1t02.wv"], d);
    assert!(ok && out.contains("Fire on the Mountain") && out.contains("Barton Hall"), "{out}");
    // Wrong number of titles is refused.
    std::fs::write(d.join("one.txt"), "Only one\n").unwrap();
    let (ok, out) = taper(&["tags", "set", "gd77 d1t01.flac", "gd77 d1t02.flac", "--titles", "one.txt"], d);
    assert!(!ok, "{out}");
}

fn taper_env(args: &[&str], cwd: &Path, cfg: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_taper"))
        .args(args)
        .current_dir(cwd)
        .env("TAPERBENCH_CONFIG_DIR", cfg)
        .env_remove("SETLISTFM_API_KEY")
        .env_remove("PHISHNET_API_KEY")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

/// Setlists saved on this computer are used without going online, and the
/// sources list names the fan sites.
#[test]
fn setlist_sources_and_saved_copies() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = tempfile::tempdir().unwrap();
    let d = dir.path();
    let (ok, out) = taper_env(&["setlist", "--sources"], d, cfg.path());
    assert!(ok && out.contains("elgoose") && out.contains("phish.net") && out.contains("setlist.fm"), "{out}");

    let saved = cfg.path().join("setlists/lookups/elgoose/goose");
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::write(
        saved.join("2023-12-31.json"),
        r#"[{"source":"El Goose","artist":"Goose","date":"2023-12-31","venue":"Madison Square Garden","city":"New York, NY",
            "tour":null,"info":"First MSG show.","url":"https://elgoose.net/setlists/goose-december-31-2023.html",
            "sets":[{"name":"Set 1","songs":[{"name":"Arcadia","segue":true,"cover_of":null,"guest":null,"info":"with horns"},
                                             {"name":"Hot Tea","segue":false,"cover_of":null,"guest":null,"info":null}]}]}]"#,
    )
    .unwrap();
    let (ok, out) = taper_env(&["setlist", "Goose", "2023-12-31"], d, cfg.path());
    assert!(ok, "{out}");
    for want in [
        "saved on this computer",
        "Madison Square Garden",
        "Arcadia >",
        "Arcadia: with horns",
        "First MSG show.",
        "Source: El Goose",
    ] {
        assert!(out.contains(want), "missing {want:?} in\n{out}");
    }
    let (ok, out) = taper_env(&["setlist", "--url", "not a link"], d, cfg.path());
    assert!(!ok && out.contains("http"), "{out}");
}

#[test]
fn profile_name_and_infofile_workflow() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = tempfile::tempdir().unwrap();
    let d = dir.path();
    let show = d.join("raw show");
    std::fs::create_dir(&show).unwrap();
    write_cd_wav(&show.join("Track 1.wav"), 2352 * 75 * 3, 1);
    write_cd_wav(&show.join("Track 2.wav"), 2352 * 75 * 2, 2);
    let (ok, out) = taper_env(&["encode", "raw show"], d, cfg.path());
    assert!(ok, "{out}");
    for f in ["Track 1.wav", "Track 2.wav"] {
        std::fs::remove_file(show.join(f)).unwrap();
    }

    let (ok, out) = taper_env(
        &[
            "profile",
            "set",
            "rig",
            "--taper",
            "Betty",
            "--email",
            "b@example.com",
            "--source",
            "Schoeps MK4 > MixPre-6",
            "--folder-tags",
            "aud,schoeps,flac16",
            "--setlistfm-key",
            "secret",
        ],
        d,
        cfg.path(),
    );
    assert!(ok, "{out}");
    let (_, out) = taper_env(&["profile", "show"], d, cfg.path());
    assert!(out.contains("rig (default)") && out.contains("Betty") && out.contains("(set)"), "{out}");
    assert!(!out.contains("secret"), "API keys must not be printed: {out}");

    // archive.org keys saved in the file by older versions are removed from
    // it (uploads keep them in the system keychain), and the option is gone.
    let file = cfg.path().join("profiles.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let old =
        text.replace("setlistfm_key =", "archive_access_key = \"AK\"\narchive_secret_key = \"SK\"\nsetlistfm_key =");
    assert!(old.contains("archive_secret_key"), "{old}");
    std::fs::write(&file, old).unwrap();
    let (ok, out) = taper_env(&["profile", "list"], d, cfg.path());
    assert!(ok && out.contains("rig"), "{out}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("archive_") && text.contains("Betty") && text.contains("secret"), "{text}");
    let (ok, out) = taper_env(&["profile", "set", "rig", "--archive-secret-key", "x"], d, cfg.path());
    assert!(!ok, "{out}");

    let (ok, out) = taper_env(&["abbr", "Grateful Dead"], d, cfg.path());
    assert!(ok && out.contains("gd (built-in list)"), "{out}");
    let (ok, out) = taper_env(&["abbr", "Tea Leaf Green", "--set", "tlg"], d, cfg.path());
    assert!(ok, "{out}");
    let (_, out) = taper_env(&["abbr", "tea leaf green"], d, cfg.path());
    assert!(out.contains("tlg (your list)"), "{out}");

    let (ok, out) = taper_env(
        &["name", "raw show", "--artist", "Grateful Dead", "--date", "5/8/77", "--rename-folder"],
        d,
        cfg.path(),
    );
    assert!(ok, "{out}");
    let folder = d.join("gd1977-05-08.aud.schoeps.flac16");
    assert!(folder.join("gd1977-05-08d1t01.flac").exists(), "{out}");
    assert!(folder.join("gd1977-05-08d1t02.flac").exists());

    // Renames that only change case work, folder included (on macOS and
    // Windows the old and new names are the same file).
    let upper = d.join("GD1977-05-08.AUD.SCHOEPS.FLAC16");
    std::fs::rename(&folder, &upper).unwrap();
    for t in ["01", "02"] {
        std::fs::rename(upper.join(format!("gd1977-05-08d1t{t}.flac")), upper.join(format!("GD1977-05-08D1T{t}.flac")))
            .unwrap();
    }
    let (ok, out) = taper_env(
        &[
            "name",
            "GD1977-05-08.AUD.SCHOEPS.FLAC16",
            "--artist",
            "Grateful Dead",
            "--date",
            "1977/05/08",
            "--rename-folder",
        ],
        d,
        cfg.path(),
    );
    assert!(ok, "{out}");
    let names = |p: &Path| -> Vec<String> {
        let mut v: Vec<String> =
            std::fs::read_dir(p).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    assert!(names(d).contains(&"gd1977-05-08.aud.schoeps.flac16".to_string()), "{out}");
    assert_eq!(names(&folder), ["gd1977-05-08d1t01.flac", "gd1977-05-08d1t02.flac"], "{out}");

    let (ok, out) = taper_env(&["checksum", "create", "-t", "ffp", "gd1977-05-08.aud.schoeps.flac16"], d, cfg.path());
    assert!(ok, "{out}");
    let (ok, out) = taper_env(
        &[
            "infofile",
            "gd1977-05-08.aud.schoeps.flac16",
            "--artist",
            "Grateful Dead",
            "--venue",
            "Barton Hall",
            "--city",
            "Ithaca, NY",
            "--no-setlist",
            "--checksums",
            "--note",
            "Great show.",
            "--write-tags",
        ],
        d,
        cfg.path(),
    );
    assert!(ok, "{out}");
    let text = std::fs::read_to_string(folder.join("gd1977-05-08.aud.schoeps.flac16.txt")).unwrap();
    for want in [
        "Grateful Dead\n1977-05-08\nBarton Hall\nIthaca, NY\n",
        "Source: Schoeps MK4 > MixPre-6",
        "Recorded by: Betty (b@example.com)",
        "01. ? [0:03]",
        "Total time: 0:05",
        "Great show.",
        "gd1977-05-08d1t01.flac:",
    ] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    let (_, out) =
        taper_env(&["tags", "show", "gd1977-05-08.aud.schoeps.flac16/gd1977-05-08d1t02.flac"], d, cfg.path());
    assert!(out.contains("Barton Hall") && out.contains("1977-05-08"), "{out}");
    // Without --force an existing info file is kept.
    let (ok, _) = taper_env(&["infofile", "gd1977-05-08.aud.schoeps.flac16", "--no-setlist"], d, cfg.path());
    assert!(!ok);
}

#[test]
fn process_levels_and_polywav_commands() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write_cd_wav(&d.join("t1.wav"), 2352 * 75 * 2, 3);
    write_cd_wav(&d.join("t2.wav"), 2352 * 75 * 2, 4);
    let (ok, out) = taper(
        &[
            "process",
            "t1.wav",
            "t2.wav",
            "--fade-in",
            "0.5",
            "--fade-out",
            "1",
            "--eq",
            "highpass:40",
            "--normalize",
            "lufs:-18",
            "--true-peak",
            "-1",
            "-f",
            "flac",
            "--dither",
            "shaped",
        ],
        d,
    );
    assert!(ok, "{out}");
    assert!(out.contains("faded in") && out.contains("faded out"), "{out}");
    assert!(d.join("t1-processed.flac").exists() && d.join("t2-processed.flac").exists());
    let (ok, out) = taper(&["levels", "t1-processed.flac", "t2-processed.flac"], d);
    assert!(ok, "{out}");
    assert!(out.contains("(all)"), "{out}");
    let (ok, out) = taper(&["process", "t1.wav"], d);
    assert!(!ok && out.contains("nothing to do"), "{out}");
    // A WAV output stays untagged for trading, whatever the case of its
    // name, even from a tagged source.
    let (ok, out) = taper(&["tags", "set", "t1-processed.flac", "--artist", "Test Band"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["process", "t1-processed.flac", "--fade-in", "0.5", "--combine", "-o", "out.WAV"], d);
    assert!(ok, "{out}");
    let wav = std::fs::read(d.join("out.WAV")).unwrap();
    assert!(wav.starts_with(b"RIFF"), "{out}");
    assert!(!wav.windows(4).any(|w| w.eq_ignore_ascii_case(b"id3 ")), "out.WAV got an ID3 chunk");

    // A 4-channel file: split ISO tracks and a pair.
    let (ok, out) = taper(&["polywav", "split", "t1.wav", "-c", "2", "-g", "1,2"], d);
    assert!(ok, "{out}");
    assert!(d.join("t1_2.wav").exists() && d.join("t1_1-2.wav").exists(), "{out}");
    let (ok, out) = taper(&["polywav", "info", "t1.wav"], d);
    assert!(ok && out.contains("2 ch"), "{out}");
    let (ok, out) = taper(&["process", "t1.wav", "-c", "3"], d);
    assert!(!ok && out.contains("doesn't exist"), "{out}");
}

#[test]
fn tracks_width_and_combine() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write_cd_wav(&d.join("st.wav"), 2352 * 75, 5);
    let (ok, out) = taper(&["process", "st.wav", "-t", "1,eq=low-shelf:200:+3", "-t", "2,pan=C", "-w", "0.8"], d);
    assert!(ok, "{out}");
    assert!(d.join("st-processed.wav").exists());
    let (ok, out) = taper(&["polywav", "split", "st.wav"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["process", "--combine", "st_1.wav", "st_2.wav", "-o", "back.flac"], d);
    assert!(ok, "{out}");
    assert!(out.contains("st_1.wav + st_2.wav"), "{out}");
    // Split and recombined hard left/right: identical audio.
    let (ok, out) = taper(&["cmp", "st.wav", "back.flac"], d);
    assert!(ok, "{out}");
    let (ok, out) =
        taper(&["process", "st.wav", "--recenter", "80", "--recenter-bands", "--mono-bass", "100", "--force"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["process", "st.wav", "--recenter=200", "--force"], d);
    assert!(!ok && out.contains("out of range"), "{out}");
    let (ok, out) = taper(&["process", "st.wav", "--mono-bass", "100"], d);
    assert!(!ok && out.contains("--recenter"), "{out}");
    let (ok, out) = taper(&["process", "st.wav", "-t", "1,wobble"], d);
    assert!(!ok && out.contains("unknown track setting"), "{out}");
}

/// Build the test plugin (VST3 and CLAP in one library) and return it.
fn gain_plugin() -> std::path::PathBuf {
    // Built once: tests run in parallel, and a second build can replace
    // the library while another test is copying it.
    static P: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    P.get_or_init(build_gain_plugin).clone()
}

fn build_gain_plugin() -> std::path::PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = root.join("target/test-plugin");
    let st = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--manifest-path"])
        .arg(root.join("crates/test-plugin/Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .status()
        .unwrap();
    assert!(st.success());
    let lib = if cfg!(windows) {
        "taperbench_test_plugin.dll"
    } else if cfg!(target_os = "macos") {
        "libtaperbench_test_plugin.dylib"
    } else {
        "libtaperbench_test_plugin.so"
    };
    target.join("debug").join(lib)
}

#[test]
fn plugin_scan_survives_broken_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let plugs = d.join("plugs");
    std::fs::create_dir(&plugs).unwrap();
    std::fs::copy(gain_plugin(), plugs.join("Gain.vst3")).unwrap();
    std::fs::write(plugs.join("Broken.vst3"), b"not a plugin").unwrap();
    // The test library is a CLAP plugin too, and a VST2 one.
    std::fs::copy(gain_plugin(), plugs.join("Gain.clap")).unwrap();
    let vst2 = if cfg!(windows) {
        "Gain.dll"
    } else if cfg!(target_os = "macos") {
        "Gain.vst"
    } else {
        "Gain.so"
    };
    std::fs::copy(gain_plugin(), plugs.join(vst2)).unwrap();
    std::fs::write(plugs.join("Broken.clap"), b"not a plugin").unwrap();
    let (ok, out) = taper(&["plugins", "list", "-p", plugs.to_str().unwrap()], d);
    assert!(ok, "{out}");
    assert!(out.contains("Gain"), "{out}");
    assert!(out.contains("skipped") && out.contains("Broken.vst3"), "{out}");
    assert!(out.contains("Gain (CLAP)") && out.contains("Delayed Gain (CLAP)"), "{out}");
    assert!(out.lines().any(|l| l.contains("Gain (CLAP)") && l.contains("CLAP ")), "{out}");
    assert!(!out.contains("Test Synth"), "instruments aren't listed: {out}");
    assert!(out.lines().any(|l| l.contains("Gain (VST2)") && l.contains("VST2 ")), "{out}");
    assert!(out.contains("Broken.clap"), "{out}");
    write_cd_wav(&d.join("t.wav"), 2352 * 75, 6);
    for (bundle, out_name) in
        [("Gain.vst3", "t-processed.wav"), ("Gain.clap", "t-processed.wav"), (vst2, "t-processed.wav")]
    {
        let _ = std::fs::remove_file(d.join(out_name));
        let gain = plugs.join(bundle);
        let spec = format!("{}|Gain=0.5", gain.display());
        let (ok, out) = taper(&["process", "t.wav", "--plugin", &spec], d);
        assert!(ok, "{bundle}: {out}");
        assert!(d.join(out_name).exists(), "{bundle}");
    }
}

/// A plugin folder of your own is searched from then on, deep inside too
/// (installers nest bundles under vendor and product folders), and its
/// plugins load by name, like those in the standard folders.
#[test]
fn your_own_plugin_folders() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = tempfile::tempdir().unwrap();
    let d = dir.path();
    let plugs = d.join("My Plugins");
    let deep = plugs.join("Vendor/Product/1.0/x64");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::copy(gain_plugin(), deep.join("Gain.clap")).unwrap();
    let folder = plugs.to_str().unwrap();

    let (ok, out) = taper_env(&["plugins", "add-folder", folder], d, cfg.path());
    assert!(ok && out.contains("Added"), "{out}");
    let (ok, out) = taper_env(&["plugins", "add-folder", folder], d, cfg.path());
    assert!(ok && out.contains("already"), "{out}");
    let (ok, out) = taper_env(&["plugins", "add-folder", "no such folder"], d, cfg.path());
    assert!(!ok, "{out}");
    let (ok, out) = taper_env(&["plugins", "folders"], d, cfg.path());
    assert!(ok && out.lines().any(|l| l.contains(folder) && l.contains("(yours)")), "{out}");

    let (ok, out) = taper_env(&["plugins", "list"], d, cfg.path());
    assert!(ok && out.contains("Delayed Gain (CLAP)"), "{out}");
    write_cd_wav(&d.join("t.wav"), 2352 * 75, 6);
    let (ok, out) = taper_env(&["process", "t.wav", "--plugin", "Gain (CLAP)|Gain=0.5"], d, cfg.path());
    assert!(ok && d.join("t-processed.wav").exists(), "{out}");

    let (ok, out) = taper_env(&["plugins", "remove-folder", folder], d, cfg.path());
    assert!(ok && out.contains("Removed"), "{out}");
    let (ok, out) = taper_env(&["plugins", "remove-folder", folder], d, cfg.path());
    assert!(!ok, "{out}");
    let (_, out) = taper_env(&["plugins", "list"], d, cfg.path());
    assert!(!out.contains("Delayed Gain (CLAP)"), "{out}");
}

/// A plugin that crashes when loaded is tried in a helper copy first, so
/// TaperBench reports it instead of crashing.
#[test]
fn plugin_that_crashes_on_load_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let gain = d.join("Gain.vst3");
    std::fs::copy(gain_plugin(), &gain).unwrap();
    write_cd_wav(&d.join("t.wav"), 2352 * 75, 6);
    let run = |args: &[&str], crash: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_taper"));
        c.args(args).current_dir(d);
        if crash {
            c.env("TAPERBENCH_TEST_PLUGIN_CRASH", "1");
        }
        let out = c.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        (out.status, text)
    };
    let g = gain.to_str().unwrap();
    let (st, out) = run(&["plugins", "params", g], false);
    assert!(st.success(), "{out}");
    assert!(out.contains("Gain"), "{out}");
    for args in [vec!["plugins", "params", g], vec!["process", "t.wav", "--plugin", g]] {
        let (st, out) = run(&args, true);
        // An ordinary failure with a message, not a crash of taper itself.
        assert!(matches!(st.code(), Some(c) if c != 0), "{out}");
        assert!(out.contains("crashed when TaperBench tried it"), "{out}");
    }
    assert!(!d.join("t-processed.wav").exists());
}

#[test]
fn clips_command_finds_flat_tops() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // Stereo 16-bit, 44.1 cycles (89 flat tops): left is a sine at four times full scale (hard
    // clipped), right is quiet.
    let frames = 4410;
    let mut data = Vec::new();
    for i in 0..frames {
        let s = (2.0 * std::f64::consts::PI * 441.0 * i as f64 / 44100.0).sin();
        let l = (s * 4.0 * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        let r = (s * 0.1 * 32768.0).round() as i16;
        data.extend_from_slice(&l.to_le_bytes());
        data.extend_from_slice(&r.to_le_bytes());
    }
    write_cd_wav(&d.join("hot.wav"), data.len(), 0);
    let mut bytes = std::fs::read(d.join("hot.wav")).unwrap();
    bytes.truncate(44);
    bytes.extend_from_slice(&data);
    std::fs::write(d.join("hot.wav"), bytes).unwrap();
    write_cd_wav(&d.join("quiet.wav"), 2352 * 10, 0);
    // Quiet: halve every sample so nothing is near full scale.
    let mut q = std::fs::read(d.join("quiet.wav")).unwrap();
    for c in q[44..].chunks_exact_mut(2) {
        let v = i16::from_le_bytes([c[0], c[1]]) / 2;
        c.copy_from_slice(&v.to_le_bytes());
    }
    std::fs::write(d.join("quiet.wav"), q).unwrap();

    let (ok, out) = taper(&["clips", "--list", "hot.wav"], d);
    assert!(!ok, "clipped file should fail: {out}");
    assert!(out.contains("hot.wav: 89 clips"), "{out}");
    assert!(out.contains("ch  1"), "{out}");
    let (ok, out) = taper(&["clips", "quiet.wav"], d);
    assert!(ok && out.contains("no clipping"), "{out}");
}

/// Some plugins (Native Instruments' Qt-based ones) crash in their own
/// clean-up code when the process exits. That must not lose the scan
/// result or make `process` fail. Linux only: it needs a C compiler to
/// build a plugin that crashes at exit.
#[cfg(target_os = "linux")]
#[test]
fn plugin_that_crashes_at_exit() {
    let Ok(st) = Command::new("cc").arg("--version").output() else { return };
    if !st.status.success() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let plugs = d.join("plugs");
    std::fs::create_dir(&plugs).unwrap();
    let gain = gain_plugin();
    // A wrapper around the gain plugin with a destructor that segfaults.
    let src = d.join("crashy.c");
    std::fs::write(
        &src,
        r#"
#include <dlfcn.h>
static void *h;
static void *sym(const char *n) {
    if (!h) h = dlopen(GAIN, RTLD_NOW | RTLD_LOCAL);
    return h ? dlsym(h, n) : 0;
}
void *GetPluginFactory(void) { void *(*f)(void) = sym("GetPluginFactory"); return f ? f() : 0; }
_Bool ModuleEntry(void *p) { _Bool (*f)(void *) = sym("ModuleEntry"); return f ? f(p) : 1; }
_Bool ModuleExit(void) { _Bool (*f)(void) = sym("ModuleExit"); return f ? f() : 1; }
__attribute__((destructor)) static void boom(void) { *(volatile int *)0 = 0; }
"#,
    )
    .unwrap();
    let crashy = plugs.join("Crashy.vst3");
    let st = Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&crashy)
        .arg(format!("-DGAIN=\"{}\"", gain.display()))
        .arg(&src)
        .arg("-ldl")
        .status()
        .unwrap();
    assert!(st.success());
    let (ok, out) = taper(&["plugins", "list", "-p", plugs.to_str().unwrap()], d);
    assert!(ok, "{out}");
    assert!(out.contains("Gain") && !out.contains("skipped"), "{out}");
    write_cd_wav(&d.join("t.wav"), 2352 * 75, 6);
    let spec = format!("{}|Gain=0.5", crashy.display());
    let (ok, out) = taper(&["process", "t.wav", "--plugin", &spec], d);
    assert!(ok, "{out}");
    assert!(d.join("t-processed.wav").exists());
}

/// `taper render` joins a recorder's parts, cuts them into named tracks and
/// saves a project with them, which renders again (only with --force over
/// what is there, or into another folder in another format).
#[test]
fn render_files_and_then_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg");
    let d = dir.path();
    write_cd_wav(&d.join("ZOOM0001.WAV"), 176400 * 3, 1);
    write_cd_wav(&d.join("ZOOM0001_002.WAV"), 176400 * 2, 2);
    // A blank line (between sets, as pasted from a setlist) isn't a track.
    std::fs::write(d.join("songs.txt"), "\u{feff}Intro\n\n  \nScarlet Begonias >\n").unwrap();
    let args = [
        "render",
        "ZOOM0001.WAV",
        "ZOOM0001_002.WAV",
        "--at",
        "0:02",
        "--titles",
        "songs.txt",
        "--artist",
        "The Band",
        "--date",
        "2024-05-04",
    ];
    let (ok, out) = taper_env(&[&args[..], &["--dry-run"]].concat(), d, &cfg);
    assert!(ok, "{out}");
    assert!(out.contains("0:00.00    0:02.00  band2024-05-04t01.flac"), "{out}");
    assert!(out.contains("0:02.00    0:03.00  band2024-05-04t02.flac"), "{out}");
    assert!(!d.join("band2024-05-04").exists(), "a dry run writes nothing");
    assert!(out.contains("info file"), "with a band and a date, an info file is written: {out}");
    assert!(!out.contains("more names") && !out.contains("names for"), "{out}");

    let (ok, out) = taper_env(&args, d, &cfg);
    assert!(ok, "{out}");
    let folder = d.join("band2024-05-04");
    for f in ["band2024-05-04t01.flac", "band2024-05-04t02.flac", "band2024-05-04.ffp", "2024-05-04 The Band.ttproj"] {
        assert!(folder.join(f).exists(), "{f} missing: {out}");
    }
    let (ok, out) = taper_env(&["tags", "show", "band2024-05-04/band2024-05-04t02.flac"], d, &cfg);
    assert!(ok && out.contains("Scarlet Begonias >") && out.contains("The Band"), "{out}");
    let (ok, out) = taper_env(&["tags", "show", "band2024-05-04/band2024-05-04t01.flac"], d, &cfg);
    assert!(ok && out.contains("Intro") && !out.contains('\u{feff}'), "{out}");
    let info: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    assert_eq!(info.len(), 1, "one info file: {info:?}");
    let text = std::fs::read_to_string(&info[0]).unwrap();
    assert!(text.contains("The Band") && text.contains("Scarlet Begonias"), "{text}");

    // The saved project renders again: not over the tracks without --force.
    let project = "band2024-05-04/2024-05-04 The Band.ttproj";
    let (ok, out) = taper_env(&["render", project], d, &cfg);
    assert!(!ok && out.contains("--force"), "{out}");
    let (ok, out) = taper_env(&["render", project, "--force"], d, &cfg);
    assert!(ok, "{out}");
    // Another folder, format and names: titles only when the pattern asks.
    let (ok, out) = taper_env(
        &["render", project, "-f", "wav", "-d", "wavs", "--no-project", "-n", "{track}_{title}", "--extra", "sbd"],
        d,
        &cfg,
    );
    assert!(ok, "{out}");
    assert!(d.join("wavs/01_intro.wav").exists() && !d.join("wavs/2024-05-04 The Band.ttproj").exists(), "{out}");
    // A Name extra, set numbers and the format in the folder name.
    let (ok, out) = taper_env(
        &[
            "render",
            project,
            "--extra",
            "sbd",
            "--set-numbers",
            "--folder",
            "{abbr}{date}{extra}.{format}",
            "--dry-run",
        ],
        d,
        &cfg,
    );
    assert!(ok, "{out}");
    assert!(out.contains("band2024-05-04sbd.flac16") && out.contains("band2024-05-04sbds1t02.flac"), "{out}");
    // A project's splits are its own.
    let (ok, out) = taper_env(&["render", project, "--at", "0:01"], d, &cfg);
    assert!(!ok && out.contains("are for audio files"), "{out}");
}

/// `taper render --start/--end` trims the show's head and tail: the first
/// track starts at the start, the last ends at the end, and the project
/// saved with them keeps the trims.
#[test]
fn render_trims_the_head_and_tail() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg");
    let d = dir.path();
    write_cd_wav(&d.join("show.wav"), 176400 * 6, 3);
    let args = [
        "render", "show.wav", "--at", "0:03", "--start", "0:01", "--end", "0:05", "-f", "wav", "-d", "out", "-n",
        "{track}",
    ];
    let (ok, out) = taper_env(&[&args[..], &["--dry-run"]].concat(), d, &cfg);
    assert!(ok, "{out}");
    assert!(out.contains("the show runs 0:01.00 to 0:05.00"), "{out}");
    assert!(out.contains("0:01.00    0:02.00  01.wav"), "{out}");
    assert!(out.contains("0:03.00    0:02.00  02.wav"), "{out}");
    let (ok, out) = taper_env(&args, d, &cfg);
    assert!(ok, "{out}");
    // The PCM of a WAV (after its "data" header; tags may come before).
    let pcm = |f: &Path| {
        let b = std::fs::read(f).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap();
        let n = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        b[at + 8..at + 8 + n].to_vec()
    };
    let (t1, t2) = (pcm(&d.join("out/01.wav")), pcm(&d.join("out/02.wav")));
    assert_eq!((t1.len(), t2.len()), (176400 * 2, 176400 * 2));
    let project = std::fs::read_to_string(d.join("out").join("show.ttproj")).unwrap();
    assert!(project.contains("\"trim\"") && project.contains("\"start\": 44100"), "{project}");
    // A split before the trimmed start is refused.
    let (ok, out) = taper_env(&["render", "show.wav", "--at", "0:01", "--start", "0:02", "-d", "x"], d, &cfg);
    assert!(!ok && out.contains("before the start of the show"), "{out}");
}

/// `taper render --cut FROM-TO` cuts out a set break: the track before
/// ends at FROM, the next starts at TO, and nothing between is written.
#[test]
fn render_cuts_out_a_set_break() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg");
    let d = dir.path();
    write_cd_wav(&d.join("show.wav"), 176400 * 8, 3);
    let args = ["render", "show.wav", "--at", "0:02", "--cut", "0:04-0:06", "-f", "wav", "-d", "out", "-n", "{track}"];
    let (ok, out) = taper_env(&[&args[..], &["--dry-run"]].concat(), d, &cfg);
    assert!(ok, "{out}");
    assert!(out.contains("cut out:   a set break, 0:04.00 to 0:06.00"), "{out}");
    assert!(out.contains("0:02.00    0:02.00  02.wav"), "{out}");
    assert!(out.contains("0:06.00    0:02.00  03.wav"), "{out}");
    let (ok, out) = taper_env(&args, d, &cfg);
    assert!(ok, "{out}");
    let pcm = |f: &Path| {
        let b = std::fs::read(f).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap();
        let n = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        b[at + 8..at + 8 + n].to_vec()
    };
    // Two seconds each: the set break's two are left out. (The render
    // tests check the samples.)
    let lens: Vec<usize> = ["01", "02", "03"].iter().map(|t| pcm(&d.join(format!("out/{t}.wav"))).len()).collect();
    assert_eq!(lens, [176400 * 2; 3]);
    assert!(!d.join("out/04.wav").exists());
    let project = std::fs::read_to_string(d.join("out").join("show.ttproj")).unwrap();
    assert!(project.contains("\"cut_from\": 176400"), "{project}");
    // A split inside the set break is refused.
    let (ok, out) = taper_env(&["render", "show.wav", "--at", "0:05", "--cut", "0:04-0:06", "-d", "y"], d, &cfg);
    assert!(!ok && out.contains("falls inside the set break"), "{out}");
}

/// `taper markers` writes a rendered project's splits for other editors:
/// the trimmed start, the split and the end, in each program's layout.
#[test]
fn markers_from_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg");
    let d = dir.path();
    write_cd_wav(&d.join("show.wav"), 176400 * 6, 3);
    let args = ["render", "show.wav", "--at", "0:03", "--start", "0:01", "--end", "0:05", "-f", "wav", "-d", "out"];
    let (ok, out) = taper_env(&args, d, &cfg);
    assert!(ok, "{out}");
    let (ok, out) = taper_env(&["markers", "out/show.ttproj", "-f", "reaper"], d, &cfg);
    assert!(ok, "{out}");
    assert!(out.contains("#,Name,Start,End,Length"), "{out}");
    assert!(out.contains("R1,Track 01,0:00:01.000,0:00:03.000,0:00:02.000"), "{out}");
    assert!(out.contains("R2,Track 02,0:00:03.000,0:00:05.000,0:00:02.000"), "{out}");
    let (ok, out) = taper_env(&["markers", "out/show.ttproj", "-f", "audacity"], d, &cfg);
    assert!(ok && out.contains("1.000000\t3.000000\tTrack 01"), "{out}");
    let (ok, out) = taper_env(&["markers", "out/show.ttproj", "-f", "midi"], d, &cfg);
    assert!(!ok && out.contains("-o FILE.mid"), "{out}");
    let (ok, out) = taper_env(&["markers", "out/show.ttproj", "-f", "midi", "-o", "m.mid"], d, &cfg);
    assert!(ok, "{out}");
    assert_eq!(&std::fs::read(d.join("m.mid")).unwrap()[..4], b"MThd");
    let (ok, out) = taper_env(&["markers", "out/show.ttproj", "-f", "cue"], d, &cfg);
    assert!(ok && out.contains("FILE \"show.wav\" WAVE") && out.contains("INDEX 01 00:03:00"), "{out}");
    let (ok, out) = taper_env(&["markers", "out/show.ttproj", "-f", "word"], d, &cfg);
    assert!(!ok && out.contains("unknown marker format"), "{out}");
}

#[test]
fn tags_cover_and_no_cover() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write_cd_wav(&d.join("t01.wav"), 2352 * 30, 1);
    let (ok, out) = taper(&["encode", "."], d);
    assert!(ok, "{out}");
    // A tiny JPEG (only the start is checked) and a file that isn't a picture.
    std::fs::write(d.join("poster.jpg"), [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F', 0]).unwrap();
    std::fs::write(d.join("fake.jpg"), b"not a picture").unwrap();
    let (ok, out) = taper(&["tags", "set", "t01.flac", "--cover", "fake.jpg"], d);
    assert!(!ok && out.contains("JPEG, PNG or GIF"), "{out}");
    let (ok, out) = taper(&["tags", "set", "t01.flac", "--artist", "Phish", "--cover", "poster.jpg"], d);
    assert!(ok, "{out}");
    let (_, out) = taper(&["tags", "show", "t01.flac"], d);
    assert!(out.contains("Album art:") && out.contains("image/jpeg"), "{out}");
    let (ok, out) = taper(&["tags", "set", "t01.flac", "--no-cover"], d);
    assert!(ok, "{out}");
    let (_, out) = taper(&["tags", "show", "t01.flac"], d);
    assert!(!out.contains("Album art:") && out.contains("Phish"), "{out}");
}

#[test]
fn len_totals_and_by_disc() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    // One second each: 176400 bytes.
    write_cd_wav(&d.join("foobar2003-10-31d1t01.wav"), 176400, 1);
    write_cd_wav(&d.join("foobar2003-10-31d1t02.wav"), 176400, 2);
    write_cd_wav(&d.join("foobar2003-10-31d2t01.wav"), 176400, 3);

    let (ok, out) = taper(&["len", "."], d);
    assert!(ok, "{out}");
    assert!(out.contains("d1t02.wav") && out.contains("(3 files)"), "{out}");

    let (ok, out) = taper(&["len", "--totals", "."], d);
    assert!(ok, "{out}");
    assert!(!out.contains("d1t02.wav") && out.contains("0:03.00") && out.contains("(3 files)"), "{out}");

    let (ok, out) = taper(&["len", "--by-disc", "."], d);
    assert!(ok, "{out}");
    assert!(out.contains("(disc 1: 2 files)") && out.contains("(disc 2: 1 file)"), "{out}");
    assert!(out.contains("(total: 3 files)") && !out.contains("d1t02.wav"), "{out}");
}

/// A CD-quality show: 40 s of music (bass and a melody), 4 s of crowd noise
/// with no bass, 40 s of music.
fn write_show_wav(path: &Path) {
    let mut samples: Vec<i16> = Vec::new();
    let mut seed = 7u32;
    for (secs, music) in [(40, true), (4, false), (40, true)] {
        for t in 0..secs * 44100 {
            let x = t as f32 / 44100.0;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.4;
            let v = if music {
                0.4 * (x * 80.0 * std::f32::consts::TAU).sin() + 0.2 * (x * 660.0 * std::f32::consts::TAU).sin()
            } else {
                noise
            };
            let s = (v * 32767.0) as i16;
            samples.extend([s, s]);
        }
    }
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&44100u32.to_le_bytes());
    h.extend_from_slice(&176400u32.to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(data.len() as u32).to_le_bytes());
    h.extend(data);
    std::fs::write(path, h).unwrap();
}

#[test]
fn gaps_suggests_points_that_split_reads() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write_show_wav(&d.join("show.wav"));

    let (ok, out) = taper(&["gaps", "show.wav"], d);
    assert!(ok, "{out}");
    let points: Vec<&str> = out.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).collect();
    assert_eq!(points.len(), 1, "{out}");
    assert!(points[0].starts_with("0:4"), "{out}");
    assert!(out.contains("the band stopped"), "{out}");

    // The suggestions file feeds straight into split.
    let (ok, out) = taper(&["gaps", "show.wav", "-o", "points.txt"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["split", "show.wav", "--points", "points.txt", "-d", "tracks"], d);
    assert!(ok, "{out}");
    assert_eq!(std::fs::read_dir(d.join("tracks")).unwrap().count(), 2, "{out}");

    // Steps that never reach the end, and cue times past it, are refused.
    for every in ["0", "NaN", "inf", "0.0000001"] {
        let (ok, out) = taper(&["split", "show.wav", "--every", every, "-d", "never"], d);
        assert!(!ok && out.contains("--every"), "--every {every}: {out}");
    }
    let (ok, out) = taper(&["split", "show.wav", "--every", "0.5", "-d", "halves"], d);
    assert!(ok, "{out}");
    assert_eq!(std::fs::read_dir(d.join("halves")).unwrap().count(), 3, "{out}");
    std::fs::write(
        d.join("huge.cue"),
        "FILE \"show.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 01 4000000000000000:00:00\n",
    )
    .unwrap();
    let (ok, out) = taper(&["split", "show.wav", "--cue", "huge.cue", "-d", "huge"], d);
    assert!(!ok && out.contains("beyond the end"), "{out}");

    // A setlist of one song: no splits.
    let (ok, out) = taper(&["gaps", "show.wav", "--songs", "1"], d);
    assert!(ok, "{out}");
    assert!(out.lines().all(|l| l.starts_with('#') || l.contains("No gaps")), "{out}");
    let (ok, _) = taper(&["gaps", "show.wav", "--sensitivity", "11"], d);
    assert!(!ok);
}

/// `taper download` takes only archive.org identifiers and links (checked
/// before anything goes online).
#[test]
fn download_refuses_what_isnt_an_archive_org_item() {
    let tmp = tempfile::tempdir().unwrap();
    let to = tmp.path().display().to_string();
    for bad in ["https://example.com/details/x", "_bad-id", "../etc"] {
        let (ok, out) = taper(&["download", "--to", &to, "--", bad], tmp.path());
        assert!(!ok, "{bad}: {out}");
        assert!(out.contains("isn't an archive.org identifier or link"), "{bad}: {out}");
    }
}

/// `taper insert` makes a PDF of case inserts from an info file.
#[test]
fn insert_makes_a_pdf_from_an_info_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(
        d.join("show.txt"),
        "The Example Band\n1987-11-20\nThe Old Hall\nLawrence, KS\n\nSource: AKG 451 > D8\n\n\
         Set 1:\n01. Opening Jam [5:01]\n02. River Song > [7:12]\n03. Low Light [4:40]\n",
    )
    .unwrap();
    let (ok, out) = taper(&["insert", "show.txt", "-k", "cd,cassette"], d);
    assert!(ok, "{out}");
    assert!(out.contains("CD front insert, CD tray card, Cassette J-card (3 tracks)"), "{out}");
    let pdf = std::fs::read(d.join("show-inserts.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Type /Page ").count(), 2, "CD page, cassette page");
    assert!(text.contains("(River Song >) Tj"));

    let (ok, out) = taper(&["insert", "show.txt", "-k", "lp"], d);
    assert!(!ok && out.contains("unknown insert"), "{out}");
    let (ok, out) = taper(&["insert", "show.txt", "--picture", "show.txt"], d);
    assert!(!ok && out.contains("not a picture"), "{out}");
}

/// Fixed tracks wait, closed, until every input is read: 60 tracks fix
/// with only 40 files open allowed (macOS allows 256 by default).
#[cfg(unix)]
#[test]
fn fixing_many_tracks_keeps_few_files_open() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for i in 0..60u8 {
        write_cd_wav(&d.join(format!("show d1t{i:02}.wav")), 2352 * 3 + 4, i);
    }
    let out = Command::new("sh")
        .arg("-c")
        .arg("ulimit -n 40 && exec \"$0\" fix -d out .")
        .arg(env!("CARGO_BIN_EXE_taper"))
        .current_dir(d)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    assert_eq!(std::fs::read_dir(d.join("out")).unwrap().count(), 60, "{text}");
}

/// Third review, RUN-7: messages name what was typed and what clashed, and
/// `taper test` explains only the marks it printed.
#[test]
fn messages_name_what_was_typed() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write_cd_wav(&d.join("a.wav"), 2352 * 75 * 3, 1);
    let (ok, out) = taper(&["split", "a.wav", "--at", "99999999999"], d);
    assert!(!ok && out.contains("split point 99999999999 is beyond the end"), "{out}");
    let (ok, out) = taper(&["split", "a.wav", "--at", "9:00.000"], d);
    assert!(!ok && out.contains("split point 9:00.000 is beyond"), "{out}");
    std::fs::write(d.join("same.txt"), "Jam\nJam\n").unwrap();
    let (ok, out) = taper(&["split", "a.wav", "--at", "0:01", "--titles", "same.txt", "-n", "%t", "-d", "out"], d);
    assert!(!ok && out.contains("track 1 and track 2 would both be written to"), "{out}");
    let (ok, out) = taper(&["test", "a.wav"], d);
    assert!(ok && !out.contains("OK* =") && !out.contains("LOSSY ="), "{out}");
    let (ok, out) = taper(&["convert", "a.wav", "-f", "tta"], d);
    assert!(ok, "{out}");
    let (ok, out) = taper(&["test", "a.tta"], d);
    assert!(ok && out.contains("OK* =") && !out.contains("LOSSY ="), "{out}");
}
