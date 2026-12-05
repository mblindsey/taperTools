//! Saved taper profiles: who recorded or transferred a show and with what
//! gear, so info files fill themselves in. Stored as TOML in the user's
//! config folder (`TaperTools/profiles.toml`; override the folder with the
//! `TAPERTOOLS_CONFIG_DIR` environment variable).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// The profile's own name, e.g. "schoeps rig" or "home transfers".
    pub name: String,
    /// Shown as "Taper:" (a name or handle).
    pub taper: Option<String>,
    pub email: Option<String>,
    /// Recording chain: "Schoeps CMC6/MK4 (ORTF, FOB) > Sound Devices MixPre-6".
    pub source: Option<String>,
    /// Transfer chain: "SD card > Audacity > TaperTools (FLAC 8)".
    pub lineage: Option<String>,
    /// Shown as "Transfer:" when different from the taper.
    pub transfer: Option<String>,
    /// Extra lines added to every info file's notes.
    pub notes: Option<String>,
    /// Folder name parts after the date, e.g. ["aud", "schoeps"].
    pub folder_tags: Vec<String>,
    /// Your own setlist.fm API key (free from https://api.setlist.fm).
    pub setlistfm_key: Option<String>,
    /// archive.org S3 keys (https://archive.org/account/s3.php).
    pub archive_access_key: Option<String>,
    pub archive_secret_key: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// Name of the profile used when none is given.
    pub default: Option<String>,
    #[serde(rename = "profile")]
    pub profiles: Vec<Profile>,
    /// Your own band abbreviations, which win over the built-in list.
    pub abbreviations: std::collections::BTreeMap<String, String>,
}

pub fn config_dir() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("TAPERTOOLS_CONFIG_DIR") {
        return Ok(PathBuf::from(d));
    }
    dirs::config_dir().map(|d| d.join("TaperTools")).ok_or_else(|| Error::msg("could not find a config folder"))
}

pub fn store_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("profiles.toml"))
}

impl Store {
    pub fn load() -> Result<Store> {
        let path = store_path()?;
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| Error::format(&path, e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
            Err(e) => Err(Error::Io { path, source: e }),
        }
    }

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
            f.write_all(text.as_bytes()).at(tmp)?;
            // A temp file left over from an earlier run keeps its old mode
            // through `open`, so set it again.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(tmp, std::fs::Permissions::from_mode(0o600)).at(tmp)?;
            }
            Ok(())
        })
    }

    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }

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

    pub fn upsert(&mut self, p: Profile) {
        match self.get_mut(&p.name) {
            Some(existing) => *existing = p,
            None => self.profiles.push(p),
        }
    }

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
}
