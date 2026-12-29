//! The provider kinds a node registers (RB-10, RB-12, RB-13), and what it keeps of their
//! credentials in `secrets.json` ([security](../../docs/architecture/security.md)).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use folo_protocol::generated::{ProviderInstanceKind, ProviderSecrets};
use folo_provider::Registry;
use folo_provider_hue::areas::AreaStore;
use folo_provider_hue::trust::{Fingerprint, PinStore, parse_fingerprint};
use folo_provider_hue::{HueKind, HueOptions};
use folo_provider_hyperion::HyperionKind;
use folo_provider_wled::{DEFAULT_RATE_HZ as WLED_RATE_HZ, WledKind};
use folo_store::{Store, StoreError};
use serde_json::{Map, Value};

/// The shared provider and capture secrets. Updates go one at a time, because a
/// write is a read, a change and a write of the whole file; the identity is not touched.
pub struct SecretsFile {
    dir: PathBuf,
    server_id: String,
    /// Shared by all that write this folder's file: a node that starts over in
    /// its process has a new `SecretsFile`, and a late write of the old one
    /// must not undo one of the new.
    one_at_a_time: Arc<Mutex<()>>,
    /// The providers' credentials as last read or written. The output makes
    /// providers from these: it steps 60 times a second and waits for no disk.
    /// `None` until the file has been read once.
    credentials: Mutex<Option<Value>>,
    #[cfg(test)]
    update_started: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

/// The lock of the secrets in `dir`, the same for everybody in this process.
fn lock_of(dir: &Path) -> Arc<Mutex<()>> {
    static LOCKS: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let mut locks = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(locks.entry(dir.to_path_buf()).or_default())
}

impl SecretsFile {
    /// The secrets in the folder of `store`, stamped with its server id.
    #[must_use]
    pub fn of(store: &Store) -> Arc<Self> {
        Self::in_dir(store.dir(), store.server_id())
    }

    /// The secrets in `dir`.
    #[must_use]
    pub fn in_dir(dir: &Path, server_id: &str) -> Arc<Self> {
        Arc::new(Self {
            dir: dir.to_path_buf(),
            server_id: server_id.to_owned(),
            one_at_a_time: lock_of(dir),
            credentials: Mutex::new(None),
            #[cfg(test)]
            update_started: Mutex::new(None),
        })
    }

    /// Changes the document with `change`, and writes it only when it came out different.
    ///
    /// # Errors
    /// [`StoreError`] when the file can't be read or written.
    pub fn update(&self, change: impl FnOnce(&mut Value)) -> Result<(), StoreError> {
        #[cfg(test)]
        if let Some(observer) = self
            .update_started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            let _ = observer.send(());
        }
        let _turn = self
            .one_at_a_time
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut secrets = folo_store::read_secrets(&self.dir)?;
        let before = secrets.clone();
        change(&mut secrets);
        if secrets != before {
            folo_store::write_secrets(&self.dir, &secrets, &self.server_id)?;
        }
        self.keep(&secrets);
        Ok(())
    }

    fn keep(&self, secrets: &Value) {
        *self
            .credentials
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(secrets["providers"].clone());
    }

    /// Reads the file for [`credentials`](Self::credentials): at the node's
    /// start, which fails without it, and on `folo reload`.
    ///
    /// # Errors
    /// [`StoreError`] when the file can't be read; what was known stays.
    pub fn load(&self) -> Result<(), StoreError> {
        let _turn = self
            .one_at_a_time
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.keep(&folo_store::read_secrets(&self.dir)?);
        Ok(())
    }

    /// An instance's credentials, from memory; `None` when it has none.
    #[must_use]
    pub fn credentials(&self, instance: &str) -> Option<ProviderSecrets> {
        let held = self
            .credentials
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        serde_json::from_value(held.as_ref()?.get(instance)?.clone()).ok()
    }

    /// Lets a concurrency test observe an update before it waits for the file lock.
    #[cfg(test)]
    pub(crate) fn observe_updates(&self) -> std::sync::mpsc::Receiver<()> {
        let (send, receive) = std::sync::mpsc::channel();
        *self
            .update_started
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(send);
        receive
    }

