//! What the update service keeps on disk: `updates.json` in the data folder
//! (ADR-0052 D11). Node state without a schema, like `hue-areas.json`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use folo_store::files::write_atomic;
use folo_update::Channel;

use super::policy::Policy;

const FILE: &str = "updates.json";

/// Members this version doesn't know are ignored: after a rollback an older
/// version reads the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Kept {
    /// A source's channel, which its controller tells it.
    pub channel: Channel,
    /// A controller's policy, its own channel included.
    pub policy: Policy,
    /// The version approved for each node, by its id.
    pub approved: BTreeMap<String, String>,
    /// The version skipped for each node.
    pub skipped: BTreeMap<String, String>,
    /// The version that failed on each node: not tried again until it is
    /// approved again.
    pub failed: BTreeMap<String, Failure>,
    /// Of a failed version that was approved again: when it had failed. The
    /// node may still report that failure, which ends no approval.
    pub retried: BTreeMap<String, u64>,
    /// The version of this node that counted as failed, runs all the same, and
    /// was approved again as it is.
    pub accepted: String,
    /// The newest source link each source speaks, as it said when it linked
    /// last: one that is switched off must not be cut off either.
    pub speaks: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Failure {
    pub version: String,
    /// Why, for a person.
    pub message: String,
    /// When it failed, in Unix milliseconds: tells one failure from another.
    pub at: u64,
}

pub struct KeptFile {
    path: PathBuf,
    now: Mutex<Kept>,
    /// Held over a change and its write, so the file gets them in order.
    writing: Mutex<()>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl KeptFile {
    /// Reads the file in the folder `data`. One that can't be read counts as
    /// empty: the defaults install nothing by themselves.
    #[must_use]
    pub fn open(data: &Path) -> Self {
        let path = data.join(FILE);
        let kept = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|why| {
                log::error!(
                    "{} can't be read, so updates start over: {why}",
                    path.display()
                );
                Kept::default()
            }),
            Err(why) => {
                if why.kind() != io::ErrorKind::NotFound {
                    log::error!("{}: {why}", path.display());
                }
                Kept::default()
            }
        };
        Self {
            path,
            now: Mutex::new(kept),
            writing: Mutex::default(),
        }
    }

    /// Holds up every change, as a slow disk does.
    #[cfg(test)]
    pub fn hold(&self) -> MutexGuard<'_, ()> {
        locked(&self.writing)
    }

    #[must_use]
    pub fn now(&self) -> Kept {
        locked(&self.now).clone()
    }

    /// Makes a change, on disk first. It writes a file: off the async threads.
    ///
    /// # Errors
    ///
    /// When it can't be written; nothing has changed then.
    pub fn change<R>(&self, change: impl FnOnce(&mut Kept) -> R) -> io::Result<R> {
        let _turn = locked(&self.writing);
        let before = self.now();
        let mut kept = before.clone();
        let result = change(&mut kept);
        if kept != before {
            let bytes = serde_json::to_vec_pretty(&kept)?;
            write_atomic(&self.path, &bytes, false)?;
            *locked(&self.now) = kept;
        }
        Ok(result)
    }

    /// Makes a change that counts even when it can't be written.
    pub fn change_anyway(&self, change: impl Fn(&mut Kept)) {
        if let Err(why) = self.change(&change) {
            log::error!("{} can't be written: {why}", self.path.display());
            change(&mut locked(&self.now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_on_disk_and_a_file_that_cant_be_read_counts_as_empty() {
        let dir = std::env::temp_dir().join(format!("folo-kept-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let kept = KeptFile::open(&dir);
        assert_eq!(kept.now(), Kept::default());
        kept.change(|_| ()).unwrap();
        assert!(!dir.join(FILE).exists(), "nothing to write");
        kept.change(|kept| kept.channel = Channel::Beta).unwrap();
        assert_eq!(KeptFile::open(&dir).now().channel, Channel::Beta);
        std::fs::write(dir.join(FILE), r#"{"channel": "beta", "later": [1]}"#).unwrap();
        assert_eq!(KeptFile::open(&dir).now().channel, Channel::Beta);
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert_eq!(KeptFile::open(&dir).now(), Kept::default());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
