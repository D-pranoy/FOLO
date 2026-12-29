//! Two sources and a controller on loopback (RB-16 steps 5 and 10, ADR-0043):
//! the sources' engines render what the controller tells them, their frames
//! drive its zone, and one takes over from the other.
//!
//! The nodes run in this process. Their engines are this test binary run again,
//! as in `api.rs`: `engine_ten` fills its surfaces with 10, `engine_two_hundred`
//! with 200.

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folo_node::cli::{LocationArgs, RunArgs};
use folo_node::client;
use folo_protocol::generated::ProviderInstanceKind;
use folo_provider::Registry;
use folo_provider::testing::{Event, RecordingKind, RecordingProvider};
use folo_supervisor::EngineCommand;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

/// An album cover that takes several Noise messages.
const ART_BYTES: usize = 150_000;
const WAIT: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------- the engines

fn rpc(value: &Value) -> Message {
    let mut bytes = vec![0x01];
    bytes.extend_from_slice(value.to_string().as_bytes());
    Message::Binary(bytes.into())
}

fn frame(surface: &Value, sequence: u32, value: u8) -> Message {
    let of = |key: &str| u16::try_from(surface[key].as_u64().unwrap()).unwrap();
    let (width, height) = (of("width"), of("height"));
    let mut bytes = vec![0x02];
    bytes.extend_from_slice(b"FOLS");
    bytes.extend_from_slice(&[1, 1, 2, 0]);
    for field in [of("index"), width, height, 0] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&sequence.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    let cells = usize::from(width) * usize::from(height);
    bytes.extend(std::iter::repeat_n(value, cells * 3));
    Message::Binary(bytes.into())
}

async fn engine(url: &str, token: &str, value: u8) {
    let mut request = url.into_client_request().unwrap();
    let subprotocol = "folo.source-link.v1".parse().unwrap();
    let headers = request.headers_mut();
    headers.insert("Sec-WebSocket-Protocol", subprotocol);
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let hello = json!({
        "version": ["1.3"],
        "node": {"id": "folo-source", "name": "fake", "version": "0", "platform": "test"},
        "purpose": {"kind": "local", "token": token},
    });
    let hello = Message::Text(hello.to_string().into());
    socket.send(hello).await.unwrap();
    socket.next().await.unwrap().unwrap();
    let mut config = json!({});
    let mut tick = tokio::time::interval(Duration::from_millis(30));
    let mut sequence = 0;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                sequence += 1;
                let notify = |method: &str, params: Value| {
                    rpc(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
                };
                let status = json!({"state": "running", "workers": {}, "inputs": {}, "errors": []});
                let media = json!({"state": "playing", "app": "", "title": format!("Song {value}"),
                    "artist": "", "album": "", "art": 1, "colors": []});
                let mut out = vec![
                    notify("status", status),
                    notify("media", media),
                    notify("activity", json!({"active": true, "quiet_s": 0})),
                ];
                for surface in config["publish"]["surfaces"].as_array().into_iter().flatten() {
                    out.push(frame(surface, sequence, value));
                }
                for message in out {
                    if socket.send(message).await.is_err() {
                        return;
                    }
                }
            }
            message = socket.next() => {
                let Some(Ok(Message::Binary(bytes))) = message else { return };
                let mut request: Value = serde_json::from_slice(&bytes[1..]).unwrap();
                let method = request["method"].as_str().unwrap().to_owned();
                let result = match method.as_str() {
                    "config.apply" => {
                        config = request["params"].take();
                        json!({})
                    }
                    // How large the configuration was that arrived here
                    "inputs.list" => json!({
                        "default_output": config.to_string().len().to_string(), "outputs": [],
                        "inputs": [], "apps": [], "screens": [], "media": true,
                    }),
                    "media.art" => json!({
                        "content_type": "image/png", "data": STANDARD.encode(vec![value; ART_BYTES]),
                    }),
                    _ => json!({}),
                };
                let answer = json!({"jsonrpc": "2.0", "id": request["id"], "result": result});
                if socket.send(rpc(&answer)).await.is_err() || method == "restart" {
                    return;
                }
            }
        }
    }
}

/// Acts as an engine when the node's link variables are set.
fn engine_test(value: u8) {
    let variable = |name| std::env::var(name).ok();
    let (Some(url), Some(token)) = (variable("FOLO_SOURCE_LINK"), variable("FOLO_SOURCE_TOKEN"))
    else {
        return; // an ordinary test run
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(engine(&url, &token, value));
    std::process::exit(0);
}

#[test]
fn engine_ten() {
    engine_test(10);
}

#[test]
fn engine_two_hundred() {
    engine_test(200);
}

// ---------------------------------------------------------------- the nodes

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("folo-multi-{}", folo_store::new_id()));
        std::fs::create_dir_all(&path).unwrap();
        support::answer_the_warning(&path);
        Self(path)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Node {
    port: u16,
    stop: oneshot::Sender<()>,
    done: tokio::task::JoinHandle<u8>,
}

