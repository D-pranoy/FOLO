//! The node's documents across a trial (ADR-0053 D12): copied before the first
//! start of a new version, and put back when the launcher goes back. A new
//! version may rewrite them in a newer form, which the old one refuses
//! (ADR-0034 D11).

use std::collections::HashSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use folo_store::files::{sync_dir, write_atomic};
use serde::{Deserialize, Serialize};

use crate::state::retry;
use crate::{ApplyError, private};

/// The updates folder, in the data folder.
pub(crate) const UPDATES: &str = "updates";
/// The one copy, in the updates folder.
const COPY: &str = "before-update";
/// In the copy: what was there. Written last, so with it the copy is whole.
const LIST: &str = "files.json";
/// The settings file, in the home.
const SETTINGS: &str = "node.toml";
/// What isn't a document, at the top of the data folder.
const NOT_DOCUMENTS: [&str; 3] = [UPDATES, "logs", "folo.lock"];

/// Where a node keeps its documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Documents {
    pub home: PathBuf,
    pub data: PathBuf,
}

/// The files of a copy: their paths below the data folder, and whether there
/// was a settings file elsewhere.
#[derive(Serialize, Deserialize)]
struct List {
    files: Vec<PathBuf>,
    settings: bool,
}

impl Documents {
    fn copy(&self) -> PathBuf {
        self.data.join(UPDATES).join(COPY)
    }

    /// The settings file, when it isn't in the data folder anyway.
    fn settings(&self) -> Option<PathBuf> {
        (self.home != self.data).then(|| self.home.join(SETTINGS))
    }

    /// Copies everything. The node must not run.
    pub(crate) fn back_up(&self) -> Result<(), ApplyError> {
        self.forget()?;
        private::folder(&self.data.join(UPDATES), false)?;
        let copy = self.copy();
        private::folder(&copy, false)?;
        let files = self.files()?;
        for file in &files {
            let to = copy.join("data").join(file);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            private::copy(&self.data.join(file), &to)?;
        }
        let settings = self.settings().filter(|path| path.is_file());
        if let Some(from) = &settings {
            private::copy(from, &copy.join(SETTINGS))?;
        }
        let list = List {
            files,
            settings: settings.is_some(),
        };
        let list = serde_json::to_vec(&list)
            .map_err(|why| ApplyError::BadState(format!("the documents' names: {why}")))?;
        write_atomic(&copy.join(LIST), &list, false)?;
        Ok(())
    }

    /// Puts everything back as it was, and removes what is new. It moves the
    /// copies, which needs no space, so it also works on a full disk; after an
    /// interruption it goes on with the rest. Without a whole copy there is
    /// nothing to do: the new version never started, or this is done.
    pub(crate) fn restore(&self) -> Result<(), ApplyError> {
        let copy = self.copy();
        let list = match fs::read(copy.join(LIST)) {
            Ok(list) => list,
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(()),
            Err(why) => return Err(why.into()),
        };
        // What goes back into the node's data must be what it put there
        private::check(&self.data.join(UPDATES), false)?;
        private::check(&copy, false)?;
        let list: List = serde_json::from_slice(&list)
            .map_err(|why| ApplyError::BadState(format!("the copy of the documents: {why}")))?;
        for file in &list.files {
            move_back(&copy.join("data").join(file), &self.data.join(file))?;
        }
        if let Some(settings) = self.settings() {
            if list.settings {
                move_back(&copy.join(SETTINGS), &settings)?;
            } else {
                remove(&settings)?;
            }
        }
        let before: HashSet<&PathBuf> = list.files.iter().collect();
        for file in self.files()? {
            if !before.contains(&file) {
                remove(&self.data.join(file))?;
            }
        }
        self.forget()
    }

    /// Removes the copy, its list first: half a copy must never look whole.
    pub(crate) fn forget(&self) -> Result<(), ApplyError> {
        let copy = self.copy();
        remove(&copy.join(LIST))?;
        match retry(|| fs::remove_dir_all(&copy)) {
            Err(why) if why.kind() != ErrorKind::NotFound => Err(why.into()),
            _ => Ok(()),
        }
    }

    /// Every document, as a path below the data folder.
    fn files(&self) -> io::Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        let mut folders = vec![PathBuf::new()];
        while let Some(folder) = folders.pop() {
            let entries = match fs::read_dir(self.data.join(&folder)) {
                Ok(entries) => entries,
                Err(why) if why.kind() == ErrorKind::NotFound => continue,
                Err(why) => return Err(why),
            };
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name();
                let top = folder.as_os_str().is_empty();
                if top && NOT_DOCUMENTS.iter().any(|other| name == *other) {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    folders.push(folder.join(name));
                } else if kind.is_file() {
                    files.push(folder.join(name));
                }
                // A link was made by a person, and leads to what isn't ours
            }
        }
        files.sort();
        Ok(files)
    }
}

