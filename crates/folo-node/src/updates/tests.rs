//! The update service against a fake release server on loopback (RB-17 step
//! 7). No test asks GitHub: the build has no public key, and these nodes, which
//! have one made for the test, are given the fake server's address.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::PathBuf;

use axum::Router;
use axum::extract::State as Served;
use axum::http::{StatusCode, Uri};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use minisign::{KeyAlgorithm, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::*;

const ARTIFACT: &[u8] = b"the headless archive";

/// A fresh folder, removed on drop.
pub(super) struct Dir(pub PathBuf);

impl Dir {
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!("folo-updates-{}", folo_store::new_id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// GitHub as the node sees it: a list of releases, and their files.
pub(super) struct Releases {
    key: KeyPair,
    versions: Mutex<Vec<String>>,
    files: Files,
    asked: Arc<Mutex<Vec<String>>>,
    address: String,
}

impl Releases {
    pub async fn new() -> Self {
        let files = Files::default();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let served = (Arc::clone(&files), Arc::clone(&asked));
        type Shared = (Files, Arc<Mutex<Vec<String>>>);
        let serve = |Served((files, asked)): Served<Shared>, uri: Uri| async move {
            asked.lock().unwrap().push(uri.path().to_owned());
            let file = files.lock().unwrap().get(uri.path()).cloned();
            file.map_or_else(
                || (StatusCode::NOT_FOUND, Vec::new()),
                |bytes| (StatusCode::OK, bytes),
            )
        };
        let app = Router::new().fallback(serve).with_state(served);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let releases = Self {
            key: KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap(),
            versions: Mutex::default(),
            files,
            asked,
            address,
        };
        releases.list();
        releases
    }

    fn put(&self, path: String, bytes: Vec<u8>) {
        self.files.lock().unwrap().insert(path, bytes);
    }

    fn sign(&self, bytes: &[u8]) -> String {
        let signature = minisign::sign(None, &self.key.sk, Cursor::new(bytes), Some("test"), None);
        STANDARD.encode(signature.unwrap().into_string())
    }

    fn list(&self) {
        let versions = self.versions.lock().unwrap();
        let list: Vec<Value> = versions
            .iter()
            .map(|version| {
                let asset = |name: &str| {
                    // Never used: the list isn't signed
                    json!({"name": name, "browser_download_url": "https://evil.example/"})
                };
                json!({"tag_name": format!("v{version}"),
                    "assets": [asset("folo-update.json"), asset("folo-update.json.sig")]})
            })
            .collect();
        self.put("/releases".into(), serde_json::to_vec(&list).unwrap());
    }

    /// Publishes a release for x86-64 and arm64 headless Linux.
    pub fn publish(&self, version: &str, source_link: &str) {
        let entry = |arch: &str| {
            json!({
                "install_type": "linux-headless",
                "arch": arch,
                "file": format!("folo_{version}_{arch}.tar.gz"),
                "size": ARTIFACT.len(),
                "sha256": folo_store::files::hex(&Sha256::digest(ARTIFACT)),
                "signature": self.sign(ARTIFACT),
            })
        };
        let manifest = json!({"format": 1, "version": version, "source_link": source_link,
            "artifacts": [entry("x86_64"), entry("aarch64")]});
        let manifest = serde_json::to_vec(&manifest).unwrap();
        let signature = self.sign(&manifest);
        self.put(
            format!("/download/v{version}/folo-update.json.sig"),
            signature.into_bytes(),
        );
        self.put(format!("/download/v{version}/folo-update.json"), manifest);
        self.versions.lock().unwrap().push(version.to_owned());
        self.list();
    }

    /// Changes a byte of a release's manifest.
    pub fn tamper(&self, version: &str) {
        let mut files = self.files.lock().unwrap();
        let path = format!("/download/v{version}/folo-update.json");
        files.get_mut(&path).unwrap()[12] ^= 1;
    }

    pub fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// The service of a headless Linux node that runs `version` and trusts this server's key.
    pub fn service(&self, dir: &Dir, version: &str) -> Updates {
        let public = STANDARD.encode(self.key.pk.to_box().unwrap().into_string());
        let own = Own {
            version: Some(ReleaseVersion::parse(version).unwrap()),
            install_type: Ok(Some(InstallType::LinuxHeadless)),
            keys: TrustedKeys::new(&[&public]),
        };
        Updates::with(&dir.0, own, Feed::at(&self.address))
    }
}

/// The version found, and the message.
fn outcome(updates: &Updates) -> (Option<String>, String) {
    let state = updates.state();
    let found = state.found.as_ref().map(|found| found.version.to_string());
    (found, state.message.clone())
}

#[tokio::test]
async fn a_check_finds_the_newest_release_of_the_channel() {
    let (dir, releases) = (Dir::new(), Releases::new().await);
    let updates = releases.service(&dir, "1.1.0");
    updates.check(Channel::Stable).await;
    assert_eq!(outcome(&updates), (None, String::new()));
    assert!(updates.state().checked > 0);
    for version in ["1.0.0", "1.1.1", "1.2.0", "1.3.0-beta.1"] {
        releases.publish(version, "1.7");
    }
    updates.check(Channel::Stable).await;
    assert_eq!(outcome(&updates), (Some("1.2.0".into()), String::new()));
    updates.check(Channel::Beta).await;
    assert_eq!(outcome(&updates).0.as_deref(), Some("1.3.0-beta.1"));
}

#[tokio::test]
async fn a_tampered_release_is_refused_without_falling_back() {
    let (dir, releases) = (Dir::new(), Releases::new().await);
    let updates = releases.service(&dir, "1.1.0");
    releases.publish("1.2.0", "1.7");
    updates.check(Channel::Stable).await;
    assert!(outcome(&updates).0.is_some());
    releases.publish("1.3.0", "1.7");
    releases.tamper("1.3.0");
    updates.check(Channel::Stable).await;
    let (found, message) = outcome(&updates);
    assert_eq!(found, None, "1.2.0 mustn't take its place");
    assert!(message.contains("1.3.0 is refused"), "{message}");
}

#[tokio::test]
async fn an_unreachable_server_keeps_what_was_found() {
    let (dir, releases) = (Dir::new(), Releases::new().await);
    let updates = releases.service(&dir, "1.1.0");
    releases.publish("1.2.0", "1.7");
    updates.check(Channel::Stable).await;
    releases.files.lock().unwrap().clear();
    updates.check(Channel::Stable).await;
    let (found, message) = outcome(&updates);
    assert_eq!(found.as_deref(), Some("1.2.0"));
    assert!(message.contains("answered 404"), "{message}");
}

#[test]
fn a_build_that_cant_trust_a_release_asks_for_none_and_says_so() {
    let dir = Dir::new();
    let updates = Updates::new(&dir.0, &dir.0);
    // This holds until the update signing key exists; then the marker decides
    let why = updates.why_not().unwrap();
    if matches!(updates.own.keys, Err(UpdateError::NoKeys)) {
        assert!(why.contains("no update public key"), "{why}");
    } else {
        assert!(why.contains("No package"), "{why}");
    }
    updates.check_now();
    assert!(!updates.begin_check(Channel::Stable));
}

#[tokio::test]
async fn a_node_checks_at_most_once_a_minute_but_for_another_channel() {
    let (dir, releases) = (Dir::new(), Releases::new().await);
    let updates = releases.service(&dir, "1.1.0");
    assert!(!updates.begin_check(Channel::Stable), "nobody asked");
    let mut begun = Vec::new();
    for channel in [Channel::Stable, Channel::Stable, Channel::Beta] {
        updates.check_now();
        let begins = updates.begin_check(channel);
        if begins {
            updates.check(channel).await;
        }
        begun.push(begins);
    }
    assert_eq!(begun, [true, false, true]);
    assert_eq!(releases.asked(), 2);
    updates.hold("not now");
    assert_eq!(updates.why_not().as_deref(), Some("not now"));
}
