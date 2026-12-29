//! The API as the apps' own pages see it (RB-15 step 7).

use axum::http::{StatusCode, header};
use serde_json::{Value, json};

use crate::access_tests::{Answer, LAN, LOCAL, REMOTE, Setup};

const NONE: Value = Value::Null;
const APPS: [&str; 2] = ["http://tauri.localhost", "tauri://localhost"];

fn header_of<'a>(answer: &'a Answer, name: &str) -> Option<&'a str> {
    answer
        .headers
        .get(name)
        .map(|value| value.to_str().unwrap())
}

/// Whether the page at `origin` may read the answer.
fn readable(answer: &Answer, origin: &str) -> bool {
    assert_eq!(header_of(answer, "access-control-allow-credentials"), None);
    header_of(answer, "access-control-allow-origin") == Some(origin)
        && header_of(answer, "vary") == Some("origin")
}

#[tokio::test]
async fn an_app_calls_the_api_with_its_key() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("control").await;
    let bearer = format!("Bearer {key}");
    for origin in APPS {
        for peer in [LAN, LOCAL] {
            let asks = [
                ("origin", origin),
                ("access-control-request-method", "PUT"),
                (
                    "access-control-request-headers",
                    "authorization,content-type",
                ),
            ];
            let answer = setup.ask(peer, "OPTIONS", "/show", &asks, &NONE).await;
            assert_eq!(answer.status, StatusCode::NO_CONTENT);
            assert!(readable(&answer, origin));
            assert_eq!(
                header_of(&answer, "access-control-allow-methods"),
                Some("GET, POST, PUT, DELETE")
            );
            assert_eq!(
                header_of(&answer, "access-control-allow-headers"),
                Some("authorization, content-type, if-match")
            );

            let with_key = [("origin", origin), ("authorization", bearer.as_str())];
            let answer = setup.ask(peer, "GET", "/state", &with_key, &NONE).await;
            assert_eq!(answer.status, StatusCode::OK, "{origin} {peer}");
            assert!(readable(&answer, origin));
            // Errors too, so the app can say what's wrong
            let answer = setup.ask(peer, "GET", "/clients", &with_key, &NONE).await;
            answer.is(403, "insufficient_scope");
            assert!(readable(&answer, origin));
        }
    }
    setup.stop().await;
}

/// Every Tauri app has these origins, and `tauri://localhost` looks like a
/// loopback name: neither may stand in for a key.
#[tokio::test]
async fn an_app_without_a_key_gets_nothing_on_this_machine_either() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("admin").await;
    let login = json!({"key": key});
    let session = setup.ask(LAN, "POST", "/auth/login", &[], &login).await;
    let cookie = session.headers[header::SET_COOKIE].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap();
    for origin in APPS {
        for peer in [LAN, LOCAL] {
            for headers in [
                vec![("origin", origin)],
                vec![("origin", origin), ("cookie", cookie)],
                // Whatever the port, it isn't the node's own page
                vec![("origin", origin), ("host", "localhost")],
            ] {
                let host = headers.iter().any(|(name, _)| *name == "host");
                if peer == LAN && host {
                    continue;
                }
                let answer = setup.ask(peer, "GET", "/state", &headers, &NONE).await;
                answer.is(401, "unauthorized");
                assert!(readable(&answer, origin));
                let body = json!({"name": "x", "scope": "admin"});
                let answer = setup.ask(peer, "POST", "/clients", &headers, &body).await;
                answer.is(401, "unauthorized");
            }
            let open = [("origin", origin)];
            let answer = setup.ask(peer, "GET", "/health", &open, &NONE).await;
            assert_eq!(answer.status, StatusCode::OK);
        }
    }
    setup.stop().await;
}

#[tokio::test]
async fn nobody_else_is_let_in() {
    let setup = Setup::new(REMOTE);
    let (_, key) = setup.issue("admin").await;
    let bearer = format!("Bearer {key}");
    for origin in [
        "https://tauri.localhost",
        "http://tauri.localhost:8080",
        "http://tauri.localhost.evil.example",
        "http://evil.example",
        "tauri://evil",
        "null",
    ] {
        for method in ["OPTIONS", "GET"] {
            let headers = [
                ("origin", origin),
                ("authorization", bearer.as_str()),
                ("access-control-request-method", "GET"),
            ];
            let answer = setup.ask(LOCAL, method, "/state", &headers, &NONE).await;
            answer.is(403, "origin_not_allowed");
            assert_eq!(header_of(&answer, "access-control-allow-origin"), None);
        }
    }
    // The node's own pages need no CORS, and an app passes the other checks first
    let own = [("origin", "http://localhost:8777")];
    let answer = setup.ask(LOCAL, "GET", "/state", &own, &NONE).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(header_of(&answer, "access-control-allow-origin"), None);
    let asks = [
        ("origin", APPS[0]),
        ("access-control-request-method", "GET"),
        ("host", "evil.example"),
    ];
    let answer = setup.ask(LAN, "OPTIONS", "/state", &asks, &NONE).await;
    answer.is(403, "host_not_allowed");
    let answer = setup
        .ask("8.8.8.8:5000", "OPTIONS", "/state", &asks[..2], &NONE)
        .await;
    answer.is(403, "client_not_allowed");
    setup.stop().await;
}
