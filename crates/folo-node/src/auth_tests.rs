//! Sessions and approval requests as another machine sees them (RB-15 step 8).

use std::sync::Arc;
use std::time::Duration;

use axum::http::{StatusCode, header};
use folo_protocol::generated::ClientKeyRequest;
use serde_json::{Value, json};

use crate::access_tests::{Answer, LAN, LOCAL, REMOTE, Setup};
use crate::auth_api;

const NONE: Value = Value::Null;

/// The cookie a login set, as a browser sends it back.
async fn log_in(setup: &Setup, key: &str) -> String {
    let body = json!({"key": key});
    let answer = setup.ask(LAN, "POST", "/auth/login", &[], &body).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
    let cookie = answer.headers[header::SET_COOKIE].to_str().unwrap();
    for part in ["HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    cookie.split(';').next().unwrap().to_owned()
}

async fn with_cookie(setup: &Setup, cookie: &str, method: &str, path: &str) -> Answer {
    setup
        .ask(LAN, method, path, &[("cookie", cookie)], &NONE)
        .await
}

#[tokio::test]
async fn a_session_has_its_keys_scope_and_ends_on_logout() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("control").await;
    let wrong = json!({"key": "folo_c_wrong"});
    let refused = setup.ask(LAN, "POST", "/auth/login", &[], &wrong).await;
    refused.is(401, "unauthorized");
    let bad = setup.ask(LAN, "POST", "/auth/login", &[], &json!({})).await;
    bad.is(400, "bad_body");

    let session = log_in(&setup, &key).await;
    assert!(!session.contains(&key));
    let state = with_cookie(&setup, &session, "GET", "/state").await;
    assert_eq!(state.status, StatusCode::OK);
    let refused = with_cookie(&setup, &session, "GET", "/clients").await;
    refused.is(403, "insufficient_scope");

    let out = with_cookie(&setup, &session, "POST", "/auth/logout").await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    let cleared = out.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    let after = with_cookie(&setup, &session, "GET", "/state").await;
    after.is(401, "unauthorized");
    setup.stop().await;
}

#[tokio::test]
async fn a_session_ends_with_its_key() {
    let setup = Setup::new(REMOTE);
    let (id, key) = setup.issue("admin").await;
    let session = log_in(&setup, &key).await;
    let path = format!("/clients/{id}");
    let revoked = with_cookie(&setup, &session, "DELETE", &path).await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    let after = with_cookie(&setup, &session, "GET", "/state").await;
    after.is(401, "unauthorized");
    setup.stop().await;
}

#[tokio::test]
async fn a_session_serves_the_nodes_own_origin_only() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("control").await;
    let session = log_in(&setup, &key).await;
    // Cookies go to every port of a host, so the port counts
    for (origin, status) in [
        ("http://tv.local:8777", 200),
        ("http://tv.local:9999", 403),
        ("http://tv.local", 403),
        ("http://evil.example", 403),
    ] {
        let headers = [("cookie", session.as_str()), ("origin", origin)];
        let answer = setup.ask(LAN, "GET", "/state", &headers, &NONE).await;
        assert_eq!(answer.status.as_u16(), status, "{origin}");
    }
    setup.stop().await;
}

/// A request for a key from the LAN, waiting on its own task.
fn ask_for_key(setup: &Arc<Setup>, id: &'static str) -> tokio::task::JoinHandle<Answer> {
    let setup = Arc::clone(setup);
    tokio::spawn(async move {
        let body = json!({"name": "Home Assistant", "request_id": id});
        setup.ask(LAN, "POST", "/auth/requests", &[], &body).await
    })
}

