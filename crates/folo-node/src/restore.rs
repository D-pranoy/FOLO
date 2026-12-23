//! Backup and restore (RB-09 step 7, ADR-0038 D25 to D27): the archive of
//! the documents, the library and the bases, and the replacement of all
//! three through `restore/` and its marker.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use folo_library::archive::Entries;
use folo_library::backup::{self, APPLIED, Contents, DOCUMENTS, LED_COUNTS, LIBRARY, Restored};
use folo_library::{LibraryError, limits};
use folo_protocol::clamp::SCHEMA_VERSION;
use folo_store::{Doc, files};
use serde_json::Value;

use crate::apply_api;
use crate::node::Node;
use crate::output;

/// Where a restore is written before anything is replaced.
pub const RESTORE_DIR: &str = "restore";
/// Present from when `restore/` is complete until every move is done.
pub const MARKER: &str = "restore.pending";

/// One restore at a time: the heavy reading and staging happen before any
/// other lock, so concurrent restores would multiply their memory.
static RESTORES: Mutex<()> = Mutex::new(());

/// The four documents a backup holds.
const BACKUP_DOCS: [Doc; 4] = [Doc::Zones, Doc::Show, Doc::Providers, Doc::Sources];

/// A backup of the node as it is: the archive's bytes and its file name.
///
/// # Errors
///
/// [`LibraryError::Io`] when a pack's preview or a base can't be read.
pub fn backup(node: &Node) -> Result<(String, Vec<u8>), LibraryError> {
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // No apply writes a base while the bases are read
    let _writes = apply_api::show_writes();
    let (documents, led_counts) = {
        // The LED counts in step with the zones. Held no longer: the output waits for it
        // to follow a describe.
        let _counts = output::led_counts_writes();
        let documents: Entries = BACKUP_DOCS
            .iter()
            .map(|doc| {
                (
                    doc.file().to_owned(),
                    folo_store::encode(&node.store.get(*doc)),
                )
            })
            .collect();
        (
            documents,
            read_led_counts(&node.store.dir().join(LED_COUNTS))?,
        )
    };
    let contents = Contents {
        documents,
        packs: node.library.backup_packs()?,
        bases: read_bases(&node.store.dir().join(APPLIED))?,
        led_counts,
    };
    let bytes = backup::write(contents, env!("CARGO_PKG_VERSION"), created)?;
    Ok((file_name(created), bytes))
}

/// The LED counts file, if there is one; a larger file isn't one.
fn read_led_counts(path: &Path) -> Result<Option<Vec<u8>>, LibraryError> {
    match fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() <= limits::JSON_FILE => Ok(Some(fs::read(path)?)),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The files of `dir` named as bases; a larger file isn't one.
fn read_bases(dir: &Path) -> Result<Entries, LibraryError> {
    let mut bases = Entries::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(bases),
        Err(error) => return Err(error.into()),
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let small = entry
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= limits::JSON_FILE);
        if backup::is_base_name(&name) && small {
            bases.insert(name, fs::read(entry.path())?);
        }
    }
    Ok(bases)
}

