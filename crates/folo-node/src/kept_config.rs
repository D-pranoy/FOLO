//! The configuration a source keeps for its next link (RB-16 step 6,
//! ADR-0051). It belongs to the controller whose key the link proved, and is
//! used only while that one is the source's owner and linked.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_store::source_config::{self, SourceConfig};
use folo_store::{SAVE_DELAY, StoreError};
use serde_json::{Value, json};

use crate::source_session::config_of;

/// The kept configuration on disk, and what waits to be written.
pub struct KeptConfig {
    dir: PathBuf,
    state: Mutex<State>,
    /// Held over the file, and taken before `state`: what was forgotten isn't
    /// written afterwards.
    file: Mutex<()>,
}

#[derive(Default)]
struct State {
    waiting: Option<SourceConfig>,
    /// What the file holds, as far as this process knows.
    stored: Option<SourceConfig>,
    /// A task will write what waits.
    due: bool,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether both say the same, whatever their revisions: a controller that
/// starts again counts from 1.
fn same(a: &SourceConfig, b: &SourceConfig) -> bool {
    a.controller == b.controller && a.config == b.config
}

/// What clients watch now says nothing about the next start (ADR-0051 D4).
fn unwatched(mut config: Value) -> Value {
    for list in ["signals", "levels"] {
        if config["publish"][list].is_array() {
            config["publish"][list] = json!([]);
        }
    }
    config
}

impl KeptConfig {
    #[must_use]
    pub fn in_dir(dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            dir: dir.to_path_buf(),
            state: Mutex::default(),
            file: Mutex::default(),
        })
    }

    /// Reads the configuration kept from the owner that `secrets` names,
    /// checked as if it had just arrived, for [`newest`](Self::newest). One of
    /// anybody else, or one that can't be read, is removed.
    pub fn load(&self, secrets: &Value) {
        let _file = locked(&self.file);
        let kept = match source_config::read(&self.dir) {
            Ok(Some(kept)) => kept,
            Ok(None) => return,
            Err(why @ StoreError::Io { .. }) => {
                log::error!("the kept configuration can't be read: {why}");
                return;
            }
            Err(why) => {
                log::error!("the kept configuration is dropped: {why}");
                self.remove();
                return;
            }
        };
        let owner = secrets["pairing"]["owner"]["public_key"].as_str();
        if owner.is_none_or(|key| key.is_empty() || key != kept.controller) {
            log::warn!("the kept configuration is dropped: it isn't from this source's controller");
            self.remove();
            return;
        }
        match config_of(&kept.config) {
            Ok((_, config)) => locked(&self.state).stored = Some(SourceConfig { config, ..kept }),
            Err(why) => {
                log::error!("the kept configuration is dropped: {}", why.message);
                self.remove();
            }
        }
    }

    /// The newest configuration of the controller with `key`, if one is kept.
    #[must_use]
    pub fn newest(&self, key: &[u8; 32]) -> Option<Value> {
        let state = locked(&self.state);
        let newest = state.waiting.as_ref().or(state.stored.as_ref())?;
        (newest.controller == URL_SAFE_NO_PAD.encode(key)).then(|| newest.config.clone())
    }

    /// Keeps a configuration of the controller with `key`, shortly. Never waits
    /// for the disk.
    pub fn keep(self: &Arc<Self>, key: &[u8; 32], revision: u64, config: &Value) {
        let new = SourceConfig {
            controller: URL_SAFE_NO_PAD.encode(key),
            revision,
            config: unwatched(config.clone()),
        };
        {
            let mut state = locked(&self.state);
            let newest = state.waiting.as_ref().or(state.stored.as_ref());
            if newest.is_some_and(|newest| same(newest, &new)) {
                return;
            }
            state.waiting = Some(new);
            if std::mem::replace(&mut state.due, true) {
                return;
            }
        }
        let kept = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            let _ = tokio::task::spawn_blocking(move || kept.flush()).await;
        });
    }

    /// Writes what waits now. What can't be written is logged, and tried again
    /// with the next configuration.
    pub fn flush(&self) {
        let _file = locked(&self.file);
        let waiting = {
            let mut state = locked(&self.state);
            state.due = false;
            state.waiting.take()
        };
        let Some(waiting) = waiting else {
            return;
        };
        match source_config::write(&self.dir, &waiting) {
            Ok(()) => locked(&self.state).stored = Some(waiting),
            Err(why) => {
                log::error!("the configuration can't be kept: {why}");
                // Better none than an older one, which may capture what the
                // controller has turned off since
                self.remove();
            }
        }
    }

    /// Forgets the configuration, on disk too.
    pub fn forget(&self) {
        let _file = locked(&self.file);
        self.remove();
    }

    /// [`forget`](Self::forget) for a caller holding `file`.
    fn remove(&self) {
        {
            let mut state = locked(&self.state);
            state.waiting = None;
            state.stored = None;
        }
        if let Err(why) = source_config::remove(&self.dir) {
            log::error!("the kept configuration can't be removed: {why}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("folo-kept-{}", folo_store::new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("source-config.json")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn config(signals: &[&str]) -> Value {
        config_of(&json!({"revision": 1, "inputs": {}, "surfaces": [], "scenes": [],
            "publish": {"surfaces": [], "levels": [], "signals":
                signals.iter().enumerate().map(|(i, s)| json!({"index": i, "signal": s})).collect::<Vec<_>>()}}))
        .unwrap()
        .1
    }

    fn owner(key: &[u8; 32]) -> Value {
        json!({"pairing": {"owner": {"public_key": URL_SAFE_NO_PAD.encode(key)}}})
    }

    #[tokio::test]
    async fn only_the_owners_configuration_is_used() {
        let dir = Dir::new();
        let (own, other) = ([1; 32], [2; 32]);
        let kept = KeptConfig::in_dir(&dir.0);
        let loaded = |kept: &KeptConfig, secrets: &Value, key: &[u8; 32]| {
            kept.load(secrets);
            kept.newest(key)
        };
        assert_eq!(loaded(&kept, &owner(&own), &own), None);
        kept.keep(&own, 3, &config(&[]));
        kept.flush();
        // As after a restart, each time
        let again = || KeptConfig::in_dir(&dir.0);
        assert_eq!(loaded(&again(), &owner(&own), &own), Some(config(&[])));
        assert_eq!(loaded(&again(), &owner(&own), &other), None);
        for stranger in [json!({}), json!({"pairing": {}}), owner(&other)] {
            kept.keep(&other, 3, &config(&[]));
            kept.keep(&own, 3, &config(&[]));
            kept.flush();
            assert!(dir.file().exists());
            assert_eq!(loaded(&again(), &stranger, &own), None, "{stranger}");
            assert!(!dir.file().exists(), "{stranger}: it is gone");
            // This process didn't see it go
            kept.forget();
        }
        // One without a key fits no owner without one either
        let nobody = json!({"format": 1, "controller": "", "revision": 1, "config": config(&[])});
        std::fs::write(dir.file(), nobody.to_string()).unwrap();
        let no_key = json!({"pairing": {"owner": {"public_key": ""}}});
        assert_eq!(loaded(&again(), &no_key, &own), None);
    }

    #[tokio::test]
    async fn a_broken_file_is_dropped() {
        let dir = Dir::new();
        let key = [1; 32];
        let no_lists = json!({"format": 1, "controller": URL_SAFE_NO_PAD.encode(key),
            "revision": 1, "config": {}});
        for broken in ["{".to_owned(), no_lists.to_string()] {
            std::fs::write(dir.file(), &broken).unwrap();
            let kept = KeptConfig::in_dir(&dir.0);
            kept.load(&owner(&key));
            assert_eq!(kept.newest(&key), None);
            assert!(!dir.file().exists(), "{broken}");
        }
    }

    #[tokio::test]
    async fn what_is_forgotten_isnt_written_later() {
        let dir = Dir::new();
        let key = [1; 32];
        let kept = KeptConfig::in_dir(&dir.0);
        kept.keep(&key, 1, &config(&[]));
        kept.forget();
        tokio::time::sleep(SAVE_DELAY * 2).await;
        assert!(!dir.file().exists());
        // The same one is kept again after that
        kept.keep(&key, 2, &config(&[]));
        kept.flush();
        assert!(dir.file().exists());
    }

    /// Clients that come and go don't write the file.
    #[tokio::test]
    async fn what_clients_watch_isnt_kept() {
        let dir = Dir::new();
        let key = [1; 32];
        let kept = KeptConfig::in_dir(&dir.0);
        kept.keep(&key, 1, &config(&["beat"]));
        kept.flush();
        std::fs::remove_file(dir.file()).unwrap();
        kept.keep(&key, 2, &config(&["beat", "spectrum"]));
        kept.flush();
        assert!(!dir.file().exists(), "nothing new to write");
    }
}