/// The waiting requests, once there are `count`.
async fn waiting(setup: &Setup, count: usize) -> Value {
    for _ in 0..500 {
        let list = setup.ask(LOCAL, "GET", "/auth/requests", &[], &NONE).await;
        if list.body.as_array().unwrap().len() == count {
            return list.body;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never {count} waiting requests");
}

async fn decide(setup: &Setup, path: &str, body: &Value) -> Answer {
    let path = format!("/auth/requests/{path}");
    setup.ask(LOCAL, "POST", &path, &[], body).await
}

#[tokio::test]
async fn an_admin_approves_or_rejects_a_waiting_client() {
    let setup = Arc::new(Setup::new(REMOTE));
    let (first, second) = (ask_for_key(&setup, "ABCD-1"), ask_for_key(&setup, "ABCD-2"));
    let list = waiting(&setup, 2).await;
    for request in list.as_array().unwrap() {
        serde_json::from_value::<ClientKeyRequest>(request.clone()).expect("a ClientKeyRequest");
        assert_eq!(request["name"], "Home Assistant");
        assert_eq!(request["address"], "192.168.1.20");
    }
    // A taken id, and a third request from this address
    let same = ask_for_key(&setup, "ABCD-1").await.unwrap();
    same.is(409, "request_pending");
    let third = ask_for_key(&setup, "ABCD-3").await.unwrap();
    third.is(429, "too_many_requests");

    let bad = decide(&setup, "ABCD-1/approve", &json!({"scope": "root"})).await;
    bad.is(400, "bad_body");
    let approved = decide(&setup, "ABCD-1/approve", &NONE).await;
    assert_eq!(approved.status, StatusCode::NO_CONTENT, "{}", approved.body);
    let result = first.await.unwrap().body;
    assert_eq!(result["state"], "approved");
    let key = result["key"].as_str().unwrap();
    let state = setup.with_key(key, "GET", "/state", &NONE).await;
    assert_eq!(state.status, StatusCode::OK);
    let refused = setup.with_key(key, "GET", "/auth/requests", &NONE).await;
    refused.is(403, "insufficient_scope");

    let rejected = decide(&setup, "ABCD-2/reject", &NONE).await;
    assert_eq!(rejected.status, StatusCode::NO_CONTENT);
    let result = second.await.unwrap().body;
    assert_eq!(result, json!({"state": "rejected"}));
    waiting(&setup, 0).await;
    decide(&setup, "ABCD-1/approve", &NONE)
        .await
        .is(404, "not_found");
    Arc::into_inner(setup).unwrap().stop().await;
}

#[tokio::test]
async fn requests_end_unanswered_or_when_the_client_hangs_up() {
    let setup = Arc::new(Setup::new(REMOTE));
    let ip = "192.168.1.20".parse().unwrap();
    let ttl = Duration::from_millis(50);
    let answer = auth_api::wait(&setup.node, ip, "HA", "ABCD", ttl).await;
    let bytes = axum::body::to_bytes(answer.into_body(), 1024)
        .await
        .unwrap();
    assert_eq!(&bytes[..], br#"{"state":"expired"}"#);

    let gone = ask_for_key(&setup, "ABCD-4");
    waiting(&setup, 1).await;
    gone.abort();
    waiting(&setup, 0).await;
    decide(&setup, "ABCD-4/approve", &NONE)
        .await
        .is(404, "not_found");
    // No key was made for either
    let clients = setup.ask(LOCAL, "GET", "/clients", &[], &NONE).await;
    assert_eq!(clients.body, json!([]));

    for id in ["abc", "with space", "a/bcd"] {
        let body = json!({"name": "HA", "request_id": id});
        let answer = setup.ask(LAN, "POST", "/auth/requests", &[], &body).await;
        answer.is(400, "bad_body");
    }
    let _ = gone.await;
    Arc::into_inner(setup).unwrap().stop().await;
}

#[tokio::test]
async fn remote_access_is_written_to_node_toml_and_waits_for_a_restart() {
    let setup = Setup::new(REMOTE);
    let file = setup.node.place.folders.settings_file();
    std::fs::write(&file, format!("# mine\n{REMOTE}")).unwrap();
    let (_, control) = setup.issue("control").await;
    let (_, admin) = setup.issue("admin").await;
    let now = setup.ask(LOCAL, "GET", "/system", &[], &NONE).await.body;
    assert_eq!(now["restart_required"], json!([]));

    let mut wanted = now.clone();
    wanted["remote_access"]["allowed_hosts"] = json!(["tv.local", "den"]);
    let refused = setup.with_key(&control, "PUT", "/system", &wanted).await;
    refused.is(403, "insufficient_scope");
    // Hosts count at once
    let answer = setup.with_key(&admin, "PUT", "/system", &wanted).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body, wanted);
    let host = [("host", "den:8777")];
    let answer = setup.ask(LAN, "GET", "/health", &host, &NONE).await;
    assert_eq!(answer.status, StatusCode::OK);

    // Turning it off waits: the LAN is served until then, and it can be taken back
    wanted["remote_access"]["enabled"] = json!(false);
    let answer = setup.with_key(&admin, "PUT", "/system", &wanted).await;
    assert_eq!(answer.body["remote_access"]["enabled"], false);
    let waiting = json!(["remote_access.enabled"]);
    assert_eq!(answer.body["restart_required"], waiting);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("# mine\n"), "{text}");
    assert!(text.contains("enabled = false"), "{text}");
    wanted["remote_access"]["enabled"] = json!(true);
    let answer = setup.with_key(&admin, "PUT", "/system", &wanted).await;
    assert_eq!(answer.body, wanted);

    // What the desktop app and the service will change
    let mut sign_in = wanted.clone();
    sign_in["start_at_sign_in"] = json!(true);
    let remote = setup.with_key(&admin, "PUT", "/system", &sign_in).await;
    remote.is(403, "loopback_only");
    let local = setup.ask(LOCAL, "PUT", "/system", &[], &sign_in).await;
    local.is(501, "not_implemented");
    for host in ["http://tv.local", "tv.local:8777", ""] {
        let mut bad = wanted.clone();
        bad["remote_access"]["allowed_hosts"] = json!([host]);
        let answer = setup.ask(LOCAL, "PUT", "/system", &[], &bad).await;
        answer.is(400, "bad_body");
    }
    let empty = setup.ask(LOCAL, "PUT", "/system", &[], &json!({})).await;
    empty.is(400, "bad_body");
    setup.stop().await;
}

#[tokio::test]
async fn a_key_can_only_push_out_its_own_sessions() {
    let setup = Setup::new(REMOTE);
    let (_, admin) = setup.issue("admin").await;
    let (_, control) = setup.issue("control").await;
    let admins = log_in(&setup, &admin).await;
    let first = log_in(&setup, &control).await;
    for _ in 0..32 {
        log_in(&setup, &control).await;
    }
    let state = with_cookie(&setup, &admins, "GET", "/state").await;
    assert_eq!(state.status, StatusCode::OK);
    let state = with_cookie(&setup, &first, "GET", "/state").await;
    state.is(401, "unauthorized");
    setup.stop().await;
}

#[tokio::test]
async fn what_a_variable_or_a_flag_fixes_stays() {
    let setup = Setup::new(REMOTE);
    let file = setup.node.place.folders.settings_file();
    std::fs::write(&file, REMOTE).unwrap();
    let mut wanted = setup.ask(LOCAL, "GET", "/system", &[], &NONE).await.body;
    wanted["remote_access"]["allowed_hosts"] = json!(["tv.local", "flag"]);
    let by = |setting, name, value| folo_settings::Override {
        setting,
        source: folo_settings::Source::Flag,
        name,
        value,
    };
    setup.node.settings().overrides = vec![
        by("remote_access.enabled", "--remote-access", json!(true)),
        by(
            "remote_access.allowed_hosts",
            "--allowed-host",
            json!(["tv.local", "flag"]),
        ),
    ];
    let mut off = wanted.clone();
    off["remote_access"]["enabled"] = json!(false);
    let mut fewer = wanted.clone();
    fewer["remote_access"]["allowed_hosts"] = json!([]);
    for (body, name) in [(off, "--remote-access"), (fewer, "--allowed-host")] {
        let answer = setup.ask(LOCAL, "PUT", "/system", &[], &body).await;
        answer.is(409, "overridden");
        assert_eq!(answer.body["error"]["details"]["by"], name);
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), REMOTE);

    // Another host goes into the file, and the flag's only if it was there
    let mut more = wanted.clone();
    more["remote_access"]["allowed_hosts"] = json!(["tv.local", "flag", "den"]);
    let answer = setup.ask(LOCAL, "PUT", "/system", &[], &more).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains(r#"allowed_hosts = ["tv.local", "den"]"#),
        "{text}"
    );
    setup.stop().await;
}

