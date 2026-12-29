//! Pairing a Hue bridge through the node (RB-13 step 3), against the Hue provider's fake bridge:
//! the keys end in `secrets.json` and in no answer or log.

#[path = "../../folo-provider-hue/tests/support/mod.rs"]
#[allow(clippy::pedantic)]
mod support;

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use folo_node::cli::{LocationArgs, RunArgs};
use folo_node::providers::{SecretsFile, SecretsPins};
use folo_provider::Registry;
use folo_provider_hue::HueKind;
use serde_json::{Value, json};
use support::fake_bridge::{BRIDGE_ID, CLIENT_KEY, Certificate, FakeBridge, USERNAME};
use tokio::sync::oneshot;

/// The node's logger is global to the process, so nodes in this process run one at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Node {
    home: PathBuf,
    port: u16,
    stop: Option<oneshot::Sender<()>>,
    done: Option<tokio::task::JoinHandle<u8>>,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Node {
    /// A node with the fake bridge as instance `hue1`, not paired, whose pairing waits for
    /// `window`.
    async fn start(bridge: &FakeBridge, window: Duration) -> Self {
        let home = std::env::temp_dir().join(format!("folo-pair-test-{}", folo_store::new_id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("node.toml"), "log_level = \"debug\"\n").unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut options = support::options(bridge);
        options.pairing_window = window;
        options.pairing_poll = Duration::from_millis(100);
        // Confirmed certificates are kept as a node keeps them
        let secrets = SecretsFile::in_dir(&home, "abcd1234");
        options.pins = Arc::new(SecretsPins::new(secrets));
        let mut registry = Registry::new();
        registry.register(Arc::new(HueKind::new(options)));
        let args = RunArgs {
            port: Some(port.to_string()),
            local_source: Some("off".to_owned()),
            ..RunArgs::default()
        };
        let location = LocationArgs {
            home: Some(home.clone()),
            service: false,
        };
        let (stop, stopped) = oneshot::channel::<()>();
        let done = tokio::spawn(async move {
            folo_node::node::run_with_providers(&location, &args, None, registry, async {
                let _ = stopped.await;
            })
            .await
        });
        let node = Self {
            home,
            port,
            stop: Some(stop),
            done: Some(done),
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < deadline, "timed out waiting for the node");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let provider = json!({
            "id": "hue1", "kind": "hue", "name": "Bridge",
            "settings": {
                "kind": "hue", "bridge_id": BRIDGE_ID,
                "address": format!("127.0.0.1:{}", bridge.endpoint.https_port),
            },
        });
        let made = node
            .call("POST", "/api/v1/providers", Some(&provider))
            .await;
        assert_eq!(made.0, 201, "{}", made.1);
        node
    }

    async fn stop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        let done = tokio::time::timeout(Duration::from_secs(30), self.done.take().unwrap());
        assert_eq!(done.await.expect("the node stops").unwrap(), 0);
    }

    async fn call(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let port = self.port;
        let body = body.map(Value::to_string).unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
            let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
            no_keys(body, "an answer");
            (status, serde_json::from_str(body).unwrap_or(Value::Null))
        })
        .await
        .unwrap()
    }

    async fn pair(&self, body: Option<&Value>) -> (u16, Value) {
        self.call("POST", "/api/v1/providers/hue1/hue/pair", body)
            .await
    }

    /// Follows the pairing to its result.
    async fn paired_result(&self, body: Option<&Value>) -> Value {
        let (status, mut answer) = self.pair(body).await;
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            assert_eq!(status, 200, "{answer}");
            if answer["state"] != "waiting" {
                return answer;
            }
            assert!(Instant::now() < deadline, "timed out pairing: {answer}");
            tokio::time::sleep(Duration::from_millis(50)).await;
            answer = self.pair(None).await.1;
        }
    }

    fn secrets(&self) -> Value {
        folo_store::read_secrets(&self.home).unwrap()
    }

    fn logs(&self) -> String {
        std::fs::read_dir(self.home.join("logs"))
            .unwrap()
            .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap_or_default())
            .collect()
    }
}

