//! Client access as another machine sees it (RB-15 step 8): the router on a
//! real socket, with every connection taken for one from the LAN.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
use folo_protocol::generated::{ClientInfo, IssuedClient};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tower::ServiceExt as _;

use crate::access::ensure_master;
use crate::node::{Node, for_tests, for_update_tests};
use crate::server::router;
use crate::updates::Updates;

pub(crate) const REMOTE: &str = "[remote_access]\nenabled = true\nallowed_hosts = [\"tv.local\"]\n";
pub(crate) const LAN: &str = "192.168.1.20:50000";
pub(crate) const LOCAL: &str = "127.0.0.1:50000";

/// A node in a folder of its own, removed on drop.
pub(crate) struct Setup {
    pub(crate) node: Arc<Node>,
    dir: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) struct Answer {
    pub(crate) status: StatusCode,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Value,
}

impl Answer {
    pub(crate) fn is(&self, status: u16, code: &str) {
        assert_eq!(
            (self.status.as_u16(), self.body["error"]["code"].as_str()),
            (status, Some(code)),
            "{}",
            self.body
        );
    }
}

impl Setup {
    pub(crate) fn new(node_toml: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("folo-access-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = for_tests(&dir, node_toml);
        Self { node, dir }
    }

    /// With an update service made for the node's folder.
    pub(crate) fn updating(node_toml: &str, service: impl FnOnce(&Path) -> Updates) -> Self {
        let dir = std::env::temp_dir().join(format!("folo-access-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = for_update_tests(&dir, node_toml, service(&dir));
        Self { node, dir }
    }

    /// `method path` from `peer`, with `headers` and a JSON body.
    pub(crate) async fn ask(
        &self,
        peer: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &Value,
    ) -> Answer {
        let peer: SocketAddr = peer.parse().unwrap();
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header(header::CONTENT_TYPE, "application/json");
        if !headers.iter().any(|(name, _)| *name == "host") {
            let local = peer.ip().is_loopback();
            let host = if local {
                "localhost:8777"
            } else {
                "tv.local:8777"
            };
            request = request.header(header::HOST, host);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        };
        let response = router(Arc::clone(&self.node))
            .layer(MockConnectInfo(peer))
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        Answer {
            status,
            headers,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// From the LAN with a key.
    pub(crate) async fn with_key(
        &self,
        key: &str,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Answer {
        let bearer = format!("Bearer {key}");
        self.ask(LAN, method, path, &[("authorization", &bearer)], body)
            .await
    }

    /// A new client's id and key, issued on this machine.
    pub(crate) async fn issue(&self, scope: &str) -> (String, String) {
        let body = json!({"name": "Phone", "scope": scope});
        let answer = self.ask(LOCAL, "POST", "/clients", &[], &body).await;
        assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        (
            text(&answer.body["client"]["id"]),
            text(&answer.body["key"]),
        )
    }

    pub(crate) async fn stop(self) {
        self.node.capture.shutdown().await;
        self.node.supervisor.shutdown().await;
    }
}

const NONE: Value = Value::Null;

#[tokio::test]
async fn a_key_is_shown_once_works_and_can_be_revoked() {
    let setup = Setup::new(REMOTE);
    let request = json!({"name": "Phone"});
    let issued = setup.ask(LOCAL, "POST", "/clients", &[], &request).await;
    assert_eq!(issued.status, StatusCode::CREATED);
    serde_json::from_value::<IssuedClient>(issued.body.clone()).expect("an IssuedClient");
    let key = issued.body["key"].as_str().unwrap();
    assert_eq!(issued.body["client"]["scope"], "control");
    let code = issued.body["connect_code"].as_str().unwrap();
    assert_eq!(
        code,
        format!(
            "folo://connect?v=1&n=test&a=tv.local:8777,test.local:8777&k={key}&f=0123456789abcdef"
        )
    );

    let state = setup.with_key(key, "GET", "/state", &NONE).await;
    assert_eq!(state.status, StatusCode::OK);
    let id = issued.body["client"]["id"].as_str().unwrap();
    let shown = setup
        .ask(LOCAL, "GET", &format!("/clients/{id}"), &[], &NONE)
        .await;
    serde_json::from_value::<ClientInfo>(shown.body.clone()).expect("a ClientInfo");
    assert!(shown.body["last_used"].as_u64().unwrap() > 0);
    // Neither the document nor the list has the key
    let list = setup.ask(LOCAL, "GET", "/clients", &[], &NONE).await;
    assert_eq!(list.body, json!([shown.body]));
    let document = setup.node.store.get(folo_store::Doc::Clients).to_string();
    assert!(!document.contains(key) && document.contains("key_hash"));

    let path = format!("/clients/{id}");
    let revoked = setup.ask(LOCAL, "DELETE", &path, &[], &NONE).await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    let refused = setup.with_key(key, "GET", "/state", &NONE).await;
    refused.is(401, "unauthorized");
    let again = setup.ask(LOCAL, "DELETE", &path, &[], &NONE).await;
    again.is(404, "not_found");
    setup.stop().await;
}

#[tokio::test]
async fn bad_requests_for_a_key_are_refused() {
    let setup = Setup::new("[remote_access]\nenabled = true\n");
    for body in [
        json!({}),
        json!({"name": "x", "scope": "root"}),
        json!({"name": "n".repeat(65)}),
        json!({"name": "x", "more": 1}),
        json!([]),
    ] {
        let host = [("host", "localhost")];
        let answer = setup.ask(LOCAL, "POST", "/clients", &host, &body).await;
        answer.is(400, "bad_body");
    }
    setup.stop().await;
    let source = Setup::new("role = \"source\"\n");
    let answer = source
        .ask(
            LOCAL,
            "POST",
            "/clients",
            &[("host", "localhost")],
            &json!({"name": "x"}),
        )
        .await;
    answer.is(409, "not_a_controller");
    source.stop().await;
}

/// Nobody can undo these from afar, so an admin's key isn't enough (ADR-0056).
#[tokio::test]
async fn switching_takes_somebody_at_the_computer() {
    let setup = Setup::new(REMOTE);
    let (_, admin) = setup.issue("admin").await;
    let code = json!({"code": "folo://join?v=1"});
    for (path, body) in [
        ("/sources/handover", &code),
        ("/system/join", &code),
        ("/system/leave", &json!({})),
    ] {
        let refused = setup.with_key(&admin, "POST", path, body).await;
        refused.is(403, "loopback_only");
    }
    setup.stop().await;
}

#[tokio::test]
async fn control_keys_reach_everyday_use_only() {
    let setup = Setup::new(REMOTE);
    let (_, control) = setup.issue("control").await;
    let (_, admin) = setup.issue("admin").await;
    let zone = json!({"name": "TV", "targets": [{"id": "t1", "name": "Strip"}]});
    let refused = setup.with_key(&control, "POST", "/zones", &zone).await;
    refused.is(403, "insufficient_scope");
    let made = setup.with_key(&admin, "POST", "/zones", &zone).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let refused = setup.with_key(&control, "GET", "/clients", &NONE).await;
    refused.is(403, "insufficient_scope");
    // Join requests hold the codes that an admin compares (ADR-0045)
    let requests = "/sources/join-requests";
    let refused = setup.with_key(&control, "GET", requests, &NONE).await;
    refused.is(403, "insufficient_scope");
    let listed = setup.with_key(&admin, "GET", requests, &NONE).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let shown = json!({"verification_code": "123456"});
    for answer in ["approve", "reject"] {
        let path = format!("{requests}/x/{answer}");
        let refused = setup.with_key(&control, "POST", &path, &shown).await;
        refused.is(403, "insufficient_scope");
    }

    // Anyone may see that the light output is held, and an admin releases it (ADR-0049 D10)
    let (warning, off) = ("/system/flash-warning", json!({"limiter": false}));
    let shown = setup.with_key(&control, "GET", warning, &NONE).await;
    assert_eq!(shown.body["held"], true, "{}", shown.body);
    let refused = setup.with_key(&control, "POST", warning, &off).await;
    refused.is(403, "insufficient_scope");
    assert!(setup.node.flash_warning.held());
    let answered = setup.with_key(&admin, "POST", warning, &off).await;
    assert_eq!(answered.body["held"], false, "{}", answered.body);

    // A zone's everyday settings, but not its devices nor its flash limiter
    let path = format!("/zones/{}", made.body["id"].as_str().unwrap());
    let mut zone = made.body.clone();
    zone["ambient"]["level"] = json!(0.5);
    let answer = setup.with_key(&control, "PUT", &path, &zone).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["ambient"]["level"].as_f64(), Some(0.5));
    let mut limiter = zone.clone();
    limiter["flash_limiter"]["enabled"] =
        json!(!zone["flash_limiter"]["enabled"].as_bool().unwrap());
    let mut targets = zone.clone();
    targets["targets"] = json!([]);
    for changed in [limiter, targets] {
        let answer = setup.with_key(&control, "PUT", &path, &changed).await;
        answer.is(403, "insufficient_scope");
        let answer = setup.with_key(&admin, "PUT", &path, &changed).await;
        assert_eq!(answer.status, StatusCode::OK);
        // Back, the limiter off again too, which takes the zones' revision (ADR-0049 D22)
        let revision = setup.node.store.get(folo_store::Doc::Zones)["revision"].to_string();
        let bearer = format!("Bearer {admin}");
        let headers = [("authorization", &*bearer), ("if-match", &*revision)];
        let answer = setup.ask(LAN, "PUT", &path, &headers, &zone).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    }
    setup.stop().await;
}

/// The node sends these to the Hue bridge by itself: a control key would rename an area there,
/// change its type or move its lights.
#[tokio::test]
async fn what_syncs_to_a_hue_bridge_is_an_admins_to_change() {
    let setup = Setup::new(REMOTE);
    let (_, control) = setup.issue("control").await;
    let (_, admin) = setup.issue("admin").await;
    let zone = json!({"name": "TV", "type": "screen"});
    let made = setup.with_key(&admin, "POST", "/zones", &zone).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let path = format!("/zones/{}", made.body["id"].as_str().unwrap());
    let edits = [
        ("name", json!("Party")),
        ("type", json!("music")),
        ("bounds", json!({"x": 9.0, "y": 9.0, "z": 9.0})),
    ];
    for (mode, writes) in [
        ("off", false),
        ("import", false),
        ("export", true),
        ("two_way", true),
    ] {
        let mut zone = made.body.clone();
        zone["hue_sync"]["mode"] = json!(mode);
        let linked = setup.with_key(&admin, "PUT", &path, &zone).await;
        assert_eq!(linked.status, StatusCode::OK, "{}", linked.body);
        let zone = linked.body;
        for (field, value) in &edits {
            let mut changed = zone.clone();
            changed[*field] = value.clone();
            let answer = setup.with_key(&control, "PUT", &path, &changed).await;
            let now = setup.with_key(&control, "GET", &path, &NONE).await.body;
            if writes {
                answer.is(403, "insufficient_scope");
                let message = answer.body["error"]["message"].as_str().unwrap();
                assert!(
                    message.contains(&format!("the zone's {field} ")),
                    "{message}"
                );
                assert_eq!(now[*field], zone[*field], "{mode} {field}");
            } else {
                assert_eq!(answer.status, StatusCode::OK, "{mode} {field}");
                assert_ne!(now[*field], zone[*field], "{mode} {field}");
            }
            let answer = setup.with_key(&admin, "PUT", &path, &changed).await;
            assert_eq!(answer.status, StatusCode::OK, "{mode} {field}");
            // On this machine no key is needed
            let answer = setup.ask(LOCAL, "PUT", &path, &[], &zone).await;
            assert_eq!(answer.status, StatusCode::OK, "{mode} {field}");
        }
        // What stays in FOLO is everyday use in every mode
        let mut everyday = zone.clone();
        everyday["ambient"]["level"] = json!(0.5);
        everyday["reactive"] = json!("auto");
        // The same size, as a browser writes whole numbers
        everyday["bounds"] = json!({"x": 4, "y": 4, "z": 2.5});
        let answer = setup.with_key(&control, "PUT", &path, &everyday).await;
        assert_eq!(answer.status, StatusCode::OK, "{mode}: {}", answer.body);
        // A body that leaves a synced field out sets its default, which is a change too
        if writes {
            let mut without = zone.clone();
            without.as_object_mut().unwrap().remove("type");
            let answer = setup.with_key(&control, "PUT", &path, &without).await;
            answer.is(403, "insufficient_scope");
        }
    }
    setup.stop().await;
}

#[tokio::test]
async fn the_master_key_is_an_admin_until_it_is_rotated() {
    let setup = Setup::new(REMOTE);
    let file = setup.dir.join("master-key");
    ensure_master("source", &setup.dir);
    assert!(!file.exists());
    ensure_master("controller", &setup.dir);
    let first = std::fs::read_to_string(&file).unwrap();
    ensure_master("controller", &setup.dir);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), first);
    let first = first.trim();
    let list = setup.with_key(first, "GET", "/clients", &NONE).await;
    assert_eq!(list.status, StatusCode::OK);
    std::fs::write(&file, format!("folo_c_{}\n", "x".repeat(43))).unwrap();
    let refused = setup.with_key(first, "GET", "/clients", &NONE).await;
    refused.is(401, "unauthorized");
    setup.stop().await;
}

#[tokio::test]
async fn wrong_keys_have_to_wait_and_loopback_never_does() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("control").await;
    for guess in 0..5 {
        let wrong = format!("folo_c_{guess}");
        let answer = setup.with_key(&wrong, "GET", "/state", &NONE).await;
        answer.is(401, "unauthorized");
    }
    // Even with the right key now
    let answer = setup.with_key(&key, "GET", "/state", &NONE).await;
    answer.is(429, "too_many_attempts");
    assert_eq!(answer.headers[header::RETRY_AFTER], "1");
    let local = setup.ask(LOCAL, "GET", "/state", &[], &NONE).await;
    assert_eq!(local.status, StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let answer = setup.with_key(&key, "GET", "/state", &NONE).await;
    assert_eq!(answer.status, StatusCode::OK);
    setup.stop().await;
}

/// The router on a real port, its clients taken for one on the LAN.
async fn serve(node: &Arc<Node>) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer: SocketAddr = LAN.parse().unwrap();
    let app = router(Arc::clone(node)).layer(MockConnectInfo(peer));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, server)
}

#[tokio::test]
async fn the_live_channel_takes_a_key_and_ends_with_it() {
    let setup = Setup::new(REMOTE);
    let (id, key) = setup.issue("control").await;
    let (port, server) = serve(&setup.node).await;
    let url = format!("ws://127.0.0.1:{port}/api/v1/live");
    let closed_with = |message: Option<Result<Message, _>>| match message {
        Some(Ok(Message::Close(Some(frame)))) => u16::from(frame.code),
        other => panic!("not closed: {other:?}"),
    };
    let wait = Duration::from_secs(10);
    let subscribe = || Message::Text(json!({"subscribe": ["status"]}).to_string().into());

    // Without a key first, or with a wrong one, nothing is served
    let wrong = Message::Text(json!({"auth": {"key": "folo_c_no"}}).to_string().into());
    for first in [subscribe(), wrong] {
        let (mut socket, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
        socket.send(first).await.unwrap();
        let next = tokio::time::timeout(wait, socket.next()).await.unwrap();
        assert_eq!(closed_with(next), 1008);
    }

    // In the first message, or in the request's header
    let (mut by_message, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let auth = json!({"auth": {"key": key}}).to_string();
    by_message.send(Message::Text(auth.into())).await.unwrap();
    let mut request = url.as_str().into_client_request().unwrap();
    let bearer = format!("Bearer {key}").parse().unwrap();
    request.headers_mut().insert("authorization", bearer);
    let (mut by_header, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    for socket in [&mut by_message, &mut by_header] {
        socket.send(subscribe()).await.unwrap();
        let next = tokio::time::timeout(wait, socket.next()).await.unwrap();
        let text = next.unwrap().unwrap().into_text().unwrap();
        assert!(text.contains("subscribed"), "{text}");
    }

    let path = format!("/clients/{id}");
    setup.ask(LOCAL, "DELETE", &path, &[], &NONE).await;
    for socket in [&mut by_message, &mut by_header] {
        let end = tokio::time::timeout(wait, async {
            loop {
                match socket.next().await {
                    Some(Ok(Message::Text(_) | Message::Binary(_))) => {}
                    end => return end,
                }
            }
        });
        assert_eq!(closed_with(end.await.unwrap()), 1008);
    }
    server.abort();
    setup.stop().await;
}

/// The audit lines so far that mention `what`.
fn lines(setup: &Setup, what: &str) -> Vec<String> {
    let lines = setup.node.access.lines.lock().unwrap();
    lines.iter().filter(|l| l.contains(what)).cloned().collect()
}

#[tokio::test]
async fn a_client_that_hangs_up_leaves_its_audit_line() {
    let setup = Setup::new(REMOTE);
    let (_, admin) = setup.issue("admin").await;
    let bearer = format!("Bearer {admin}");
    for (method, path, content) in [
        ("POST", "/clients", "application/json"),
        ("POST", "/library/packs", "application/zip"),
        ("DELETE", "/library/packs/a%2Fb", "application/json"),
        ("POST", "/system/restore", "application/zip"),
        ("POST", "/providers/discover", "application/json"),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header(header::HOST, "tv.local")
            .header(header::AUTHORIZATION, &bearer)
            .header(header::CONTENT_TYPE, content)
            .body(Body::from(r#"{"name": "x"}"#))
            .unwrap();
        let peer: SocketAddr = LAN.parse().unwrap();
        let app = router(Arc::clone(&setup.node)).layer(MockConnectInfo(peer));
        // Dropped after its first poll, as the server does when a client hangs up
        let mut answer = Box::pin(app.oneshot(request));
        tokio::select! {
            biased;
            _ = &mut answer => {}
            () = std::future::ready(()) => {}
        }
        drop(answer);
        let what = format!("{method} /api/v1{path} ");
        let mut found = Vec::new();
        for _ in 0..1000 {
            found = lines(&setup, &what);
            if !found.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(found.len(), 1, "{what}: {found:?}");
        // It ran to its end, rather than being cut off
        assert!(!found[0].contains("unfinished"), "{found:?}");
    }
    let clients = setup.ask(LOCAL, "GET", "/clients", &[], &NONE).await;
    assert_eq!(clients.body.as_array().unwrap().len(), 2);
    assert_eq!(lines(&setup, &admin), Vec::<String>::new());
    setup.stop().await;
}

#[tokio::test]
async fn refused_and_unfinished_requests_leave_a_line_too() {
    let setup = Setup::new(REMOTE);
    let (id, control) = setup.issue("control").await;
    setup.with_key(&control, "DELETE", "/zones/z1", &NONE).await;
    let expected = format!("audit: {id} DELETE /api/v1/zones/z1 403");
    assert_eq!(lines(&setup, "zones/z1"), [expected]);
    // Reading and everyday use leave none
    setup.with_key(&control, "GET", "/state", &NONE).await;
    setup.with_key(&control, "PUT", "/show", &json!({})).await;
    assert_eq!(lines(&setup, &id).len(), 1);
    let method = axum::http::Method::PUT;
    drop(crate::access::AuditLine::new(
        &setup.node,
        "master",
        &method,
        "/x",
    ));
    assert_eq!(lines(&setup, "/x"), ["audit: master PUT /x unfinished"]);
    setup.stop().await;
}

#[cfg(unix)]
#[test]
fn a_widened_master_key_file_is_narrowed_at_the_next_start() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("folo-master-{}", folo_store::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    ensure_master("controller", &dir);
    let file = dir.join("master-key");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    ensure_master("controller", &dir);
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn a_widened_master_key_file_is_narrowed_at_the_next_start() {
    let dir = std::env::temp_dir().join(format!("folo-master-{}", folo_store::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    ensure_master("controller", &dir);
    let file = dir.join("master-key");
    let icacls = |args: &[&str]| {
        let output = std::process::Command::new("icacls")
            .arg(&file)
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.lines().filter(|line| line.contains(":(")).count()
    };
    icacls(&["/grant", "*S-1-5-32-545:(R)", "/Q"]); // BUILTIN\Users
    assert_eq!(icacls(&[]), 2);
    ensure_master("controller", &dir);
    assert_eq!(icacls(&[]), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Only a key that isn't a client's needs the master key's file. A disk that
/// takes its time must hold up that request only, not the thread every other
/// one runs on: this test has just one.
#[tokio::test]
async fn a_slow_master_key_file_holds_up_nothing_else() {
    let setup = Arc::new(Setup::new(REMOTE));
    ensure_master("controller", &setup.dir);
    let master = std::fs::read_to_string(setup.dir.join("master-key")).unwrap();
    let (_, client) = setup.issue("control").await;
    let (held, holding) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let disk = Arc::clone(&setup.node.access.disk);
    let slow = std::thread::spawn(move || {
        let _turn = disk.lock().unwrap();
        held.send(()).unwrap();
        // Lets go by itself, so that a blocked thread fails the test
        let _ = released.recv_timeout(Duration::from_secs(10));
    });
    holding.recv().unwrap();

    let started = std::time::Instant::now();
    let asking = Arc::clone(&setup);
    let waiting = tokio::spawn(async move {
        let key = master.trim();
        asking.with_key(key, "GET", "/clients", &NONE).await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let answer = setup.with_key(&client, "GET", "/state", &NONE).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!waiting.is_finished());

    release.send(()).unwrap();
    assert_eq!(waiting.await.unwrap().status, StatusCode::OK);
    slow.join().unwrap();
    Arc::into_inner(setup).unwrap().stop().await;
}

#[tokio::test]
async fn guesses_sent_together_have_to_wait_too() {
    let setup = Arc::new(Setup::new(REMOTE));
    let mut guesses = Vec::new();
    for guess in 0..40 {
        let setup = Arc::clone(&setup);
        guesses.push(tokio::spawn(async move {
            let wrong = format!("folo_c_{guess}");
            setup.with_key(&wrong, "GET", "/state", &NONE).await.status
        }));
    }
    let mut wrong = 0;
    for guess in guesses {
        wrong += usize::from(guess.await.unwrap() == StatusCode::UNAUTHORIZED);
    }
    assert_eq!(wrong, 5);
    Arc::into_inner(setup).unwrap().stop().await;
}
