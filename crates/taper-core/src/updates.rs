//! Is there a newer TaperBench? Asks GitHub for TaperBench's releases and
//! picks the newest one above the running version.
//!
//! Nothing here runs unless the user turns on **Check for updates
//! automatically** in the desktop app's Settings, or presses **Check now**
//! there. The request is one unauthenticated GET of GitHub's public release
//! list, with TaperBench's user agent (its name and version) and nothing
//! else about the user. Releases are `v0.x` pre-releases for now, so
//! pre-releases count; drafts never do. Parsing is kept apart from fetching
//! so it can be tested offline.

use serde::Deserialize;

use crate::error::Result;
use crate::online::{agent, net_err};

/// GitHub's list of TaperBench's releases, newest first.
pub const RELEASES_API: &str = "https://api.github.com/repos/mblindsey/taperbench/releases?per_page=30";

/// The running version, as `Cargo.toml` gives it.
/// Where TaperBench's releases are shown.
pub const RELEASES_PAGE: &str = "https://github.com/mblindsey/taperbench/releases";

/// The page to open for `release`: its own when it is one of TaperBench's
/// release pages, otherwise the list of releases. The address comes from
/// the internet, so the Download button never opens anywhere else.
pub fn download_page(release: &Release) -> &str {
    if release.url.starts_with(&format!("{RELEASES_PAGE}/")) {
        &release.url
    } else {
        RELEASES_PAGE
    }
}

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// A release newer than the running version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// The version, without the tag's `v`: "0.1.22".
    pub version: String,
    /// The release's page on GitHub, with its notes and downloads.
    pub url: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
}

/// Fetches the release list and returns the newest release above
/// [`CURRENT`], or `None` when this is the newest.
pub fn check() -> Result<Option<Release>> {
    let mut resp = agent()
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| net_err("GitHub", e))?;
    let body = resp.body_mut().read_to_string().map_err(|e| net_err("GitHub", e))?;
    newest(&body, CURRENT)
}

/// The newest release in GitHub's release list `json` that is above
/// `current`. Tags that aren't versions (`v1.2.3` or `1.2.3`) are skipped.
pub fn newest(json: &str, current: &str) -> Result<Option<Release>> {
    let list: Vec<GhRelease> = serde_json::from_str(json).map_err(|e| net_err("GitHub's release list", e))?;
    let Some(now) = parse_version(current) else { return Ok(None) };
    Ok(list
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let v = parse_version(&r.tag_name)?;
            Some((v, r))
        })
        .filter(|(v, _)| *v > now)
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| Release { version: r.tag_name.trim_start_matches(['v', 'V']).to_string(), url: r.html_url }))
}

/// `v0.1.21` or `0.1.21` as numbers (missing parts are 0; anything after a
/// `-` or `+` is ignored).
fn parse_version(tag: &str) -> Option<(u64, u64, u64)> {
    let core = tag.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>());
    let major = parts.next()?.ok()?;
    let minor = parts.next().transpose().ok()?.unwrap_or(0);
    let patch = parts.next().transpose().ok()?.unwrap_or(0);
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shaped like GitHub's `GET /repos/{owner}/{repo}/releases` answer
    /// (only the fields read here, plus one that isn't).
    const LIST: &str = r#"[
        {"tag_name": "v0.2.0", "html_url": "https://example.com/v0.2.0", "draft": true, "prerelease": true},
        {"tag_name": "v0.1.22", "html_url": "https://example.com/v0.1.22", "draft": false, "prerelease": true},
        {"tag_name": "nightly", "html_url": "https://example.com/nightly", "draft": false, "prerelease": true},
        {"tag_name": "v0.1.21", "html_url": "https://example.com/v0.1.21", "draft": false, "prerelease": true},
        {"tag_name": "v0.1.9", "html_url": "https://example.com/v0.1.9", "draft": false, "prerelease": true}
    ]"#;

    #[test]
    fn picks_the_newest_published_release_above_this_one() {
        let r = newest(LIST, "0.1.21").unwrap().unwrap();
        assert_eq!(r, Release { version: "0.1.22".into(), url: "https://example.com/v0.1.22".into() });
        // Only TaperBench's own release pages are opened.
        assert_eq!(download_page(&r), RELEASES_PAGE);
        let ours = Release { version: "0.1.22".into(), url: format!("{RELEASES_PAGE}/tag/v0.1.22") };
        assert_eq!(download_page(&ours), ours.url);
        assert_eq!(newest(LIST, "0.1.8").unwrap().unwrap().version, "0.1.22");
        // 0.1.10 is newer than 0.1.9: numbers, not text.
        assert_eq!(newest(LIST, "0.1.10").unwrap().unwrap().version, "0.1.22");
        let old = r#"[{"tag_name": "v0.1.9", "html_url": "https://example.com/v0.1.9"}]"#;
        assert_eq!(newest(old, "0.1.10").unwrap(), None);
        // Up to date, or ahead of every release (a build from main).
        assert_eq!(newest(LIST, "0.1.22").unwrap(), None);
        assert_eq!(newest(LIST, "0.3.0").unwrap(), None);
        assert_eq!(newest("[]", "0.1.21").unwrap(), None);
        // Not a release list: an error, not "up to date".
        assert!(newest(r#"{"message": "API rate limit exceeded"}"#, "0.1.21").is_err());
    }

    #[test]
    fn reads_versions() {
        assert_eq!(parse_version("v0.1.21"), Some((0, 1, 21)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("v1.0.0-rc.1"), Some((1, 0, 0)));
        assert_eq!(parse_version("nightly"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert!(parse_version(CURRENT).is_some());
    }
}
