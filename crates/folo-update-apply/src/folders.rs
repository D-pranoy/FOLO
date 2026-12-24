//! Archive installs: a folder per version behind the launcher's pointer
//! (ADR-0053 D3, docs/specs/archive-install.md).

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use folo_store::files::sync_dir;
use folo_update::{InstallType, ReleaseVersion};

use crate::archive::{self, Kind, LIMITS, Limits};
use crate::state::{LAUNCHER_FILE, State, retry};
use crate::{ApplyError, Installed, Next, Plan, Strategy, Verified};

pub(crate) const VERSIONS: &str = "versions";
const LOCK_FILE: &str = "update.lock";
/// Where a version is unpacked before it gets its name. Not a version, so
/// nothing starts it.
const STAGING: &str = ".staging";

/// The folder of the launcher that `executable` belongs to: where
/// `portable.ini` and a portable install's `data` are. `None` when the
/// executable isn't in the version folder of an archive install.
#[must_use]
pub fn launcher_folder(executable: &Path) -> Option<PathBuf> {
    let folder = executable.parent()?;
    ReleaseVersion::parse(folder.file_name()?.to_str()?).ok()?;
    let versions = folder.parent()?;
    let root = versions.parent()?;
    (versions.file_name()? == VERSIONS && root.join(LAUNCHER_FILE).is_file())
        .then(|| root.to_owned())
}

pub(crate) fn version_folder(root: &Path, version: &ReleaseVersion) -> PathBuf {
    root.join(VERSIONS).join(version.to_string())
}

/// Takes a lock file, for as long as the result lives.
pub(crate) fn lock(path: &Path) -> Result<Option<File>, ApplyError> {
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(why)) => Err(why.into()),
    }
}

pub(crate) struct Folders {
    root: PathBuf,
    install_type: InstallType,
    running: ReleaseVersion,
    limits: Limits,
}

impl Folders {
    pub(crate) fn new(installed: &Installed) -> Result<Self, ApplyError> {
        if !installed.launched {
            return Err(ApplyError::NoLauncher);
        }
        let root = launcher_folder(&installed.executable).ok_or_else(|| {
            ApplyError::BadInstall(format!(
                "{} isn't in a version folder of a launcher",
                installed.executable.display()
            ))
        })?;
        Ok(Self {
            root,
            install_type: installed.install_type,
            running: installed.running.clone(),
            limits: LIMITS,
        })
    }

    /// The state, if `version` may be applied now.
    fn check(&self, version: &ReleaseVersion) -> Result<State, ApplyError> {
        let path = self.root.join(LAUNCHER_FILE);
        let state = State::load(&path)?
            .ok_or_else(|| ApplyError::BadState(format!("{} is missing", path.display())))?;
        // On trial, or already switched and waiting for the restart
        if state.trial.is_some() || state.current != self.running {
            return Err(ApplyError::Unfinished);
        }
        may_apply(version, &self.running, Some(&state))?;
        Ok(state)
    }

    /// Unpacks `package` and checks that it is what the launcher can start.
    fn unpack(
        &self,
        package: &Verified,
        program: Option<&str>,
        staging: &Path,
    ) -> Result<(), ApplyError> {
        let kind = if self.install_type == InstallType::LinuxHeadless {
            Kind::TarGz
        } else {
            Kind::Zip
        };
        fs::create_dir(staging)?;
        let prefix = format!("{VERSIONS}/{}", package.version());
        archive::unpack(kind, package.file(), &prefix, staging, self.limits)?;
        let program = program
            .ok_or_else(|| ApplyError::BadState(format!("{LAUNCHER_FILE} names no program")))?;
        if !is_program(&staging.join(program)) {
            return Err(ApplyError::BadArchive(format!(
                "it has no {prefix}/{program}"
            )));
        }
        if InstallType::beside(staging)? != Some(self.install_type) {
            return Err(ApplyError::BadArchive(format!(
                "its marker isn't {}",
                self.install_type.id()
            )));
        }
        Ok(())
    }

    /// Deletes every version but the one that runs, and what an interrupted
    /// update left.
    fn tidy(&self, versions: &Path) -> Result<(), ApplyError> {
        let running = self.running.to_string();
        for entry in fs::read_dir(versions)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy() == running.as_str() {
                continue;
            }
            if entry.file_type()?.is_dir() {
                retry(|| fs::remove_dir_all(entry.path()))?;
            } else {
                retry(|| fs::remove_file(entry.path()))?;
            }
        }
        Ok(())
    }
}

