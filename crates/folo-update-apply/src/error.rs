//! Why an update wasn't downloaded or applied.

use std::path::PathBuf;

use folo_update::UpdateError;

use crate::Instructions;

/// Why a file couldn't be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// Not an HTTPS address, or one with a user name in it.
    NotHttps(String),
    /// The server refused.
    Status(u16),
    /// The connection failed, broke off or stood still.
    Network(String),
    /// The answer makes no sense, or is longer than allowed.
    BadAnswer(String),
}

impl FetchError {
    /// Whether asking again can help.
    #[must_use]
    pub fn is_passing(&self) -> bool {
        match self {
            Self::NotHttps(_) | Self::BadAnswer(_) => false,
            Self::Status(code) => matches!(code, 408 | 416 | 425 | 429 | 500..=599),
            Self::Network(_) => true,
        }
    }
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotHttps(url) => write!(f, "{url:?} is not an HTTPS address"),
            Self::Status(code) => write!(f, "the server answered {code}"),
            Self::Network(why) => write!(f, "the connection failed: {why}"),
            Self::BadAnswer(why) => write!(f, "the server's answer is unusable: {why}"),
        }
    }
}

impl std::error::Error for FetchError {}

/// Why an update wasn't applied. The version that runs is untouched.
#[derive(Debug)]
pub enum ApplyError {
    /// The download isn't the artifact the manifest describes, or can't be read.
    Refused(UpdateError),
    Fetch(FetchError),
    /// The update has no artifact for this install: it is only announced.
    NothingToDownload,
    /// This install isn't updated by the node: here is how an admin does it.
    ByHand(Instructions),
    /// Another update is being applied.
    Busy,
    /// The running version is still on trial, or waits for a restart.
    Unfinished,
    /// This version was tried before and failed. An admin can approve it again.
    FailedBefore(String),
    /// Not newer than the version that runs.
    NotNewer(String),
    /// The archive breaks the rules of docs/specs/archive-install.md.
    BadArchive(String),
    /// `launcher.json` or the updates folder's record can't be used.
    BadState(String),
    /// The install doesn't look as its marker says.
    BadInstall(String),
    /// Another user could change what the node would run or keep there.
    Unsafe(String),
    /// The installer needs administrator rights, which the node doesn't have.
    NeedsAdmin(PathBuf),
    Io(std::io::Error),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "the update is refused: {why}"),
            Self::Fetch(why) => write!(f, "the download failed: {why}"),
            Self::NothingToDownload => f.write_str("this update has nothing to download"),
            Self::ByHand(how) => write!(f, "this install is updated by hand: {}", how.text),
            Self::Busy => f.write_str("another update is being applied"),
            Self::Unfinished => f.write_str("the last update isn't finished yet"),
            Self::FailedBefore(version) => {
                write!(f, "{version} failed on this computer before")
            }
            Self::NotNewer(version) => write!(f, "{version} is not newer than what runs"),
            Self::BadArchive(why) => write!(f, "the archive is refused: {why}"),
            Self::BadState(why) => write!(f, "the update record can't be used: {why}"),
            Self::BadInstall(why) => write!(f, "this install can't be updated: {why}"),
            Self::Unsafe(why) => write!(f, "it isn't safe to update: {why}"),
            Self::NeedsAdmin(path) => {
                write!(f, "{} needs administrator rights", path.display())
            }
            Self::Io(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for ApplyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Refused(why) => Some(why),
            Self::Fetch(why) => Some(why),
            Self::Io(why) => Some(why),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ApplyError {
    fn from(why: std::io::Error) -> Self {
        Self::Io(why)
    }
}

impl From<FetchError> for ApplyError {
    fn from(why: FetchError) -> Self {
        Self::Fetch(why)
    }
}

impl From<UpdateError> for ApplyError {
    fn from(why: UpdateError) -> Self {
        Self::Refused(why)
    }
}
