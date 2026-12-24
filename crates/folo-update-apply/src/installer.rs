//! The Windows installer: a detached silent run (ADR-0053 D7).

use std::path::PathBuf;

use folo_update::ReleaseVersion;

use crate::folders::{lock, may_apply};
use crate::health::{begin_trial, undo_trial};
use crate::private;
use crate::state::{State, record};
use crate::{ApplyError, Installed, Next, Plan, Strategy, Verified};

/// The installer's command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallerCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// Starts an installer. Tests bring one that only takes note.
pub(crate) trait Run: Send + Sync {
    /// Starts it so that it outlives this process, and doesn't wait for it.
    ///
    /// # Errors
    ///
    /// When it can't be started.
    fn run(&self, command: &InstallerCommand) -> Result<(), ApplyError>;
}

/// Starts it for real.
pub(crate) struct SystemRun;

impl Run for SystemRun {
    fn run(&self, command: &InstallerCommand) -> Result<(), ApplyError> {
        const ERROR_ELEVATION_REQUIRED: i32 = 740;
        let mut process = std::process::Command::new(&command.program);
        process
            .args(&command.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // Not in the node's folder, which the installer replaces
        if let Some(folder) = command.program.parent() {
            process.current_dir(folder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            process.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        match process.spawn() {
            Ok(_) => Ok(()),
            Err(why) if why.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
                Err(ApplyError::NeedsAdmin(command.program.clone()))
            }
            Err(why) => Err(why.into()),
        }
    }
}

pub(crate) struct Installer<R> {
    updates: PathBuf,
    running: ReleaseVersion,
    service: bool,
    run: R,
}

impl<R: Run> Installer<R> {
    pub(crate) fn new(installed: &Installed, run: R) -> Self {
        Self {
            updates: installed.updates(),
            running: installed.running.clone(),
            service: installed.service,
            run,
        }
    }

    /// Silent, as an update (the hooks keep the earlier choices), and for the
    /// app started again afterwards. A service is started by the hooks.
    fn args(&self) -> Vec<String> {
        let mut args = vec!["/S".to_owned(), "/UPDATE".to_owned()];
        if !self.service {
            args.push("/R".to_owned());
        }
        args
    }

    fn check(&self, version: &ReleaseVersion) -> Result<(), ApplyError> {
        let state = State::load(&record(&self.updates))?;
        if state.as_ref().is_some_and(|state| state.trial.is_some()) {
            return Err(ApplyError::Unfinished);
        }
        may_apply(version, &self.running, state.as_ref())
    }
}

impl<R: Run> Strategy for Installer<R> {
    fn plan(&self, version: &ReleaseVersion) -> Result<Plan, ApplyError> {
        self.check(version)?;
        Ok(Plan::RunInstaller { args: self.args() })
    }

    fn apply(&self, package: &Verified) -> Result<Next, ApplyError> {
        let _updates = private::folder(&self.updates, true)?;
        let Some(_lock) = lock(&self.updates.join("update.lock"))? else {
            return Err(ApplyError::Busy);
        };
        self.check(package.version())?;
        // Held until the installer has started, like the file in `package`:
        // what starts is what was checked, and nothing was put beside it
        let (program, _folder) = package.to_run()?;
        // Noted first: the installer may stop this node at any moment
        let before = begin_trial(&self.updates, &self.running, package.version())?;
        let command = InstallerCommand {
            program,
            args: self.args(),
        };
        if let Err(why) = self.run.run(&command) {
            undo_trial(&self.updates, before.as_ref())?;
            return Err(why);
        }
        Ok(Next::InstallerRunning)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use folo_update::InstallType;

    use super::*;
    use crate::download::verified;
    use crate::testing::{Folder, update, v};
    use crate::{AfterTrial, Startup, did_not_happen, startup};

    const KIND: InstallType = InstallType::WindowsInstaller;

    /// Takes note of the command; no test ever starts an installer.
    #[derive(Default)]
    struct Noted {
        commands: Mutex<Vec<InstallerCommand>>,
        needs_admin: bool,
    }

    impl Run for &Noted {
        fn run(&self, command: &InstallerCommand) -> Result<(), ApplyError> {
            self.commands.lock().unwrap().push(command.clone());
            if self.needs_admin {
                return Err(ApplyError::NeedsAdmin(command.program.clone()));
            }
            Ok(())
        }
    }

    fn installed(folder: &Folder, running: &str) -> Installed {
        Installed {
            install_type: KIND,
            executable: folder.join("folo.exe"),
            appimage: None,
            home: folder.join("home"),
            data: folder.join("data"),
            running: v(running),
            launched: false,
            service: false,
        }
    }

    fn apply(folder: &Folder, noted: &Noted, service: bool) -> Result<Next, ApplyError> {
        let installed = Installed {
            service,
            ..installed(folder, "1.1.0")
        };
        let package = verified(
            &update(KIND, "1.2.0", b"setup"),
            &installed.updates(),
            b"setup",
        );
        Installer::new(&installed, noted).apply(&package)
    }

    #[test]
    fn the_checked_download_runs_silently_as_an_update() {
        for (service, args) in [
            (true, &["/S", "/UPDATE"][..]),
            (false, &["/S", "/UPDATE", "/R"]),
        ] {
            let (folder, noted) = (Folder::new(), Noted::default());
            let next = apply(&folder, &noted, service).unwrap();
            assert_eq!(next, Next::InstallerRunning);
            let commands = noted.commands.lock().unwrap();
            assert_eq!(commands.len(), 1);
            assert_eq!(commands[0].args, args);
            let expected = folder.join("data/updates/download/FOLO_x64-setup.exe");
            assert_eq!(
                std::fs::canonicalize(&commands[0].program).unwrap(),
                std::fs::canonicalize(expected).unwrap()
            );
        }
    }

    /// `data/updates` was a junction to a folder of another user's, who points it
    /// elsewhere after the check: the checked file starts, or none.
    #[cfg(windows)]
    #[test]
    fn a_junction_changed_after_the_check_changes_nothing() {
        let (folder, noted) = (Folder::new(), Noted::default());
        let (real, link) = (folder.join("real"), folder.join("data").join("updates"));
        std::fs::create_dir(folder.join("data")).unwrap();
        let package = verified(&update(KIND, "1.2.0", b"setup"), &real, b"setup");
        let junction = |to: &std::path::Path| {
            let _ = std::fs::remove_dir(&link);
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([&*link, to])
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        };
        junction(&real);
        let evil = folder.join("evil");
        std::fs::create_dir_all(evil.join("download")).unwrap();
        std::fs::write(evil.join("download/FOLO_x64-setup.exe"), "evil").unwrap();
        junction(&evil);
        let installed = installed(&folder, "1.1.0");
        let result = Installer::new(&installed, &noted).apply(&package);
        // The record would go through the junction, so nothing starts at all
        assert!(matches!(result, Err(ApplyError::Unsafe(_))), "{result:?}");
        assert!(noted.commands.lock().unwrap().is_empty());
        let (path, _held) = package.to_run().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"setup");
    }

    /// A folder that lost its protection between the check and the start.
    #[cfg(windows)]
    #[test]
    fn a_folder_opened_up_after_the_check_is_noticed() {
        let (folder, noted) = (Folder::new(), Noted::default());
        let installed = installed(&folder, "1.1.0");
        let package = verified(
            &update(KIND, "1.2.0", b"setup"),
            &installed.updates(),
            b"setup",
        );
        let granted = std::process::Command::new("icacls")
            .arg(installed.updates().join("download"))
            .args(["/grant", "*S-1-5-32-545:(OI)(CI)(M)", "/Q"]) // BUILTIN\Users
            .output()
            .unwrap();
        assert!(granted.status.success(), "{granted:?}");
        let result = Installer::new(&installed, &noted).apply(&package);
        assert!(matches!(result, Err(ApplyError::Unsafe(_))), "{result:?}");
        assert!(noted.commands.lock().unwrap().is_empty());
        assert!(!record(&installed.updates()).exists());
    }

    #[test]
    fn a_healthy_new_version_ends_the_trial() {
        let (folder, noted) = (Folder::new(), Noted::default());
        apply(&folder, &noted, true).unwrap();
        let new = installed(&folder, "1.2.0");
        let Startup::Trial(trial) = startup(&new).unwrap() else {
            panic!("1.2.0 must be on trial");
        };
        trial.healthy().unwrap();
        assert!(matches!(startup(&new).unwrap(), Startup::Normal));
    }

    #[test]
    fn an_unhealthy_new_version_keeps_running_and_is_reported() {
        let (folder, noted) = (Folder::new(), Noted::default());
        apply(&folder, &noted, true).unwrap();
        let Startup::Trial(trial) = startup(&installed(&folder, "1.2.0")).unwrap() else {
            panic!("1.2.0 must be on trial");
        };
        let AfterTrial::KeepRunning(failed) = trial.unhealthy().unwrap() else {
            panic!("nothing rolls an installer back");
        };
        assert!(!failed.rolled_back);
        assert_eq!(failed.version, v("1.2.0"));
    }

    #[test]
    fn an_installer_that_did_nothing_is_reported() {
        let (folder, noted) = (Folder::new(), Noted::default());
        let old = installed(&folder, "1.1.0");
        assert_eq!(did_not_happen(&old).unwrap(), None);
        apply(&folder, &noted, true).unwrap();
        assert!(matches!(
            apply(&folder, &noted, true),
            Err(ApplyError::Unfinished)
        ));
        let failed = did_not_happen(&old).unwrap().unwrap();
        assert_eq!((failed.version, failed.rolled_back), (v("1.2.0"), true));
        // One attempt: nothing starts it again by itself
        assert!(matches!(
            apply(&folder, &noted, true),
            Err(ApplyError::FailedBefore(_))
        ));
        assert_eq!(noted.commands.lock().unwrap().len(), 1);
    }

    #[test]
    fn missing_rights_leave_no_trial_behind() {
        let folder = Folder::new();
        let noted = Noted {
            needs_admin: true,
            ..Noted::default()
        };
        let result = apply(&folder, &noted, false);
        assert!(matches!(result, Err(ApplyError::NeedsAdmin(_))));
        assert!(!record(&folder.join("data")).exists());
        let old = installed(&folder, "1.1.0");
        assert!(matches!(startup(&old).unwrap(), Startup::Normal));
    }

    /// Someone installed another version by hand in between.
    #[test]
    fn another_version_clears_the_record() {
        let (folder, noted) = (Folder::new(), Noted::default());
        apply(&folder, &noted, true).unwrap();
        let newer = installed(&folder, "1.3.0");
        assert!(matches!(startup(&newer).unwrap(), Startup::Normal));
        assert!(!record(&newer.updates()).exists());
    }
}
