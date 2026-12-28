//! `source-config.json`: the last configuration a source took from its owner
//! controller, with that controller's key (ADR-0051). Node state rather than a
//! document: owner-only, never served, and not in backups.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{StoreError, files};

const FILE: &str = "source-config.json";
/// How the file is laid out. Another number is a file this FOLO can't read.
const FORMAT: u64 = 1;

/// A source's configuration, and whose it is.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceConfig {
    /// The static public key of the controller it came from, base64url.
    pub controller: String,
    /// The revision it came with. A controller counts from 1 at each start.
    pub revision: u64,
    /// As the file has it: whoever reads it checks it as if it had just arrived.
    pub config: Value,
}

fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The kept configuration in `dir`; `None` when there is none.
///
/// # Errors
///
/// [`StoreError::Structural`] when the file isn't one, or [`StoreError::Io`].
pub fn read(dir: &Path) -> Result<Option<SourceConfig>, StoreError> {
    let file = path_in(dir);
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(StoreError::Io { file, error }),
    };
    let broken = |why: String| StoreError::Structural {
        file: path_in(dir),
        why,
    };
    let mut kept: Value =
        serde_json::from_slice(&bytes).map_err(|e| broken(format!("it isn't JSON ({e})")))?;
    if kept["format"].as_u64() != Some(FORMAT) {
        return Err(broken("it has another format".into()));
    }
    let controller = kept["controller"].as_str().unwrap_or_default().to_owned();
    let revision = kept["revision"].as_u64();
    let (Some(revision), true) = (revision, kept["config"].is_object()) else {
        return Err(broken("it holds no configuration".into()));
    };
    Ok(Some(SourceConfig {
        controller,
        revision,
        config: kept["config"].take(),
    }))
}

/// Replaces the kept configuration in `dir`, atomically and owner-only.
///
/// # Errors
///
/// [`StoreError::Io`]; the file is then as it was.
pub fn write(dir: &Path, kept: &SourceConfig) -> Result<(), StoreError> {
    let document = json!({
        "format": FORMAT,
        "controller": kept.controller,
        "revision": kept.revision,
        "config": kept.config,
    });
    let file = path_in(dir);
    files::write_atomic(&file, document.to_string().as_bytes(), true)
        .map_err(|error| StoreError::Io { file, error })
}

/// Removes the kept configuration from `dir`, if there is one.
///
/// # Errors
///
/// [`StoreError::Io`]; the file may still be there.
pub fn remove(dir: &Path) -> Result<(), StoreError> {
    let file = path_in(dir);
    match std::fs::remove_file(&file) {
        Ok(()) => {
            files::sync_dir(dir);
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(StoreError::Io { file, error }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_back_what_it_kept_and_forgets_it() {
        let dir = std::env::temp_dir().join(format!("folo-kept-{}", crate::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir).unwrap(), None);
        remove(&dir).unwrap();
        let kept = SourceConfig {
            controller: "key".into(),
            revision: 7,
            config: json!({"surfaces": [], "gain": 1.10}),
        };
        write(&dir, &kept).unwrap();
        assert_eq!(read(&dir).unwrap(), Some(kept));
        for broken in [
            "{",
            "[]",
            r#"{"format": 2, "controller": "key", "revision": 7, "config": {}}"#,
            r#"{"format": 1, "controller": "key", "revision": 7, "config": []}"#,
            r#"{"format": 1, "controller": "key", "config": {}}"#,
        ] {
            std::fs::write(path_in(&dir), broken).unwrap();
            let refused = read(&dir).unwrap_err();
            assert!(matches!(refused, StoreError::Structural { .. }), "{broken}");
        }
        remove(&dir).unwrap();
        assert_eq!(read(&dir).unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
