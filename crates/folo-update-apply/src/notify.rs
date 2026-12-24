//! Installs that the node doesn't update: those of a package or container
//! manager, and those it can't write to (ADR-0053 D10 and D11).

use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use folo_update::{InstallType, ReleaseVersion};

use crate::state::retry;
use crate::{ApplyError, Next, Plan, Strategy, Verified};

/// The releases' pages.
const RELEASES: &str = "https://github.com/D-pranoy/FOLO/releases/tag/v";

/// How an admin updates an install that FOLO doesn't update itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instructions {
    /// What to do, in a sentence or two.
    pub text: String,
    /// The commands, in order.
    pub commands: Vec<String>,
    pub release_url: String,
}

/// Why the node doesn't update an install by itself.
#[derive(Debug, Clone)]
pub(crate) enum Reason {
    /// A package or container manager does.
    Manager(InstallType),
    /// An archive install whose launcher didn't start the node: nothing could
    /// roll the update back.
    NoLauncher,
    /// The node may not write where its files are. For a service that is how
    /// it should be: it can't replace the program it runs.
    ReadOnly(PathBuf),
}

impl Reason {
    pub(crate) fn instructions(&self, version: &ReleaseVersion) -> Instructions {
        const BY_HAND: &str = "Download the new version from the release page, stop FOLO, put the new files in the place of the old ones, and start it again. Keep the folder \"data\" if there is one.";
        let (text, commands): (String, &[&str]) = match self {
            Self::Manager(InstallType::Deb) => (
                "Download the .deb package for your computer from the release page. Then install it from the folder it is in.".to_owned(),
                &["sudo apt install ./<the downloaded file>.deb"],
            ),
            Self::Manager(InstallType::Rpm) => (
                "Download the .rpm package for your computer from the release page. Then install it from the folder it is in.".to_owned(),
                &["sudo dnf install ./<the downloaded file>.rpm"],
            ),
            Self::Manager(InstallType::Aur) => (
                "Update the folo-bin package with your AUR helper, or build it again with makepkg. The AUR can be a little later than the release.".to_owned(),
                &["paru -S folo-bin"],
            ),
            Self::Manager(InstallType::Docker) => (
                "Run this in the folder of your compose.yaml. If it names a version of the image, change that first.".to_owned(),
                &["docker compose pull", "docker compose up -d"],
            ),
            Self::Manager(_) => (BY_HAND.to_owned(), &[]),
            Self::NoLauncher => (
                format!("FOLO can't update itself here, because its launcher didn't start it. {BY_HAND}"),
                &[],
            ),
            Self::ReadOnly(folder) => (
                format!(
                    "FOLO can't update itself here, because it may not write to {}. {BY_HAND}",
                    folder.display()
                ),
                &[],
            ),
        };
        Instructions {
            text,
            commands: commands.iter().map(|&command| command.to_owned()).collect(),
            release_url: format!("{RELEASES}{version}"),
        }
    }
}

/// Never touches the install.
pub(crate) struct NotifyOnly(pub Reason);

impl Strategy for NotifyOnly {
    fn plan(&self, version: &ReleaseVersion) -> Result<Plan, ApplyError> {
        Ok(Plan::Tell(self.0.instructions(version)))
    }

    fn apply(&self, package: &Verified) -> Result<Next, ApplyError> {
        Err(ApplyError::ByHand(self.0.instructions(package.version())))
    }
}

/// Whether this process has no right to write there, or nobody has, as in the
/// sandbox of a service with `ProtectSystem=strict`.
pub(crate) fn may_not_write(why: &std::io::Error) -> bool {
    matches!(
        why.kind(),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
    )
}

/// The first of `folders` that this process can't write to. It tries: rights
/// alone don't tell about a read-only file system or a service's sandbox.
pub(crate) fn read_only<'a>(folders: &[&'a Path]) -> Result<Option<&'a Path>, ApplyError> {
    for folder in folders {
        let probe = folder.join(format!(".folo-probe-{}", std::process::id()));
        match File::create_new(&probe) {
            Ok(file) => {
                drop(file);
                retry(|| fs::remove_file(&probe))?;
            }
            Err(why) if why.kind() == ErrorKind::AlreadyExists => {}
            Err(why) if may_not_write(&why) => return Ok(Some(folder)),
            Err(why) => return Err(why.into()),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both ways a system says no. A full disk isn't one.
    #[test]
    fn a_read_only_system_is_like_missing_rights() {
        for kind in [ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem] {
            assert!(may_not_write(&kind.into()), "{kind}");
        }
        assert!(!may_not_write(&ErrorKind::StorageFull.into()));
        #[cfg(target_os = "linux")]
        assert!(may_not_write(&std::io::Error::from_raw_os_error(30))); // EROFS
    }
}
