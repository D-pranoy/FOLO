//! The `AppImage`: one file, replaced by a rename (ADR-0053 D8).

use std::fs::{self, File};
use std::io::{Read, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use folo_store::files::sync_dir;
use folo_update::ReleaseVersion;

use crate::folders::{lock, may_apply};
use crate::health::{begin_trial, undo_trial};
use crate::notify::{Reason, read_only};
use crate::state::{State, record, retry};
use crate::{ApplyError, Installed, Next, Plan, Strategy, Verified};

/// The old file, in the updates folder until the new one is healthy.
pub(crate) const PREVIOUS: &str = "previous.AppImage";
/// The start of the new file's name while it is written.
const STAGING: &str = "update-";

pub(crate) struct AppImage {
    /// The file itself, not a link to it.
    file: PathBuf,
    updates: PathBuf,
    running: ReleaseVersion,
}

impl AppImage {
    pub(crate) fn new(installed: &Installed) -> Result<Self, ApplyError> {
        let file = installed.appimage.as_ref().ok_or_else(|| {
            ApplyError::BadInstall("it isn't certain which AppImage file it runs from".to_owned())
        })?;
        // A link stays, and what it points to is replaced
        let file = fs::canonicalize(file)?;
        if !file.is_file() {
            return Err(ApplyError::BadInstall(format!(
                "{} isn't a file",
                file.display()
            )));
        }
        Ok(Self {
            file,
            updates: installed.updates(),
            running: installed.running.clone(),
        })
    }

    fn check(&self, version: &ReleaseVersion) -> Result<(), ApplyError> {
        let state = State::load(&record(&self.updates))?;
        if state.as_ref().is_some_and(|state| state.trial.is_some()) {
            return Err(ApplyError::Unfinished);
        }
        may_apply(version, &self.running, state.as_ref())
    }

    /// Why an admin has to do it instead.
    fn by_hand(&self) -> Result<Option<Reason>, ApplyError> {
        let folder = self.file.parent().unwrap_or(Path::new("/"));
        Ok(read_only(&[folder])?.map(|folder| Reason::ReadOnly(folder.to_owned())))
    }

    /// A hidden file beside the `AppImage`.
    fn beside(&self, what: &str) -> PathBuf {
        let name = self.file.file_name().unwrap_or_default().to_string_lossy();
        self.file.with_file_name(format!(".{name}.{what}"))
    }

    /// Where the new file is written: the same folder, so that the rename
    /// stays on one file system, under a name that no other update uses. What
    /// interrupted updates left goes; the lock says that none is running.
    fn staging(&self) -> Result<PathBuf, ApplyError> {
        let staging = self.beside(STAGING);
        let start = staging.file_name().unwrap_or_default().to_string_lossy();
        for entry in fs::read_dir(self.file.parent().unwrap_or(Path::new("/")))? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with(&*start) {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(self.beside(&format!("{STAGING}{}", folo_store::new_id())))
    }

    fn replace(&self, package: &Verified, staging: &Path) -> Result<(), ApplyError> {
        let mut new = File::create_new(staging)?;
        let mut from = package.file();
        from.seek(SeekFrom::Start(0))?;
        // Checked again as it is copied: what is written is what was signed
        package.artifact().verify(Copying { from, to: &mut new })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&self.file)?.permissions().mode() & 0o777;
            new.set_permissions(fs::Permissions::from_mode(mode | 0o100))?;
        }
        new.sync_all()?;
        drop(new);
        // Whole on the disk before the original goes
        let previous = self.updates.join(PREVIOUS);
        match fs::remove_file(&previous) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => return Err(why.into()),
            _ => crate::private::copy(&self.file, &previous, u64::MAX)?,
        }
        retry(|| fs::rename(staging, &self.file))?;
        if let Some(folder) = self.file.parent() {
            sync_dir(folder);
        }
        Ok(())
    }
}