    /// The document as stored; null when it can't be read.
    #[must_use]
    pub fn read(&self) -> Value {
        self.try_read().unwrap_or_default()
    }

    /// The document as stored, for a reader to whom "can't be read" and
    /// "holds nothing" differ. It waits for a write in progress.
    ///
    /// # Errors
    /// [`StoreError`] when the file can't be read.
    pub fn try_read(&self) -> Result<Value, StoreError> {
        let _turn = self
            .one_at_a_time
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        folo_store::read_secrets(&self.dir)
    }

    /// Removes an instance's credentials, when it is deleted.
    pub fn forget_provider(&self, instance: &str) {
        let forgotten = self.update(|secrets| {
            object_at(secrets, "providers").remove(instance);
        });
        if let Err(error) = forgotten {
            log::warn!("provider {instance}: its credentials can't be removed: {error}");
        }
    }

    /// Keeps the credentials a provider now holds with its instance: what it has is put over
    /// what was stored, and what it doesn't have is left as it was.
    pub fn keep_provider(&self, instance: &str, held: &ProviderSecrets) {
        let Ok(Value::Object(held)) = serde_json::to_value(held) else {
            return;
        };
        let kept = self.update(|secrets| {
            let providers = object_at(secrets, "providers");
            let own = object_at_map(providers, instance);
            own.extend(held);
        });
        if let Err(error) = kept {
            log::warn!("provider {instance}: its credentials can't be kept: {error}");
        }
    }

    /// Keeps what a pairing with the Hue bridge `bridge_id` gave: the instance's old keys and
    /// the bridge's old pin go, in the same write as the new ones come. So do the keys of the
    /// `others`, the instances with the same bridge, that were given under another certificate.
    ///
    /// # Errors
    /// [`StoreError`] when the file can't be read or written; nothing has changed then.
    pub fn keep_pairing(
        &self,
        instance: &str,
        bridge_id: &str,
        held: &ProviderSecrets,
        others: &[String],
    ) -> Result<(), StoreError> {
        let new = serde_json::to_value(held).unwrap_or_default();
        let bridge = bridge_id.to_ascii_lowercase();
        self.update(|secrets| {
            let pins = object_at(secrets, "pinned_certificates");
            match new.get("certificate_sha256") {
                Some(certificate) if !certificate.is_null() => {
                    pins.insert(bridge, certificate.clone());
                }
                // Signify signed it: an unsigned certificate is news from now on
                _ => {
                    pins.remove(&bridge);
                }
            }
            let providers = object_at(secrets, "providers");
            for other in others {
                let same = providers.get(other).is_none_or(|keys| {
                    keys.get("certificate_sha256") == new.get("certificate_sha256")
                });
                if !same {
                    providers.remove(other);
                }
            }
            providers.insert(instance.to_owned(), new);
        })
    }
}

fn object_at<'a>(value: &'a mut Value, key: &str) -> &'a mut Map<String, Value> {
    if !value[key].is_object() {
        value[key] = Value::Object(Map::new());
    }
    value[key]
        .as_object_mut()
        .expect("it was just made an object")
}

fn object_at_map<'a>(map: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let entry = map
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    entry.as_object_mut().expect("it was just made an object")
}

/// The certificates people confirmed for Hue bridges, kept in `secrets.json`
/// (`pinned_certificates`, by lowercase bridge id).
pub struct SecretsPins {
    secrets: Arc<SecretsFile>,
}

impl SecretsPins {
    #[must_use]
    pub fn new(secrets: Arc<SecretsFile>) -> Self {
        Self { secrets }
    }
}

impl PinStore for SecretsPins {
    fn pinned(&self, bridge_id: &str) -> Option<Fingerprint> {
        let secrets = self.secrets.read();
        let found = secrets["pinned_certificates"][bridge_id.to_ascii_lowercase()].as_str()?;
        parse_fingerprint(found)
    }
}

/// The file of [`AreaFile`], in the data folder.
const AREAS_FILE: &str = "hue-areas.json";

