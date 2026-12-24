//! Archive installs: a folder per version behind the launcher's pointer
//! (ADR-0053 D3, docs/specs/archive-install.md).

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use folo_store::files::sync_dir;
use folo_update::{InstallType, ReleaseVersion};

use crate::archive::{self, Kind, LIMITS, Limits};
use crate::documents::Documents;
use crate::notify::{Reason, read_only};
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
    let mut options = File::options();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        // On Linux whoever can read a file can hold its lock
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path)?;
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
    documents: Option<Documents>,
    limits: Limits,
}

impl Folders {
    pub(crate) fn new(installed: &Installed, root: PathBuf) -> Result<Self, ApplyError> {
        // Updates delete old versions, and the data must not go with them. A
        // rollback puts all of the data back, and FOLO itself isn't data.
        let place = real(&root);
        for folder in [&installed.home, &installed.data] {
            let folder = real(folder);
            if folder.starts_with(place.join(VERSIONS)) || place.starts_with(&folder) {
                return Err(ApplyError::BadInstall(format!(
                    "its data and its program share the folder {}",
                    folder.display()
                )));
            }
        }
        Ok(Self {
            root,
            install_type: installed.install_type,
            running: installed.running.clone(),
            documents: installed.documents(),
            limits: LIMITS,
        })
    }

    /// Why an admin has to do it instead.
    fn by_hand(&self) -> Result<Option<Reason>, ApplyError> {
        let versions = self.root.join(VERSIONS);
        let folder = read_only(&[&self.root, &versions])?;
        Ok(folder.map(|folder| Reason::ReadOnly(folder.to_owned())))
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
        if let Some(documents) = &self.documents {
            documents.check()?;
        }
        Ok(state)
    }

