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
use folo_protocol::generated::{UpdatePolicy, UpdateStatus};
use minisign::{KeyAlgorithm, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::*;
use crate::access_tests::{LAN, LOCAL, REMOTE, Setup};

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
/// What the fake server serves, and what it was asked for.
type Shared = (Files, Arc<Mutex<Vec<String>>>);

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
    pub fn service(&self, dir: &Path, version: &str) -> Updates {
        let public = STANDARD.encode(self.key.pk.to_box().unwrap().into_string());
        let own = Own {
            version: Some(ReleaseVersion::parse(version).unwrap()),
            install_type: Ok(Some(InstallType::LinuxHeadless)),
            keys: TrustedKeys::new(&[&public]),
        };
        Updates::with(dir, own, Feed::at(&self.address))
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
    let updates = releases.service(&dir.0, "1.1.0");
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
    let updates = releases.service(&dir.0, "1.1.0");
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
    let updates = releases.service(&dir.0, "1.1.0");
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

/// A minute passes since the last check.
fn a_minute_later(updates: &Updates) {
    let mut state = updates.state();
    let (at, on) = state.last.unwrap();
    state.last = Some((at.checked_sub(CHECK_AT_MOST_EVERY).unwrap(), on));
}

#[tokio::test]
async fn a_node_checks_at_most_once_a_minute() {
    let (dir, releases) = (Dir::new(), Releases::new().await);
    let updates = releases.service(&dir.0, "1.1.0");
    assert!(!updates.begin_check(Channel::Stable), "nobody asked");
    updates.check_now();
    assert!(updates.begin_check(Channel::Stable));
    updates.check(Channel::Stable).await;
    updates.check_now();
    assert!(!updates.begin_check(Channel::Stable));
    assert!(!updates.state().wanted, "the last check answers this");
    // Another channel needs a check of its own, but no sooner
    updates.check_now();
    assert!(!updates.begin_check(Channel::Beta));
    a_minute_later(&updates);
    assert!(updates.begin_check(Channel::Beta));
    assert_eq!(releases.asked(), 1);
    updates.hold("not now");
    assert_eq!(updates.why_not().as_deref(), Some("not now"));
}

#[tokio::test]
async fn a_node_goes_no_further_than_the_others_can_follow() {
    let (dir, releases) = (Dir::new(), Releases::new().await);
    let updates = releases.service(&dir.0, "1.1.0");
    for (version, link) in [
        ("1.2.0", "1.8"),
        ("1.3.0", "1.8"),
        ("1.4.0", "1.9"),
        ("2.0.0", "2.0"),
    ] {
        releases.publish(version, link);
    }
    updates.check(Channel::Stable).await;
    assert_eq!(
        outcome(&updates).0.as_deref(),
        Some("2.0.0"),
        "alone it may"
    );
    let step = Basis {
        channel: Channel::Stable,
        reach: Some((1, 8)),
    };
    updates.check(step).await;
    assert_eq!(outcome(&updates).0.as_deref(), Some("1.3.0"));
    let beyond = updates.state().beyond.clone().unwrap();
    assert_eq!(beyond.to_string(), "2.0.0");
    // Passing a release over isn't falling back from one that fails its check
    releases.tamper("1.4.0");
    updates.check(step).await;
    let (found, message) = outcome(&updates);
    assert_eq!(found, None);
    assert!(message.contains("1.4.0 is refused"), "{message}");
}

// ---------------------------------------------------------------- the API

const NONE: Value = Value::Null;
/// The id of the node `for_tests` makes.
const OWN: &str = "0123456789abcdef";

/// The only row of a node without sources.
async fn own(setup: &Setup) -> Value {
    let table = setup.ask(LOCAL, "GET", "/updates", &[], &NONE).await;
    assert_eq!(table.status, StatusCode::OK);
    let parsed = serde_json::from_value::<UpdateStatus>(table.body.clone());
    parsed.expect("an UpdateStatus");
    table.body["nodes"][0].clone()
}

#[tokio::test]
async fn the_table_says_that_this_build_refuses_every_update() {
    let setup = Setup::new("");
    let row = own(&setup).await;
    assert_eq!((&row["node"], &row["state"]), (&json!(OWN), &json!("idle")));
    let Err(UpdateError::NoKeys) = setup.node.updates.own.keys else {
        return setup.stop().await;
    };
    assert!(
        row["message"]
            .as_str()
            .unwrap()
            .contains("refuses every update")
    );
    let checked = setup.ask(LOCAL, "POST", "/updates/check", &[], &NONE).await;
    assert_eq!(checked.status, StatusCode::ACCEPTED);
    let path = format!("/updates/{OWN}/approve");
    let refused = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
    refused.is(409, "up_to_date");
    setup.stop().await;
}

#[tokio::test]
async fn changing_anything_about_updates_needs_the_admin_scope() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("control").await;
    let table = setup.with_key(&key, "GET", "/updates", &NONE).await;
    assert_eq!(table.status, StatusCode::OK);
    // What is wrong may name folders: only an admin reads it
    let message = |table: &Value| table["nodes"][0]["message"].as_str().unwrap().to_owned();
    let (_, admin) = setup.issue("admin").await;
    let full = setup.with_key(&admin, "GET", "/updates", &NONE).await;
    assert!(!message(&full.body).contains("told more"));
    assert!(message(&table.body).contains("told more"));
    setup.node.updates.tell_changes(
        &setup.node,
        &setup.node.updates.rows(&setup.node),
        &Kept::default(),
    );
    let (_, events) = setup.node.updates.events_since(0);
    assert!(
        events.len() == 1 && events[0].get("message").is_none(),
        "{events:?}"
    );
    for (method, path) in [
        ("POST", "/updates/check".to_owned()),
        ("POST", "/updates/approve".to_owned()),
        ("POST", format!("/updates/{OWN}/approve")),
        ("POST", format!("/updates/{OWN}/skip")),
        ("PUT", "/updates/policy".to_owned()),
    ] {
        let refused = setup.with_key(&key, method, &path, &json!({})).await;
        refused.is(403, "insufficient_scope");
        let keyless = setup.ask(LAN, method, &path, &[], &json!({})).await;
        assert_eq!(keyless.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    setup.stop().await;
}

#[tokio::test]
async fn a_source_leaves_the_decisions_to_its_controller() {
    let setup = Setup::new("role = \"source\"\n");
    assert_eq!(own(&setup).await["role"], "source");
    for path in [
        "/updates/approve".to_owned(),
        format!("/updates/{OWN}/skip"),
    ] {
        let refused = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
        refused.is(409, "not_a_controller");
    }
    setup.stop().await;
}

#[tokio::test]
async fn bodies_that_break_the_contract_are_refused() {
    let setup = Setup::new("");
    let one = format!("/updates/{OWN}/approve");
    for (path, body) in [
        ("/updates/check", json!({"now": true})),
        ("/updates/approve", json!([])),
        ("/updates/approve", json!({"updates": "all"})),
        ("/updates/approve", json!({"updates": [OWN]})),
        ("/updates/approve", json!({"updates": [{"node": OWN}]})),
        ("/updates/approve", json!({"nodes": [OWN]})),
        (&one, json!({"version": 1})),
        (&one, json!({"version": "1".repeat(33)})),
        (&one, json!({"other": 1})),
    ] {
        let refused = setup.ask(LOCAL, "POST", path, &[], &body).await;
        refused.is(400, "bad_body");
    }
    let gone = setup.ask(LOCAL, "POST", "/updates/gone/approve", &[], &NONE);
    gone.await.is(404, "not_found");
    setup.stop().await;
}

// ---------------------------------------------------------------- installing

/// Plays the code that downloads and installs.
#[derive(Default)]
struct FakeApplier {
    refuses_download: bool,
    /// The download goes on until it is stopped.
    never_done: bool,
    by_hand: Option<String>,
    /// This start isn't a normal one.
    start: Option<apply::Started>,
    /// This start is on trial until then.
    trial: Option<std::time::Instant>,
    /// Whether each download was approved by a person.
    approved: Mutex<Vec<bool>>,
    urls: Mutex<Vec<String>>,
    installed: Mutex<Vec<String>>,
}

impl Applier for FakeApplier {
    fn by_hand(&self, _version: &ReleaseVersion) -> Result<Option<String>, String> {
        Ok(self.by_hand.clone())
    }

    fn download<'a>(
        &'a self,
        _update: &'a Update,
        url: String,
        approved: bool,
        progress: &'a (dyn Fn(f64) + Send + Sync),
    ) -> apply::Doing<'a, Result<(), String>> {
        Box::pin(async move {
            self.urls.lock().unwrap().push(url);
            self.approved.lock().unwrap().push(approved);
            progress(0.5);
            if self.never_done {
                std::future::pending::<()>().await;
            }
            if self.refuses_download {
                return Err("its checksum is wrong".into());
            }
            Ok(())
        })
    }

    fn install(&self, version: &ReleaseVersion) -> Result<Next, String> {
        self.installed.lock().unwrap().push(version.to_string());
        Ok(Next::Exit(75))
    }

    fn started(&self) -> apply::Started {
        if let Some(start) = &self.start {
            return start.clone();
        }
        let version = ReleaseVersion::parse("1.1.0").unwrap();
        self.trial
            .map_or(apply::Started::Normally, |until| apply::Started::Trial {
                version,
                until,
            })
    }

    fn healthy(&self) -> Result<(), String> {
        Ok(())
    }

    fn unhealthy(&self) -> Result<Next, String> {
        Err("it can't go back".into())
    }

    fn did_not_happen(&self) -> String {
        "nothing happened".into()
    }
}

/// A controller at 1.1.0 that has found `version`, with this applier.
async fn found(version: &str, applier: &Arc<FakeApplier>) -> (Setup, Releases) {
    let releases = Releases::new().await;
    releases.publish(version, "1.7");
    let applier: Arc<dyn Applier> = applier.clone();
    let setup = Setup::updating("", |dir| releases.service(dir, "1.1.0").applying(applier));
    setup.node.updates.check(Channel::Stable).await;
    (setup, releases)
}

/// Steps until the node's own row has `state`.
async fn until(setup: &Setup, state: &str) -> Value {
    for _ in 0..200 {
        step(&setup.node).await;
        let row = own(setup).await;
        if row["state"] == state {
            return row;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never {state}: {}", own(setup).await);
}

async fn put_policy(setup: &Setup, policy: Value) {
    let answer = setup.ask(LOCAL, "PUT", "/updates/policy", &[], &policy);
    assert_eq!(answer.await.status, StatusCode::OK, "{policy}");
}

/// A window that is over for at least the next hours, in UTC.
fn shut() -> Value {
    let hour = Timestamp::now()
        .to_zoned_datetime(TimeZone::UTC)
        .time()
        .hour();
    let hour = (i32::from(hour) + 12) % 24;
    json!({"window": {"enabled": true, "time_zone": "UTC",
        "start": format!("{hour:02}:00"), "end": format!("{hour:02}:30")}})
}

#[tokio::test]
async fn an_approved_update_waits_for_the_window_and_then_restarts_the_node() {
    let applier = Arc::new(FakeApplier::default());
    let (setup, _releases) = found("1.2.0", &applier).await;
    put_policy(&setup, shut()).await;
    step(&setup.node).await;
    assert_eq!(
        own(&setup).await["state"],
        "available",
        "nobody approved it"
    );
    let path = format!("/updates/{OWN}/approve");
    let other = json!({"version": "1.1.9"});
    let refused = setup.ask(LOCAL, "POST", &path, &[], &other).await;
    refused.is(409, "other_version");
    assert_eq!(refused.body["error"]["details"]["version"], "1.2.0");
    let approved = setup
        .ask(LOCAL, "POST", "/updates/approve", &[], &NONE)
        .await;
    assert_eq!(approved.status, StatusCode::ACCEPTED);
    assert_eq!(approved.body, json!({"approved": [OWN], "refused": []}));
    let row = until(&setup, "ready").await;
    assert_eq!(
        (&row["approved"], &row["waiting"]),
        (&json!(true), &json!("window"))
    );
    assert!(row["release_url"].as_str().unwrap().ends_with("/v1.2.0"));
    assert!(applier.installed.lock().unwrap().is_empty());
    assert!(applier.urls.lock().unwrap()[0].contains("/download/v1.2.0/folo_1.2.0_"));
    // The window opens
    put_policy(&setup, json!({})).await;
    until(&setup, "installing").await;
    let next = tokio::time::timeout(Duration::from_secs(5), setup.node.updates.leaving());
    assert_eq!(next.await.unwrap(), Next::Exit(75));
    assert_eq!(*applier.installed.lock().unwrap(), ["1.2.0"]);
    let lines = setup.node.access.lines.lock().unwrap().clone();
    let line = format!("audit: local approved FOLO 1.2.0 for {OWN}");
    assert!(lines.contains(&line), "{lines:?}");
    let set = "audit: local set the update policy to {\"channel\":\"stable\",\"mode\":\"approve\"";
    assert!(lines.iter().any(|line| line.starts_with(set)), "{lines:?}");
    let skip = format!("/updates/{OWN}/skip");
    let late = setup.ask(LOCAL, "POST", &skip, &[], &NONE).await;
    late.is(409, "installing");
    setup.stop().await;
}

#[tokio::test]
async fn a_failed_update_waits_for_another_approval() {
    let applier = Arc::new(FakeApplier {
        refuses_download: true,
        ..FakeApplier::default()
    });
    let (setup, _releases) = found("1.1.1", &applier).await;
    // Automatic: a patch release needs no approval, but it isn't tried again and again
    put_policy(&setup, json!({"mode": "automatic"})).await;
    let row = until(&setup, "failed").await;
    assert_eq!(row["message"], "its checksum is wrong");
    for _ in 0..5 {
        step(&setup.node).await;
    }
    assert_eq!(applier.urls.lock().unwrap().len(), 1);
    let lines = setup.node.access.lines.lock().unwrap().clone();
    let line = format!("audit: policy approved FOLO 1.1.1 for {OWN}");
    assert!(lines.contains(&line), "{lines:?}");
    let path = format!("/updates/{OWN}/approve");
    let approved = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
    assert_eq!(approved.status, StatusCode::ACCEPTED);
    step(&setup.node).await;
    until(&setup, "failed").await;
    // The second time a person said so, which the applier needs to know
    assert_eq!(*applier.approved.lock().unwrap(), [false, true]);
    setup.stop().await;
}

#[tokio::test]
async fn skipping_takes_an_approval_back_and_stops_the_download() {
    let applier = Arc::new(FakeApplier::default());
    let (setup, _releases) = found("1.2.0", &applier).await;
    put_policy(&setup, shut()).await;
    let path = format!("/updates/{OWN}/approve");
    setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
    until(&setup, "ready").await;
    let skip = format!("/updates/{OWN}/skip");
    let skipped = setup.ask(LOCAL, "POST", &skip, &[], &NONE).await;
    assert_eq!(skipped.status, StatusCode::NO_CONTENT);
    let row = until(&setup, "available").await;
    assert_eq!(
        (&row["approved"], &row["skipped"]),
        (&json!(false), &json!(true))
    );
    setup.stop().await;
}

#[tokio::test]
async fn a_policy_that_only_shows_updates_refuses_approvals() {
    let applier = Arc::new(FakeApplier::default());
    let (setup, _releases) = found("1.1.1", &applier).await;
    put_policy(&setup, json!({"mode": "notify"})).await;
    let shown = setup.ask(LOCAL, "GET", "/updates/policy", &[], &NONE).await;
    assert_eq!(shown.body["mode"], "notify");
    assert_eq!(shown.body["window"]["enabled"], false);
    serde_json::from_value::<UpdatePolicy>(shown.body).expect("an UpdatePolicy");
    for path in [
        "/updates/approve".to_owned(),
        format!("/updates/{OWN}/approve"),
    ] {
        let refused = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
        refused.is(409, "notify_only");
    }
    let bad = json!({"window": {"time_zone": "Mars/Olympus"}});
    let refused = setup.ask(LOCAL, "PUT", "/updates/policy", &[], &bad).await;
    refused.is(400, "bad_body");
    setup.stop().await;
}

// ---------------------------------------------------------------- over the source link

const SOURCE: &str = "fedcba9876543210";

/// A controller with a paired source that has linked at 1.0.0.
async fn with_source(version: &str) -> (Setup, Releases) {
    let applier = Arc::new(FakeApplier::default());
    let (setup, releases) = found(version, &applier).await;
    let sources = json!({"id": SOURCE, "name": "Desk", "role": "owner", "public_key": "k"});
    let added = setup.node.store.update(Doc::Sources, |document| {
        let mut all = list(document, SOURCES).to_vec();
        all.push(sources);
        Ok::<_, folo_store::StoreError>(crate::api::with_list(document, SOURCES, all))
    });
    added.unwrap();
    setup
        .node
        .updates
        .linked(SOURCE, &json!("1.0.0"), &json!(["1.7", "1.6"]));
    (setup, releases)
}

#[tokio::test]
async fn every_paired_source_has_a_row_and_keeps_its_approval_while_it_is_away() {
    let (setup, _releases) = with_source("1.2.0").await;
    {
        let mut state = setup.node.updates.state();
        let remote = state.remotes.get_mut(SOURCE).unwrap();
        remote.available = Some(ReleaseVersion::parse("1.2.0").unwrap());
        remote.install_type = Some(InstallType::Deb);
        remote.installs = false;
    }
    let rows = setup.ask(LOCAL, "GET", "/updates", &[], &NONE).await.body;
    serde_json::from_value::<UpdateStatus>(rows.clone()).expect("an UpdateStatus");
    let row = &rows["nodes"][1];
    assert_eq!(
        (&row["node"], &row["current"]),
        (&json!(SOURCE), &json!("1.0.0"))
    );
    let nodes = json!({"updates": [{"node": SOURCE, "version": "1.2.0"},
        {"node": "gone", "version": "1.2.0"}, {"node": OWN, "version": "1.1.9"}]});
    let answer = setup
        .ask(LOCAL, "POST", "/updates/approve", &[], &nodes)
        .await;
    let refused = json!([{"node": SOURCE, "code": "not_installable"},
        {"node": "gone", "code": "not_found"}, {"node": OWN, "code": "other_version"}]);
    assert_eq!(answer.body, json!({"approved": [], "refused": refused}));
    {
        let mut state = setup.node.updates.state();
        state.remotes.get_mut(SOURCE).unwrap().installs = true;
    }
    let answer = setup
        .ask(LOCAL, "POST", "/updates/approve", &[], &NONE)
        .await;
    assert_eq!(answer.body["approved"], json!([OWN, SOURCE]));
    step(&setup.node).await;
    let rows = setup.ask(LOCAL, "GET", "/updates", &[], &NONE).await.body;
    assert_eq!(rows["nodes"][1]["waiting"], "offline");
    // The approval is on disk, for after the controller's own restart
    let kept = KeptFile::open(setup.node.store.dir()).now();
    assert_eq!(kept.approved.get(SOURCE).map(String::as_str), Some("1.2.0"));
    setup.stop().await;
}

/// A source at 1.1.0 that has found 1.2.0.
async fn source(applier: Arc<FakeApplier>) -> (Setup, Releases) {
    let releases = Releases::new().await;
    releases.publish("1.2.0", "1.7");
    let toml = "role = \"source\"\n";
    let setup = Setup::updating(toml, |dir| releases.service(dir, "1.1.0").applying(applier));
    setup.node.updates.check(Channel::Stable).await;
    (setup, releases)
}

#[tokio::test]
async fn a_source_installs_only_what_it_found_itself_and_was_approved() {
    let applier = Arc::new(FakeApplier::default());
    let (setup, _releases) = source(Arc::clone(&applier)).await;
    let node = &setup.node;
    for (method, params, code) in [
        ("update.approve", json!({"version": "1.3.0"}), -32000),
        ("update.approve", json!({"version": "newest"}), -32602),
        ("update.approve", Value::Null, -32602),
        ("update.check", json!({"channel": "nightly"}), -32602),
        ("update.other", Value::Null, -32601),
    ] {
        let refused = link::answer(node, method, &params).unwrap_err();
        assert_eq!(refused.code, code, "{method} {params}");
    }
    step(node).await;
    assert_eq!(own(&setup).await["state"], "available");
    let mut reported = link::Reported::default();
    let available = json!({"version": "1.2.0", "install_type": "linux-headless",
        "installs": true});
    assert_eq!(
        node.updates.reports(node, &mut reported),
        [("update.available", available)]
    );
    assert!(
        node.updates.reports(node, &mut reported).is_empty(),
        "nothing new"
    );
    let approve = json!({"version": "1.2.0"});
    link::answer(node, "update.approve", &approve).unwrap();
    until(&setup, "installing").await;
    let progress = json!({"version": "1.2.0", "progress": 1.0});
    assert_eq!(
        node.updates.reports(node, &mut reported),
        [("update.progress", progress)]
    );
    let late = link::answer(node, "update.cancel", &Value::Null);
    assert_eq!(late.unwrap_err().code, -32000);
    let next = tokio::time::timeout(Duration::from_secs(5), node.updates.leaving());
    assert_eq!(next.await.unwrap(), Next::Exit(75));
    setup.stop().await;
}

#[tokio::test]
async fn a_source_tells_its_failure_on_every_link_and_before_anything_else() {
    let applier = Arc::new(FakeApplier {
        refuses_download: true,
        ..FakeApplier::default()
    });
    let (setup, _releases) = source(applier).await;
    let node = &setup.node;
    let approve = json!({"version": "1.2.0"});
    link::answer(node, "update.approve", &approve).unwrap();
    until(&setup, "failed").await;
    let at = node.updates.kept.now().failed[OWN].at;
    let result = json!({"version": "1.2.0", "result": "failed",
        "message": "its checksum is wrong", "failed_at": at});
    // The second link stands for one after a restart: only the disk knows it
    for _ in 0..2 {
        let mut reported = link::Reported::default();
        let sent = node.updates.reports(node, &mut reported);
        assert_eq!(sent[0], ("update.result", result.clone()));
        assert_eq!(sent[1].0, "update.available");
        assert_eq!(node.updates.reports(node, &mut reported), [], "nothing new");
    }
    // Ordered again, it is history
    link::answer(node, "update.approve", &approve).unwrap();
    for _ in 0..200 {
        if node.updates.kept.now().failed.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let sent = node.updates.reports(node, &mut link::Reported::default());
    assert!(sent.iter().all(|(method, _)| *method != "update.result"));
    setup.stop().await;
}

#[tokio::test]
async fn a_source_keeps_the_channel_its_owner_tells_it() {
    let (setup, releases) = source(Arc::default()).await;
    releases.publish("1.3.0-beta.1", "1.7");
    let node = &setup.node;
    let beta = json!({"channel": "beta"});
    link::answer(node, "update.check", &beta).unwrap();
    for _ in 0..200 {
        step(node).await;
        if own(&setup).await["available"] == "1.3.0-beta.1" {
            let kept = KeptFile::open(node.store.dir()).now();
            assert_eq!(kept.channel, Channel::Beta);
            return setup.stop().await;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the beta was never found");
}

#[tokio::test]
async fn an_install_the_node_cant_write_to_says_how_a_person_updates_it() {
    const HOW: &str = "FOLO can't update itself here, because it may not write to /opt/folo.";
    let applier = Arc::new(FakeApplier {
        by_hand: Some(HOW.into()),
        ..FakeApplier::default()
    });
    let (setup, _releases) = found("1.1.1", &applier).await;
    put_policy(&setup, json!({"mode": "automatic"})).await;
    step(&setup.node).await;
    let row = own(&setup).await;
    assert_eq!(
        (&row["available"], &row["state"]),
        (&json!("1.1.1"), &json!("available"))
    );
    assert_eq!(
        (&row["installs"], &row["message"]),
        (&json!(false), &json!(HOW))
    );
    let path = format!("/updates/{OWN}/approve");
    let refused = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
    refused.is(409, "not_installable");
    assert!(
        applier.urls.lock().unwrap().is_empty(),
        "nothing is downloaded"
    );
    setup.stop().await;
    // A source tells its controller the same, and refuses what it can't do
    let (setup, _releases) = source(applier).await;
    let sent = setup
        .node
        .updates
        .reports(&setup.node, &mut link::Reported::default());
    let (_, available) = &sent[0];
    assert_eq!(
        (&available["installs"], &available["message"]),
        (&json!(false), &json!(HOW))
    );
    let approve = json!({"version": "1.2.0"});
    let refused = link::answer(&setup.node, "update.approve", &approve);
    assert_eq!(refused.unwrap_err().message, HOW);
    setup.stop().await;
}

#[tokio::test]
async fn a_new_version_proves_itself_or_the_admin_hears_of_it() {
    let releases = Releases::new().await;
    // Without an engine of its own it is well as soon as it serves
    for (toml, message, result) in [
        ("[local_source]\nenabled = false\n", "", "installed"),
        ("", "it can't go back", "failed"),
    ] {
        let applier: Arc<dyn Applier> = Arc::new(FakeApplier {
            trial: Some(std::time::Instant::now()),
            ..FakeApplier::default()
        });
        let setup = Setup::updating(toml, |dir| releases.service(dir, "1.1.0").applying(applier));
        Updates::after_start(&setup.node).await;
        let settled = || {
            setup
                .node
                .updates
                .order(&setup.node, &Kept::default())
                .settled
        };
        assert!(!settled(), "on trial");
        step(&setup.node).await;
        assert_eq!(settled(), result == "installed");
        let shown = own(&setup).await["message"].clone();
        assert!(shown.as_str().unwrap().starts_with(message), "{shown}");
        assert_eq!(shown == "", message.is_empty());
        let ended = setup.node.updates.state().result.clone().unwrap();
        assert_eq!(ended["result"], result, "{toml}");
        assert_eq!(ended["version"], "1.1.0");
        setup.stop().await;
    }
}

#[tokio::test]
async fn a_source_whose_link_ends_waits_for_its_owners_word_again() {
    let applier = Arc::new(FakeApplier {
        never_done: true,
        ..FakeApplier::default()
    });
    let (setup, _releases) = source(Arc::clone(&applier)).await;
    let node = &setup.node;
    let link = link::Owned(&node.updates);
    let approve = json!({"version": "1.2.0"});
    link::answer(node, "update.approve", &approve).unwrap();
    until(&setup, "downloading").await;
    // The admin may skip it while the link is down
    drop(link);
    let row = until(&setup, "available").await;
    assert_eq!(row["approved"], false);
    for _ in 0..5 {
        step(node).await;
    }
    assert_eq!(own(&setup).await["state"], "available");
    assert!(applier.installed.lock().unwrap().is_empty());
    assert!(node.updates.state().job.is_none());
    setup.stop().await;
}

#[tokio::test]
async fn a_controller_that_becomes_a_source_leaves_its_policy_behind() {
    let releases = Releases::new().await;
    releases.publish("1.1.1", "1.7");
    let applier = Arc::new(FakeApplier::default());
    let installs: Arc<dyn Applier> = applier.clone();
    let setup = Setup::updating("role = \"source\"\n", |dir| {
        let mut before = shut();
        before["mode"] = json!("automatic");
        let kept = json!({"policy": before, "approved": {OWN: "1.1.1"}});
        std::fs::write(dir.join("updates.json"), kept.to_string()).unwrap();
        releases.service(dir, "1.1.0").applying(installs)
    });
    let node = &setup.node;
    assert_eq!(node.updates.kept.now().approved.len(), 1);
    node.updates.check(Channel::Stable).await;
    step(node).await;
    let row = own(&setup).await;
    assert_eq!(
        (&row["state"], &row["approved"]),
        (&json!("available"), &json!(false))
    );
    Updates::forget_policy(node).await;
    assert_eq!(KeptFile::open(node.store.dir()).now(), Kept::default());
    assert!(applier.urls.lock().unwrap().is_empty());
    setup.stop().await;
}

#[tokio::test]
async fn an_old_window_doesnt_hold_back_what_the_owner_approved() {
    let (setup, _releases) = source(Arc::default()).await;
    let node = &setup.node;
    let policy = policy::Policy::read(shut()).unwrap();
    node.updates
        .kept
        .change(|kept| kept.policy = policy)
        .unwrap();
    let approve = json!({"version": "1.2.0"});
    link::answer(node, "update.approve", &approve).unwrap();
    until(&setup, "installing").await;
    setup.stop().await;
}

#[tokio::test]
async fn approving_all_leaves_out_what_was_skipped() {
    let applier = Arc::new(FakeApplier::default());
    let (setup, _releases) = found("1.2.0", &applier).await;
    let skip = format!("/updates/{OWN}/skip");
    setup.ask(LOCAL, "POST", &skip, &[], &NONE).await;
    let all = setup
        .ask(LOCAL, "POST", "/updates/approve", &[], &NONE)
        .await;
    assert_eq!(all.body, json!({"approved": [], "refused": []}));
    // Named with its version, it is what a person wants
    let named = json!({"updates": [{"node": OWN, "version": "1.2.0"}]});
    let one = setup
        .ask(LOCAL, "POST", "/updates/approve", &[], &named)
        .await;
    assert_eq!(one.body["approved"], json!([OWN]));
    setup.stop().await;
}

#[tokio::test]
async fn a_controller_refuses_what_would_cut_off_its_sources_and_offers_the_step_between() {
    let (setup, releases) = with_source("1.2.0").await;
    let node = &setup.node;
    releases.publish("1.3.0", "1.9");
    // Found while it had no sources
    node.updates.check(Channel::Stable).await;
    let first = async || {
        let table = setup.ask(LOCAL, "GET", "/updates", &[], &NONE).await;
        table.body["nodes"][0].clone()
    };
    assert_eq!(first().await["available"], "1.3.0");
    let path = format!("/updates/{OWN}/approve");
    let refused = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
    refused.is(409, "cuts_off_sources");
    // With them it finds the step between, and says why
    let kept = node.updates.kept.now();
    node.updates.check(node.updates.basis(node, &kept)).await;
    let row = first().await;
    assert_eq!(row["available"], "1.2.0");
    assert!(
        row["message"]
            .as_str()
            .unwrap()
            .contains("1.3.0 is out too"),
        "{row}"
    );
    let approved = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
    assert_eq!(approved.status, StatusCode::ACCEPTED);
    // An older source holds it back further
    let reach = |node: &Node| node.updates.basis(node, &kept).reach;
    assert_eq!(reach(node), Some((1, 8)));
    node.updates
        .linked(SOURCE, &json!("1.0.0"), &json!(["1.6", "1.5"]));
    assert_eq!(reach(node), Some((1, 7)));
    setup.stop().await;
}

#[tokio::test]
async fn after_a_rollback_the_table_and_a_refused_start_say_what_to_do() {
    let releases = Releases::new().await;
    let applier: Arc<dyn Applier> = Arc::new(FakeApplier {
        start: Some(apply::Started::Failed {
            version: ReleaseVersion::parse("1.2.0").unwrap(),
            rolled_back: true,
            message: "FOLO 1.2.0 didn't work. The settings are kept in X.".into(),
        }),
        ..FakeApplier::default()
    });
    let setup = Setup::updating("", |dir| releases.service(dir, "1.1.0").applying(applier));
    let updates = &setup.node.updates;
    let what = updates.last_failure().unwrap();
    assert!(what.contains("kept in X"));
    Updates::after_start(&setup.node).await;
    let row = own(&setup).await;
    assert_eq!(
        (&row["state"], &row["message"]),
        (&json!("failed"), &json!(what))
    );
    updates.hold("the demo");
    assert_eq!(updates.last_failure(), None);
    setup.stop().await;
}

/// A source's session with an owner that sends `requests`, reads an answer to
/// each, and goes away.
async fn owned_by(node: &Arc<Node>, requests: &[(&str, Value)]) -> Vec<Value> {
    use folo_identity::Identity;
    use folo_pairing::noise::{Initiator, respond};
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::WebSocketStream;
    use tokio_tungstenite::tungstenite::{Message, protocol::Role};

    let owner = Identity::generate().unwrap();
    let start = Initiator::start(node.identity.secret_key(), owner.public_key_bytes());
    let (initiator, first) = start.unwrap();
    let (mut theirs, answer) = respond(owner.secret_key(), &first).unwrap();
    let mut ours = initiator.finish(&answer).unwrap();
    let (near, far) = tokio::io::duplex(64 * 1024);
    let departures = node.joiner.departures();
    assert!(node.joiner.trust(owner.public_key_bytes(), departures));
    let mut near = WebSocketStream::from_raw_socket(near, Role::Client, None).await;
    let mut far = WebSocketStream::from_raw_socket(far, Role::Server, None).await;
    let peer = async {
        for (id, (method, params)) in requests.iter().enumerate() {
            let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            let mut plain = vec![0x01];
            plain.extend_from_slice(request.to_string().as_bytes());
            let sealed = theirs.seal(&plain).unwrap();
            far.send(Message::binary(sealed)).await.unwrap();
        }
        let mut answers = Vec::new();
        while answers.len() < requests.len() {
            let Some(Ok(Message::Binary(bytes))) = far.next().await else {
                panic!("the link ended");
            };
            let plain = theirs.open(&bytes).unwrap();
            let message = plain.get(1..).unwrap_or_default();
            let message: Value = serde_json::from_slice(message).unwrap_or_default();
            if message.get("id").is_some() {
                answers.push(message);
            }
        }
        far.close(None).await.unwrap();
        answers
    };
    let session = crate::source_session::session(node, &mut near, &mut ours);
    let both = async { tokio::join!(session, peer).1 };
    let answers = tokio::time::timeout(Duration::from_secs(20), both);
    answers.await.unwrap()
}

/// An approval that has a failure to forget writes to the disk. What comes
/// after it, a cancel or the end of the link, must still have the last word.
#[tokio::test]
#[allow(clippy::await_holding_lock)] // it plays a slow disk
async fn an_approval_never_outlives_the_cancel_or_the_link_after_it() {
    let (setup, _releases) = source(Arc::default()).await;
    let node = &setup.node;
    let approve = ("update.approve", json!({"version": "1.2.0"}));
    for requests in [
        vec![approve.clone(), ("update.cancel", Value::Null)],
        vec![approve.clone()],
    ] {
        let failure = kept::Failure {
            version: "1.2.0".into(),
            message: "before".into(),
            at: 1,
        };
        let fails = |kept: &mut Kept| kept.failed.insert(OWN.into(), failure);
        node.updates.kept.change(fails).unwrap();
        // The disk takes its time
        let slow = node.updates.kept.hold();
        let answers = owned_by(node, &requests).await;
        assert!(
            answers.iter().all(|a| a["result"] == json!({})),
            "{answers:?}"
        );
        assert_eq!(node.updates.state().ordered, None);
        drop(slow);
        for _ in 0..200 {
            if node.updates.kept.now().failed.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(node.updates.kept.now().failed.is_empty());
        assert_eq!(node.updates.state().ordered, None, "{requests:?}");
    }
    setup.stop().await;
}

/// The Docker image (RB-22): its container manager updates it. The node says so
/// and never offers to do it itself, whatever the policy.
#[tokio::test]
async fn a_container_shows_an_update_and_never_installs_it() {
    let releases = Releases::new().await;
    releases.publish("1.1.1", "1.7");
    let applier = Arc::new(FakeApplier {
        by_hand: Some("docker compose pull".into()),
        ..FakeApplier::default()
    });
    let installs: Arc<dyn Applier> = applier.clone();
    let setup = Setup::updating("[local_source]\nenabled = false\n", |dir| {
        let mut updates = releases.service(dir, "1.1.0").applying(installs);
        updates.own.install_type = Ok(Some(InstallType::Docker));
        updates
    });
    setup.node.updates.check(Channel::Stable).await;
    let row = own(&setup).await;
    assert_eq!(
        (&row["available"], &row["installs"], &row["install_type"]),
        (&json!("1.1.1"), &json!(false), &json!("docker"))
    );
    let message = row["message"].as_str().unwrap();
    assert!(message.contains("docker compose pull"), "{message}");
    let path = format!("/updates/{OWN}/approve");
    let refused = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
    refused.is(409, "not_installable");
    let everything = json!({});
    let all = setup.ask(LOCAL, "POST", "/updates/approve", &[], &everything);
    assert_eq!(all.await.body["approved"], json!([]));
    let mut policy = json!({"mode": "automatic"});
    policy["window"] = json!({"enabled": false});
    let put = setup
        .ask(LOCAL, "PUT", "/updates/policy", &[], &policy)
        .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.body);
    for _ in 0..3 {
        step(&setup.node).await;
    }
    assert_eq!(own(&setup).await["state"], "available");
    assert!(
        applier.urls.lock().unwrap().is_empty(),
        "nothing downloaded"
    );
    assert!(!setup.node.updates.unsettled(), "nor is it on trial");
    setup.stop().await;
}

/// Whoever leaves its owner, or was handed over, isn't updated by it any more:
/// what that one approved stops, and it can't approve it again.
#[tokio::test]
async fn an_approval_doesnt_outlive_its_owner() {
    let applier = Arc::new(FakeApplier {
        never_done: true,
        ..FakeApplier::default()
    });
    let (setup, _releases) = source(applier).await;
    let node = &setup.node;
    let approve = json!({"version": "1.2.0"});
    link::answer(node, "update.approve", &approve).unwrap();
    until(&setup, "downloading").await;
    // As Leave, a release and a handover do, while the link is still up
    node.joiner.trust_nobody();
    node.rest();
    let row = until(&setup, "available").await;
    assert_eq!(row["approved"], false);
    assert!(node.updates.state().job.is_none());
    setup.stop().await;
}

/// The next start in this process would take a trial that goes on for a failed
/// one: the node waits for its end, whether or not its lights are held.
#[tokio::test]
async fn starting_over_waits_for_the_trial_of_a_new_version() {
    let releases = Releases::new().await;
    let applier: Arc<dyn Applier> = Arc::new(FakeApplier {
        trial: Some(std::time::Instant::now() + Duration::from_secs(60)),
        ..FakeApplier::default()
    });
    let setup = Setup::updating("[local_source]\nenabled = false\n", |dir| {
        releases.service(dir, "1.1.0").applying(applier)
    });
    let node = &setup.node;
    // Nobody has answered the photosensitivity warning here: that isn't unwell
    assert!(node.flash_warning.held());
    Updates::after_start(node).await;
    let short = Duration::from_millis(300);
    let waits = tokio::time::timeout(short, node.updates.undisturbed()).await;
    assert!(waits.is_err(), "it waits");
    // A controller doesn't even begin to become a source
    let other = Setup::new("");
    let one_use = json!({});
    let invite = other.ask(LOCAL, "POST", "/sources/invites", &[], &one_use);
    let join = json!({"code": invite.await.body["code"], "become_source": true});
    let refused = setup.ask(LOCAL, "POST", "/system/join", &[], &join).await;
    refused.is(409, "updating");
    other.stop().await;
    step(node).await;
    tokio::time::timeout(short, node.updates.undisturbed())
        .await
        .expect("the new version is well");
    let ended = node.updates.state().result.clone().unwrap();
    assert_eq!(ended["result"], "installed");
    setup.stop().await;
}

/// Every step of an update restarts the controller. A source that is switched
/// off meanwhile still speaks what it spoke, and must not be cut off.
#[tokio::test]
async fn a_source_that_is_off_is_remembered_through_a_restart() {
    let (setup, releases) = with_source("1.2.0").await;
    let node = &setup.node;
    let old = json!(["1.6", "1.5"]);
    node.updates.linked(SOURCE, &json!("1.0.0"), &old);
    step(node).await;
    // The controller starts again, and the source doesn't link
    let dir = node.store.dir().to_owned();
    let restarted = releases.service(&dir, "1.1.0");
    assert!(restarted.state().remotes.is_empty());
    let reach = |updates: &Updates| updates.basis(node, &updates.kept.now()).reach;
    assert_eq!(reach(&restarted), Some((1, 7)));
    // One that never said what it speaks may be an old one too
    let nothing = Dir::new();
    let unknown = releases.service(&nothing.0, "1.1.0");
    assert_eq!(reach(&unknown), Some((1, 7)));
    // It goes with the pairing
    let unpaired = node.store.update(Doc::Sources, |document| {
        Ok::<_, folo_store::StoreError>(crate::api::with_list(document, SOURCES, Vec::new()))
    });
    unpaired.unwrap();
    step(node).await;
    assert!(node.updates.kept.now().speaks.is_empty());
    assert_eq!(reach(&node.updates), None);
    setup.stop().await;
}

#[tokio::test]
async fn approving_a_failed_version_again_remembers_the_failure() {
    let (setup, _releases) = with_source("1.2.0").await;
    let node = &setup.node;
    {
        let mut state = node.updates.state();
        let remote = state.remotes.get_mut(SOURCE).unwrap();
        remote.available = Some(ReleaseVersion::parse("1.2.0").unwrap());
        remote.installs = true;
    }
    let version = ReleaseVersion::parse("1.2.0").unwrap();
    Updates::failed(node, SOURCE, &version, "it broke", Some(5)).await;
    let path = format!("/updates/{SOURCE}/approve");
    // Twice: a second click changes nothing about it
    for _ in 0..2 {
        let answer = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
        assert_eq!(answer.status, StatusCode::ACCEPTED);
        step(node).await;
        assert_eq!(node.updates.kept.now().retried.get(SOURCE), Some(&5));
    }
    // It fails once more: that ends the approval, and what was known before it
    Updates::failed(node, SOURCE, &version, "again", Some(6)).await;
    let kept = node.updates.kept.now();
    assert!(kept.approved.is_empty() && kept.retried.is_empty());
    assert_eq!(kept.failed[SOURCE].at, 6);
    setup.stop().await;
}

/// Sources must not follow a version that failed and still runs, or one of
/// which nobody knows whether it is on trial.
#[tokio::test]
async fn a_start_that_isnt_sound_is_shown_and_holds_the_sources_back() {
    let releases = Releases::new().await;
    let failed = apply::Started::Failed {
        version: ReleaseVersion::parse("1.1.0").unwrap(),
        rolled_back: false,
        message: "it doesn't run properly".into(),
    };
    let unclear = apply::Started::Unclear {
        message: "the record can't be read".into(),
    };
    for (start, message) in [
        (failed, "it doesn't run properly"),
        (unclear, "the record can't be read"),
    ] {
        let applier: Arc<dyn Applier> = Arc::new(FakeApplier {
            start: Some(start),
            ..FakeApplier::default()
        });
        let setup = Setup::updating("", |dir| releases.service(dir, "1.1.0").applying(applier));
        let node = &setup.node;
        // As after any later restart: the failure is known already
        for _ in 0..2 {
            node.updates.state().unwell = None;
            Updates::after_start(node).await;
            step(node).await;
            let shown = own(&setup).await["message"].clone();
            assert!(shown.as_str().unwrap().starts_with(message), "{shown}");
            assert!(!node.updates.order(node, &Kept::default()).settled);
        }
        setup.stop().await;
    }
}

#[tokio::test]
async fn a_source_that_is_behind_is_named_and_one_that_boasts_isnt_believed() {
    let (setup, releases) = with_source("1.2.0").await;
    let node = &setup.node;
    let reach = |node: &Node| node.updates.basis(node, &node.updates.kept.now()).reach;
    for boast in [json!(["1.7", "2.0"]), json!(["1.99", "1.7"])] {
        node.updates.linked(SOURCE, &json!("1.0.0"), &boast);
        assert_eq!(reach(node), Some((1, 8)), "{boast}");
    }
    releases.publish("1.3.0", "1.8");
    node.updates
        .linked(SOURCE, &json!("1.0.0"), &json!(["1.6"]));
    let basis = node.updates.basis(node, &node.updates.kept.now());
    node.updates.check(basis).await;
    let table = setup.ask(LOCAL, "GET", "/updates", &[], &NONE).await;
    let message = table.body["nodes"][0]["message"].as_str().unwrap();
    assert!(message.contains("updated first: Desk."), "{message}");
    setup.stop().await;
}

/// The source never says that it stopped, and the same version is approved again.
#[tokio::test]
async fn an_unanswered_cancel_doesnt_keep_the_next_approval_back() {
    let (setup, _releases) = with_source("1.2.0").await;
    let node = &setup.node;
    let version = ReleaseVersion::parse("1.2.0").unwrap();
    let told = |approved: bool| {
        let row = Row {
            node: SOURCE.into(),
            role: "source",
            remote: true,
            linked: true,
            available: Some(version.clone()),
            installs: true,
            ..Row::default()
        };
        let mut kept = Kept::default();
        if approved {
            kept.approved.insert(SOURCE.into(), "1.2.0".into());
        }
        Updates::tell(node, &[row], &kept, &node.updates.order(node, &kept));
        let state = node.updates.state();
        let remote = &state.remotes[SOURCE];
        (remote.is_told(&version), remote.owes_a_stop())
    };
    assert_eq!(told(true), (true, false));
    assert_eq!(told(false), (false, false));
    let unanswered = || {
        let mut state = node.updates.state();
        state.remotes.get_mut(SOURCE).unwrap().stop_unanswered();
    };
    unanswered();
    assert_eq!(told(true), (true, false), "told again at once");
    told(false);
    unanswered();
    assert_eq!(told(false), (false, false), "the stop is sent again");
    setup.stop().await;
}

/// Brought ahead of a source by hand, a controller still gets the patches of
/// its own source link: they cut off nobody who isn't cut off already.
#[tokio::test]
async fn a_controller_that_is_far_ahead_still_gets_patches() {
    let (setup, releases) = with_source("1.2.0").await;
    let node = &setup.node;
    let old = |kept: &mut Kept| kept.speaks.insert(SOURCE.into(), "1.2".into());
    node.updates.kept.change(old).unwrap();
    node.updates.state().remotes.clear();
    releases.publish("1.3.0", "1.8");
    let basis = node.updates.basis(node, &node.updates.kept.now());
    assert_eq!(basis.reach, Some((1, 7)));
    node.updates.check(basis).await;
    assert_eq!(outcome(&node.updates).0.as_deref(), Some("1.2.0"));
    setup.stop().await;
}

#[tokio::test]
async fn an_admin_can_say_that_a_version_that_counts_as_failed_works() {
    let releases = Releases::new().await;
    let failed = apply::Started::Failed {
        version: ReleaseVersion::parse("1.1.0").unwrap(),
        rolled_back: false,
        message: "it was slow to start".into(),
    };
    let unclear = apply::Started::Unclear {
        message: "the record can't be read".into(),
    };
    let path = format!("/updates/{OWN}/approve");
    let running = json!({"version": "1.1.0"});
    for (start, may) in [(failed, true), (unclear, false)] {
        let applier: Arc<dyn Applier> = Arc::new(FakeApplier {
            start: Some(start),
            ..FakeApplier::default()
        });
        let setup = Setup::updating("", |dir| releases.service(dir, "1.1.0").applying(applier));
        let node = &setup.node;
        let settled = || node.updates.order(node, &Kept::default()).settled;
        Updates::after_start(node).await;
        // It has to be named: a click on "approve" alone says nothing about it
        let unnamed = setup.ask(LOCAL, "POST", &path, &[], &NONE).await;
        unnamed.is(409, "up_to_date");
        let named = setup.ask(LOCAL, "POST", &path, &[], &running).await;
        if may {
            assert_eq!(named.status, StatusCode::ACCEPTED);
            assert_eq!(own(&setup).await["message"], "");
            // Also after the next start, which still finds the old record
            Updates::after_start(node).await;
        } else {
            // Its launcher may be about to go back: no word of a person helps
            named.is(409, "up_to_date");
        }
        assert_eq!(settled(), may);
        setup.stop().await;
    }
}