impl Strategy for AppImage {
    fn plan(&self, version: &ReleaseVersion) -> Result<Plan, ApplyError> {
        if let Some(reason) = self.by_hand()? {
            return Ok(Plan::Tell(reason.instructions(version)));
        }
        self.check(version)?;
        Ok(Plan::ReplaceFile {
            file: self.file.clone(),
        })
    }

    fn apply(&self, package: &Verified) -> Result<Next, ApplyError> {
        if let Some(reason) = self.by_hand()? {
            return Err(ApplyError::ByHand(reason.instructions(package.version())));
        }
        // Nodes with other homes may run from the same file
        let Some(_lock) = lock(&self.beside("lock"))? else {
            return Err(ApplyError::Busy);
        };
        self.check(package.version())?;
        let staging = self.staging()?;
        // Noted before the file changes: after a power loss in between, the
        // old version starts and sees that the update didn't happen
        let before = begin_trial(&self.updates, &self.running, package.version())?;
        if let Err(why) = self.replace(package, &staging) {
            let _ = fs::remove_file(&staging);
            undo_trial(&self.updates, before.as_ref())?;
            return Err(why);
        }
        Ok(Next::Relaunch(self.file.clone()))
    }
}

/// The `AppImage` that `executable` runs from: `$APPIMAGE`, if it is mounted at
/// `$APPDIR` and `executable` is in there. Programs started from another
/// `AppImage`, a terminal for example, inherit that one's variables.
pub(crate) fn running_image(executable: &Path) -> Option<PathBuf> {
    let file = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let folder = fs::canonicalize(std::env::var_os("APPDIR")?).ok()?;
    let executable = fs::canonicalize(executable).ok()?;
    let mounts = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let certain = is_mounted_from(&file, &folder, &executable, &mounts);
    if !certain {
        log::warn!("updates: {} isn't the AppImage that runs", file.display());
    }
    certain.then_some(file)
}

/// Whether `mounts`, as in Linux's `mountinfo`, has `file` at `folder` with
/// `executable` in it. An `AppImage`'s runtime names the mount after its file.
fn is_mounted_from(file: &Path, folder: &Path, executable: &Path, mounts: &str) -> bool {
    let (Some(name), Some(folder)) = (file.file_name().and_then(|n| n.to_str()), folder.to_str())
    else {
        return false;
    };
    // Where one folder is mounted twice, the last is the one that is seen
    let mount = mounts.lines().rev().find_map(|line| {
        let (place, device) = line.split_once(" - ")?;
        let place = unescape(place.split(' ').nth(4)?);
        let mut device = device.split(' ');
        let (kind, source) = (device.next()?, unescape(device.next()?));
        (place == folder).then(|| (kind.to_owned(), source))
    });
    mount.is_some_and(|(kind, source)| {
        kind.starts_with("fuse")
            && Path::new(&source).file_name().and_then(|n| n.to_str()) == Some(name)
            && executable.starts_with(folder)
    })
}

/// `mountinfo` writes a space, tab, line end and backslash as `\040` and so on.
fn unescape(text: &str) -> String {
    [
        ("\\040", " "),
        ("\\011", "\t"),
        ("\\012", "\n"),
        ("\\134", "\\"),
    ]
    .iter()
    .fold(text.to_owned(), |text, (code, plain)| {
        text.replace(code, plain)
    })
}

/// Reads `from` and writes every byte to `to` on the way.
struct Copying<'a, R> {
    from: R,
    to: &'a mut File,
}

impl<R: Read> Read for Copying<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let got = self.from.read(buffer)?;
        std::io::Write::write_all(self.to, &buffer[..got])?;
        Ok(got)
    }
}

#[cfg(test)]
mod tests {
    use folo_update::InstallType;

    use super::*;
    use crate::download::verified;
    use crate::testing::{Folder, noise, update, v};
    use crate::{Startup, forget_failure, startup};

    const KIND: InstallType = InstallType::AppImage;
    /// The app's folder after an update: nothing half done.
    const LEFT: [&str; 3] = [".FOLO.AppImage.lock", "FOLO.AppImage", "data"];

