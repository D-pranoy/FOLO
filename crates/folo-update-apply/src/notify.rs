//! Installs that a package or container manager updates (ADR-0053 D10).

use folo_update::{InstallType, ReleaseVersion};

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

pub(crate) struct NotifyOnly {
    install_type: InstallType,
}

impl NotifyOnly {
    pub(crate) fn new(install_type: InstallType) -> Self {
        Self { install_type }
    }

    fn instructions(&self, version: &ReleaseVersion) -> Instructions {
        let (text, commands): (_, &[&str]) = match self.install_type {
            InstallType::Deb => (
                "Download the .deb package for your computer from the release page. Then install it from the folder it is in.",
                &["sudo apt install ./<the downloaded file>.deb"],
            ),
            InstallType::Rpm => (
                "Download the .rpm package for your computer from the release page. Then install it from the folder it is in.",
                &["sudo dnf install ./<the downloaded file>.rpm"],
            ),
            InstallType::Aur => (
                "Update the folo-bin package with your AUR helper, or build it again with makepkg. The AUR can be a little later than the release.",
                &["paru -S folo-bin"],
            ),
            InstallType::Docker => (
                "Run this in the folder of your compose.yaml. If it names a version of the image, change that first.",
                &["docker compose pull", "docker compose up -d"],
            ),
            _ => ("Download the new version from the release page.", &[]),
        };
        Instructions {
            text: text.to_owned(),
            commands: commands.iter().map(|&command| command.to_owned()).collect(),
            release_url: format!("{RELEASES}{version}"),
        }
    }
}

impl Strategy for NotifyOnly {
    fn plan(&self, version: &ReleaseVersion) -> Result<Plan, ApplyError> {
        Ok(Plan::Tell(self.instructions(version)))
    }

    fn apply(&self, _package: &Verified) -> Result<Next, ApplyError> {
        Err(ApplyError::NotifyOnly)
    }
}
