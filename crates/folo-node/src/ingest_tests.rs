//! Ingest as a program on the LAN or on this machine sees it (RB-16 steps 8
//! and 10, ADR-0050): tokens, the checks before the upgrade, frames on their
//! way to a target, and what ends a connection.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::connect_info::MockConnectInfo;
use axum::http::{StatusCode, header};
use folo_protocol::generated::{
    IngestSurfacesMessage, IngestTokenInfo, IssuedIngestToken, ProviderInstanceKind,
};
use folo_provider::Registry;
use folo_provider::testing::RecordingKind;
use folo_store::Doc;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::access_tests::{LAN, LOCAL, REMOTE, Setup};
use crate::ingest::tests::frame;
use crate::node::Node;
use crate::output::Output;
use crate::server::router;

const NONE: Value = Value::Null;
const TOKENS: &str = "/ingest/tokens";
const WAIT: Duration = Duration::from_secs(10);
const POLICY: u16 = 1008;

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A zone whose strip `main` (4 cells) feeds the line target `lamp` 1:1, with
/// a second strip `side`. Its reactive mode shows the sources only.
async fn add_zone(setup: &Setup) -> String {
    let zone = json!({
        "id": "desk", "name": "Desk", "reactive": "on",
        "surfaces": [
            {"id": "main", "kind": "strip", "resolution": {"width": 4, "height": 1},
                "role": "strip.main", "background": "#0A0000", "sources": ["local"]},
            {"id": "side", "kind": "strip", "resolution": {"width": 2, "height": 1}, "role": "strip.side"},
        ],
        "targets": [{
            "id": "lamp", "kind": "line", "geometry": {"kind": "line", "count": 4},
            "provider": {"instance": "rec", "address": {"start": 0, "count": 4}},
        }],
        "mappings": [{
            "id": "m", "surface": "main", "target": "lamp", "method": "manual",
            "ranges": [{"cells": {"start": 0, "count": 4}, "elements": {"start": 0, "count": 4}}],
        }],
    });
    let made = setup.ask(LOCAL, "POST", "/zones", &[], &zone).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    made.body["id"].as_str().unwrap().to_owned()
}

/// Surfaces of the zone `desk`, as a request for a token names them.
fn on(surfaces: &[&str]) -> Value {
    let places = surfaces
        .iter()
        .map(|id| json!({"zone": "desk", "surface": id}));
    places.collect()
}

/// A new token's id and the token.
async fn issue(setup: &Setup, body: &Value) -> (String, String) {
    let made = setup.ask(LOCAL, "POST", TOKENS, &[], body).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    serde_json::from_value::<IssuedIngestToken>(made.body.clone()).expect("an IssuedIngestToken");
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    (text(&made.body["info"]["id"]), text(&made.body["token"]))
}

/// The sources of a surface, in order.
fn sources(setup: &Setup, surface: usize) -> Value {
    setup.node.store.get(Doc::Zones)["zones"][0]["surfaces"][surface]["sources"].clone()
}

/// The router on a real port, its clients taken for ones at `peer`.
async fn serve(node: &Arc<Node>, peer: &str) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer: SocketAddr = peer.parse().unwrap();
    let app = router(Arc::clone(node)).layer(MockConnectInfo(peer));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, server)
}