/// Moves a copy back. One that is gone was moved before an interruption.
fn move_back(from: &Path, to: &Path) -> Result<(), ApplyError> {
    if !from.exists() {
        return Ok(());
    }
    let folder = to.parent().unwrap_or(to);
    fs::create_dir_all(folder)?;
    match retry(|| fs::rename(from, to)) {
        // The settings can be on another drive than the data
        Err(why) if why.kind() == ErrorKind::CrossesDevices => {
            write_atomic(to, &fs::read(from)?, false)?;
            fs::remove_file(from)?;
        }
        result => result?,
    }
    sync_dir(folder);
    Ok(())
}

fn remove(file: &Path) -> io::Result<()> {
    match retry(|| fs::remove_file(file)) {
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn write(folder: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    fn read(folder: &Path, name: &str) -> Option<String> {
        fs::read_to_string(folder.join(name)).ok()
    }

    fn documents(folder: &Folder) -> Documents {
        let documents = Documents {
            home: folder.join("home"),
            data: folder.join("data"),
        };
        write(&documents.home, &[("node.toml", "old")]);
        write(
            &documents.data,
            &[
                ("zones.json", "old"),
                ("library/a/b/pack.json", "old"),
                ("logs/folo.log", "old"),
                ("folo.lock", "1"),
            ],
        );
        documents
    }

    /// What a new version might do.
    fn change(documents: &Documents) {
        write(&documents.home, &[("node.toml", "new")]);
        write(
            &documents.data,
            &[
                ("zones.json", "new"),
                ("sources.json", "new"),
                ("library/a/b/other.json", "new"),
                ("logs/folo.log", "new"),
            ],
        );
        fs::remove_file(documents.data.join("library/a/b/pack.json")).unwrap();
    }

    fn assert_as_before(documents: &Documents) {
        let data = &documents.data;
        assert_eq!(read(&documents.home, "node.toml").as_deref(), Some("old"));
        assert_eq!(read(data, "zones.json").as_deref(), Some("old"));
        assert_eq!(read(data, "library/a/b/pack.json").as_deref(), Some("old"));
        assert_eq!(read(data, "sources.json"), None);
        assert_eq!(read(data, "library/a/b/other.json"), None);
        // The log tells what happened, so it stays
        assert_eq!(read(data, "logs/folo.log").as_deref(), Some("new"));
        assert!(!documents.copy().exists());
    }

    #[test]
    fn everything_comes_back_as_it_was() {
        let folder = Folder::new();
        let documents = documents(&folder);
        documents.back_up().unwrap();
        change(&documents);
        documents.restore().unwrap();
        assert_as_before(&documents);
        // Again, as after a rollback that couldn't be noted: nothing changes
        write(&documents.data, &[("zones.json", "later")]);
        documents.restore().unwrap();
        assert_eq!(
            read(&documents.data, "zones.json").as_deref(),
            Some("later")
        );
    }

    #[test]
    fn an_interrupted_restore_goes_on() {
        let folder = Folder::new();
        let documents = documents(&folder);
        documents.back_up().unwrap();
        change(&documents);
        let one = documents.copy().join("data/zones.json");
        fs::rename(one, documents.data.join("zones.json")).unwrap();
        documents.restore().unwrap();
        assert_as_before(&documents);
    }

    /// Cut off while copying: the new version never started.
    #[test]
    fn half_a_copy_is_never_put_back() {
        let folder = Folder::new();
        let documents = documents(&folder);
        documents.back_up().unwrap();
        fs::remove_file(documents.copy().join(LIST)).unwrap();
        write(&documents.data, &[("zones.json", "later")]);
        documents.restore().unwrap();
        assert_eq!(
            read(&documents.data, "zones.json").as_deref(),
            Some("later")
        );
        documents.back_up().unwrap();
        change(&documents);
        documents.restore().unwrap();
        assert_eq!(
            read(&documents.data, "zones.json").as_deref(),
            Some("later")
        );
    }

    /// A home without settings, in one folder with the data.
    #[test]
    fn one_folder_for_both_works_too() {
        let folder = Folder::new();
        let documents = Documents {
            home: folder.join("data"),
            data: folder.join("data"),
        };
        write(&documents.data, &[("node.toml", "old")]);
        documents.back_up().unwrap();
        write(&documents.data, &[("node.toml", "new"), ("x.json", "new")]);
        documents.restore().unwrap();
        assert_eq!(read(&documents.data, "node.toml").as_deref(), Some("old"));
        assert_eq!(read(&documents.data, "x.json"), None);
    }

    #[test]
    fn a_secret_stays_a_secret() {
        let folder = Folder::new();
        let documents = documents(&folder);
        let secrets = documents.data.join("secrets.json");
        write_atomic(&secrets, b"old", true).unwrap();
        documents.back_up().unwrap();
        fs::write(&secrets, "new").unwrap();
        documents.restore().unwrap();
        assert_eq!(fs::read(&secrets).unwrap(), b"old");
        // A copy of it is owner-only just when it is itself
        let copy = documents.data.join("copy");
        private::copy(&secrets, &copy).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&copy).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        #[cfg(windows)]
        assert!(private::is_owner_only(&secrets).unwrap());
    }
}
