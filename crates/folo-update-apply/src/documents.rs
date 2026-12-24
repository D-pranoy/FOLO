//! A copy of the node's documents from before an update (ADR-0053 D12). A new
//! version may rewrite them in a newer form, which the old one refuses
//! (ADR-0034 D11).
//!
//! **FOLO never puts the copy back by itself.** The documents are in two
//! folders that other things share, so they can't be switched in one step, and
//! a launcher with every right mustn't write where another user might have
//! put a link. A person can: [`FailedUpdate`](crate::FailedUpdate) says how.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use folo_store::Doc;
use folo_store::files::sync_dir;
use serde::{Deserialize, Serialize};

use crate::state::retry;
use crate::{ApplyError, private};

/// The updates folder, in the data folder.
pub(crate) const UPDATES: &str = "updates";
/// The copy, in the updates folder. It is whole, or it isn't there.
const COPY: &str = "before-update";
const UNFINISHED: &str = "before-update.new";
/// The settings file, in the home.
const SETTINGS: &str = "node.toml";
/// What the node writes in its data folder besides the store's documents.
const OTHERS: [&str; 4] = [
    "secrets.json",
    "led-counts.json",
    "hue-areas.json",
    "hue-sync.json",
];
/// More than any of them needs.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Where a node keeps its documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Documents {
    pub home: PathBuf,
    pub data: PathBuf,
}

impl Documents {
    fn updates(&self) -> PathBuf {
        self.data.join(UPDATES)
    }

    /// The copy, if there is one.
    pub(crate) fn copy(&self) -> Option<PathBuf> {
        Some(self.updates().join(COPY)).filter(|copy| copy.is_dir())
    }

    /// Every file that is copied, whether or not it is there.
    fn files(&self) -> Vec<PathBuf> {
        let names = Doc::ALL.iter().map(|doc| doc.file()).chain(OTHERS);
        std::iter::once(self.home.join(SETTINGS))
            .chain(names.map(|name| self.data.join(name)))
            .collect()
    }

