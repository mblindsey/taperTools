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

    // Refuses to overwrite originals without --force.
    let (ok, out) = taper(&["fix", "."], d);
    assert!(!ok && out.contains("--force"), "{out}");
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