async fn connect(port: u16, path: &str, token: &str) -> Client {
    let url = format!("ws://127.0.0.1:{port}/api/v1{path}");
    let mut request = url.into_client_request().unwrap();
    let bearer = format!("Bearer {token}").parse().unwrap();
    request.headers_mut().insert("authorization", bearer);
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

async fn next(client: &mut Client) -> Message {
    loop {
        let message = tokio::time::timeout(WAIT, client.next()).await.unwrap();
        match message.expect("a message").expect("no error") {
            Message::Ping(_) | Message::Pong(_) => {}
            message => return message,
        }
    }
}

/// The next `surfaces` message's surfaces.
async fn told(client: &mut Client) -> Value {
    let Message::Text(text) = next(client).await else {
        panic!("not a text message");
    };
    let message: Value = serde_json::from_str(text.as_str()).unwrap();
    serde_json::from_value::<IngestSurfacesMessage>(message.clone()).expect("the contract's");
    assert_eq!(message["data"]["stale_ms"], 500);
    message["data"]["surfaces"].clone()
}

/// The code and reason the connection is closed with, skipping what comes before.
async fn closed(client: &mut Client) -> (u16, String) {
    loop {
        if let Message::Close(Some(frame)) = next(client).await {
            return (frame.code.into(), frame.reason.as_str().to_owned());
        }
    }
}

async fn send(client: &mut Client, bytes: Vec<u8>) {
    client.send(Message::Binary(bytes.into())).await.unwrap();
}

/// The first element's red on the target `lamp` after a step of the output.
fn red(node: &Arc<Node>) -> Option<u8> {
    red_of(node, "lamp")
}

fn red_of(node: &Arc<Node>, target: &str) -> Option<u8> {
    node.output.step(node);
    node.output.published(|published| {
        let frame = published.targets.get(target)?;
        frame
            .value
            .get(folo_protocol::frames::SURFACE_HEADER_LEN)
            .copied()
    })
}

/// Steps the output until the target's red is `wanted`.
async fn shows(node: &Arc<Node>, wanted: u8) {
    let start = Instant::now();
    loop {
        let now = red(node);
        if now == Some(wanted) {
            return;
        }
        assert!(start.elapsed() < WAIT, "{now:?} instead of {wanted}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn a_token_is_shown_once_and_takes_its_place_among_the_sources() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let body = json!({"name": "Game", "surfaces": on(&["main", "side"])});
    let (id, token) = issue(&setup, &body).await;
    assert!(token.starts_with("folo_i_") && id.starts_with("ingest-"));
    // Last, so nothing that runs loses its surface
    assert_eq!(sources(&setup, 0), json!(["local", id]));
    assert_eq!(sources(&setup, 1), json!([id]));

    let list = setup.ask(LOCAL, "GET", TOKENS, &[], &NONE).await.body;
    let info = list[0].clone();
    serde_json::from_value::<IngestTokenInfo>(info.clone()).expect("an IngestTokenInfo");
    assert_eq!(info["kind"], "surfaces");
    let there = |surface: &str| json!({"zone": "desk", "surface": surface, "exists": true});
    assert_eq!(info["surfaces"], json!([there("main"), there("side")]));
    assert_eq!(
        (&info["connected"], &info["last_used"]),
        (&json!(false), &json!(0))
    );
    let document = setup.node.store.get(Doc::Clients).to_string();
    for text in [list.to_string(), document.clone()] {
        assert!(!text.contains(&token), "{text}");
    }
    assert!(document.contains("key_hash") && !list.to_string().contains("key_hash"));

    let path = format!("{TOKENS}/{id}");
    let gone = setup.ask(LOCAL, "DELETE", &path, &[], &NONE).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    assert_eq!(sources(&setup, 0), json!(["local"]));
    assert_eq!(sources(&setup, 1), json!([]));
    setup
        .ask(LOCAL, "DELETE", &path, &[], &NONE)
        .await
        .is(404, "not_found");
    // Both changes have their audit line, and none has the token
    let lines = setup.node.access.lines.lock().unwrap().join("\n");
    assert!(lines.contains(&format!("local POST /api/v1{TOKENS} 201")));
    assert!(lines.contains(&format!("local DELETE /api/v1{path} 204")));
    assert!(!lines.contains(&token));
    setup.stop().await;
}

#[tokio::test]
async fn bad_requests_for_a_token_change_nothing() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let before = setup.node.store.get(Doc::Zones);
    let many: Vec<Value> = (0..17)
        .map(|i| json!({"zone": "desk", "surface": format!("s{i}")}))
        .collect();
    for body in [
        json!({}),
        json!({"name": "x"}),
        json!({"name": "x", "surfaces": []}),
        json!({"name": "x", "surfaces": ["main"]}),
        json!({"name": "x", "surfaces": [{"surface": "main"}]}),
        json!({"name": "x", "surfaces": [{"zone": "", "surface": "main"}]}),
        json!({"name": "x", "surfaces": many}),
        json!({"name": "x", "surfaces": on(&["main", "main"])}),
        json!({"name": "x", "surfaces": on(&["main"]), "kind": "local"}),
        json!({"name": "n".repeat(65), "surfaces": on(&["main"])}),
    ] {
        let answer = setup.ask(LOCAL, "POST", TOKENS, &[], &body).await;
        answer.is(400, "bad_body");
    }
    let unknown = json!({"name": "x", "surfaces": on(&["main", "none"])});
    let answer = setup.ask(LOCAL, "POST", TOKENS, &[], &unknown).await;
    answer.is(404, "not_found");
    assert_eq!(answer.body["error"]["details"]["what"], "surface");
    assert_eq!(*setup.node.store.get(Doc::Zones), *before);
    setup.stop().await;

    // On a source the controller assigns the surfaces
    let source = Setup::new("role = \"source\"\n");
    let body = json!({"name": "x", "surfaces": on(&["main"])});
    let answer = source.ask(LOCAL, "POST", TOKENS, &[], &body).await;
    answer.is(400, "bad_body");
    source.stop().await;
}

#[tokio::test]
async fn a_full_list_of_tokens_leaves_no_trace_in_the_zones() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let token = |i: usize| json!({"id": format!("ingest-{i}"), "key_hash": format!("{i}")});
    let tokens: Vec<Value> = (0..64).map(token).collect();
    let filled = setup.node.store.update(Doc::Clients, |document| {
        let mut document = document.clone();
        document["ingest_tokens"] = json!(tokens);
        Ok::<_, folo_store::StoreError>(document)
    });
    assert_eq!(
        filled.unwrap()["ingest_tokens"].as_array().unwrap().len(),
        64
    );
    let body = json!({"name": "x", "surfaces": on(&["main"])});
    let answer = setup.ask(LOCAL, "POST", TOKENS, &[], &body).await;
    answer.is(409, "list_full");
    assert_eq!(sources(&setup, 0), json!(["local"]));
    setup.stop().await;
}

#[tokio::test]
async fn each_key_opens_its_own_doors_only() {
    const SURFACES: &str = "/ingest/surfaces";
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (_, control) = setup.issue("control").await;
    let (_, admin) = setup.issue("admin").await;
    let body = json!({"name": "Game", "surfaces": on(&["main"])});
    let (_, token) = issue(&setup, &body).await;

    // Tokens are an admin's business, their list too
    for (method, path) in [
        ("GET", TOKENS),
        ("POST", TOKENS),
        ("DELETE", "/ingest/tokens/x"),
    ] {
        let refused = setup.with_key(&control, method, path, &body).await;
        refused.is(403, "insufficient_scope");
    }
    let listed = setup.with_key(&admin, "GET", TOKENS, &NONE).await;
    assert_eq!(listed.status, StatusCode::OK);

    // No key but a token, from this machine neither
    for peer in [LAN, LOCAL] {
        let answer = setup.ask(peer, "GET", SURFACES, &[], &NONE).await;
        answer.is(401, "unauthorized");
        for key in [&admin, &control] {
            let bearer = format!("Bearer {key}");
            let headers = [("authorization", bearer.as_str())];
            let answer = setup.ask(peer, "GET", SURFACES, &headers, &NONE).await;
            answer.is(401, "unauthorized");
        }
    }
    // Nor in the URL
    let path = format!("{SURFACES}?token={token}");
    let answer = setup.ask(LAN, "GET", &path, &[], &NONE).await;
    answer.is(401, "unauthorized");
    // It is checked before the upgrade, which this request isn't
    let answer = setup.with_key(&token, "GET", SURFACES, &NONE).await;
    answer.is(400, "websocket_required");
    // And opens nothing else
    let answer = setup.with_key(&token, "GET", "/state", &NONE).await;
    answer.is(401, "unauthorized");
    let login = json!({"key": token});
    let answer = setup.ask(LAN, "POST", "/auth/login", &[], &login).await;
    answer.is(401, "unauthorized");
    setup.stop().await;
}

/// A page on another site is refused before its token is looked at, and IPv6's
/// loopback address is one, at both endpoints.
#[tokio::test]
async fn other_sites_are_refused_and_ipv6_loopback_counts() {
    let controller = Setup::new(REMOTE);
    add_zone(&controller).await;
    let game = json!({"name": "Game", "surfaces": on(&["main"])});
    let (_, external) = issue(&controller, &game).await;
    let source = Setup::new("role = \"source\"\n");
    let (_, local) = issue(&source, &json!({"name": "Script"})).await;
    for (setup, path, token) in [
        (&controller, "/ingest/surfaces", external),
        (&source, "/ingest/local", local),
    ] {
        let bearer = format!("Bearer {token}");
        let auth = ("authorization", bearer.as_str());
        let foreign = [auth, ("origin", "https://evil.example")];
        let answer = setup.ask(LOCAL, "GET", path, &foreign, &NONE).await;
        answer.is(403, "origin_not_allowed");
        for (peer, host) in [
            ("[::1]:50000", "[::1]:8777"),
            ("[::ffff:127.0.0.1]:50000", "localhost"),
        ] {
            let headers = [auth, ("host", host)];
            let answer = setup.ask(peer, "GET", path, &headers, &NONE).await;
            answer.is(400, "websocket_required");
        }
    }
    controller.stop().await;
    source.stop().await;
}

#[tokio::test]
async fn wrong_tokens_have_to_wait_and_a_right_one_clears_nothing() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (_, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    let ask = async |key: &str| setup.with_key(key, "GET", "/ingest/surfaces", &NONE).await;
    for guess in 0..4 {
        ask(&format!("folo_i_{guess}"))
            .await
            .is(401, "unauthorized");
        // The holder of a token can't use it to go on guessing
        ask(&token).await.is(400, "websocket_required");
    }
    ask("folo_i_4").await.is(401, "unauthorized");
    let answer = ask(&token).await;
    answer.is(429, "too_many_attempts");
    assert_eq!(answer.headers[header::RETRY_AFTER], "1");
    // The same address with a client key: one count for both
    let answer = setup.with_key("folo_c_x", "GET", "/state", &NONE).await;
    answer.is(429, "too_many_attempts");
    setup.stop().await;
}

#[tokio::test]
async fn frames_reach_the_target_until_they_go_stale() {
    let setup = Setup::new(REMOTE);
    let zone = add_zone(&setup).await;
    let (id, token) = issue(
        &setup,
        &json!({"name": "Game", "surfaces": on(&["side", "main"])}),
    )
    .await;
    let (port, server) = serve(&setup.node, LAN).await;
    shows(&setup.node, 10).await; // the background

    let mut client = connect(port, "/ingest/surfaces", &token).await;
    let expected = json!([
        {"index": 0, "zone": "desk", "id": "side", "width": 2, "height": 1, "active": true},
        {"index": 1, "zone": "desk", "id": "main", "width": 4, "height": 1, "active": true},
    ]);
    assert_eq!(told(&mut client).await, expected);
    let list = setup.ask(LOCAL, "GET", TOKENS, &[], &NONE).await.body;
    assert_eq!(list[0]["connected"], true);
    assert!(list[0]["last_used"].as_u64().unwrap() > 0);

    send(&mut client, frame(1, 1, (4, 1), 200)).await;
    shows(&setup.node, 200).await;
    let quiet = |node: &Arc<Node>| node.output.published(|p| p.zones[&zone].quiet_s);
    assert!(quiet(&setup.node) < 0.4, "the program counts as active");
    // An older frame isn't taken, a newer one is, with the surface's master
    let mut dimmed = (*setup.node.store.get(Doc::Zones)).clone()["zones"][0].clone();
    dimmed["surfaces"][0]["master"] = json!(0.5);
    let path = format!("/zones/{zone}");
    let put = setup.ask(LOCAL, "PUT", &path, &[], &dimmed).await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.body);
    send(&mut client, frame(1, 2, (4, 1), 200)).await;
    shows(&setup.node, 100).await;

    // Nothing for 500 ms: the background (at half) again, and silence
    shows(&setup.node, 5).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    red(&setup.node);
    assert!(quiet(&setup.node) > 0.0);

    // A surface that doesn't list the token any more doesn't show it
    dimmed["surfaces"][0]["sources"] = json!(["local"]);
    setup.ask(LOCAL, "PUT", &path, &[], &dimmed).await;
    send(&mut client, frame(1, 3, (4, 1), 200)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(red(&setup.node), Some(5));
    dimmed["surfaces"][0]["sources"] = json!(["local", id]);
    setup.ask(LOCAL, "PUT", &path, &[], &dimmed).await;
    send(&mut client, frame(1, 4, (4, 1), 200)).await;
    shows(&setup.node, 100).await;
    server.abort();
    setup.stop().await;
}

/// The review's M1: a surface id is unique within its zone only, and a
/// `control` key may write another zone's surfaces.
#[tokio::test]
async fn a_token_never_reaches_another_zones_surface_with_the_same_id() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (id, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    let bed = json!({
        "id": "bed", "name": "Bedroom", "reactive": "on",
        "surfaces": [{"id": "other", "kind": "strip", "resolution": {"width": 4, "height": 1},
            "role": "strip.main", "background": "#140000"}],
        "targets": [{
            "id": "bedside", "kind": "line", "geometry": {"kind": "line", "count": 4},
            "provider": {"instance": "rec", "address": {"start": 4, "count": 4}},
        }],
        "mappings": [{
            "id": "m", "surface": "other", "target": "bedside", "method": "manual",
            "ranges": [{"cells": {"start": 0, "count": 4}, "elements": {"start": 0, "count": 4}}],
        }],
    });
    let made = setup.ask(LOCAL, "POST", "/zones", &[], &bed).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);

    // Someone with an everyday key gives a bedroom surface the id, and the token as a source
    let (_, control) = setup.issue("control").await;
    let mut bed = made.body.clone();
    bed["surfaces"][0]["id"] = json!("main");
    bed["surfaces"][0]["sources"] = json!([id]);
    bed["mappings"][0]["surface"] = json!("main");
    let put = setup.with_key(&control, "PUT", "/zones/bed", &bed).await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.body);

    let (port, server) = serve(&setup.node, LAN).await;
    let mut client = connect(port, "/ingest/surfaces", &token).await;
    assert_eq!(told(&mut client).await.as_array().unwrap().len(), 1);
    // Both zones on: its own zone takes the frame, the other one keeps its background
    send(&mut client, frame(0, 1, (4, 1), 200)).await;
    shows(&setup.node, 200).await;
    assert_eq!(red_of(&setup.node, "bedside"), Some(20));

    // Its own zone off: nothing, rather than the other one
    let off = setup
        .ask(LOCAL, "POST", "/zones/desk/deactivate", &[], &NONE)
        .await;
    assert!(off.status.is_success(), "{}", off.body);
    loop {
        if told(&mut client).await[0]["active"] == false {
            break;
        }
    }
    for sequence in 2..12 {
        send(&mut client, frame(0, sequence, (4, 1), 200)).await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(red_of(&setup.node, "bedside"), Some(20));
    }

    // Its surface renamed, by the same key: the token reaches nothing and the list says so
    let mut desk = setup.node.store.get(Doc::Zones)["zones"][0].clone();
    desk["surfaces"][0]["id"] = json!("renamed");
    let put = setup.with_key(&control, "PUT", "/zones/desk", &desk).await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.body);
    assert_eq!(told(&mut client).await, json!([]));
    let list = setup.ask(LOCAL, "GET", TOKENS, &[], &NONE).await.body;
    let gone = json!([{"zone": "desk", "surface": "main", "exists": false}]);
    assert_eq!(list[0]["surfaces"], gone);
    server.abort();
    setup.stop().await;
}