fn no_keys(text: &str, what: &str) {
    let text = text.to_ascii_lowercase();
    assert!(!text.contains(USERNAME), "{what} holds the application key");
    assert!(!text.contains(CLIENT_KEY), "{what} holds the client key");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pressed_button_pairs_and_the_instance_uses_the_keys() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    bridge.state().presses_after = 5;
    let mut node = Node::start(&bridge, Duration::from_secs(30)).await;
    let (status, first) = node.pair(None).await;
    assert_eq!((status, &first["state"]), (200, &json!("waiting")));
    assert!(
        first["message"].as_str().unwrap().contains("link button"),
        "{first}"
    );
    assert!((25..=30).contains(&first["seconds_left"].as_u64().unwrap()));
    assert_eq!(first["certificate_sha256"], Value::Null);
    let result = node.paired_result(None).await;
    assert_eq!(result, json!({"state": "paired", "message": "Paired"}));

    let stored = node.secrets();
    assert_eq!(stored["providers"]["hue1"]["app_key"], USERNAME);
    let client_key = stored["providers"]["hue1"]["client_key"].as_str().unwrap();
    assert!(client_key.eq_ignore_ascii_case(CLIENT_KEY));
    // The instance was made again with them
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, lights) = node
            .call("GET", "/api/v1/providers/hue1/admin/lights", None)
            .await;
        if status == 200 {
            break;
        }
        assert!(Instant::now() < deadline, "not connected: {lights}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    no_keys(&node.logs(), "the log");
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_button_nobody_presses_times_out_and_keeps_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    bridge.state().presses_after = 1000;
    let mut node = Node::start(&bridge, Duration::from_millis(500)).await;
    let result = node.paired_result(None).await;
    assert_eq!(result["state"], "timeout");
    assert_eq!(result["seconds_left"], Value::Null);
    assert_eq!(node.secrets()["providers"]["hue1"], Value::Null);
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_signify_did_not_sign_is_confirmed_before_pairing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::with_certificate(Certificate::SelfSigned).await;
    let mut node = Node::start(&bridge, Duration::from_secs(30)).await;
    let refused = node.paired_result(None).await;
    assert_eq!(refused["state"], "failed");
    let fingerprint = refused["certificate_sha256"].as_str().unwrap();
    assert_eq!(refused["certificate_changed"], false);
    assert_eq!(fingerprint.len(), 64, "{refused}");
    // Clients made before the field read the message
    let message = refused["message"].as_str().unwrap();
    assert!(message.ends_with(fingerprint), "{message}");
    // Nothing was sent to it
    assert!(!bridge.requests().iter().any(|r| r.starts_with("POST")));

    let other = json!({"certificate_sha256": "00".repeat(32)});
    let again = node.paired_result(Some(&other)).await;
    assert_eq!(again["state"], "failed");
    assert_eq!(again["certificate_sha256"], fingerprint);

    let confirmed = json!({"certificate_sha256": fingerprint});
    assert_eq!(
        node.paired_result(Some(&confirmed)).await["state"],
        "paired"
    );
    let stored = node.secrets();
    assert_eq!(stored["pinned_certificates"][BRIDGE_ID], fingerprint);
    assert_eq!(stored["providers"]["hue1"]["app_key"], USERNAME);
    no_keys(&node.logs(), "the log");
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_hue_instance_pairs_and_the_body_is_checked() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(1)).await;
    let (status, answer) = node
        .call("POST", "/api/v1/providers/nope/hue/pair", None)
        .await;
    assert_eq!(
        (status, &answer["error"]["code"]),
        (404, &json!("not_found"))
    );
    // A fingerprint with or without colons, and nothing else
    let colons = json!({"certificate_sha256": vec!["Ab"; 32].join(":")});
    assert_eq!(node.pair(Some(&colons)).await.0, 200);
    let short = "0".repeat(63);
    for bad in [short.as_str(), "", "confirmed", &format!("{short}g")] {
        let asked = json!({"certificate_sha256": bad});
        assert_eq!(node.pair(Some(&asked)).await.0, 400, "{bad}");
    }
    let (status, answer) = node.pair(Some(&json!({"app_key": "x"}))).await;
    assert_eq!(
        (status, &answer["error"]["code"]),
        (400, &json!("bad_body"))
    );
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_bridge_with_another_certificate_is_a_change_and_not_accepted() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(3)).await;
    assert_eq!(node.paired_result(None).await["state"], "paired");
    let secrets = node.secrets();

    // Another device answers for it, with its id and a certificate nobody signed
    let other = FakeBridge::with_certificate(Certificate::SelfSigned).await;
    let path = "/api/v1/providers/hue1";
    let mut instance = node.call("GET", path, None).await.1;
    instance["settings"]["address"] = json!(address_of(&other));
    assert_eq!(node.call("PUT", path, Some(&instance)).await.0, 200);
    // The last result is kept for 10 s
    tokio::time::sleep(Duration::from_secs(11)).await;
    let refused = node.paired_result(None).await;
    assert_eq!(refused["state"], "failed");
    assert_eq!(refused["certificate_changed"], true);
    assert_eq!(node.secrets(), secrets);
    assert!(!other.requests().iter().any(|r| r.starts_with("POST")));

    // Accepted, but nobody presses the button: all stays as it was, and the instance, which
    // tries to connect all the while, tells the new device nothing
    other.state().presses_after = 1000;
    let accepted = json!({"certificate_sha256": refused["certificate_sha256"]});
    assert_eq!(
        node.paired_result(Some(&accepted)).await["state"],
        "timeout"
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(node.secrets(), secrets);
    let told: BTreeSet<String> = other.requests().into_iter().collect();
    assert_eq!(
        told,
        ["GET /api/config", "POST /api"].map(str::to_owned).into()
    );

    // Pressed: the pin and the keys are replaced together
    other.state().presses_after = 0;
    assert_eq!(node.paired_result(Some(&accepted)).await["state"], "paired");
    let stored = node.secrets();
    let certificate = &refused["certificate_sha256"];
    assert_eq!(stored["pinned_certificates"][BRIDGE_ID], *certificate);
    assert_eq!(
        stored["providers"]["hue1"]["certificate_sha256"],
        *certificate
    );
    node.stop().await;
}

