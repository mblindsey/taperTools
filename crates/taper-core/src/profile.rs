//! Saved taper profiles: who recorded or transferred a show and with what
//! gear, so info files fill themselves in. Stored as TOML in the user's
//! config folder (`TaperBench/profiles.toml`; override the folder with the
//! `TAPERBENCH_CONFIG_DIR` environment variable).
//!
//! Profiles save what stays the same from show to show (who the taper is,
//! the recording and transfer chain, API keys) so the info file and names fill
//! themselves in. They live in `profiles.toml` in the user's config folder
//! (`~/.config/TaperBench` on Linux, `~/Library/Application Support/TaperBench`
//! on macOS, `%APPDATA%\TaperBench` on Windows), or in the folder named by
//! `TAPERBENCH_CONFIG_DIR`. Because the file can hold API keys it is created
//! readable by the user only.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};

/// One saved profile.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// The profile's own name, e.g. "schoeps rig" or "home transfers".
    pub name: String,
    /// Shown as "Taper:" (a name or handle).
    pub taper: Option<String>,
    /// Contact address, if the taper wants it in info files.
    pub email: Option<String>,
    /// Recording chain: "Schoeps CMC6/MK4 (ORTF, FOB) > Sound Devices MixPre-6".
    pub source: Option<String>,
    /// Transfer chain: "SD card > Audacity > TaperBench (FLAC 8)".
    pub lineage: Option<String>,
    /// Shown as "Transfer:" when different from the taper.
    pub transfer: Option<String>,
    /// Extra lines added to every info file's notes.
    pub notes: Option<String>,
    /// Lines of your own under every info file's header, such as a team
    /// name: "Key: value" lines or free text.
    pub extra_lines: Option<String>,
    /// How your info files are laid out (labels, times, track numbers),
    /// used for new shows.
    pub info_style: Option<crate::infofile::InfoStyle>,
    /// How your shows' folders and files are named (patterns, set numbers,
    /// title case, separators), used for new shows.
    pub naming: Option<crate::naming::Naming>,
    /// Folder name parts after the date, e.g. ["aud", "schoeps"].
    pub folder_tags: Vec<String>,
    /// Your own setlist.fm API key (free from https://api.setlist.fm).
    pub setlistfm_key: Option<String>,
    /// Your own phish.net API key (free from https://api.phish.net/keys).
    pub phishnet_key: Option<String>,
}

// By hand, so a profile printed with `{:?}` never shows the API keys.
impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hidden = |k: &Option<String>| k.as_ref().map(|_| "(hidden)");
        f.debug_struct("Profile")
            .field("name", &self.name)
            .field("taper", &self.taper)
            .field("email", &self.email)
            .field("source", &self.source)
            .field("lineage", &self.lineage)
            .field("transfer", &self.transfer)
            .field("notes", &self.notes)
            .field("extra_lines", &self.extra_lines)
            .field("info_style", &self.info_style)
            .field("naming", &self.naming)
            .field("folder_tags", &self.folder_tags)
            .field("setlistfm_key", &hidden(&self.setlistfm_key))
            .field("phishnet_key", &hidden(&self.phishnet_key))
            .finish()
    }
}

impl Profile {
    /// The profile as it's saved: spaces trimmed from its text, empty
    /// fields left out, the extra lines keeping their indents. The Edit
    /// profiles boxes leave the text as typed until then, so a space typed
    /// at the end of a word isn't taken away before the next one.
    pub fn tidied(&self) -> Profile {
        let t = |v: &Option<String>| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(String::from);
        Profile {
            name: self.name.trim().to_string(),
            taper: t(&self.taper),
            email: t(&self.email),
            source: t(&self.source),
            lineage: t(&self.lineage),
            transfer: t(&self.transfer),
            notes: t(&self.notes),
            extra_lines: self.extra_lines.as_deref().filter(|v| !v.trim().is_empty()).map(|v| v.trim_end().to_string()),
            info_style: self.info_style.clone(),
            naming: self.naming.clone(),
            folder_tags: self
                .folder_tags
                .iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
                .map(String::from)
                .collect(),
            setlistfm_key: t(&self.setlistfm_key),
            phishnet_key: t(&self.phishnet_key),
        }
    }
}