/// How often the lamp's brightness jumped while a program strobed it, and how
/// long that took: what the provider was sent, after the adapters.
async fn strobed(limiter: bool) -> (usize, Duration) {
    let setup = Setup::new(REMOTE);
    // Unanswered, the photosensitivity warning holds the light output (ADR-0049)
    let answer = json!({"limiter": false});
    let path = "/system/flash-warning";
    let answered = setup.ask(LOCAL, "POST", path, &[], &answer).await;
    assert_eq!(answered.status, StatusCode::OK, "{}", answered.body);
    let provider = json!({"id": "rec", "name": "Recorder", "kind": "hyperion",
        "settings": {"kind": "hyperion"}});
    let made = setup.ask(LOCAL, "POST", "/providers", &[], &provider).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    add_zone(&setup).await;
    let mut zone = setup.node.store.get(Doc::Zones)["zones"][0].clone();
    zone["flash_limiter"] = json!({"enabled": limiter});
    let put = setup.ask(LOCAL, "PUT", "/zones/desk", &[], &zone).await;
    assert_eq!(put.body["flash_limiter"]["enabled"], limiter);
    let (_, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    let (port, server) = serve(&setup.node, LAN).await;
    let mut client = connect(port, "/ingest/surfaces", &token).await;
    told(&mut client).await;

    // An output with a provider that records, beside the test node's own
    let kind = Arc::new(RecordingKind::new(
        ProviderInstanceKind::Hyperion,
        Vec::new(),
    ));
    let mut registry = Registry::new();
    registry.register(kind.clone());
    let output = Output::new(registry);
    let start = Instant::now();
    for sequence in 0..30u32 {
        let value = if sequence % 2 == 0 { 255 } else { 0 };
        send(&mut client, frame(0, sequence, (4, 1), value)).await;
        // 10 flashes a second and fewer on a slow machine, each step sent
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            output.step(&setup.node);
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    let took = start.elapsed();
    let sent: Vec<u8> = kind.created()[0]
        .sends()
        .iter()
        .filter_map(|(_, frame)| frame.targets.iter().find(|t| t.target == "lamp"))
        .map(|target| target.colors.to_bytes()[0])
        .collect();
    output.shutdown().await;
    server.abort();
    setup.stop().await;
    let jumps = sent.windows(2).filter(|w| w[0].abs_diff(w[1]) > 100);
    (jumps.count(), took)
}

/// The review's M2: the limiter is the zone's, and off by default. Where it is
/// on, it holds what a program sends like any source's frames.
#[tokio::test]
async fn a_programs_strobe_is_held_where_the_flash_limiter_is_on_only() {
    let (jumps, _) = strobed(false).await;
    assert!(jumps >= 20, "{jumps} jumps without the limiter");
    let (jumps, took) = strobed(true).await;
    // Three flashes, which are six jumps, in any 0.98 s, and one for the release
    let windows = usize::try_from(took.as_millis() / 980 + 1).unwrap();
    assert!(
        jumps <= 7 * windows,
        "{jumps} jumps in {took:?} with the limiter"
    );
    assert!(jumps > 0);
}

#[tokio::test]
async fn revoking_a_token_ends_its_connection_and_its_picture_at_once() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (id, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    let (port, server) = serve(&setup.node, LAN).await;
    let mut client = connect(port, "/ingest/surfaces", &token).await;
    told(&mut client).await;
    send(&mut client, frame(0, 1, (4, 1), 200)).await;
    shows(&setup.node, 200).await;

    let path = format!("{TOKENS}/{id}");
    setup.ask(LOCAL, "DELETE", &path, &[], &NONE).await;
    // Without waiting for the frame to go stale
    assert_eq!(red(&setup.node), Some(10));
    let (code, reason) = closed(&mut client).await;
    assert_eq!(
        (code, reason.as_str()),
        (POLICY, "the ingest token was revoked")
    );
    let answer = setup
        .with_key(&token, "GET", "/ingest/surfaces", &NONE)
        .await;
    answer.is(401, "unauthorized");

    // One that goes away in the document only, as an edited file does
    let (_, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    let mut client = connect(port, "/ingest/surfaces", &token).await;
    told(&mut client).await;
    let removed = setup.node.store.update(Doc::Clients, |document| {
        let mut document = document.clone();
        document["ingest_tokens"] = json!([]);
        Ok::<_, folo_store::StoreError>(document)
    });
    removed.unwrap();
    assert_eq!(closed(&mut client).await.0, POLICY);
    server.abort();
    setup.stop().await;
}

/// The review's L7: the store writes half a second later by itself, and a crash
/// in that time would bring the token, or the client key, back.
#[tokio::test]
async fn a_revocation_is_on_disk_when_it_is_answered() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (token, _) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    let (client, _) = setup.issue("admin").await;
    setup.node.store.flush().unwrap();
    let file = setup.node.store.dir().join("clients.json");
    let on_disk = || std::fs::read_to_string(&file).unwrap();
    for (path, id) in [(TOKENS, token), ("/clients", client)] {
        assert!(on_disk().contains(&id), "{path}");
        let path = format!("{path}/{id}");
        let gone = setup.ask(LOCAL, "DELETE", &path, &[], &NONE).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        assert!(!on_disk().contains(&id), "{path}");
    }
    setup.stop().await;
}

#[tokio::test]
async fn a_second_connection_replaces_the_first() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (_, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    let (port, server) = serve(&setup.node, LAN).await;
    let mut first = connect(port, "/ingest/surfaces", &token).await;
    told(&mut first).await;
    send(&mut first, frame(0, 900, (4, 1), 200)).await;
    shows(&setup.node, 200).await;
    let mut second = connect(port, "/ingest/surfaces", &token).await;
    told(&mut second).await;
    let (code, reason) = closed(&mut first).await;
    assert_eq!(
        (code, reason.as_str()),
        (POLICY, "another connection uses this token")
    );
    // Its count starts over
    send(&mut second, frame(0, 1, (4, 1), 90)).await;
    shows(&setup.node, 90).await;
    server.abort();
    setup.stop().await;
}

#[tokio::test]
async fn what_isnt_a_frame_of_the_token_ends_the_connection() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (_, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["side"])})).await;
    let (port, server) = serve(&setup.node, LAN).await;
    let good = frame(0, 1, (2, 1), 200);
    let changed = |at: usize, value: u8| {
        let mut bytes = good.clone();
        bytes[at] = value;
        Message::Binary(bytes.into())
    };
    let too_large = Message::Binary(vec![0; 110_621].into());
    for (message, code) in [
        (changed(0, b'X'), POLICY),
        (changed(6, 0b11), POLICY),
        (Message::Binary(good[..30].to_vec().into()), POLICY),
        (Message::Binary(Vec::new().into()), POLICY),
        (Message::Text("{}".into()), POLICY),
        // The zone's other surface, which the token isn't bound to
        (Message::Binary(frame(1, 1, (4, 1), 200).into()), POLICY),
        (too_large, 1009),
    ] {
        let mut client = connect(port, "/ingest/surfaces", &token).await;
        told(&mut client).await;
        client.send(message.clone()).await.unwrap();
        let (closed_with, reason) = closed(&mut client).await;
        assert_eq!(closed_with, code, "{reason}");
    }
    assert_eq!(red(&setup.node), Some(10), "nothing got through");

    // A frame of another size is dropped, and the program told the size again
    let mut client = connect(port, "/ingest/surfaces", &token).await;
    let first = told(&mut client).await;
    send(&mut client, frame(0, 1, (3, 1), 200)).await;
    assert_eq!(told(&mut client).await, first);
    // As it is when the surface changes
    let mut zone = setup.node.store.get(Doc::Zones)["zones"][0].clone();
    zone["surfaces"][1]["resolution"]["width"] = json!(3);
    let path = format!("/zones/{}", zone["id"].as_str().unwrap());
    setup.ask(LOCAL, "PUT", &path, &[], &zone).await;
    assert_eq!(told(&mut client).await[0]["width"], 3);
    server.abort();
    setup.stop().await;
}