fn second(bridge: &FakeBridge) -> Value {
    json!({
        "id": "hue2", "kind": "hue", "name": "Again",
        "settings": {"kind": "hue", "bridge_id": BRIDGE_ID.to_uppercase(), "address": address_of(bridge)},
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_certificate_takes_the_old_keys_from_every_instance_of_the_bridge() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(30)).await;
    let made = node
        .call("POST", "/api/v1/providers", Some(&second(&bridge)))
        .await;
    assert_eq!(made.0, 201, "{}", made.1);
    // Only the second one is paired, with the bridge Signify signed
    let path = "/api/v1/providers/hue2/hue/pair";
    let deadline = Instant::now() + Duration::from_secs(60);
    while node.call("POST", path, None).await.1["state"] != "paired" {
        assert!(Instant::now() < deadline, "timed out pairing");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(node.secrets()["providers"]["hue2"]["app_key"], USERNAME);

    let other = FakeBridge::with_certificate(Certificate::SelfSigned).await;
    let at = json!({"address": address_of(&other)});
    let refused = node.paired_result(Some(&at)).await;
    // The first instance was never paired, but its bridge was
    assert_eq!(refused["certificate_changed"], true, "{refused}");
    let mut accepted = at.clone();
    accepted["certificate_sha256"] = refused["certificate_sha256"].clone();
    assert_eq!(node.paired_result(Some(&accepted)).await["state"], "paired");
    let stored = node.secrets();
    assert_eq!(stored["providers"]["hue1"]["app_key"], USERNAME);
    assert_eq!(stored["providers"]["hue2"], Value::Null);
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_instance_moves_to_an_address_only_once_it_is_paired_there() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(2)).await;
    assert_eq!(node.paired_result(None).await["state"], "paired");
    let path = "/api/v1/providers/hue1";
    let before = node.call("GET", path, None).await.1;

    let other = FakeBridge::with_certificate(Certificate::SelfSigned).await;
    other.state().presses_after = 1000;
    let mut at = json!({"address": address_of(&other)});
    // Another address isn't answered with the last result
    let refused = node.paired_result(Some(&at)).await;
    assert_eq!(refused["state"], "failed", "{refused}");
    assert_eq!(node.call("GET", path, None).await.1, before);
    at["certificate_sha256"] = refused["certificate_sha256"].clone();
    assert_eq!(node.paired_result(Some(&at)).await["state"], "timeout");
    assert_eq!(node.call("GET", path, None).await.1, before);

    other.state().presses_after = 0;
    assert_eq!(node.paired_result(Some(&at)).await["state"], "paired");
    let after = node.call("GET", path, None).await.1;
    assert_eq!(after["settings"]["address"], address_of(&other));
    // What is at an address without its bridge isn't told, here or by a probe
    let stranger = FakeBridge::start().await;
    stranger.state().claims = Some(json!({"name": "NAS", "bridgeid": "s3cret"}));
    let mut told = Vec::new();
    for address in ["127.0.0.1:1".to_owned(), address_of(&stranger)] {
        let failed = node.paired_result(Some(&json!({"address": address}))).await;
        assert_eq!(failed["state"], "failed");
        told.push(failed["message"].as_str().unwrap().to_owned());
        let probed = node
            .call("POST", PROBE, Some(&json!({"address": address})))
            .await;
        told.push(probed.1["error"]["message"].as_str().unwrap().to_owned());
    }
    assert!(told.iter().all(|message| *message == told[0]), "{told:?}");

    for bad in [
        json!({"address": null}),
        json!({"address": "host/path"}),
        json!({"address": ""}),
        json!({"address": 1}),
    ] {
        assert_eq!(node.pair(Some(&bad)).await.0, 400, "{bad}");
    }
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_instance_given_another_bridge_loses_its_keys() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(30)).await;
    assert_eq!(node.paired_result(None).await["state"], "paired");
    let keys = node.secrets()["providers"]["hue1"].clone();
    assert_eq!(keys["bridge_id"], BRIDGE_ID);

    let path = "/api/v1/providers/hue1";
    let mut instance = node.call("GET", path, None).await.1;
    // The same bridge, and a write that is refused, change nothing
    instance["name"] = json!("Renamed");
    instance["settings"]["bridge_id"] = json!(BRIDGE_ID.to_uppercase());
    assert_eq!(node.call("PUT", path, Some(&instance)).await.0, 200);
    assert_eq!(node.call("PUT", path, Some(&json!([]))).await.0, 422);
    assert_eq!(node.secrets()["providers"]["hue1"], keys);

    instance["settings"]["bridge_id"] = json!("001788fffe000009");
    assert_eq!(node.call("PUT", path, Some(&instance)).await.0, 200);
    assert_eq!(node.secrets()["providers"]["hue1"], Value::Null);
    node.stop().await;
}