/// The entertainment areas FOLO created, by lowercase bridge id, kept in the data folder. A
/// file that is missing or can't be read means none is known, so FOLO makes a new area rather
/// than take over one it finds.
pub struct AreaFile {
    path: PathBuf,
    /// What the file held, read once; kept even when a write fails, so one run makes one area.
    areas: Mutex<Option<Map<String, Value>>>,
}

impl AreaFile {
    #[must_use]
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join(AREAS_FILE),
            areas: Mutex::new(None),
        }
    }

    fn with<T>(&self, use_areas: impl FnOnce(&mut Map<String, Value>) -> T) -> T {
        let mut areas = self.areas.lock().unwrap_or_else(PoisonError::into_inner);
        use_areas(areas.get_or_insert_with(|| {
            std::fs::read(&self.path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default()
        }))
    }
}

impl AreaStore for AreaFile {
    fn managed(&self, bridge_id: &str) -> Option<String> {
        let id = bridge_id.to_ascii_lowercase();
        self.with(|areas| areas.get(&id).and_then(Value::as_str).map(str::to_owned))
    }

    fn remember(&self, bridge_id: &str, area_id: &str) {
        let id = bridge_id.to_ascii_lowercase();
        self.with(|areas| {
            areas.insert(id.clone(), Value::String(area_id.to_owned()));
            let bytes = Value::Object(areas.clone()).to_string().into_bytes();
            if let Err(error) = folo_store::files::write_atomic(&self.path, &bytes, false) {
                log::warn!("bridge {id}: the area made for it can't be kept: {error}");
            }
        });
    }
}

/// The kinds a node runs: Hyperion, WLED and Hue.
#[must_use]
pub fn built_in(secrets: &Arc<SecretsFile>) -> Registry {
    let mut registry = Registry::new();
    registry.register(Arc::new(HyperionKind));
    registry.register(Arc::new(WledKind::new()));
    let options = HueOptions {
        pins: Arc::new(SecretsPins::new(Arc::clone(secrets))),
        areas: Arc::new(AreaFile::in_dir(&secrets.dir)),
        ..HueOptions::default()
    };
    registry.register(Arc::new(HueKind::new(options)));
    registry
}

/// The output rate of a new instance of `kind` whose creation names none, when the kind's run
/// book sets one other than the contract's 40.
#[must_use]
pub fn default_rate_hz(kind: &str) -> Option<u32> {
    (kind == kind_name(ProviderInstanceKind::Wled)).then_some(WLED_RATE_HZ)
}