#[tokio::test]
async fn ipv6_clients_cant_take_every_place() {
    let setup = Arc::new(Setup::new(REMOTE));
    let mut tasks = Vec::new();
    for i in 1..=8 {
        let setup = Arc::clone(&setup);
        tasks.push(tokio::spawn(async move {
            // From two networks: a machine has an address in each
            let network = if i % 2 == 0 { "fd00" } else { "fe80" };
            let peer = format!("[{network}::{i}]:5000");
            let body = json!({"name": "x", "request_id": format!("many-{i}")});
            setup.ask(&peer, "POST", "/auth/requests", &[], &body).await
        }));
    }
    waiting(&setup, 8).await;
    let body = json!({"name": "x", "request_id": "many-9"});
    let ninth = setup
        .ask("[fd00::9]:5000", "POST", "/auth/requests", &[], &body)
        .await;
    ninth.is(429, "too_many_requests");
    // A client on IPv4 still gets its place
    let real = ask_for_key(&setup, "real");
    waiting(&setup, 9).await;
    tasks.push(real);
    for task in tasks {
        task.abort();
        let _ = task.await;
    }
    Arc::into_inner(setup).unwrap().stop().await;
}

#[tokio::test]
async fn an_admin_who_hangs_up_while_approving_leaves_an_audit_line() {
    let setup = Arc::new(Setup::new(REMOTE));
    let (admin, key) = setup.issue("admin").await;
    let client = ask_for_key(&setup, "ABCD");
    waiting(&setup, 1).await;
    let body = json!({"scope": "admin"});
    {
        let approving = setup.with_key(&key, "POST", "/auth/requests/ABCD/approve", &body);
        tokio::pin!(approving);
        tokio::select! {
            biased;
            _ = &mut approving => {}
            () = std::future::ready(()) => {}
        }
    }
    let result = client.await.unwrap().body;
    assert_eq!(result["state"], "approved");
    let expected = format!("audit: {admin} POST /api/v1/auth/requests/ABCD/approve 204");
    for _ in 0..500 {
        if setup.node.access.lines.lock().unwrap().contains(&expected) {
            Arc::into_inner(setup).unwrap().stop().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no audit line for the approval");
}

#[tokio::test]
async fn logins_leave_audit_lines_without_the_key() {
    let setup = Setup::new(REMOTE);
    let (id, key) = setup.issue("control").await;
    log_in(&setup, &key).await;
    let wrong = json!({"key": "folo_c_wrong"});
    setup.ask(LAN, "POST", "/auth/login", &[], &wrong).await;
    let lines = setup.node.access.lines.lock().unwrap().clone();
    let expected = [
        format!("audit: {id} POST /api/v1/auth/login 204"),
        "audit: nobody POST /api/v1/auth/login 401".to_owned(),
    ];
    assert_eq!(lines[lines.len() - 2..], expected);
    assert!(!lines.iter().any(|line| line.contains("folo_c_")));
    setup.stop().await;
}

#[tokio::test]
async fn a_lan_name_needs_a_key_on_this_machine_too() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("control").await;
    let body = json!({"name": "x", "scope": "admin"});
    for (host, origin) in [
        ("test.local:8777", "http://test.local:8777"),
        ("192.168.1.9:8777", "http://192.168.1.9:8777"),
        ("localhost:8777", "http://test.local:8777"),
        ("test:8777", "http://localhost:8777"),
    ] {
        let headers = [("host", host), ("origin", origin)];
        let answer = setup.ask(LOCAL, "POST", "/clients", &headers, &body).await;
        answer.is(401, "unauthorized");
    }
    let bearer = format!("Bearer {key}");
    let headers = [("host", "test.local:8777"), ("authorization", &bearer)];
    let answer = setup.ask(LOCAL, "GET", "/state", &headers, &NONE).await;
    assert_eq!(answer.status, StatusCode::OK);
    for origin in ["http://localhost:5173", "http://127.0.0.1:8777"] {
        let headers = [("host", "localhost:8777"), ("origin", origin)];
        let answer = setup.ask(LOCAL, "GET", "/clients", &headers, &NONE).await;
        assert_eq!(answer.status, StatusCode::OK, "{origin}");
    }
    setup.stop().await;
}

#[tokio::test]
async fn a_session_in_use_gets_its_cookie_again() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("control").await;
    let session = log_in(&setup, &key).await;
    let answer = with_cookie(&setup, &session, "GET", "/state").await;
    assert!(answer.headers.get(header::SET_COOKIE).is_none());

    // Once a day, whatever the answer is
    setup.node.access.a_day_passes();
    let answer = with_cookie(&setup, &session, "GET", "/clients").await;
    answer.is(403, "insufficient_scope");
    let cookie = answer.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with(&format!("{session};")));
    // It outlives a session of 30 unused days
    for part in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=2678400"] {
        assert!(cookie.contains(part), "{part}");
    }
    let answer = with_cookie(&setup, &session, "GET", "/state").await;
    assert!(answer.headers.get(header::SET_COOKIE).is_none());

    // Not to another site, a client that used its key, or one logging out
    setup.node.access.a_day_passes();
    let headers = [("cookie", session.as_str()), ("origin", "http://tv.local")];
    let answer = setup.ask(LAN, "GET", "/state", &headers, &NONE).await;
    answer.is(403, "origin_not_allowed");
    assert!(answer.headers.get(header::SET_COOKIE).is_none());
    let bearer = format!("Bearer {key}");
    let headers = [("cookie", session.as_str()), ("authorization", &bearer)];
    let answer = setup.ask(LAN, "GET", "/state", &headers, &NONE).await;
    assert!(answer.headers.get(header::SET_COOKIE).is_none());
    let out = with_cookie(&setup, &session, "POST", "/auth/logout").await;
    let cookies: Vec<_> = out.headers.get_all(header::SET_COOKIE).iter().collect();
    assert_eq!(cookies.len(), 1);
    assert!(cookies[0].to_str().unwrap().contains("Max-Age=0"));
    setup.stop().await;
}