/// Everything in `profiles.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// Name of the profile used when none is given.
    pub default: Option<String>,
    /// The folder Tools › Import from disc last copied shows into.
    pub import_dest: Option<PathBuf>,
    /// Saved profiles.
    #[serde(rename = "profile")]
    pub profiles: Vec<Profile>,
    /// Your own band abbreviations, which win over the built-in list.
    pub abbreviations: std::collections::BTreeMap<String, String>,
    /// Band sites, by band name: the info file's "Band Site" line when the
    /// setlist doesn't come from the band's own site.
    pub band_sites: std::collections::BTreeMap<String, String>,
    /// CD drives' read offsets (samples), by the name the drive reports,
    /// saved when set or found so each rip uses them.
    pub drive_offsets: std::collections::BTreeMap<String, i32>,
    /// CD burners' write offset corrections (samples), by drive name,
    /// saved when set or found by verifying a burn.
    pub write_offsets: std::collections::BTreeMap<String, i32>,
    /// The version of archive.org's upload rules
    /// ([`crate::upload::policy::RULES_VERSION`]) last read and confirmed on
    /// the Upload tab; 0 when never. Uploads wait until the current rules
    /// have been read.
    pub upload_rules_read: u32,
    /// The Upload tab's More subjects (tags separated by semicolons), kept
    /// for the next show.
    pub upload_subjects: String,
}

/// The folder TaperBench keeps its settings in.
///
/// Up to 0.1.21 the app was called TaperTools and kept them in a folder of
/// that name: the first time the new folder is wanted and doesn't exist
/// yet, the old one is copied to it (and left in place, for an older
/// version still installed).
pub fn config_dir() -> Result<PathBuf> {
    if let Some(d) = crate::util::env_var_os("CONFIG_DIR") {
        return Ok(PathBuf::from(d));
    }
    let base = dirs::config_dir().ok_or_else(|| Error::msg("could not find a config folder"))?;
    let dir = base.join("TaperBench");
    static MIGRATED: std::sync::Once = std::sync::Once::new();
    MIGRATED.call_once(|| migrate_config_dir(&base.join("TaperTools"), &dir));
    Ok(dir)
}

