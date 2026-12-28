//! GitHub's list of releases (`GET /repos/{owner}/{repo}/releases`). It is
//! not signed: it only says where to look, and the manifest decides.

use crate::{Channel, ReleaseVersion, UpdateError};

/// The manifest's file name in a release.
pub const MANIFEST_FILE: &str = "folo-update.json";
/// The file name of the manifest's signature.
pub const MANIFEST_SIGNATURE_FILE: &str = "folo-update.json.sig";

#[derive(serde::Deserialize)]
struct Listed {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// A file of a release.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

/// A published release of FOLO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: ReleaseVersion,
    pub assets: Vec<Asset>,
}

impl Release {
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

/// Reads GitHub's answer. Drafts and tags that aren't release versions (such
/// as `v0.9.0-legacy`) are left out.
///
/// # Errors
///
/// When it isn't a JSON list of releases.
pub fn parse_releases(json: &[u8]) -> Result<Vec<Release>, UpdateError> {
    let listed: Vec<Listed> =
        serde_json::from_slice(json).map_err(|why| UpdateError::BadReleases(why.to_string()))?;
    Ok(listed
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            Some(Release {
                version: ReleaseVersion::from_tag(&r.tag_name).ok()?,
                assets: r.assets,
            })
        })
        .collect())
}

/// The releases a node at `current` may go to, among those that carry a
/// manifest and its signature: the newest first.
#[must_use]
pub fn offered<'a>(
    releases: &'a [Release],
    channel: Channel,
    current: &ReleaseVersion,
) -> Vec<&'a Release> {
    let mut offered: Vec<_> = releases
        .iter()
        .filter(|r| channel.offers(&r.version, current))
        .filter(|r| r.asset(MANIFEST_FILE).is_some() && r.asset(MANIFEST_SIGNATURE_FILE).is_some())
        .collect();
    offered.sort_by(|a, b| b.version.cmp(&a.version));
    offered
}

/// The newest of the releases [`offered`].
#[must_use]
pub fn newest<'a>(
    releases: &'a [Release],
    channel: Channel,
    current: &ReleaseVersion,
) -> Option<&'a Release> {
    offered(releases, channel, current).first().copied()
}