#[tokio::test]
async fn local_ingest_is_for_programs_on_the_sources_machine() {
    const PATH: &str = "/ingest/local";
    let source = Setup::new(&format!("role = \"source\"\n{REMOTE}"));
    let (_, token) = issue(&source, &json!({"name": "Script"})).await;
    let bearer = format!("Bearer {token}");
    let auth = ("authorization", bearer.as_str());
    // Another machine, even with the right token
    let answer = source.ask(LAN, "GET", PATH, &[auth], &NONE).await;
    answer.is(403, "loopback_only");
    // This machine by a name of the LAN, which someone there could take over
    let by_name = [auth, ("host", "tv.local:8777")];
    let answer = source.ask(LOCAL, "GET", PATH, &by_name, &NONE).await;
    answer.is(403, "loopback_only");
    let answer = source.ask(LOCAL, "GET", PATH, &[], &NONE).await;
    answer.is(401, "unauthorized");
    let answer = source.ask(LOCAL, "GET", PATH, &[auth], &NONE).await;
    answer.is(400, "websocket_required");
    // External ingest is the controller's
    let answer = source
        .ask(LOCAL, "GET", "/ingest/surfaces", &[auth], &NONE)
        .await;
    answer.is(403, "not_a_controller");

    // The surfaces are those the controller assigns, whenever it does
    let (port, server) = serve(&source.node, LOCAL).await;
    let mut client = connect(port, PATH, &token).await;
    assert_eq!(told(&mut client).await, json!([]));
    let config = |ids: &[&str]| {
        let surfaces: Vec<Value> = ids
            .iter()
            .map(|id| json!({"surface": {"id": id}}))
            .collect();
        let sizes: Vec<Value> = ids
            .iter()
            .map(|_| json!({"width": 5, "height": 1}))
            .collect();
        json!({"surfaces": surfaces, "scenes": [], "publish": {"surfaces": sizes}})
    };
    source.node.supervisor.set_config(Some(config(&["b"])));
    let b = json!({"index": 0, "id": "b", "width": 5, "height": 1, "active": true});
    assert_eq!(told(&mut client).await, json!([b]));
    // An index keeps its surface when the controller numbers them afresh
    source.node.supervisor.set_config(Some(config(&["a", "b"])));
    let a = json!({"index": 1, "id": "a", "width": 5, "height": 1, "active": true});
    assert_eq!(told(&mut client).await, json!([b, a]));
    send(&mut client, frame(1, 1, (5, 1), 7)).await;
    let start = Instant::now();
    while source.node.ingest.sent()[0].frames.is_empty() {
        assert!(start.elapsed() < WAIT);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(source.node.ingest.sent()[0].frames[0].0.surface, "a");
    server.abort();
    source.stop().await;

    let controller = Setup::new(REMOTE);
    let answer = controller.ask(LOCAL, "GET", PATH, &[auth], &NONE).await;
    answer.is(403, "not_a_source");
    controller.stop().await;
}

#[tokio::test]
async fn a_token_works_at_the_endpoint_of_its_kind_only() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (id, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["main"])})).await;
    // As a node has it that was a source when the token was made
    let turned = setup.node.store.update(Doc::Clients, |document| {
        let mut document = document.clone();
        document["ingest_tokens"][0]["kind"] = json!("local");
        Ok::<_, folo_store::StoreError>(document)
    });
    assert_eq!(turned.unwrap()["ingest_tokens"][0]["id"], id.as_str());
    let answer = setup
        .with_key(&token, "GET", "/ingest/surfaces", &NONE)
        .await;
    answer.is(401, "unauthorized");
    setup.stop().await;
}

