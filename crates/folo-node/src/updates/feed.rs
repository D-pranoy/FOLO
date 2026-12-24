//! Asking GitHub for the newest release (ADR-0052 D1, ADR-0047 D9): its list
//! of releases, then the release's manifest and signature, which
//! `folo-update` checks. Files are asked for at addresses made here, never at
//! one the unsigned list gives.

use std::time::Duration;

use folo_provider_hue::trust;
use folo_update::{
    Channel, InstallType, MANIFEST_FILE, MANIFEST_SIGNATURE_FILE, MAX_MANIFEST_BYTES,
    MAX_SIGNATURE_BYTES, ReleaseVersion, TrustedKeys, Update, offered, parse_releases,
};

use super::order::within;

/// The project's page, where its releases are.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// All a request says of the node.
const USER_AGENT: &str = "FOLO";
/// The longest list of releases that is read.
const MAX_LIST_BYTES: usize = 16 * 1024 * 1024;
/// How long each request may take, its answer included.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How many releases a check reads when the newest ones are out of reach.
const MAX_MANIFESTS: usize = 20;
/// GitHub sends a release's files from another host.
const REDIRECTS: usize = 5;

/// Why a check found nothing out.
#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    /// GitHub couldn't be asked: what was found before still counts.
    Unreachable(String),
    /// The newest release isn't trusted, and no older one takes its place.
    Refused(String),
}

/// What a check found.
#[derive(Debug, Default)]
pub struct Seen {
    /// The update this node may go to; `None` when there is none.
    pub update: Option<Update>,
    /// The newest release, when its source link is beyond this node's reach.
    pub beyond: Option<ReleaseVersion>,
}

/// What a check goes by.
pub struct Look<'a> {
    pub keys: &'a TrustedKeys,
    pub current: &'a ReleaseVersion,
    pub channel: Channel,
    pub install_type: InstallType,
    /// The newest source link the update may speak (order.rs); any without one.
    pub reach: Option<(u32, u32)>,
}

/// Where the releases are.
pub struct Feed {
    list: String,
    files: String,
    https_only: bool,
}

/// A release's page, for people.
#[must_use]
pub fn release_url(version: &ReleaseVersion) -> String {
    format!("{REPOSITORY}/releases/tag/v{version}")
}

impl Feed {
    /// FOLO's releases on GitHub.
    #[must_use]
    pub fn github() -> Self {
        let project = REPOSITORY.trim_start_matches("https://github.com/");
        Self {
            list: format!("https://api.github.com/repos/{project}/releases?per_page=100"),
            files: format!("{REPOSITORY}/releases/download"),
            https_only: true,
        }
    }

    /// A fake release server of a test, on loopback.
    #[cfg(test)]
    pub fn at(server: &str) -> Self {
        assert!(server.starts_with("http://127.0.0.1:"), "{server}");
        Self {
            list: format!("{server}/releases"),
            files: format!("{server}/download"),
            https_only: false,
        }
    }

    /// The address of a release's file.
    #[must_use]
    pub fn address(&self, version: &ReleaseVersion, file: &str) -> String {
        format!("{}/v{version}/{file}", self.files)
    }

    /// The update for this node: the newest release within its reach, and the
    /// newest one beyond it. A release is only ever passed over for its
    /// source link, which its verified manifest names: one that fails a check
    /// ends the search (ADR-0047 D9).
    ///
    /// # Errors
    ///
    /// [`Failed`]
    pub async fn look(&self, look: &Look<'_>) -> Result<Seen, Failed> {
        let http = self.client().await.map_err(Failed::Unreachable)?;
        let get = |url: String, limit| {
            let http = http.clone();
            async move { get(&http, &url, limit).await.map_err(Failed::Unreachable) }
        };
        let list = get(self.list.clone(), MAX_LIST_BYTES).await?;
        let releases = parse_releases(&list).map_err(|why| Failed::Unreachable(why.to_string()))?;
        let mut seen = Seen::default();
        let offered = offered(&releases, look.channel, look.current);
        for release in offered.into_iter().take(MAX_MANIFESTS) {
            let version = &release.version;
            let manifest = get(self.address(version, MANIFEST_FILE), MAX_MANIFEST_BYTES).await?;
            let signature = self.address(version, MANIFEST_SIGNATURE_FILE);
            let signature = get(signature, MAX_SIGNATURE_BYTES).await?;
            let update = Update::from_manifest(
                &manifest,
                &String::from_utf8_lossy(&signature),
                look.keys,
                version,
                look.current,
                look.channel,
                look.install_type,
                std::env::consts::ARCH,
            )
            .map_err(|why| Failed::Refused(format!("version {version} is refused: {why}")))?;
            if within(update.source_link, look.reach) {
                seen.update = Some(update);
                break;
            }
            seen.beyond.get_or_insert(update.version);
        }
        Ok(seen)
    }

    /// Made for each check: they are a day apart, and the system's
    /// certificates change meanwhile.
    async fn client(&self) -> Result<reqwest::Client, String> {
        // Reading the system's certificates takes a while
        let tls = tokio::task::spawn_blocking(|| trust::public_config(&[]))
            .await
            .map_err(|_| "the certificates can't be read".to_owned())?
            .map_err(|why| why.to_string())?;
        reqwest::Client::builder()
            .use_preconfigured_tls(tls)
            .https_only(self.https_only)
            .redirect(reqwest::redirect::Policy::limited(REDIRECTS))
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT)
            .build()
            .map_err(|why| why.without_url().to_string())
    }
}

/// The body at `url`, at most `limit` bytes of it.
async fn get(http: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let failed = |why: reqwest::Error| format!("{url} can't be read: {}", reason(why));
    let mut answer = http.get(url).send().await.map_err(failed)?;
    if !answer.status().is_success() {
        return Err(format!("{url} answered {}", answer.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(failed)? {
        if body.len() + chunk.len() > limit {
            return Err(format!("the answer of {url} is too long"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The innermost cause, which says more than "error sending request".
fn reason(why: reqwest::Error) -> String {
    let why = why.without_url();
    let mut cause: &dyn std::error::Error = &why;
    while let Some(next) = cause.source() {
        cause = next;
    }
    cause.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_are_asked_for_over_https_from_the_projects_page() {
        let feed = Feed::github();
        let version = ReleaseVersion::parse("1.2.0-beta.3").unwrap();
        let file = feed.address(&version, MANIFEST_FILE);
        assert!(feed.https_only);
        for address in [&feed.list, &file, &release_url(&version)] {
            assert!(address.starts_with("https://"), "{address}");
        }
        assert!(feed.list.starts_with("https://api.github.com/repos/"));
        assert!(file.ends_with("/releases/download/v1.2.0-beta.3/folo-update.json"));
        assert!(release_url(&version).ends_with("/releases/tag/v1.2.0-beta.3"));
    }
}
