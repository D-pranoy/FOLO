//! Why an update is refused.

/// Why an update is refused. Every one of them means: don't install.
#[derive(Debug)]
pub enum UpdateError {
    /// Not a version FOLO releases (`X.Y.Z` or `X.Y.Z-beta.N`).
    BadVersion(String),
    /// The install-type marker names no install type FOLO knows.
    BadMarker(String),
    /// The list of releases can't be read.
    BadReleases(String),
    /// A public key can't be read.
    BadKey,
    /// This build has no public key, so it can't trust any update.
    NoKeys,
    /// The signature can't be read.
    BadSignatureFormat,
    /// The signature was made with a key this build doesn't trust.
    UnknownKey,
    /// The signature doesn't belong to these bytes.
    BadSignature,
    /// The manifest verified, but breaks the format's rules.
    BadManifest(String),
    /// The manifest is for another version than its release.
    WrongVersion { release: String, manifest: String },
    /// The release isn't newer than the node, or not on its channel.
    NotEligible(String),
    /// The release has nothing for this install type and architecture.
    NoArtifact { install_type: String, arch: String },
    /// The download is shorter or longer than the manifest says.
    WrongSize { expected: u64, got: u64 },
    /// The download's SHA-256 isn't the manifest's.
    WrongChecksum,
    /// Reading failed.
    Io(std::io::Error),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadVersion(text) => write!(f, "{text:?} is not a FOLO release version"),
            Self::BadMarker(text) => write!(f, "{text:?} is not an install type"),
            Self::BadReleases(why) => write!(f, "the list of releases can't be read: {why}"),
            Self::BadKey => f.write_str("an update public key can't be read"),
            Self::NoKeys => f.write_str("this build has no update public key"),
            Self::BadSignatureFormat => f.write_str("the signature can't be read"),
            Self::UnknownKey => f.write_str("the signature is from a key this build doesn't trust"),
            Self::BadSignature => f.write_str("the signature doesn't match"),
            Self::BadManifest(why) => write!(f, "the update manifest is invalid: {why}"),
            Self::WrongVersion { release, manifest } => {
                write!(f, "release {release} carries a manifest for {manifest}")
            }
            Self::NotEligible(version) => write!(f, "{version} is not an update for this node"),
            Self::NoArtifact { install_type, arch } => {
                write!(f, "the release has nothing for {install_type} on {arch}")
            }
            Self::WrongSize { expected, got } => {
                write!(f, "the download has {got} bytes, not {expected}")
            }
            Self::WrongChecksum => f.write_str("the download's SHA-256 doesn't match"),
            Self::Io(why) => write!(f, "reading failed: {why}"),
        }
    }
}

impl std::error::Error for UpdateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(why) => Some(why),
            _ => None,
        }
    }
}

impl From<std::io::Error> for UpdateError {
    fn from(why: std::io::Error) -> Self {
        Self::Io(why)
    }
}