/// The review's L4: a program that sends too fast can't go on by connecting again.
#[tokio::test]
async fn a_flood_ends_the_connection_and_counts_for_the_next_one() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    let (id, token) = issue(&setup, &json!({"name": "Game", "surfaces": on(&["side"])})).await;
    let (port, server) = serve(&setup.node, LAN).await;
    let mut client = connect(port, "/ingest/surfaces", &token).await;
    told(&mut client).await;
    // The node answers in the middle of it, so sending may fail before the end
    for sequence in 0..20_000 {
        let message = Message::Binary(frame(0, sequence, (2, 1), 1).into());
        if client.send(message).await.is_err() {
            break;
        }
    }
    let reason = loop {
        match tokio::time::timeout(WAIT, client.next()).await.unwrap() {
            Some(Ok(Message::Close(Some(frame)))) => break Some(frame.reason.as_str().to_owned()),
            Some(Ok(_)) => {}
            // The end got lost behind what the node never read
            Some(Err(_)) | None => break None,
        }
    };
    assert!(reason.is_none_or(|reason| reason == "too many messages"));
    // The next one goes on with what is left, whether or not it is let in by now:
    // a count of its own would be at 1,140
    let _again = connect(port, "/ingest/surfaces", &token).await;
    let start = Instant::now();
    while !setup.node.ingest.connected(&id) && start.elapsed() < Duration::from_secs(1) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let left = setup.node.ingest.left(&id);
    assert!(left < 1_100.0, "{left}");
    server.abort();
    setup.stop().await;
}