fn kind_name(kind: ProviderInstanceKind) -> &'static str {
    match kind {
        ProviderInstanceKind::Hyperion => "hyperion",
        ProviderInstanceKind::Wled => "wled",
        ProviderInstanceKind::Hue => "hue",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn secrets_in_new_dir() -> (PathBuf, Arc<SecretsFile>) {
        let dir = std::env::temp_dir().join(format!("folo-pins-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.clone(), SecretsFile::in_dir(&dir, "abcd1234"))
    }

    #[test]
    fn a_pairing_replaces_the_keys_and_the_pin_of_its_bridge() {
        let (dir, secrets) = secrets_in_new_dir();
        let pins = SecretsPins::new(Arc::clone(&secrets));
        assert_eq!(pins.pinned("ECB5FAFFFE000001"), None);
        let held = |value: Value| serde_json::from_value::<ProviderSecrets>(value).unwrap();
        let unsigned = held(json!({
            "app_key": "old", "client_key": "psk", "certificate_sha256": "07".repeat(32),
        }));
        secrets
            .keep_pairing("hue", "ECB5FAFFFE000001", &unsigned, &[])
            .unwrap();
        // a new store over the same file sees it: it was written, not held
        let again = SecretsPins::new(SecretsFile::in_dir(&dir, "abcd1234"));
        assert_eq!(again.pinned("ecb5fafffe000001"), Some([7; 32]));
        let stored = folo_store::read_secrets(&dir).unwrap();
        assert_eq!(
            stored["pinned_certificates"]["ecb5fafffe000001"],
            "07".repeat(32)
        );
        // One Signify signed: nothing of the earlier pairing is left, here or with another
        // instance of the bridge; what an instance of another bridge has isn't touched
        secrets
            .keep_pairing("elsewhere", "ecb5fafffe000002", &unsigned, &[])
            .unwrap();
        secrets
            .keep_pairing("second", "ecb5fafffe000001", &unsigned, &["hue".into()])
            .unwrap();
        let stored = folo_store::read_secrets(&dir).unwrap();
        assert_eq!(stored["providers"]["hue"]["app_key"], "old");
        let signed = held(json!({"app_key": "new"}));
        secrets
            .keep_pairing("hue", "ecb5fafffe000001", &signed, &["second".into()])
            .unwrap();
        assert_eq!(again.pinned("ecb5fafffe000001"), None);
        let stored = folo_store::read_secrets(&dir).unwrap();
        assert_eq!(stored["providers"]["hue"], json!({"app_key": "new"}));
        assert_eq!(stored["providers"]["second"], Value::Null);
        assert_eq!(stored["providers"]["elsewhere"]["app_key"], "old");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_providers_credentials_are_merged_into_its_entry() {
        let (dir, secrets) = secrets_in_new_dir();
        let first: ProviderSecrets =
            serde_json::from_value(json!({"app_key": "key", "client_key": "psk"})).unwrap();
        secrets.keep_provider("hue", &first);
        let later: ProviderSecrets = serde_json::from_value(json!({"app_key": "new"})).unwrap();
        secrets.keep_provider("hue", &later);
        let stored = folo_store::read_secrets(&dir).unwrap();
        assert_eq!(stored["providers"]["hue"]["app_key"], "new");
        assert_eq!(stored["providers"]["hue"]["client_key"], "psk");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file that can't be read is not a provider without credentials.
    #[test]
    fn credentials_survive_a_file_that_cant_be_read() {
        let (dir, secrets) = secrets_in_new_dir();
        let key: ProviderSecrets = serde_json::from_value(json!({"app_key": "key"})).unwrap();
        secrets.keep_provider("hue", &key);
        let known = |secrets: &SecretsFile| {
            let own = secrets.credentials("hue");
            serde_json::to_value(own).unwrap()["app_key"].clone()
        };
        assert_eq!(known(&secrets), "key");
        assert!(secrets.credentials("other").is_none());
        std::fs::write(dir.join("secrets.json"), "{").unwrap();
        assert!(secrets.load().is_err());
        assert_eq!(known(&secrets), "key");

        // Another node over the same folder reads it once it can
        let again = SecretsFile::in_dir(&dir, "abcd1234");
        assert!(again.load().is_err());
        let stored = json!({"providers": {"hue": {"app_key": "new"}}}).to_string();
        std::fs::write(dir.join("secrets.json"), stored).unwrap();
        again.load().unwrap();
        assert_eq!(known(&again), "new");
        secrets.forget_provider("hue");
        assert!(secrets.credentials("hue").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_areas_folo_made_outlive_the_node_and_a_bad_file_means_none() {
        let (dir, _) = secrets_in_new_dir();
        AreaFile::in_dir(&dir).remember("001788FFFE23BFC2", "area-1");
        let again = AreaFile::in_dir(&dir);
        assert_eq!(again.managed("001788fffe23bfc2").as_deref(), Some("area-1"));

        std::fs::write(dir.join(AREAS_FILE), b"not json").unwrap();
        assert_eq!(AreaFile::in_dir(&dir).managed("001788fffe23bfc2"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_built_in_kinds_are_hyperion_wled_and_hue() {
        let (dir, secrets) = secrets_in_new_dir();
        let registry = built_in(&secrets);
        for kind in [
            ProviderInstanceKind::Hyperion,
            ProviderInstanceKind::Wled,
            ProviderInstanceKind::Hue,
        ] {
            assert!(registry.is_implemented(kind), "{kind:?}");
        }
        assert_eq!(default_rate_hz("wled"), Some(60));
        assert_eq!(default_rate_hz("hue"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