    fn installed(folder: &Path, running: &str) -> Installed {
        let file = folder.join("FOLO.AppImage");
        if !file.exists() {
            fs::write(&file, "the old app").unwrap();
        }
        Installed {
            install_type: KIND,
            executable: folder.join("mounted/folo"),
            appimage: Some(file),
            home: folder.join("home"),
            data: folder.join("data"),
            running: v(running),
            launched: false,
            service: false,
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn apply(folder: &Path, bytes: &[u8]) -> Next {
        let installed = installed(folder, "1.1.0");
        // From an update that was interrupted
        fs::write(folder.join(".FOLO.AppImage.update-1234"), "half").unwrap();
        let package = verified(&update(KIND, "1.2.0", bytes), &installed.updates(), bytes);
        installed.strategy().unwrap().apply(&package).unwrap()
    }

    #[test]
    fn the_file_is_replaced_and_the_old_one_kept_until_the_new_one_is_healthy() {
        let (folder, bytes) = (Folder::new(), noise(200_000));
        let Next::Relaunch(file) = apply(&folder, &bytes) else {
            panic!("the app must start again");
        };
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(names(&folder), LEFT);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o100, 0o100);
        }
        let previous = installed(&folder, "1.2.0").updates().join(PREVIOUS);
        assert_eq!(fs::read(&previous).unwrap(), b"the old app");

        let new = installed(&folder, "1.2.0");
        let Startup::Trial(trial) = startup(&new).unwrap() else {
            panic!("1.2.0 must be on trial");
        };
        trial.healthy().unwrap();
        assert!(!previous.exists());
        assert!(matches!(startup(&new).unwrap(), Startup::Normal));
    }

    /// Two nodes with homes of their own, from one file: the second waits for
    /// its next try, and touches neither the file nor the first one's copy.
    #[test]
    fn one_update_of_a_file_at_a_time() {
        let folder = Folder::new();
        let mut second = installed(&folder, "1.1.0");
        second.data = folder.join("data-2");
        let package = verified(&update(KIND, "1.2.0", b"new"), &second.updates(), b"new");
        let first_lock = lock(&folder.join(".FOLO.AppImage.lock")).unwrap().unwrap();
        let first_copy = folder.join(".FOLO.AppImage.update-first");
        fs::write(&first_copy, "half").unwrap();
        let strategy = second.strategy().unwrap();
        let result = strategy.apply(&package);
        assert!(matches!(result, Err(ApplyError::Busy)), "{result:?}");
        assert_eq!(fs::read(&first_copy).unwrap(), b"half");
        let file = fs::read(folder.join("FOLO.AppImage")).unwrap();
        assert_eq!(file, b"the old app");
        assert!(!record(&second.updates()).exists());
        drop(first_lock);
        strategy.apply(&package).unwrap();
        assert!(!first_copy.exists());
    }

    #[test]
    fn a_new_version_that_never_gets_healthy_is_reported() {
        let folder = Folder::new();
        apply(&folder, b"the new app");
        let new = installed(&folder, "1.2.0");
        assert!(matches!(startup(&new).unwrap(), Startup::Trial(_)));
        // It crashed, and starts again
        for _ in 0..2 {
            let Startup::Failed(failed) = startup(&new).unwrap() else {
                panic!("the trial is over");
            };
            assert!(!failed.rolled_back);
            assert_eq!(failed.version, v("1.2.0"));
            let previous = failed.previous_file.unwrap();
            assert_eq!(fs::read(previous).unwrap(), b"the old app");
        }
        // Back by hand: the same version isn't taken again until an admin says so
        let old = installed(&folder, "1.1.0");
        let strategy = old.strategy().unwrap();
        assert!(matches!(
            strategy.plan(&v("1.2.0")),
            Err(ApplyError::FailedBefore(_))
        ));
        forget_failure(&old).unwrap();
        assert!(strategy.plan(&v("1.2.0")).is_ok());
    }