#[tokio::test]
async fn a_change_that_cant_be_applied_leaves_node_toml_as_it_was() {
    for before in [Some(format!("# mine\n{REMOTE}")), None] {
        let setup = Setup::new(REMOTE);
        let file = setup.node.place.folders.settings_file();
        let data = setup.node.place.folders.data.clone();
        if let Some(text) = &before {
            std::fs::write(&file, text).unwrap();
        }
        let now = setup.ask(LOCAL, "GET", "/system", &[], &NONE).await.body;
        let mut wanted = now.clone();
        wanted["remote_access"]["allowed_hosts"] = json!(["tv.local", "den"]);
        // The reload reads both of these
        for broken in ["secrets.json", "zones.json"] {
            let broken = data.join(broken);
            std::fs::write(&broken, "[]").unwrap();
            let answer = setup.ask(LOCAL, "PUT", "/system", &[], &wanted).await;
            answer.is(422, "reload_failed");
            assert_eq!(std::fs::read_to_string(&file).ok(), before);
            let still = setup.ask(LOCAL, "GET", "/system", &[], &NONE).await;
            assert_eq!(still.body, now);
            std::fs::remove_file(&broken).unwrap();
        }
        // Once they can be read, the same change goes through
        let answer = setup.ask(LOCAL, "PUT", "/system", &[], &wanted).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        assert_eq!(answer.body, wanted);
        assert!(std::fs::read_to_string(&file).unwrap().contains("den"));
        setup.stop().await;
    }
}
