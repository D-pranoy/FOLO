//! How each install type is updated, behind one trait (ADR-0020 D1).

use std::path::PathBuf;

use folo_update::{InstallType, ReleaseVersion};

use crate::appimage::AppImage;
use crate::documents::{Documents, UPDATES};
use crate::folders::{Folders, launcher_folder};
use crate::installer::{Installer, SystemRun};
use crate::launcher::LAUNCHER_ENV;
use crate::notify::{Instructions, NotifyOnly, Reason};
use crate::{ApplyError, Verified};

/// The install this node runs from.
#[derive(Debug, Clone)]
pub struct Installed {
    pub install_type: InstallType,
    /// The node's executable.
    pub executable: PathBuf,
    /// The `AppImage` file the node runs from, if that is certain:
    /// `$APPIMAGE` alone may be another program's.
    pub appimage: Option<PathBuf>,
    /// The node's home, where `node.toml` is, and its data folder. Both as
    /// absolute paths.
    pub home: PathBuf,
    pub data: PathBuf,
    /// The version that runs.
    pub running: ReleaseVersion,
    /// Whether the launcher started this process.
    pub launched: bool,
    /// Whether the node runs as a service.
    pub service: bool,
}

impl Installed {
    /// The install of this process. `None` without a marker: a build that no
    /// package installed, which isn't updated.
    ///
    /// # Errors
    ///
    /// When the marker can't be read, or the executable can't be found.
    pub fn detect(
        home: PathBuf,
        data: PathBuf,
        running: ReleaseVersion,
        service: bool,
    ) -> Result<Option<Self>, ApplyError> {
        let executable = std::env::current_exe()?;
        let folder = executable
            .parent()
            .ok_or_else(|| ApplyError::BadInstall("the executable has no folder".to_owned()))?;
        let Some(install_type) = InstallType::beside(folder)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            install_type,
            appimage: crate::appimage::running_image(&executable),
            executable,
            home,
            data,
            running,
            launched: std::env::var_os(LAUNCHER_ENV).is_some(),
            service,
        }))
    }

    /// The folder for downloads and records, in the data folder.
    #[must_use]
    pub fn updates(&self) -> PathBuf {
        self.data.join(UPDATES)
    }

    /// How this install is updated.
    ///
    /// # Errors
    ///
    /// When the install doesn't look as its marker says.
    pub fn strategy(&self) -> Result<Box<dyn Strategy>, ApplyError> {
        Ok(match self.install_type {
            InstallType::WindowsPortable
            | InstallType::WindowsHeadless
            | InstallType::LinuxHeadless => match self.launcher() {
                Some(root) => Box::new(Folders::new(self, root)?),
                None => Box::new(NotifyOnly(Reason::NoLauncher)),
            },
            InstallType::AppImage => Box::new(AppImage::new(self)?),
            InstallType::WindowsInstaller => Box::new(Installer::new(self, SystemRun)),
            InstallType::Deb | InstallType::Rpm | InstallType::Aur | InstallType::Docker => {
                Box::new(NotifyOnly(Reason::Manager(self.install_type)))
            }
        })
    }

    /// The folder of the launcher that started this node.
    fn launcher(&self) -> Option<PathBuf> {
        launcher_folder(&self.executable).filter(|_| self.launched)
    }

    /// What the launcher puts back when it goes back. Nothing goes back from
    /// the installer or the `AppImage`.
    pub(crate) fn documents(&self) -> Option<Documents> {
        self.has_launcher().then(|| Documents {
            home: self.home.clone(),
            data: self.data.clone(),
        })
    }

    /// Whether the launcher looks after this install's trial and rollback.
    pub(crate) fn has_launcher(&self) -> bool {
        matches!(
            self.install_type,
            InstallType::WindowsPortable
                | InstallType::WindowsHeadless
                | InstallType::LinuxHeadless
        )
    }
}

/// One way to update an install. The methods block.
pub trait Strategy: Send + Sync {
    /// What applying `version` would do. It checks what can be checked
    /// without the download, and changes nothing. It tries whether it could:
    /// an install that the node can't write to gets [`Plan::Tell`].
    ///
    /// # Errors
    ///
    /// The reason [`apply`](Self::apply) would refuse.
    fn plan(&self, version: &ReleaseVersion) -> Result<Plan, ApplyError>;

    /// Applies a checked download. After an error the version that runs is
    /// still the one that starts next.
    ///
    /// # Errors
    ///
    /// When this install can't take the update, or something fails.
    fn apply(&self, package: &Verified) -> Result<Next, ApplyError>;
}

/// What an update will do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Unpack into `to`, then start that instead of `from`.
    Folders { from: PathBuf, to: PathBuf },
    /// Replace this file, then start it again.
    ReplaceFile { file: PathBuf },
    /// Run the downloaded installer with these arguments.
    RunInstaller { args: Vec<String> },
    /// Nothing: tell the admin how.
    Tell(Instructions),
}

/// What the node has to do for the update to take effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Stop, and exit with [`EXIT_RESTART`](crate::EXIT_RESTART): the launcher
    /// starts the new version.
    Restart,
    /// Start this file again, and stop.
    Relaunch(PathBuf),
    /// Nothing: the installer stops this node and starts the new one. A node
    /// that still runs ten minutes later calls
    /// [`did_not_happen`](crate::did_not_happen).
    InstallerRunning,
}
