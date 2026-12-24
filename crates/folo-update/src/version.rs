//! Release versions and channels (ADR-0020 D4, ADR-0047 D1).

use semver::Version;

use crate::UpdateError;

/// The API's `NodeUpdate` carries versions of at most this many characters.
const MAX_CHARS: usize = 32;

/// A version FOLO releases: `X.Y.Z`, or `X.Y.Z-beta.N`. Ordered by `SemVer`
/// precedence, so a beta comes before its stable version.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseVersion(Version);

impl ReleaseVersion {
    /// Reads `1.2.0` or `1.2.0-beta.3`.
    ///
    /// # Errors
    ///
    /// Any other pre-release, build metadata, or not a semantic version.
    pub fn parse(text: &str) -> Result<Self, UpdateError> {
        let bad = || UpdateError::BadVersion(text.chars().take(MAX_CHARS).collect());
        if text.len() > MAX_CHARS {
            return Err(bad());
        }
        let version = Version::parse(text).map_err(|_| bad())?;
        let beta = version
            .pre
            .strip_prefix("beta.")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !version.build.is_empty() || !(version.pre.is_empty() || beta) {
            return Err(bad());
        }
        Ok(Self(version))
    }

    /// Reads a release tag, `v1.2.0`.
    ///
    /// # Errors
    ///
    /// A tag without the `v`, or whose rest isn't a release version.
    pub fn from_tag(tag: &str) -> Result<Self, UpdateError> {
        let version = tag
            .strip_prefix('v')
            .ok_or_else(|| UpdateError::BadVersion(tag.chars().take(MAX_CHARS).collect()))?;
        Self::parse(version)
    }

    #[must_use]
    pub fn is_beta(&self) -> bool {
        !self.0.pre.is_empty()
    }

    /// Whether this is a later patch release of `current`'s minor version,
    /// both stable (ADR-0052 D9).
    #[must_use]
    pub fn is_patch_of(&self, current: &Self) -> bool {
        let minor = |version: &Self| (version.0.major, version.0.minor);
        !self.is_beta() && !current.is_beta() && minor(self) == minor(current) && self > current
    }
}

impl std::fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Which releases a node hears about. The names are `UpdatePolicy`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    /// Betas, and the stable versions they lead to.
    Beta,
}

impl Channel {
    /// Whether a node on this channel and at `current` may go to `candidate`:
    /// on the channel, and strictly newer. Never a downgrade, also not after
    /// leaving the beta channel.
    #[must_use]
    pub fn offers(self, candidate: &ReleaseVersion, current: &ReleaseVersion) -> bool {
        (self == Self::Beta || !candidate.is_beta()) && candidate > current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> ReleaseVersion {
        ReleaseVersion::parse(text).unwrap()
    }

    #[test]
    fn only_release_versions_are_read() {
        for good in ["0.0.0", "1.2.3", "1.2.3-beta.1", "10.20.30-beta.40"] {
            assert_eq!(v(good).to_string(), good);
        }
        for bad in [
            "",
            "1.2",
            "v1.2.3",
            "1.2.3-beta",
            "1.2.3-beta.01",
            "1.2.3-beta.x",
            "1.2.3-beta.1.2",
            "1.2.3-rc.1",
            "1.2.3+build",
            " 1.2.3",
            "1.2.3-beta.11111111111111111111111111",
        ] {
            assert!(ReleaseVersion::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tags_need_their_v() {
        assert_eq!(
            ReleaseVersion::from_tag("v1.2.0-beta.3").unwrap(),
            v("1.2.0-beta.3")
        );
        for bad in ["1.2.0", "vv1.2.0", "V1.2.0", "v0.9.0-legacy", "nightly"] {
            assert!(ReleaseVersion::from_tag(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn betas_count_numerically_and_come_before_stable() {
        assert!(v("1.0.0-beta.2") < v("1.0.0-beta.10"));
        assert!(v("1.0.0-beta.10") < v("1.0.0"));
        assert!(v("1.0.0") < v("1.0.1-beta.1"));
    }

    #[test]
    fn stable_never_offers_a_beta_and_no_channel_a_downgrade() {
        let (stable, beta) = (Channel::Stable, Channel::Beta);
        assert!(stable.offers(&v("1.1.0"), &v("1.0.0")));
        assert!(!stable.offers(&v("1.1.0-beta.1"), &v("1.0.0")));
        assert!(beta.offers(&v("1.1.0-beta.1"), &v("1.0.0")));
        assert!(beta.offers(&v("1.1.0"), &v("1.1.0-beta.1")));
        // a node that left the beta channel waits for something newer
        assert!(!stable.offers(&v("1.0.0"), &v("1.1.0-beta.1")));
        assert!(stable.offers(&v("1.1.0"), &v("1.1.0-beta.1")));
        for channel in [stable, beta] {
            assert!(!channel.offers(&v("1.0.0"), &v("1.0.0")));
            assert!(!channel.offers(&v("0.9.0"), &v("1.0.0")));
        }
    }

    #[test]
    fn a_patch_release_changes_the_last_number_only() {
        assert!(v("1.2.4").is_patch_of(&v("1.2.3")));
        for (candidate, current) in [
            ("1.2.3", "1.2.3"),
            ("1.2.2", "1.2.3"),
            ("1.3.0", "1.2.3"),
            ("2.2.4", "1.2.3"),
            ("1.2.4-beta.1", "1.2.3"),
            ("1.2.3", "1.2.3-beta.1"),
        ] {
            assert!(!v(candidate).is_patch_of(&v(current)), "{candidate}");
        }
    }

    #[test]
    fn the_channels_are_named_as_in_the_api() {
        assert_eq!(serde_json::to_string(&Channel::Beta).unwrap(), "\"beta\"");
        assert_eq!(
            serde_json::from_str::<Channel>("\"stable\"").unwrap(),
            Channel::default()
        );
    }
}