    /// Refuses an update that would get no copy because a document isn't a
    /// file. A link is somebody's own arrangement, and isn't followed.
    pub(crate) fn check(&self) -> Result<(), ApplyError> {
        for file in self.files() {
            match fs::symlink_metadata(&file) {
                Ok(meta) if !meta.is_file() => {
                    return Err(ApplyError::BadInstall(format!(
                        "{} is a link or not a file, so it can't be copied first",
                        file.display()
                    )));
                }
                Err(why) if why.kind() != ErrorKind::NotFound => return Err(why.into()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether a node runs with this home: it holds `folo.lock` (ADR-0034 D4).
    pub(crate) fn node_runs(&self) -> bool {
        let mut options = File::options();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            // The node keeps the file open and lets others only read it
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_SHARE_READ: u32 = 1;
            const ERROR_SHARING_VIOLATION: i32 = 32;
            options.share_mode(FILE_SHARE_READ);
            options
                .open(self.home.join("folo.lock"))
                .is_err_and(|why| why.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
        }
        #[cfg(not(windows))]
        {
            options
                .open(self.home.join("folo.lock"))
                .is_ok_and(|file| matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)))
        }
    }

    /// Copies the documents, in place of an older copy. The node must not run.
    /// Returns the reason when there is to be no copy: a launcher with every
    /// right keeps away from folders that others may write to.
    pub(crate) fn back_up(&self) -> Result<Option<&'static str>, ApplyError> {
        if private::has_every_right()? {
            return Ok(Some("FOLO runs with an administrator's rights"));
        }
        if !private::is_own(&self.data)? {
            return Ok(Some("the data folder belongs to another user"));
        }
        self.copy_all().map(|()| None)
    }

    fn copy_all(&self) -> Result<(), ApplyError> {
        let (unfinished, copy) = (self.updates().join(UNFINISHED), self.updates().join(COPY));
        let _updates = private::folder(&self.updates(), false)?;
        remove(&unfinished)?;
        let copied = self.copy_into(&unfinished);
        if copied.is_err() {
            // On a full disk the old version needs the room
            let _ = remove(&unfinished);
        }
        copied?;
        remove(&copy)?;
        retry(|| fs::rename(&unfinished, &copy))?;
        sync_dir(&self.updates());
        Ok(())
    }

    fn copy_into(&self, folder: &Path) -> Result<(), ApplyError> {
        self.check()?;
        let _held = private::folder(folder, false)?;
        for file in self.files() {
            let to = folder.join(file.file_name().unwrap_or_default());
            match private::copy(&file, &to, MAX_BYTES) {
                Err(why) if why.kind() == ErrorKind::NotFound => {}
                result => result?,
            }
        }
        sync_dir(folder);
        Ok(())
    }

    /// Removes the copy: the new version is healthy. Like making it, that is
    /// not for a node with every right. It has made none, and what is there
    /// could lead it to delete somewhere else.
    pub(crate) fn forget(&self) -> Result<(), ApplyError> {
        if private::has_every_right()? {
            return match fs::symlink_metadata(self.updates().join(COPY)) {
                Err(why) if why.kind() == ErrorKind::NotFound => Ok(()),
                _ => Err(ApplyError::Unsafe(format!(
                    "{} isn't removed with an administrator's rights",
                    self.updates().join(COPY).display()
                ))),
            };
        }
        self.remove_copy()
    }

    /// Removes the copy from an `updates` folder that is the node's own, and
    /// held so that it stays that. From any other nothing is removed.
    fn remove_copy(&self) -> Result<(), ApplyError> {
        let _updates = match private::check(&self.updates(), false) {
            Err(ApplyError::Io(why)) if why.kind() == ErrorKind::NotFound => return Ok(()),
            held => held?,
        };
        remove(&self.updates().join(UNFINISHED))?;
        remove(&self.updates().join(COPY))?;
        Ok(())
    }
}

fn remove(folder: &Path) -> io::Result<()> {
    match retry(|| fs::remove_dir_all(folder)) {
        Err(why) if why.kind() != ErrorKind::NotFound => Err(why),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn documents(folder: &Folder) -> Documents {
        let documents = Documents {
            home: folder.join("home"),
            data: folder.join("data"),
        };
        fs::create_dir(&documents.home).unwrap();
        fs::create_dir(&documents.data).unwrap();
        fs::write(documents.home.join("node.toml"), "old").unwrap();
        fs::write(documents.data.join("zones.json"), "old").unwrap();
        documents
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_known_documents_are_copied_and_nothing_else() {
        let folder = Folder::new();
        let documents = documents(&folder);
        assert_eq!(documents.copy(), None);
        fs::write(documents.data.join("holiday.mp4"), "x").unwrap();
        fs::create_dir(documents.data.join("library")).unwrap();
        let secrets = documents.data.join("secrets.json");
        folo_store::files::write_atomic(&secrets, b"old", true).unwrap();
        // Twice: a copy takes the place of an older one
        for text in ["old", "later"] {
            fs::write(documents.data.join("zones.json"), text).unwrap();
            documents.copy_all().unwrap();
            let copy = documents.copy().unwrap();
            assert_eq!(names(&copy), ["node.toml", "secrets.json", "zones.json"]);
            assert_eq!(fs::read_to_string(copy.join("zones.json")).unwrap(), text);
            assert_eq!(names(&documents.updates()), [COPY]);
        }
        documents.remove_copy().unwrap();
        documents.remove_copy().unwrap();
        assert_eq!(documents.copy(), None);
    }

    /// The old copy stays, and nothing half done.
    #[test]
    fn a_failed_copy_leaves_nothing_behind() {
        let folder = Folder::new();
        let documents = documents(&folder);
        documents.copy_all().unwrap();
        let large = File::create(documents.data.join("zones.json")).unwrap();
        large.set_len(MAX_BYTES + 1).unwrap();
        documents.copy_all().unwrap_err();
        assert_eq!(names(&documents.updates()), [COPY]);
        let copy = documents.copy().unwrap().join("zones.json");
        assert_eq!(fs::read(copy).unwrap(), b"old");
    }

    #[test]
    fn a_read_only_document_is_copied() {
        let folder = Folder::new();
        let documents = documents(&folder);
        let file = documents.data.join("zones.json");
        let set = |read_only: bool| {
            let mut rights = fs::metadata(&file).unwrap().permissions();
            rights.set_readonly(read_only);
            fs::set_permissions(&file, rights).unwrap();
        };
        set(true);
        // Twice: the first copy must not stand in the way either
        let copied = [documents.copy_all(), documents.copy_all()];
        set(false);
        for copied in copied {
            copied.unwrap();
        }
        documents.remove_copy().unwrap();
    }

    /// A link in the place of a document, and the data folder behind one: the
    /// first refuses the update, and neither leads the copy anywhere else.
    #[test]
    fn links_are_not_followed() {
        let folder = Folder::new();
        let documents = documents(&folder);
        let (secret, zones) = (folder.join("theirs"), documents.data.join("zones.json"));
        fs::create_dir(&secret).unwrap();
        fs::remove_file(&zones).unwrap();
        link(&secret, &zones);
        assert!(matches!(documents.check(), Err(ApplyError::BadInstall(_))));
        documents.copy_all().unwrap_err();
        assert_eq!(documents.copy(), None);

        // `updates` itself as a link
        let other = Folder::new();
        let documents = self::documents(&other);
        link(&secret, &documents.updates());
        let result = documents.copy_all();
        assert!(matches!(result, Err(ApplyError::Unsafe(_))), "{result:?}");
        assert_eq!(fs::read_dir(&secret).unwrap().count(), 0);
    }

    /// `updates` leads to a folder of someone else's that has the same name in
    /// it: nothing there is deleted, whatever rights the node has.
    #[test]
    fn removing_the_copy_never_follows_a_link() {
        let folder = Folder::new();
        let documents = documents(&folder);
        documents.remove_copy().unwrap(); // there never was an update
        let theirs = folder.join("theirs");
        for name in [COPY, UNFINISHED] {
            fs::create_dir_all(theirs.join(name)).unwrap();
            fs::write(theirs.join(name).join("file"), "theirs").unwrap();
        }
        link(&theirs, &documents.updates());
        for result in [documents.remove_copy(), documents.forget()] {
            assert!(matches!(result, Err(ApplyError::Unsafe(_))), "{result:?}");
        }
        for name in [COPY, UNFINISHED] {
            assert!(theirs.join(name).join("file").exists(), "{name}");
        }
    }

    /// A link to a folder, which on Windows needs no rights as a junction.
    fn link(to: &Path, at: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([at, to])
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    #[test]
    fn a_running_node_is_seen_by_its_lock() {
        let folder = Folder::new();
        let documents = documents(&folder);
        assert!(!documents.node_runs());
        let lock = crate::testing::home_lock(&documents.home);
        assert!(documents.node_runs());
        drop(lock);
        assert!(!documents.node_runs());
    }
}