const PROBE: &str = "/api/v1/providers/hue/probe";

fn address_of(bridge: &FakeBridge) -> String {
    format!("127.0.0.1:{}", bridge.endpoint.https_port)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_typed_address_is_asked_which_bridge_it_is_and_nothing_is_kept() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::with_certificate(Certificate::SelfSigned).await;
    let mut node = Node::start(&bridge, Duration::from_secs(1)).await;
    let (providers, secrets) = (
        node.call("GET", "/api/v1/providers", None).await.1,
        node.secrets(),
    );
    let address = address_of(&bridge);
    let (status, found) = node
        .call("POST", PROBE, Some(&json!({"address": address})))
        .await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(
        found,
        json!({
            "bridge_id": BRIDGE_ID.to_lowercase(), "name": "Hue Bridge", "model": "BSB002",
            "address": address, "signed": false,
        })
    );
    assert_eq!(
        node.call("GET", "/api/v1/providers", None).await.1,
        providers
    );
    assert_eq!(node.secrets(), secrets);
    // Having been asked about earns the bridge nothing: its certificate is still to be confirmed
    let refused = node.paired_result(None).await;
    assert_eq!(refused["state"], "failed");
    assert!(refused["certificate_sha256"].is_string(), "{refused}");
    assert!(!bridge.requests().iter().any(|r| r.starts_with("POST")));
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_probe_takes_an_address_and_nothing_else() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(1)).await;
    let host = address_of(&bridge);
    for bad in [
        json!({}),
        json!([host]),
        json!({"address": ""}),
        json!({"address": 1}),
        json!({"address": host, "path": "/x"}),
        json!({"address": format!("{host}/clip/v2")}),
        json!({"address": format!("{host}\\clip")}),
        json!({"address": format!("user@{host}")}),
        json!({"address": format!("https://{host}")}),
        json!({"address": "bridge.test:65536"}),
        json!({"address": "\u{1}>\u{f5}"}),
        json!({"address": "a".repeat(256)}),
    ] {
        let (status, answer) = node.call("POST", PROBE, Some(&bad)).await;
        assert_eq!(
            (status, &answer["error"]["code"]),
            (400, &json!("bad_body")),
            "{bad}"
        );
    }
    assert_eq!(bridge.requests(), Vec::<String>::new());
    // Nothing listens on port 1
    let nobody = json!({"address": "127.0.0.1:1"});
    let (status, answer) = node.call("POST", PROBE, Some(&nobody)).await;
    assert_eq!(
        (status, &answer["error"]["code"]),
        (502, &json!("provider_error"))
    );
    let message = answer["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("no Hue bridge that FOLO can use answered"),
        "{message}"
    );
    node.stop().await;
}