impl Node {
    /// A controller without an engine, or a source with the engine `engine`.
    async fn start(home: &Home, engine: Option<&str>, registry: Registry) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        Self::start_at(port, home, engine, registry).await
    }

    async fn start_at(port: u16, home: &Home, engine: Option<&str>, registry: Registry) -> Self {
        let role = if engine.is_some() {
            "source"
        } else {
            "controller"
        };
        let args = RunArgs {
            port: Some(port.to_string()),
            role: Some(role.to_owned()),
            local_source: Some("off".to_owned()),
            // Nothing here searches the LAN
            discovery: Some("off".to_owned()),
            ..RunArgs::default()
        };
        let location = LocationArgs {
            home: Some(home.0.clone()),
            service: false,
        };
        let test = engine.unwrap_or("none");
        let command = EngineCommand {
            program: std::env::current_exe().unwrap(),
            args: [test, "--exact", "--nocapture", "--test-threads=1"]
                .map(Into::into)
                .to_vec(),
        };
        let (stop, stopped) = oneshot::channel::<()>();
        let done = tokio::spawn(async move {
            folo_node::node::run_with_providers(&location, &args, Some(command), registry, async {
                let _ = stopped.await;
            })
            .await
        });
        let node = Self { port, stop, done };
        let deadline = Instant::now() + WAIT;
        while node.try_call("GET", "/health", None).await.is_err() {
            assert!(Instant::now() < deadline, "the node doesn't start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        node
    }

    async fn try_call(
        &self,
        method: &'static str,
        path: &str,
        body: Option<Value>,
    ) -> std::io::Result<(u16, String)> {
        let (port, path) = (self.port, format!("/api/v1{path}"));
        tokio::task::spawn_blocking(move || {
            let body = body.map(|body| body.to_string());
            client::request(port, method, &path, body.as_deref())
        })
        .await
        .unwrap()
    }

    async fn call(&self, method: &'static str, path: &str, body: Option<Value>) -> (u16, Value) {
        let started = Instant::now();
        let answer = self.try_call(method, path, body).await;
        let (status, text) =
            answer.unwrap_or_else(|e| panic!("{method} {path} after {:?}: {e}", started.elapsed()));
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Joins `controller`; returns this source's id.
    async fn join(&self, controller: &Self) -> String {
        let (_, invite) = controller
            .call("POST", "/sources/invites", Some(json!({})))
            .await;
        let code = json!({"code": invite["code"]});
        let (status, joined) = self.call("POST", "/system/join", Some(code)).await;
        assert_eq!((status, &joined["state"]), (200, &json!("connected")));
        let (_, status) = self.call("GET", "/system/status", None).await;
        status["id"].as_str().unwrap().to_owned()
    }

    async fn stop(self) {
        let _ = self.stop.send(());
        let stopped = tokio::time::timeout(Duration::from_secs(30), self.done).await;
        assert_eq!(stopped.expect("the node stops").unwrap(), 0);
    }
}

/// Waits until the lamp's last colours are all `value`.
async fn lamp_shows(provider: &RecordingProvider, value: u8) {
    let shown = || {
        let events = provider.events();
        events.iter().rev().find_map(|event| {
            let Event::Send { frame, .. } = event else {
                return None;
            };
            let lamp = frame.targets.iter().find(|t| t.target == "lamp")?;
            Some(lamp.colors.to_bytes())
        })
    };
    let deadline = Instant::now() + WAIT;
    while !shown().is_some_and(|bytes| bytes.iter().all(|b| *b == value)) {
        assert!(Instant::now() < deadline, "no {value}: {:?}", shown());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A scene whose `config.apply` is longer than a Noise message.
fn large_show(zone: &Value) -> Value {
    let layers = |role: &str| -> Vec<Value> {
        let id = |i| json!({"id": format!("{role}-{i}"), "name": "x".repeat(60)});
        (0..64).map(id).collect()
    };
    let roles = ["strip.main", "strip.a", "strip.b", "strip.c"];
    let roles: serde_json::Map<String, Value> = roles
        .iter()
        .map(|role| ((*role).to_owned(), json!(layers(role))))
        .collect();
    json!({
        "active": {zone.as_str().unwrap(): "s1"},
        "scenes": [{"id": "s1", "name": "Large", "layers_by_role": roles}],
    })
}

/// A zone with one lamp, whose strip the sources `ids` render with a large scene.
async fn one_zone(controller: &Node, ids: &[String]) {
    let provider = json!({"id": "rec", "name": "Recorder", "kind": "hyperion", "settings": {"kind": "hyperion"}});
    assert_eq!(
        controller
            .call("POST", "/providers", Some(provider))
            .await
            .0,
        201
    );
    let zone = json!({
        "name": "Desk", "reactive": "on",
        "surfaces": [{"id": "main", "kind": "strip", "resolution": {"width": 10, "height": 1},
            "role": "strip.main", "sources": ids}],
        "targets": [{"id": "lamp", "kind": "line", "geometry": {"kind": "line", "count": 10},
            "provider": {"instance": "rec", "address": {"start": 0, "count": 10}}}],
        "mappings": [{"id": "m", "surface": "main", "target": "lamp", "method": "manual",
            "ranges": [{"cells": {"start": 0, "count": 10}, "elements": {"start": 0, "count": 10}}]}],
    });
    let (status, zone) = controller.call("POST", "/zones", Some(zone)).await;
    assert_eq!(status, 201, "{zone}");
    let show = large_show(&zone["id"]);
    assert_eq!(controller.call("PUT", "/show", Some(show)).await.0, 200);
    for id in ids {
        let path = format!("/sources/{id}");
        let assigned = json!({"surfaces": ["main"]});
        assert_eq!(controller.call("PUT", &path, Some(assigned)).await.0, 200);
    }
}

fn recorder() -> Registry {
    let mut registry = Registry::new();
    registry.register(Arc::new(RecordingKind::new(
        ProviderInstanceKind::Hyperion,
        Vec::new(),
    )));
    registry
}

/// Waits until the length of the configuration that the source's engine has
/// is as `fits` says.
async fn engine_config(source: &Node, what: &str, fits: impl Fn(usize) -> bool) {
    let deadline = Instant::now() + WAIT;
    loop {
        let (status, inputs) = source.call("GET", "/sources/local/inputs", None).await;
        let length = inputs["default_output"].as_str().unwrap_or_default();
        if length.parse().is_ok_and(&fits) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: {status} {length:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// ADR-0051: the source keeps its controller's configuration over a restart,
/// uses it only while that one is linked, and forgets it once it is told that
/// it isn't paired any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_source_keeps_its_configuration_until_it_is_unpaired() {
    let homes = [Home::new(), Home::new()];
    let controller = Node::start(&homes[0], None, recorder()).await;
    let source = Node::start(&homes[1], Some("engine_ten"), Registry::new()).await;
    let id = source.join(&controller).await;
    one_zone(&controller, std::slice::from_ref(&id)).await;
    let large = |length| length > 65_535;
    engine_config(&source, "the configuration arrives", large).await;

    // Without its controller it does nothing: no configuration means no input
    // is open, and no capture runs
    let port = controller.port;
    controller.stop().await;
    engine_config(&source, "it rests when the link ends", |length| {
        !large(length)
    })
    .await;
    source.stop().await;
    let kept = homes[1].0.join("source-config.json");
    assert!(kept.exists());
    let source = Node::start(&homes[1], Some("engine_ten"), Registry::new()).await;
    engine_config(&source, "it rests after a restart", |length| !large(length)).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    engine_config(&source, "and goes on resting", |length| !large(length)).await;
    let controller = Node::start_at(port, &homes[0], None, recorder()).await;
    engine_config(&source, "it works again for its controller", large).await;

    // Away, so that it only hears of it by being refused
    source.stop().await;
    let path = format!("/sources/{id}");
    assert_eq!(
        controller.call("DELETE", &path, Some(json!({}))).await.0,
        204
    );
    assert!(kept.exists());
    let source = Node::start(&homes[1], Some("engine_ten"), Registry::new()).await;
    engine_config(&source, "the unpaired source has nothing to do", |length| {
        !large(length)
    })
    .await;
    let deadline = Instant::now() + WAIT;
    while kept.exists() {
        assert!(Instant::now() < deadline, "it doesn't forget");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    engine_config(&source, "nor afterwards", |length| !large(length)).await;
    source.stop().await;
    controller.stop().await;
    assert!(!kept.exists(), "not even after it stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_sources_drive_a_controllers_zone() {
    let homes = [Home::new(), Home::new(), Home::new()];
    let kind = Arc::new(RecordingKind::new(
        ProviderInstanceKind::Hyperion,
        Vec::new(),
    ));
    let mut registry = Registry::new();
    registry.register(kind.clone());
    let controller = Node::start(&homes[0], None, registry).await;
    let ten = Node::start(&homes[1], Some("engine_ten"), Registry::new()).await;
    let two_hundred = Node::start(&homes[2], Some("engine_two_hundred"), Registry::new()).await;
    let ids = [
        ten.join(&controller).await,
        two_hundred.join(&controller).await,
    ];

    // The first one before the second
    one_zone(&controller, &ids).await;

    let deadline = Instant::now() + WAIT;
    while kind.created().is_empty() {
        assert!(Instant::now() < deadline, "no provider");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lamp = Arc::clone(kind.created().last().unwrap());
    lamp_shows(&lamp, 10).await;

    // Requests reach each source, and long messages go both ways
    for (id, value) in ids.iter().zip([10, 200]) {
        // The lamp shows the first source: the other may not have its configuration yet
        let deadline = Instant::now() + WAIT;
        loop {
            let (_, inputs) = controller
                .call("GET", &format!("/sources/{id}/inputs"), None)
                .await;
            let length: usize = inputs["default_output"].as_str().unwrap().parse().unwrap();
            if length > 65_535 {
                break;
            }
            assert!(Instant::now() < deadline, "{length}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let (_, media) = controller
            .call("GET", &format!("/sources/{id}/media"), None)
            .await;
        assert_eq!(media["title"], format!("Song {value}"));
        let path = format!("/sources/{id}/media/art");
        let (status, art) = controller.try_call("GET", &path, None).await.unwrap();
        assert_eq!(status, 200);
        // 200 isn't UTF-8 by itself: each byte became a replacement character
        assert_eq!(art.chars().count(), ART_BYTES);
        let next = json!({"action": "next"});
        let path = format!("/sources/{id}/media/control");
        assert_eq!(controller.call("POST", &path, Some(next)).await.0, 204);
    }

    // The first source goes: the second takes over, and gives way when it is back
    ten.stop().await;
    lamp_shows(&lamp, 200).await;
    let path = format!("/sources/{}/inputs", ids[0]);
    assert_eq!(controller.call("GET", &path, None).await.0, 503);
    let ten = Node::start(&homes[1], Some("engine_ten"), Registry::new()).await;
    lamp_shows(&lamp, 10).await;

    // An unpaired source stops counting at once
    let path = format!("/sources/{}", ids[0]);
    assert_eq!(
        controller.call("DELETE", &path, Some(json!({}))).await.0,
        204
    );
    lamp_shows(&lamp, 200).await;

    ten.stop().await;
    two_hundred.stop().await;
    controller.stop().await;
}

/// ADR-0057: a paired source renders the surfaces that name it, though its own list in
/// `sources.json` is empty.
#[tokio::test(flavor = "multi_thread")]
async fn a_paired_source_renders_a_surface_that_only_names_it() {
    let homes = [Home::new(), Home::new()];
    let kind = Arc::new(RecordingKind::new(
        ProviderInstanceKind::Hyperion,
        Vec::new(),
    ));
    let mut registry = Registry::new();
    registry.register(kind.clone());
    let controller = Node::start(&homes[0], None, registry).await;
    let source = Node::start(&homes[1], Some("engine_ten"), Registry::new()).await;
    let id = source.join(&controller).await;
    let provider = json!({"id": "rec", "name": "Recorder", "kind": "hyperion", "settings": {"kind": "hyperion"}});
    let (status, _) = controller.call("POST", "/providers", Some(provider)).await;
    assert_eq!(status, 201);
    let zone = json!({
        "name": "Desk", "reactive": "on",
        "surfaces": [{"id": "main", "kind": "strip", "resolution": {"width": 10, "height": 1},
            "role": "strip.main", "sources": [id]}],
        "targets": [{"id": "lamp", "kind": "line", "geometry": {"kind": "line", "count": 10},
            "provider": {"instance": "rec", "address": {"start": 0, "count": 10}}}],
        "mappings": [{"id": "m", "surface": "main", "target": "lamp", "method": "manual",
            "ranges": [{"cells": {"start": 0, "count": 10}, "elements": {"start": 0, "count": 10}}]}],
    });
    assert_eq!(controller.call("POST", "/zones", Some(zone)).await.0, 201);
    let path = format!("/sources/{id}");
    let (_, stored) = controller.call("GET", &path, None).await;
    assert_eq!(stored["surfaces"], json!([]));

    let deadline = Instant::now() + WAIT;
    while kind.created().is_empty() {
        assert!(Instant::now() < deadline, "no provider");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lamp = Arc::clone(kind.created().last().unwrap());
    lamp_shows(&lamp, 10).await;
    source.stop().await;
    controller.stop().await;
}