    /// A power loss after the note and before the rename.
    #[test]
    fn a_replacement_that_never_happened_is_reported() {
        let folder = Folder::new();
        let old = installed(&folder, "1.1.0");
        begin_trial(&old.updates(), &v("1.1.0"), &v("1.2.0")).unwrap();
        let Startup::Failed(failed) = startup(&old).unwrap() else {
            panic!("the update didn't happen");
        };
        assert!(failed.rolled_back);
        assert_eq!(failed.previous_file, None);
    }

    /// Changed after it was checked: possible where a file can't be locked.
    #[cfg(unix)]
    #[test]
    fn a_download_changed_after_its_check_is_noticed() {
        let folder = Folder::new();
        let installed = installed(&folder, "1.1.0");
        let bytes = noise(1000);
        let package = verified(&update(KIND, "1.2.0", &bytes), &installed.updates(), &bytes);
        fs::write(package.path(), noise(999)).unwrap();
        let result = installed.strategy().unwrap().apply(&package);
        assert!(matches!(result, Err(ApplyError::Refused(_))), "{result:?}");
        let file = fs::read(folder.join("FOLO.AppImage")).unwrap();
        assert_eq!(file, b"the old app");
        assert_eq!(names(&folder), LEFT);
        assert!(!record(&installed.updates()).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_folder_is_told_how() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Folder::new();
        let apps = folder.join("apps");
        fs::create_dir(&apps).unwrap();
        let installed = installed(&apps, "1.1.0");
        let mode = |mode| fs::set_permissions(&apps, fs::Permissions::from_mode(mode));
        mode(0o555).unwrap();
        if fs::write(apps.join("x"), "x").is_ok() {
            return; // the superuser may write everywhere
        }
        let plan = installed.strategy().unwrap().plan(&v("1.2.0"));
        mode(0o755).unwrap();
        assert!(matches!(plan, Ok(Plan::Tell(_))), "{plan:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_file_stays_a_link() {
        let folder = Folder::new();
        let mut installed = installed(&folder, "1.1.0");
        let link = folder.join("link");
        std::os::unix::fs::symlink(folder.join("FOLO.AppImage"), &link).unwrap();
        installed.appimage = Some(link.clone());
        let package = verified(&update(KIND, "1.2.0", b"new"), &installed.updates(), b"new");
        installed.strategy().unwrap().apply(&package).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&link).unwrap(), b"new");
    }

    #[test]
    fn only_the_mounted_image_with_the_node_in_it_is_ours() {
        const MOUNTS: &str = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
90 22 0:50 / /tmp/.mount_TermAbc ro,nosuid shared:9 - fuse.Term.AppImage Term.AppImage ro
91 22 0:51 / /tmp/.mount_FOLO\\040x ro,nosuid shared:9 - fuse.FOLO\\040x.AppImage FOLO\\040x.AppImage ro
";
        let ours = |file: &str, folder: &str, node: &str| {
            is_mounted_from(Path::new(file), Path::new(folder), Path::new(node), MOUNTS)
        };
        let (file, folder) = ("/home/a/FOLO x.AppImage", "/tmp/.mount_FOLO x");
        assert!(ours(file, folder, "/tmp/.mount_FOLO x/usr/bin/folo"));
        // An unpacked FOLO, started from a terminal that is an AppImage
        let terminal = "/home/a/Term.AppImage";
        let unpacked = "/home/a/squashfs-root/usr/bin/folo";
        assert!(!ours(terminal, "/tmp/.mount_TermAbc", unpacked));
        assert!(!ours(terminal, "/home/a/squashfs-root", unpacked));
        // The variables of two programs, mixed
        let node = "/tmp/.mount_FOLO x/usr/bin/folo";
        assert!(!ours(terminal, folder, node));
        assert!(!ours(file, "/tmp/.mount_FOLO", node));
    }

    #[test]
    fn it_needs_to_know_its_file() {
        let folder = Folder::new();
        let mut installed = installed(&folder, "1.1.0");
        installed.appimage = None;
        assert!(matches!(
            installed.strategy(),
            Err(ApplyError::BadInstall(_))
        ));
    }
}