fn pair_posts(bridge: &FakeBridge) -> usize {
    bridge
        .requests()
        .iter()
        .filter(|r| *r == "POST /api")
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_huge_retry_after_doesnt_hold_the_pairing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(30)).await;
    {
        let mut state = bridge.state();
        state.rate_limited = 1;
        state.retry_after = 1_000_000;
    }
    assert_eq!(node.paired_result(None).await["state"], "paired");
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_follower_gets_the_result_of_one_pairing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(30)).await;
    assert_eq!(node.paired_result(None).await["state"], "paired");
    let asked = pair_posts(&bridge);
    assert_eq!(node.paired_result(None).await["state"], "paired");
    assert_eq!(pair_posts(&bridge), asked);
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_instance_ends_its_pairing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    bridge.state().presses_after = 1000;
    let mut node = Node::start(&bridge, Duration::from_secs(30)).await;
    assert_eq!(node.pair(None).await.1["state"], "waiting");
    let (status, _) = node.call("DELETE", "/api/v1/providers/hue1", None).await;
    assert_eq!(status, 204);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let asked = pair_posts(&bridge);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(pair_posts(&bridge), asked);
    assert_eq!(node.secrets()["providers"]["hue1"], Value::Null);
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_from_the_bridge_is_not_followed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge, Duration::from_secs(5)).await;
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let port = elsewhere.local_addr().unwrap().port();
    bridge.state().redirect_to = Some(format!("http://127.0.0.1:{port}/"));
    assert_eq!(node.paired_result(None).await["state"], "failed");
    assert!(elsewhere.accept().is_err(), "the redirect was followed");
    node.stop().await;
}
