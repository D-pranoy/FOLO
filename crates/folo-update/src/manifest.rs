//! The update manifest, `folo-update.json` (ADR-0047 D4 and D5,
//! docs/specs/update-manifest.md).

use std::collections::HashSet;

use minisign_verify::{PublicKey, Signature};

use crate::verify::decode_signature;
use crate::{Channel, InstallType, ReleaseVersion, TrustedKeys, UpdateError};

/// The manifest format this crate reads.
pub const FORMAT: u32 = 1;
/// The longest manifest that is read.
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// The largest artifact a manifest may list.
pub const MAX_ARTIFACT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_FILE_NAME: usize = 128;

#[derive(serde::Deserialize)]
struct FormatOnly {
    format: u32,
}

/// Unknown members are ignored, so a later release can add some.
#[derive(serde::Deserialize)]
struct Manifest {
    version: String,
    source_link: String,
    artifacts: Vec<Entry>,
}

#[derive(serde::Deserialize)]
struct Entry {
    install_type: String,
    arch: String,
    file: String,
    size: u64,
    sha256: String,
    signature: String,
}

/// An update this node may install, from a manifest whose signature verified.
#[derive(Debug, Clone)]
pub struct Update {
    pub version: ReleaseVersion,
    /// The source-link contract version of the release, `(major, minor)`:
    /// when it differs, the controller updates first (ADR-0020 D5).
    pub source_link: (u32, u32),
    /// What to download. `None` for installs that are only told.
    pub artifact: Option<Artifact>,
}

/// A file of the release, for this install type and architecture.
#[derive(Clone)]
pub struct Artifact {
    /// The file's name in the release: a plain name, safe to create.
    pub file: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub(crate) signature: Signature,
    pub(crate) key: PublicKey,
}

impl std::fmt::Debug for Artifact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Artifact")
            .field("file", &self.file)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Update {
    /// Verifies the manifest of `release` and finds what this install needs.
    /// `arch` is Rust's name for it ([`std::env::consts::ARCH`]).
    ///
    /// The signature is checked before anything in the manifest is read.
    ///
    /// # Errors
    ///
    /// When the signature is wrong, the manifest breaks its format or belongs
    /// to another version, the version isn't newer than `current` or not on
    /// the channel, or nothing in it fits this install.
    #[allow(clippy::too_many_arguments)] // each is a different fact the check needs
    pub fn from_manifest(
        manifest: &[u8],
        signature: &str,
        keys: &TrustedKeys,
        release: &ReleaseVersion,
        current: &ReleaseVersion,
        channel: Channel,
        install_type: InstallType,
        arch: &str,
    ) -> Result<Self, UpdateError> {
        if manifest.len() > MAX_MANIFEST_BYTES {
            return Err(bad("it is too long"));
        }
        keys.verify(manifest, signature)?;

        let json = |why: serde_json::Error| bad(why.to_string());
        let FormatOnly { format } = serde_json::from_slice(manifest).map_err(json)?;
        if format != FORMAT {
            return Err(bad(format!("format {format} is not {FORMAT}")));
        }
        let manifest: Manifest = serde_json::from_slice(manifest).map_err(json)?;
        let version = ReleaseVersion::parse(&manifest.version)?;
        if version != *release {
            return Err(UpdateError::WrongVersion {
                release: release.to_string(),
                manifest: version.to_string(),
            });
        }
        let source_link =
            contract_version(&manifest.source_link).ok_or_else(|| bad("source_link"))?;
        let mut seen = HashSet::new();
        for entry in &manifest.artifacts {
            entry.check()?;
            if !seen.insert((&entry.install_type, &entry.arch)) {
                return Err(bad(format!(
                    "{} on {} is listed twice",
                    entry.install_type, entry.arch
                )));
            }
        }
        if !channel.offers(&version, current) {
            return Err(UpdateError::NotEligible(version.to_string()));
        }

        let artifact = if install_type.updates_itself() {
            let entry = manifest
                .artifacts
                .iter()
                .find(|e| e.install_type == install_type.id() && e.arch == arch)
                .ok_or_else(|| UpdateError::NoArtifact {
                    install_type: install_type.id().to_owned(),
                    arch: arch.to_owned(),
                })?;
            let signature = decode_signature(&entry.signature)?;
            Some(Artifact {
                file: entry.file.clone(),
                size: entry.size,
                sha256: parse_sha256(&entry.sha256).ok_or_else(|| bad("sha256"))?,
                key: keys.key_of(&signature)?.clone(),
                signature,
            })
        } else {
            None
        };
        Ok(Self {
            version,
            source_link,
            artifact,
        })
    }
}

impl Entry {
    /// The rules every entry keeps, also one for an install type this build
    /// doesn't know.
    fn check(&self) -> Result<(), UpdateError> {
        if !is_plain_name(&self.file) {
            return Err(bad("an artifact's file isn't a plain file name"));
        }
        if self.size == 0 || self.size > MAX_ARTIFACT_BYTES {
            return Err(bad(format!("the size of {}", self.file)));
        }
        if parse_sha256(&self.sha256).is_none() {
            return Err(bad(format!("the sha256 of {}", self.file)));
        }
        Ok(())
    }
}

fn bad(why: impl Into<String>) -> UpdateError {
    UpdateError::BadManifest(why.into())
}

/// Letters, digits, `.`, `_` and `-`, starting with a letter or digit and not
/// ending in a dot: no folders, drives, streams or hidden files.
fn is_plain_name(name: &str) -> bool {
    name.len() <= MAX_FILE_NAME
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// 64 lower-case hex digits.
fn parse_sha256(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(bytes)
}

/// `1.0`, or `1.0.2`, whose patch part doesn't matter here.
fn contract_version(text: &str) -> Option<(u32, u32)> {
    let parts: Vec<u32> = text
        .split('.')
        .map(|part| {
            part.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| part.parse().ok())?
        })
        .collect::<Option<_>>()?;
    match parts[..] {
        [major, minor] | [major, minor, _] => Some((major, minor)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_plain() {
        for good in ["FOLO_1.2.0_x64-setup.exe", "folo_1.2.0_linux_arm64.tar.gz"] {
            assert!(is_plain_name(good), "{good}");
        }
        for bad in [
            "", ".", "..", ".hidden", "a/b", "a\\b", "../a", "C:a", "a:stream", "a b", "a.",
            "-flag", "a\0", "\u{e9}",
        ] {
            assert!(!is_plain_name(bad), "{bad:?}");
        }
        assert!(!is_plain_name(&"a".repeat(MAX_FILE_NAME + 1)));
    }

    #[test]
    fn checksums_are_lower_case_hex() {
        assert_eq!(parse_sha256(&"0f".repeat(32)), Some([15; 32]));
        for bad in ["0F".repeat(32), "0f".repeat(31), "+f".repeat(32)] {
            assert!(parse_sha256(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn contract_versions_have_two_or_three_numbers() {
        assert_eq!(contract_version("1.0"), Some((1, 0)));
        assert_eq!(contract_version("2.13.4"), Some((2, 13)));
        for bad in ["", "1", "1.", "1.+2", "1.2.3.4", "v1.0", "1.99999999999"] {
            assert!(contract_version(bad).is_none(), "{bad}");
        }
    }
}
