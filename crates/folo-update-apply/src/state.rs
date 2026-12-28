//! Which version is current, and whether it is on trial (ADR-0053 D3 and
//! D5): `launcher.json` of an archive install
//! (docs/specs/archive-install.md), and the same record in the updates
//! folder for the installer and the `AppImage`.
//!
//! The pointer and the trial are one file, replaced by a rename: a power loss
//! leaves the old one or the new one, never half a switch.

use std::path::{Path, PathBuf};
use std::time::Duration;

use folo_update::ReleaseVersion;
use serde::{Deserialize, Serialize};

use crate::ApplyError;
use crate::documents::Documents;

/// The state file of an archive install, beside the launcher.
pub const LAUNCHER_FILE: &str = "launcher.json";
const FORMAT: u32 = 1;
/// More than the file ever needs.
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Written {
    format: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program: Option<String>,
    current: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trial: Option<WrittenTrial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
    /// Members of a later FOLO, kept for it.
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct WrittenTrial {
    previous: String,
    started: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    documents: Option<Documents>,
}

/// `current` hasn't reported healthy yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unconfirmed {
    /// The version to go back to.
    pub previous: ReleaseVersion,
    /// Whether the one trial has begun.
    pub started: bool,
    /// What the launcher keeps as it was. Only in `launcher.json`.
    pub documents: Option<Documents>,
}

/// What the state file says.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct State {
    /// What the launcher starts, in the version's folder. Only in
    /// `launcher.json`.
    pub program: Option<String>,
    pub current: ReleaseVersion,
    pub trial: Option<Unconfirmed>,
    /// A version that isn't applied again by itself.
    pub failed: Option<ReleaseVersion>,
    rest: serde_json::Map<String, serde_json::Value>,
}

impl State {
    /// An install at `current`, with nothing on trial.
    #[must_use]
    pub(crate) fn new(program: Option<String>, current: ReleaseVersion) -> Self {
        Self {
            program,
            current,
            trial: None,
            failed: None,
            rest: serde_json::Map::new(),
        }
    }

    /// Makes `to` current, on trial.
    pub(crate) fn switch(&mut self, to: ReleaseVersion, documents: Option<Documents>) {
        let previous = std::mem::replace(&mut self.current, to);
        self.trial = Some(Unconfirmed {
            previous,
            started: false,
            documents,
        });
        self.failed = None;
    }

    /// The trial ended without a healthy report. Returns the version that
    /// failed; `current` stays.
    pub(crate) fn fail(&mut self) -> Option<Unconfirmed> {
        let trial = self.trial.take()?;
        self.failed = Some(self.current.clone());
        Some(trial)
    }

    /// [`fail`](Self::fail), and the previous version is current again.
    pub(crate) fn roll_back(&mut self) {
        if let Some(trial) = self.fail() {
            self.current = trial.previous;
        }
    }

    /// Reads the file. `None` when there is none.
    ///
    /// # Errors
    ///
    /// When it can't be read or breaks its format.
    pub(crate) fn load(path: &Path) -> Result<Option<Self>, ApplyError> {
        let bytes = match retry(|| {
            if std::fs::metadata(path)?.len() > MAX_BYTES {
                return Err(std::io::Error::other("it is too long"));
            }
            std::fs::read(path)
        }) {
            Ok(bytes) => bytes,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(bad(path, &why)),
        };
        let written: Written = serde_json::from_slice(&bytes).map_err(|why| bad(path, &why))?;
        if written.format != FORMAT {
            return Err(bad(path, &format!("format {}", written.format)));
        }
        let version = |text: &str| ReleaseVersion::parse(text).map_err(|why| bad(path, &why));
        if let Some(program) = &written.program
            && !is_plain_program(program)
        {
            return Err(bad(path, &"program isn't a plain file name"));
        }
        Ok(Some(Self {
            program: written.program,
            current: version(&written.current)?,
            trial: written
                .trial
                .map(|trial| {
                    Ok::<_, ApplyError>(Unconfirmed {
                        previous: version(&trial.previous)?,
                        started: trial.started,
                        documents: trial.documents,
                    })
                })
                .transpose()?,
            failed: written.failed.as_deref().map(version).transpose()?,
            rest: written.rest,
        }))
    }

