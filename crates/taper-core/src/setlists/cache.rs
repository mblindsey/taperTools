//! Setlists saved on this computer, so a show looked up once is there again
//! without asking the site, even after the site has gone away.
//!
//! They are kept as JSON in the `setlists` folder of TaperTools' settings
//! folder (see [`crate::profile::config_dir`]): `lookups/<source>/<artist>/
//! <date>.json` for lookups by artist and date, `links/<hash>.json` for
//! links. Delete the folder to forget them all.

use std::path::PathBuf;

use sha1::{Digest, Sha1};

use super::Setlist;
use crate::error::{IoContext, Result};
use crate::naming::ShowDate;

/// Where saved setlists live.
pub fn dir() -> Result<PathBuf> {
    Ok(crate::profile::config_dir()?.join("setlists"))
}

/// A file name part made only of safe characters.
fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let s: String = s.chars().take(60).collect();
    if s.is_empty() {
        "_".into()
    } else {
        s
    }
}

/// The saved file for a lookup, relative to [`dir`].
pub fn lookup_key(source: &str, artist: &str, date: ShowDate) -> PathBuf {
    PathBuf::from("lookups").join(slug(source)).join(slug(&super::norm(artist))).join(format!("{}.json", date.long()))
}

/// The saved file for a link, relative to [`dir`].
pub fn url_key(url: &str) -> PathBuf {
    let h = Sha1::digest(url.trim().as_bytes());
    let hex: String = h.iter().take(10).map(|b| format!("{b:02x}")).collect();
    PathBuf::from("links").join(format!("{hex}.json"))
}

/// A saved answer, if there is one (a damaged file counts as none).
pub fn load(key: &std::path::Path) -> Option<Vec<Setlist>> {
    let text = std::fs::read_to_string(dir().ok()?.join(key)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Save an answer.
pub fn save(key: &std::path::Path, v: &[Setlist]) -> Result<()> {
    let path = dir()?.join(key);
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).at(p)?;
    }
    let text = serde_json::to_string_pretty(v).map_err(|e| crate::error::Error::msg(e.to_string()))?;
    // Write then rename, so a crash never leaves half a file.
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, text).at(&tmp)?;
    std::fs::rename(&tmp, &path).at(&path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_safe_file_names() {
        let k = lookup_key("elgoose", "../../Goose & Friends", ShowDate::parse("2023-12-31").unwrap());
        assert_eq!(k, PathBuf::from("lookups/elgoose/gooseandfriends/2023-12-31.json"));
        let u = url_key("https://example.com/show?id=1");
        assert!(u.starts_with("links") && u.to_string_lossy().ends_with(".json"));
        assert_eq!(u, url_key(" https://example.com/show?id=1 "));
    }
}