/// Whether the launcher can start it.
pub(crate) fn is_program(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    let startable = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let startable = true;
    // A Linux archive's modes don't survive on Windows, where only tests unpack one
    meta.is_file() && meta.len() > 0 && startable
}

/// The rules for every install that updates itself: only a newer version, and
/// none that failed before.
pub(crate) fn may_apply(
    version: &ReleaseVersion,
    running: &ReleaseVersion,
    state: Option<&State>,
) -> Result<(), ApplyError> {
    if version <= running {
        return Err(ApplyError::NotNewer(version.to_string()));
    }
    if state.is_some_and(|state| state.failed.as_ref() == Some(version)) {
        return Err(ApplyError::FailedBefore(version.to_string()));
    }
    Ok(())
}

impl Strategy for Folders {
    fn plan(&self, version: &ReleaseVersion) -> Result<Plan, ApplyError> {
        self.check(version)?;
        Ok(Plan::Folders {
            from: version_folder(&self.root, &self.running),
            to: version_folder(&self.root, version),
        })
    }

    fn apply(&self, package: &Verified) -> Result<Next, ApplyError> {
        let Some(_lock) = lock(&self.root.join(LOCK_FILE))? else {
            return Err(ApplyError::Busy);
        };
        let mut state = self.check(package.version())?;
        let versions = self.root.join(VERSIONS);
        self.tidy(&versions)?;
        let staging = versions.join(STAGING);
        let target = version_folder(&self.root, package.version());
        let unpacked = self
            .unpack(package, state.program.as_deref(), &staging)
            .and_then(|()| Ok(retry(|| fs::rename(&staging, &target))?));
        if let Err(why) = unpacked {
            let _ = fs::remove_dir_all(&staging);
            return Err(why);
        }
        sync_dir(&versions);
        // Until here the old version is current; this one step switches
        state.switch(package.version().clone());
        state.save(&self.root.join(LAUNCHER_FILE))?;
        Ok(Next::Restart)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::download::verified;
    use crate::testing::{
        Folder, archive_install, package, read_state, tar_gz, update, v, write_state,
    };

    const KIND: InstallType = InstallType::LinuxHeadless;

    fn installed(root: &Path, install_type: InstallType) -> Installed {
        Installed {
            install_type,
            executable: archive_install(root, install_type),
            appimage: None,
            updates: root.join("data"),
            running: v("1.1.0"),
            launched: true,
            service: false,
        }
    }

    fn apply(installed: &Installed, version: &str, archive: &[u8]) -> Result<Next, ApplyError> {
        let update = update(installed.install_type, version, archive);
        let package = verified(&update, &installed.updates, archive);
        installed.strategy()?.apply(&package)
    }

    /// The names in `versions`.
    fn versions(root: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(root.join(VERSIONS))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn every_archive_install_switches_to_its_new_folder() {
        for install_type in [
            InstallType::WindowsPortable,
            InstallType::WindowsHeadless,
            KIND,
        ] {
            let root = Folder::new();
            let installed = installed(&root, install_type);
            fs::write(root.join("portable.ini"), "").unwrap();
            let archive = package(install_type, "1.2.0", b"the new node");
            let next = apply(&installed, "1.2.0", &archive).unwrap();
            assert_eq!(next, Next::Restart);
            assert_eq!(versions(&root), ["1.1.0", "1.2.0"]);
            let new = root.join("versions/1.2.0");
            assert_eq!(fs::read(new.join("lib/engine.bin")).unwrap(), b"the engine");
            assert_eq!(
                read_state(&root)["trial"],
                json!({"previous": "1.1.0", "started": false})
            );
            assert_eq!(read_state(&root)["current"], "1.2.0");
            // The archive's own launcher and state stay out
            let launcher = root.join(crate::testing::PROGRAM);
            assert_eq!(fs::read(launcher).unwrap(), b"the launcher");
            assert!(root.join("portable.ini").exists());
            // Until the restart nothing else is applied
            let again = apply(&installed, "1.3.0", &package(install_type, "1.3.0", b"x"));
            assert!(matches!(again, Err(ApplyError::Unfinished)), "{again:?}");
        }
    }

    /// A power loss before the switch leaves the old version current, and
    /// pieces that the next try clears away.
    #[test]
    fn an_interrupted_update_is_done_again() {
        let root = Folder::new();
        let installed = installed(&root, KIND);
        for leftover in ["versions/.staging/lib", "versions/1.2.0", "versions/1.0.0"] {
            fs::create_dir_all(root.join(leftover)).unwrap();
            fs::write(root.join(leftover).join("half"), "x").unwrap();
        }
        assert_eq!(read_state(&root)["current"], "1.1.0");
        apply(&installed, "1.2.0", &package(KIND, "1.2.0", b"new")).unwrap();
        assert_eq!(versions(&root), ["1.1.0", "1.2.0"]);
        assert!(!root.join("versions/1.2.0/half").exists());
    }

    #[test]
    fn a_refused_archive_changes_nothing() {
        let marker = KIND.id().as_bytes();
        let node = format!("versions/1.2.0/{}", crate::testing::PROGRAM);
        let cases = [
            ("another version", package(KIND, "1.3.0", b"new")),
            (
                "no program",
                tar_gz(&[("versions/1.2.0/install-type", marker, 0o644)]),
            ),
            ("no marker", tar_gz(&[(&node, b"new", 0o755)])),
            (
                "another install type",
                tar_gz(&[
                    (&node, b"new", 0o755),
                    ("versions/1.2.0/install-type", b"deb", 0o644),
                ]),
            ),
            (
                "a zip",
                package(InstallType::WindowsHeadless, "1.2.0", b"new"),
            ),
        ];
        for (name, archive) in cases {
            let root = Folder::new();
            let installed = installed(&root, KIND);
            let before = read_state(&root);
            let result = apply(&installed, "1.2.0", &archive);
            assert!(
                matches!(result, Err(ApplyError::BadArchive(_))),
                "{name}: {result:?}"
            );
            assert_eq!(read_state(&root), before, "{name}");
            assert_eq!(versions(&root), ["1.1.0"], "{name}");
        }
    }

    #[test]
    fn it_refuses_what_it_may_not_apply() {
        let root = Folder::new();
        let mut installed = installed(&root, KIND);
        let strategy = installed.strategy().unwrap();
        write_state(&root, &json!({"current": "1.1.0", "failed": "1.2.0"}));
        assert!(matches!(
            strategy.plan(&v("1.2.0")),
            Err(ApplyError::FailedBefore(_))
        ));
        assert!(strategy.plan(&v("1.2.1")).is_ok());
        for older in ["1.1.0", "1.0.9"] {
            assert!(matches!(
                strategy.plan(&v(older)),
                Err(ApplyError::NotNewer(_))
            ));
        }
        let trial = json!({"previous": "1.0.0", "started": true});
        write_state(&root, &json!({"current": "1.1.0", "trial": trial}));
        assert!(matches!(
            strategy.plan(&v("1.2.0")),
            Err(ApplyError::Unfinished)
        ));
        installed.launched = false;
        assert!(matches!(installed.strategy(), Err(ApplyError::NoLauncher)));
        installed.launched = true;
        installed.executable = root.join("folo");
        assert!(matches!(
            installed.strategy(),
            Err(ApplyError::BadInstall(_))
        ));
    }

    #[test]
    fn one_update_at_a_time() {
        let root = Folder::new();
        let installed = installed(&root, KIND);
        let held = lock(&root.join(LOCK_FILE)).unwrap().unwrap();
        let archive = package(KIND, "1.2.0", b"new");
        assert!(matches!(
            apply(&installed, "1.2.0", &archive),
            Err(ApplyError::Busy)
        ));
        drop(held);
        apply(&installed, "1.2.0", &archive).unwrap();
    }

    #[test]
    fn the_launcher_s_folder_is_found_from_the_node() {
        let root = Folder::new();
        let node = archive_install(&root, KIND);
        assert_eq!(launcher_folder(&node).as_deref(), Some(&*root));
        assert_eq!(launcher_folder(&root.join("folo")), None);
        assert_eq!(launcher_folder(&root.join("versions/x/folo")), None);
        fs::remove_file(root.join(LAUNCHER_FILE)).unwrap();
        assert_eq!(launcher_folder(&node), None);
    }
}