    /// Unpacks `package` into `staging`, and returns the folder there that is
    /// the new version: `versions/<version>` in an archive that also serves
    /// a first install, or else the whole.
    fn unpack(
        &self,
        package: &Verified,
        program: Option<&str>,
        staging: &Path,
    ) -> Result<PathBuf, ApplyError> {
        let bad = |why: String| ApplyError::BadArchive(why);
        let (kind, suffix) = if self.install_type == InstallType::LinuxHeadless {
            (Kind::TarGz, ".tar.gz")
        } else {
            (Kind::Zip, ".zip")
        };
        let file = &package.artifact().file;
        let wrapper = file
            .strip_suffix(suffix)
            .ok_or_else(|| bad(format!("{file} isn't a {suffix}")))?;
        let version = package.version().to_string();
        fs::create_dir(staging)?;
        archive::unpack(
            kind,
            package.file(),
            wrapper,
            &version,
            staging,
            self.limits,
        )?;
        let folder = if staging.join(VERSIONS).exists() {
            version_folder(staging, package.version())
        } else {
            // It belongs beside the launcher, where a first install has it
            let _ = fs::remove_file(staging.join("portable.ini"));
            staging.to_owned()
        };
        let program = program
            .ok_or_else(|| ApplyError::BadState(format!("{LAUNCHER_FILE} names no program")))?;
        if !is_program(&folder.join(program)) {
            return Err(bad(format!("it has no {program} of {version}")));
        }
        if InstallType::beside(&folder)? != Some(self.install_type) {
            return Err(bad(format!("its marker isn't {}", self.install_type.id())));
        }
        Ok(folder)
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

/// The path without links, and with Windows' own spelling, as far as it exists.
fn real(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut there = path;
    loop {
        if let Ok(mut real) = fs::canonicalize(there) {
            real.extend(missing.iter().rev());
            return real;
        }
        let (Some(parent), Some(name)) = (there.parent(), there.file_name()) else {
            return path.to_owned();
        };
        missing.push(name);
        there = parent;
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
        if let Some(reason) = self.by_hand()? {
            return Ok(Plan::Tell(reason.instructions(version)));
        }
        self.check(version)?;
        Ok(Plan::Folders {
            from: version_folder(&self.root, &self.running),
            to: version_folder(&self.root, version),
        })
    }

    fn apply(&self, package: &Verified) -> Result<Next, ApplyError> {
        if let Some(reason) = self.by_hand()? {
            return Err(ApplyError::ByHand(reason.instructions(package.version())));
        }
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
            .and_then(|folder| Ok(retry(|| fs::rename(&folder, &target))?));
        // What is left of it: nothing, the first install's files, or a failure
        let _ = fs::remove_dir_all(&staging);
        unpacked?;
        sync_dir(&versions);
        // Until here the old version is current; this one step switches
        state.switch(package.version().clone(), self.documents.clone());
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
        Folder, archive_install, first_install, package, read_state, tar_gz, update, v, write_state,
    };

    const KIND: InstallType = InstallType::LinuxHeadless;

    fn installed(root: &Path, install_type: InstallType) -> Installed {
        Installed {
            install_type,
            executable: archive_install(root, install_type),
            appimage: None,
            home: root.join("home"),
            data: root.join("data"),
            running: v("1.1.0"),
            launched: true,
            service: false,
        }
    }

    fn apply(installed: &Installed, version: &str, archive: &[u8]) -> Result<Next, ApplyError> {
        let update = update(installed.install_type, version, archive);
        let package = verified(&update, &installed.updates(), archive);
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
            let archive = package(install_type, b"the new node");
            let next = apply(&installed, "1.2.0", &archive).unwrap();
            assert_eq!(next, Next::Restart);
            assert_eq!(versions(&root), ["1.1.0", "1.2.0"]);
            let new = root.join("versions/1.2.0");
            assert_eq!(fs::read(new.join("lib/engine.bin")).unwrap(), b"the engine");
            assert_eq!(
                read_state(&root)["trial"],
                json!({
                    "previous": "1.1.0",
                    "started": false,
                    "documents": {"home": installed.home, "data": installed.data},
                })
            );
            assert_eq!(read_state(&root)["current"], "1.2.0");
            assert!(!new.join("portable.ini").exists());
            assert!(root.join("portable.ini").exists());
            // Until the restart nothing else is applied
            let again = apply(&installed, "1.3.0", &package(install_type, b"x"));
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
        apply(&installed, "1.2.0", &package(KIND, b"new")).unwrap();
        assert_eq!(versions(&root), ["1.1.0", "1.2.0"]);
        assert!(!root.join("versions/1.2.0/half").exists());
    }

    #[test]
    fn a_refused_archive_changes_nothing() {
        let marker = KIND.id().as_bytes();
        let node = |folder: &str| format!("folo_linux_x64/{folder}{}", crate::testing::PROGRAM);
        let label = |folder: &str| format!("folo_linux_x64/{folder}install-type");
        let cases = [
            (
                "another version",
                tar_gz(&[
                    (&node(""), b"a launcher", 0o755),
                    (&node("versions/1.3.0/"), b"new", 0o755),
                    (&label("versions/1.3.0/"), marker, 0o644),
                ]),
            ),
            ("no program", tar_gz(&[(&label(""), marker, 0o644)])),
            ("no marker", tar_gz(&[(&node(""), b"new", 0o755)])),
            (
                "another install type",
                tar_gz(&[(&node(""), b"new", 0o755), (&label(""), b"deb", 0o644)]),
            ),
            (
                "another folder",
                tar_gz(&[("folo_linux_arm64/folo", b"new", 0o755)]),
            ),
            ("a zip", package(InstallType::WindowsHeadless, b"new")),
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

    /// The archive that also serves a first install: launcher and all.
    #[test]
    fn a_first_install_s_archive_updates_too() {
        let root = Folder::new();
        let installed = installed(&root, KIND);
        let archive = first_install(KIND, "1.2.0", b"the new node");
        apply(&installed, "1.2.0", &archive).unwrap();
        assert_eq!(versions(&root), ["1.1.0", "1.2.0"]);
        let new = root.join("versions/1.2.0");
        assert_eq!(
            fs::read(new.join(crate::testing::PROGRAM)).unwrap(),
            b"the new node"
        );
        // The archive's own launcher and state stay out
        let launcher = root.join(crate::testing::PROGRAM);
        assert_eq!(fs::read(launcher).unwrap(), b"the launcher");
        assert_eq!(read_state(&root)["program"], crate::testing::PROGRAM);
    }

    /// A folder that a service may only read (`ProtectSystem=strict`).
    #[cfg(unix)]
    #[test]
    fn a_read_only_install_is_told_how() {
        use std::os::unix::fs::PermissionsExt as _;
        for locked in ["", VERSIONS] {
            let root = Folder::new();
            let installed = installed(&root, KIND);
            let archive = package(KIND, b"new");
            let update = update(KIND, "1.2.0", &archive);
            let package = verified(&update, &installed.updates(), &archive);
            let folder = root.join(locked);
            let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
            mode(0o555).unwrap();
            if fs::write(folder.join("x"), "x").is_ok() {
                return; // the superuser may write everywhere
            }
            let strategy = installed.strategy().unwrap();
            let plan = strategy.plan(&v("1.2.0"));
            let applied = strategy.apply(&package);
            mode(0o755).unwrap();
            let Ok(Plan::Tell(how)) = plan else {
                panic!("{plan:?}");
            };
            assert!(how.text.contains("may not write"), "{}", how.text);
            assert!(matches!(applied, Err(ApplyError::ByHand(_))), "{applied:?}");
            assert_eq!(versions(&root), ["1.1.0"]);
        }
    }

    #[test]
    fn data_inside_a_version_is_never_deleted() {
        let root = Folder::new();
        let mut installed = installed(&root, KIND);
        let mut inside = vec![root.join("versions/1.1.0/data"), root.to_path_buf()];
        if cfg!(windows) {
            inside.push(root.join("VERSIONS/1.1.0/Data"));
        }
        for data in inside {
            installed.data = data;
            assert!(
                matches!(installed.strategy(), Err(ApplyError::BadInstall(_))),
                "{}",
                installed.data.display()
            );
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
        // Without its launcher, in two ways
        installed.launched = false;
        let elsewhere = Installed {
            launched: true,
            executable: root.join("folo"),
            ..installed.clone()
        };
        for alone in [&installed, &elsewhere] {
            let plan = alone.strategy().unwrap().plan(&v("1.2.0")).unwrap();
            let Plan::Tell(how) = plan else {
                panic!("{plan:?}");
            };
            assert!(how.text.contains("launcher"), "{}", how.text);
        }
    }

    #[test]
    fn one_update_at_a_time() {
        let root = Folder::new();
        let installed = installed(&root, KIND);
        let held = lock(&root.join(LOCK_FILE)).unwrap().unwrap();
        let archive = package(KIND, b"new");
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