/// `folo-backup-<UTC date and time>.zip` (ADR-0038 D25).
fn file_name(created: u64) -> String {
    let (days, seconds) = (created / 86_400, created % 86_400);
    let (year, month, day) = civil(days);
    format!(
        "folo-backup-{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z.zip",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// The date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// Checks the whole backup, then replaces the documents, the library and the
/// bases with it (ADR-0038 D27). Nothing changes when a check fails.
///
/// # Errors
///
/// The errors of `POST /system/restore`.
pub fn restore(node: &Node, bytes: &[u8]) -> Result<(), LibraryError> {
    let _alone = RESTORES.lock().unwrap_or_else(PoisonError::into_inner);
    let restored = backup::read(bytes)?;
    node.library.check_backup(&restored)?;
    let mut documents = documents_of(&restored)?;
    let data = node.store.dir().to_path_buf();
    // Held until the moves are done, so no apply writes a base meanwhile
    let _writes = apply_api::show_writes();
    let _counts = output::led_counts_writes();
    // And none is paired or unpaired
    let _pairing = node.sources.pairing();
    keep_pairings(node, &mut documents);
    let staging = data.join(RESTORE_DIR);
    let result = stage(&staging, &restored).and_then(|()| {
        node.store.restore(documents, |files| {
            stage_documents(&data, files)?;
            // From the marker on the restore is binding: a move that fails now is
            // finished at the next start, and the node goes on with the backup's
            // state in memory so a later write can't undo the moves already made
            node.library.replace_all(&restored.packs, || {
                if let Err(error) = move_into_place(&data) {
                    log::error!("restore: a move failed, the next start finishes it: {error}");
                }
                Ok(())
            })
        })
    });
    if let Err(error) = &result {
        if data.join(MARKER).exists() {
            // The moves are the node's to finish, at its next start
            log::error!("restore: stopped after its marker was written: {error}");
        } else {
            let _ = fs::remove_dir_all(&staging);
        }
    }
    result?;
    node.refresh_engine();
    log::info!("restore: the documents, the library and the bases are the backup's");
    Ok(())
}

/// A backup gives sources their settings back, never their access: a key stays
/// only where the same one is paired now. Otherwise a restore would let in
/// again what has been unpaired since.
fn keep_pairings(node: &Node, documents: &mut [(Doc, Value)]) {
    let now = node.store.get(Doc::Sources);
    let paired = |source: &Value| {
        let sources = now["sources"].as_array().into_iter().flatten();
        let mut same = sources.filter(|own| own["id"] == source["id"]);
        same.any(|own| own["public_key"] == source["public_key"])
    };
    let restored = documents.iter_mut().filter(|(doc, _)| *doc == Doc::Sources);
    for source in restored
        .filter_map(|(_, value)| value["sources"].as_array_mut())
        .flatten()
    {
        if source["public_key"] != "" && !paired(source) {
            log::info!(
                "restore: source {} isn't paired now and stays so",
                source["id"]
            );
            source["public_key"] = "".into();
        }
    }
}

/// The backup's documents, clamped; a newer schema is `incompatible`.
fn documents_of(restored: &Restored) -> Result<Vec<(Doc, Value)>, LibraryError> {
    BACKUP_DOCS
        .iter()
        .map(|doc| {
            let bytes = &restored.documents[doc.file()];
            let newer = serde_json::from_slice::<Value>(bytes)
                .ok()
                .and_then(|v| v.get("schema_version")?.as_i64())
                .filter(|v| *v > SCHEMA_VERSION);
            if let Some(found) = newer {
                return Err(LibraryError::IncompatibleBackup {
                    what: "schema_version",
                    found,
                    supported: SCHEMA_VERSION,
                });
            }
            folo_store::parse(*doc, bytes)
                .map(|value| (*doc, value))
                .map_err(|e| match e {
                    folo_store::StoreError::Structural { why, .. } => {
                        LibraryError::structural(doc.file(), why)
                    }
                    folo_store::StoreError::Io { error, .. } => error.into(),
                })
        })
        .collect()
}

/// Writes the packs and the bases into a clean `restore/`.
fn stage(staging: &Path, restored: &Restored) -> Result<(), LibraryError> {
    let _ = fs::remove_dir_all(staging);
    fs::create_dir_all(staging)?;
    backup::stage(&staging.join(LIBRARY), &staging.join(APPLIED), restored)?;
    // Always staged, so that moving it can be repeated: a backup without the counts empties
    // them, and the next describe follows every target
    let counts = restored.led_counts.as_deref().unwrap_or(b"{}\n");
    files::write_atomic(&staging.join(LED_COUNTS), counts, false)?;
    Ok(())
}

/// Writes the documents into `restore/`, then the marker that makes the
/// restore binding: from there, the node finishes it even after a crash.
fn stage_documents(data: &Path, documents: &[(Doc, Vec<u8>)]) -> Result<(), LibraryError> {
    for (doc, bytes) in documents {
        files::write_atomic(&data.join(RESTORE_DIR).join(doc.file()), bytes, false)?;
    }
    // Every name in restore/ is durable before the marker says it is complete
    sync_tree(&data.join(RESTORE_DIR));
    files::write_atomic(&data.join(MARKER), b"restore/ is complete\n", false)?;
    Ok(())
}

/// Makes the directory entries below `dir` durable where the platform allows it.
fn sync_tree(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                sync_tree(&entry.path());
            }
        }
    }
    files::sync_dir(dir);
}

/// Whether the document `saved` is newer than its `staged` copy. A restore gives
/// each document the revision after the node's, so a higher one on disk was
/// saved by the running node since.
///
/// # Errors
///
/// When either is there but can't be read: which one is newer isn't known then,
/// so neither may replace the other.
fn saved_since(saved: &Path, staged: &Path) -> io::Result<bool> {
    let revision = |path: &Path| match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|document| document["revision"].as_u64())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    };
    let revisions = revision(saved)?.zip(revision(staged)?);
    Ok(revisions.is_some_and(|(saved, staged)| saved > staged))
}