/// Copies the settings folder `old` to `new` when only `old` exists. The
/// copy is made beside `new` and renamed into place, so a copy stopped
/// halfway is never taken for the settings. Best effort: on failure the
/// app starts with default settings, as on a first run.
fn migrate_config_dir(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    let Some(parent) = new.parent() else { return };
    let tmp = parent.join(format!(".TaperBench-migrating-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    if copy_dir(old, &tmp).is_err() || std::fs::rename(&tmp, new).is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Where `profiles.toml` lives.
pub fn store_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("profiles.toml"))
}

impl Store {
    /// Read the saved settings; an empty store when there are none yet.
    pub fn load() -> Result<Store> {
        let path = store_path()?;
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let store: Store = toml::from_str(&text).map_err(|e| Error::format(&path, e.to_string()))?;
                // Versions up to 0.1.10 let `taper profile set` save
                // archive.org S3 keys here, in plain text, though nothing
                // used them (uploads keep the keys in the system keychain).
                // They aren't read any more; write the file again without
                // them.
                if ["archive_access_key", "archive_secret_key"].iter().any(|k| text.contains(k)) {
                    let _ = store.save();
                }
                Ok(store)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
            Err(e) => Err(Error::Io { path, source: e }),
        }
    }

    /// Save the settings (written to a temporary file first, then moved into
    /// place, so a crash can't leave a half-written file).
    pub fn save(&self) -> Result<()> {
        let path = store_path()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).at(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| Error::msg(e.to_string()))?;
        crate::util::write_replacing(&path, |tmp| {
            use std::io::Write;
            // The file can hold API keys: on macOS and Linux it is created
            // readable by this user only (mode 600) from the first byte. On
            // Windows, files in the per-user config folder are private to
            // the user already.
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts.open(tmp).at(tmp)?;
            // The temporary file already exists (reserved empty), so `open`
            // keeps its mode: make it private before writing anything.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(tmp, std::fs::Permissions::from_mode(0o600)).at(tmp)?;
            }
            f.write_all(text.as_bytes()).at(tmp)?;
            f.sync_all().at(tmp)?;
            Ok(())
        })
    }

    /// The profile called `name` (case-insensitive).
    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// The profile called `name`, for editing.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Profile> {
        self.profiles.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// The named profile, or the default one, or the only one.
    pub fn pick(&self, name: Option<&str>) -> Result<Option<&Profile>> {
        match name {
            Some(n) => self.get(n).map(Some).ok_or_else(|| Error::msg(format!("no profile named {n:?}"))),
            None => Ok(match &self.default {
                Some(d) => self.get(d),
                None if self.profiles.len() == 1 => self.profiles.first(),
                None => None,
            }),
        }
    }

    /// Add `p`, or replace the profile with the same name.
    pub fn upsert(&mut self, p: Profile) {
        match self.get_mut(&p.name) {
            Some(existing) => *existing = p,
            None => self.profiles.push(p),
        }
    }

    /// Delete the profile called `name`; false if there was none.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.profiles.len();
        self.profiles.retain(|p| !p.name.eq_ignore_ascii_case(name));
        if self.default.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(name)) {
            self.default = None;
        }
        self.profiles.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_tapertools_settings_are_copied_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("TaperTools"), tmp.path().join("TaperBench"));
        std::fs::create_dir_all(old.join("setlists")).unwrap();
        std::fs::write(old.join("profiles.toml"), "x = 1\n").unwrap();
        std::fs::write(old.join("setlists/a.json"), "{}").unwrap();
        migrate_config_dir(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("profiles.toml")).unwrap(), "x = 1\n");
        assert!(new.join("setlists/a.json").is_file());
        assert!(old.join("profiles.toml").is_file(), "the old folder stays");
        // Once the new folder exists it's never overwritten.
        std::fs::write(new.join("profiles.toml"), "x = 2\n").unwrap();
        migrate_config_dir(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("profiles.toml")).unwrap(), "x = 2\n");
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 2, "no leftover temporary folder");
    }

    #[test]
    fn toml_roundtrip_and_picking() {
        let mut s = Store::default();
        s.upsert(Profile { name: "rig".into(), taper: Some("Jane".into()), ..Default::default() });
        s.upsert(Profile { name: "home".into(), folder_tags: vec!["aud".into()], ..Default::default() });
        s.abbreviations.insert("Some Band".into(), "sb".into());
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Store = toml::from_str(&text).unwrap();
        assert_eq!(back, s);
        assert!(s.pick(None).unwrap().is_none(), "two profiles and no default");
        s.default = Some("HOME".into());
        assert_eq!(s.pick(None).unwrap().unwrap().name, "home");
        assert_eq!(s.pick(Some("Rig")).unwrap().unwrap().taper.as_deref(), Some("Jane"));
        assert!(s.pick(Some("nope")).is_err());
        assert!(s.remove("home"));
        assert_eq!(s.default, None);
        assert_eq!(s.pick(None).unwrap().unwrap().name, "rig");
    }

    #[test]
    fn tidied_trims_and_drops_empty_fields() {
        let p = Profile {
            name: " rig ".into(),
            taper: Some("Jane Doe ".into()),
            email: Some("  ".into()),
            source: Some("Schoeps MK4 > ".into()),
            extra_lines: Some("  TEAM\n  indented\n\n".into()),
            folder_tags: vec!["aud".into(), " ".into(), " schoeps ".into()],
            ..Default::default()
        }
        .tidied();
        assert_eq!(p.name, "rig");
        assert_eq!(p.taper.as_deref(), Some("Jane Doe"));
        assert_eq!(p.email, None);
        assert_eq!(p.source.as_deref(), Some("Schoeps MK4 >"));
        assert_eq!(p.extra_lines.as_deref(), Some("  TEAM\n  indented"));
        assert_eq!(p.folder_tags, ["aud", "schoeps"]);
    }
}