/// The log has the token's id and why its connection ended, and nothing of
/// the token or of what the program sent.
#[tokio::test]
async fn the_log_has_no_token_and_no_pixels() {
    let setup = Setup::new(REMOTE);
    add_zone(&setup).await;
    crate::logs::init(log::LevelFilter::Debug);
    let file = setup.node.place.folders.data.join("ingest-test.log");
    crate::logs::open_file(&file).unwrap();
    let (id, token) = issue(
        &setup,
        &json!({"name": "SecretGame", "surfaces": on(&["main"])}),
    )
    .await;
    let (port, server) = serve(&setup.node, LAN).await;
    let mut client = connect(port, "/ingest/surfaces", &token).await;
    told(&mut client).await;
    send(&mut client, frame(0, 1, (4, 1), 171)).await;
    shows(&setup.node, 171).await;
    client
        .send(Message::Text("PRIVATE-TEXT".into()))
        .await
        .unwrap();
    closed(&mut client).await;
    let start = Instant::now();
    let log = loop {
        let log = std::fs::read_to_string(&file).unwrap();
        if log.contains("is gone") {
            break log;
        }
        assert!(start.elapsed() < WAIT, "{log}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    crate::logs::close_file();
    assert!(
        log.contains(&format!("connected with ingest token {id}")),
        "{log}"
    );
    assert!(log.contains("text messages aren't taken"), "{log}");
    let hash = setup.node.store.get(Doc::Clients)["ingest_tokens"][0]["key_hash"].clone();
    let hash = hash.as_str().unwrap();
    // Named, not shown: a failure would print the secret itself
    for (what, secret) in [
        ("the token", &token[7..]),
        ("the token's hash", hash),
        ("the program's name", "SecretGame"),
        ("the text it sent", "PRIVATE-TEXT"),
        ("a pixel", "171, 171"),
        ("a pixel in hex", "abab"),
    ] {
        assert!(!log.contains(secret), "{what} is in the log");
    }
    server.abort();
    setup.stop().await;
}