/// Moves what `restore/` holds into the data folder and removes the marker.
/// It can run again after an interruption: what has moved is no longer there.
/// Between a move that failed and the next start the node goes on, from the
/// backup's state: documents it has saved since stay. A source unpaired in that
/// time would be paired again otherwise.
fn move_into_place(data: &Path) -> io::Result<()> {
    let staging = data.join(RESTORE_DIR);
    // The counts right after the zones they are about: a zones move that fails leaves both
    // staged, so a describe before the next start can't part them
    let [zones, others @ ..] = DOCUMENTS;
    for name in [zones, LED_COUNTS].into_iter().chain(others) {
        let (from, to) = (staging.join(name), data.join(name));
        if !from.is_file() {
            continue;
        }
        if saved_since(&to, &from)? {
            log::info!("restore: {name} was changed since and stays as it is");
            fs::remove_file(&from)?;
        } else {
            fs::rename(&from, &to)?;
        }
    }
    for name in [LIBRARY, APPLIED] {
        let from = staging.join(name);
        if from.is_dir() {
            let to = data.join(name);
            match fs::remove_dir_all(&to) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            fs::rename(&from, &to)?;
        }
    }
    fs::remove_file(data.join(MARKER))?;
    match fs::remove_dir_all(&staging) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// At the start of a node: finishes a restore whose marker was left behind,
/// or removes a `restore/` that was never completed (ADR-0038 D27).
///
/// # Errors
///
/// When the moves can't be finished; the node doesn't start with the data
/// folder half restored.
pub fn recover(data: &Path) -> io::Result<()> {
    if data.join(MARKER).exists() {
        log::warn!("restore: finishing a restore that was interrupted");
        return move_into_place(data);
    }
    match fs::remove_dir_all(data.join(RESTORE_DIR)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            log::warn!("restore: an unfinished restore/ can't be removed: {error}");
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_saved_since_a_failed_move_stay() {
        let data = std::env::temp_dir().join(format!("folo-since-{}", folo_store::new_id()));
        let staging = data.join(RESTORE_DIR);
        fs::create_dir_all(&staging).unwrap();
        fs::write(data.join(MARKER), "").unwrap();
        let write = |dir: &Path, name: &str, revision: u64, what: &str| {
            let document = serde_json::json!({"revision": revision, "what": what});
            fs::write(dir.join(name), document.to_string()).unwrap();
        };
        // Changed since, not changed since, and one the node never had
        write(&staging, "sources.json", 5, "restored");
        write(&data, "sources.json", 6, "changed since");
        write(&staging, "show.json", 5, "restored");
        write(&data, "show.json", 4, "from before");
        write(&staging, "zones.json", 1, "restored");
        recover(&data).unwrap();
        let what = |name: &str| {
            let document: Value =
                serde_json::from_slice(&fs::read(data.join(name)).unwrap()).unwrap();
            document["what"].as_str().unwrap().to_owned()
        };
        assert_eq!(what("sources.json"), "changed since");
        assert_eq!(
            (what("show.json"), what("zones.json")),
            ("restored".into(), "restored".into())
        );
        assert!(!data.join(MARKER).exists() && !staging.exists());
        fs::remove_dir_all(&data).unwrap();
    }

    /// Open elsewhere without read sharing: which one is newer isn't known.
    #[cfg(windows)]
    #[test]
    fn a_document_that_cant_be_read_is_never_replaced() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_DELETE: u32 = 4;
        let data = std::env::temp_dir().join(format!("folo-held-{}", folo_store::new_id()));
        let staging = data.join(RESTORE_DIR);
        fs::create_dir_all(&staging).unwrap();
        fs::write(data.join(MARKER), "").unwrap();
        let saved = data.join("sources.json");
        fs::write(staging.join("sources.json"), r#"{"revision": 5}"#).unwrap();
        fs::write(&saved, r#"{"revision": 6}"#).unwrap();
        let mut sharing = fs::OpenOptions::new();
        sharing.read(true).share_mode(FILE_SHARE_DELETE);

        let held = sharing.open(&saved).unwrap();
        assert!(recover(&data).is_err());
        drop(held);
        assert_eq!(fs::read(&saved).unwrap(), br#"{"revision": 6}"#);
        assert!(data.join(MARKER).exists() && staging.join("sources.json").is_file());

        // The next start, with the file free
        recover(&data).unwrap();
        assert_eq!(fs::read(&saved).unwrap(), br#"{"revision": 6}"#);
        assert!(!data.join(MARKER).exists() && !staging.exists());
        fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_failed_zones_move_leaves_the_counts_staged_with_them() {
        let data = std::env::temp_dir().join(format!("folo-moves-{}", folo_store::new_id()));
        let staging = data.join(RESTORE_DIR);
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("zones.json"), "restored zones").unwrap();
        fs::write(staging.join(LED_COUNTS), "restored counts").unwrap();
        fs::write(data.join(MARKER), "").unwrap();
        fs::write(data.join(LED_COUNTS), "old counts").unwrap();
        // A folder that isn't empty, where the file goes: the move fails, on every platform
        fs::create_dir_all(data.join("zones.json/in-the-way")).unwrap();

        assert!(move_into_place(&data).is_err());
        assert!(staging.join("zones.json").is_file() && staging.join(LED_COUNTS).is_file());
        assert_eq!(fs::read(data.join(LED_COUNTS)).unwrap(), b"old counts");

        // The next start, with the way free: whatever was saved meanwhile is replaced
        fs::remove_dir_all(data.join("zones.json")).unwrap();
        fs::write(data.join(LED_COUNTS), "newer counts").unwrap();
        recover(&data).unwrap();
        assert_eq!(
            fs::read(data.join("zones.json")).unwrap(),
            b"restored zones"
        );
        assert_eq!(fs::read(data.join(LED_COUNTS)).unwrap(), b"restored counts");
        assert!(!data.join(MARKER).exists() && !staging.exists());
        fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn names_use_the_utc_date_and_time() {
        assert_eq!(file_name(0), "folo-backup-19700101T000000Z.zip");
        assert_eq!(file_name(1_782_493_445), "folo-backup-20260626T170405Z.zip");
        assert_eq!(file_name(951_782_400), "folo-backup-20000229T000000Z.zip");
    }
}