    /// Replaces the file, flushed to the disk before the rename.
    ///
    /// # Errors
    ///
    /// When it can't be written. The old file is still there then.
    pub(crate) fn save(&self, path: &Path) -> Result<(), ApplyError> {
        let written = Written {
            format: FORMAT,
            program: self.program.clone(),
            current: self.current.to_string(),
            trial: self.trial.as_ref().map(|trial| WrittenTrial {
                previous: trial.previous.to_string(),
                started: trial.started,
                documents: trial.documents.clone(),
            }),
            failed: self.failed.as_ref().map(ToString::to_string),
            rest: self.rest.clone(),
        };
        let mut bytes = serde_json::to_vec_pretty(&written).map_err(|why| bad(path, &why))?;
        bytes.push(b'\n');
        retry(|| folo_store::files::write_atomic(path, &bytes, false)).map_err(ApplyError::Io)
    }
}

fn bad(path: &Path, why: &dyn std::fmt::Display) -> ApplyError {
    ApplyError::BadState(format!("{}: {why}", path.display()))
}

/// A file name without folders, drives or streams, also not on Windows.
fn is_plain_program(name: &str) -> bool {
    crate::archive::is_safe_part(name) && !name.starts_with('-')
}

/// Windows refuses to rename or open a file that a virus scanner or the other
/// process of the launcher and node just holds. A moment later it works.
pub(crate) fn retry<T>(mut action: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut tries = if cfg!(windows) { 20 } else { 1 };
    loop {
        match action() {
            Err(why) if tries > 1 && is_held(&why) => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn is_held(why: &std::io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    why.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(
            why.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
        )
}

/// The record of the installs without a launcher, in the updates folder.
pub(crate) fn record(updates: &Path) -> PathBuf {
    updates.join("update-state.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, v};

    #[test]
    fn a_switch_and_its_ends() {
        let mut state = State::new(Some("folo".to_owned()), v("1.1.0"));
        state.switch(v("1.2.0"), None);
        assert_eq!(state.current, v("1.2.0"));
        let trial = state.trial.clone().unwrap();
        assert_eq!((trial.previous, trial.started), (v("1.1.0"), false));
        state.roll_back();
        assert_eq!(state.current, v("1.1.0"));
        assert_eq!(state.failed, Some(v("1.2.0")));
        assert_eq!(state.trial, None);
        state.roll_back(); // nothing left to go back from
        assert_eq!(state.current, v("1.1.0"));
        state.switch(v("1.3.0"), None);
        assert_eq!(state.failed, None);
    }

    #[test]
    fn it_is_read_as_it_was_written() {
        let folder = Folder::new();
        let path = folder.join(LAUNCHER_FILE);
        assert_eq!(State::load(&path).unwrap(), None);
        let mut state = State::new(Some("folo".to_owned()), v("1.1.0"));
        let documents = Documents {
            home: folder.join("home"),
            data: folder.join("data"),
        };
        state.switch(v("1.2.0-beta.1"), Some(documents));
        state.save(&path).unwrap();
        assert_eq!(State::load(&path).unwrap(), Some(state));
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 1);
    }

    #[test]
    fn members_of_a_later_folo_are_kept() {
        let folder = Folder::new();
        let path = folder.join(LAUNCHER_FILE);
        let text = r#"{"format": 1, "program": "folo", "current": "1.1.0", "later": {"a": 1}}"#;
        std::fs::write(&path, text).unwrap();
        let mut state = State::load(&path).unwrap().unwrap();
        state.switch(v("1.2.0"), None);
        state.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(written["later"]["a"], 1);
        assert_eq!(written["trial"]["previous"], "1.1.0");
    }

    #[test]
    fn a_broken_file_is_an_error() {
        let folder = Folder::new();
        let path = folder.join(LAUNCHER_FILE);
        for bad in [
            "",
            "\0\0\0\0",
            "{}",
            r#"{"format": 2, "current": "1.1.0"}"#,
            r#"{"format": 1, "current": "../1.1.0"}"#,
            r#"{"format": 1, "current": "1.1.0", "program": "../folo"}"#,
            r#"{"format": 1, "current": "1.1.0", "trial": {"previous": "x", "started": true}}"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(
                matches!(State::load(&path), Err(ApplyError::BadState(_))),
                "{bad}"
            );
        }
    }
}
