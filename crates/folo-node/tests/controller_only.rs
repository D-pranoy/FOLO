//! The controller-only build of the Docker image (ADR-0055 D1, RB-22 step 1):
//! `cargo test -p folo-node --no-default-features --test controller_only`.
#![cfg(not(feature = "local-source"))]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use folo_node::client;
use serde_json::{Value, json};

/// A fresh home, removed afterwards.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("folo-controller-{}", folo_store::new_id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A node that is killed with its test.
struct Running(Child, u16);

impl Running {
    /// A controller on `home`, once it answers its health check.
    fn start(home: &Home) -> Self {
        let port = free_port();
        let node = folo(&home.0, &[])
            .env("FOLO_LISTEN_PORT", port.to_string())
            // Even when a setting asks for the local source
            .env("FOLO_LOCAL_SOURCE_ENABLED", "on")
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let node = Self(node, port);
        let deadline = Instant::now() + Duration::from_secs(60);
        while node.folo(home, &["health"]).0 != 0 {
            assert!(Instant::now() < deadline, "the node doesn't start");
            std::thread::sleep(Duration::from_millis(100));
        }
        node
    }

    /// A command beside the running node: its status and what it printed.
    fn folo(&self, home: &Home, args: &[&str]) -> (i32, String) {
        let mut command = folo(&home.0, args);
        command.env("FOLO_LISTEN_PORT", self.1.to_string());
        let output = command.output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (output.status.code().unwrap(), said)
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        body: Option<&str>,
    ) -> (u16, Value) {
        let path = format!("/api/v1{path}");
        let (status, text) = client::request_with_key(self.1, method, &path, key, body).unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `folo <args>` as in the image: the home comes from `FOLO_HOME`.
fn folo(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_folo"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("FOLO_") {
            command.env_remove(name);
        }
    }
    command
        .args(args)
        .current_dir(home)
        .env("FOLO_HOME", home)
        .stdin(Stdio::null());
    command
}

fn output(home: &Path, args: &[&str]) -> (i32, String) {
    let Output { status, stderr, .. } = folo(home, args).output().unwrap();
    (
        status.code().unwrap(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn it_runs_as_a_controller_and_starts_no_worker() {
    let home = Home::new();
    let port = free_port().to_string();
    assert_eq!(output(&home.0, &["health", "--port", &port]).0, 1);

    let node = Running::start(&home);
    let (_, key) = node.folo(&home, &["token", "show"]);
    let (code, status) = node.folo(&home, &["status", "--json"]);
    assert_eq!(code, 0, "{status}");
    let status: Value = serde_json::from_str(&status).unwrap();
    assert_eq!(
        (&status["running"], &status["role"]),
        (&json!(true), &json!("controller"))
    );
    for worker in ["folo-source", "folo-capture"] {
        assert_eq!(status["workers"][worker]["state"], "stopped", "{status}");
        assert_eq!(status["workers"][worker]["restarts"], 0, "{status}");
    }
    assert_eq!(node.call("GET", "/sources/local", Some(&key), None).0, 404);
    // A new zone doesn't wait for a source this node can't have (ADR-0055 D12)
    let (code, zone) = node.call("POST", "/zones", Some(&key), Some(r#"{"name": "Desk"}"#));
    assert_eq!(code, 201, "{zone}");
    assert_eq!(zone["surfaces"][0]["role"], "canvas.room");
    assert_eq!(zone["surfaces"][0]["sources"], json!([]), "{zone}");

    let log = std::fs::read_to_string(home.0.join("logs/folo.log")).unwrap();
    assert!(log.contains("local_source.enabled is ignored"), "{log}");

    // The first start says how to go on; the key is in no log (ADR-0055 D5)
    assert!(
        log.contains("docker exec <container> folo token show"),
        "{log}"
    );
    assert!(log.contains("remote access is off"), "{log}");
    assert!(key.starts_with("folo_c_"), "a key");
    assert!(!log.contains(&key) && !log.contains("folo_c_"));
}

/// A proxy on the same machine makes every stranger a loopback client, with a
/// loopback `Host` when it sets one, as `client` sends it here (ADR-0055 D8).
#[test]
fn loopback_clients_need_a_key_and_the_commands_send_it() {
    let home = Home::new();
    let node = Running::start(&home);
    for (method, path, body) in [
        ("GET", "/state", None),
        ("GET", "/info", None),
        ("GET", "/clients", None),
        ("GET", "/system/status", None),
        ("GET", "/system/backup", None),
        ("POST", "/system/reload", Some("{}")),
        (
            "POST",
            "/clients",
            Some(r#"{"name": "x", "scope": "admin"}"#),
        ),
        ("POST", "/sources/invites", Some("{}")),
    ] {
        let (status, answer) = node.call(method, path, None, body);
        assert_eq!(status, 401, "{method} {path}: {answer}");
    }
    // The health check needs none, and says nothing but that it is up
    let health = node.call("GET", "/health", None, None);
    assert_eq!(health, (200, json!({"status": "ok"})));
    // Nor is loopback the capture agent's any more
    let (status, answer) = node.call("GET", "/capture-link", None, None);
    assert_eq!(
        (status, &answer["error"]["code"]),
        (403, &json!("loopback_only"))
    );

    // The commands read the key from the node's files
    let (_, key) = node.folo(&home, &["token", "show"]);
    assert_eq!(node.folo(&home, &["status"]).0, 0);
    assert_eq!(node.folo(&home, &["reload"]).0, 0);
    assert_eq!(node.call("GET", "/state", Some(&key), None).0, 200);
    // What was for the machine's owner takes an admin's key
    let control = Some(r#"{"name": "x", "scope": "control"}"#);
    let (status, made) = node.call("POST", "/clients", Some(&key), control);
    assert_eq!(status, 201);
    let control = made["key"].as_str();
    assert_eq!(node.call("GET", "/state", control, None).0, 200);
    assert_eq!(node.call("GET", "/system/status", control, None).0, 403);
    // Also those that came with other branches
    assert_eq!(node.folo(&home, &["identity"]).0, 0);
    let answered = node.folo(&home, &["flash-warning", "--limiter", "on"]);
    assert_eq!(answered.0, 0, "{}", answered.1);
    // It can't become what it wouldn't start as, and stays a controller
    let switch = Some(r#"{"code": "folo://join", "become_source": true}"#);
    let (status, answer) = node.call("POST", "/system/join", Some(&key), switch);
    assert_eq!(
        (status, &answer["error"]["code"]),
        (409, &json!("controller_only"))
    );
    // A rotated key counts at once, for the commands too
    assert_eq!(node.folo(&home, &["token", "rotate"]).0, 0);
    assert_eq!(node.call("GET", "/state", Some(&key), None).0, 401);
    assert_eq!(node.folo(&home, &["status"]).0, 0);
}

#[test]
fn it_refuses_what_needs_an_engine() {
    let home = Home::new();
    let (status, said) = output(&home.0, &["--role", "source"]);
    assert_eq!(status, 1, "{said}");
    assert!(said.contains("can't be a source"), "{said}");

    let (status, said) = output(&home.0, &["--demo"]);
    assert_eq!(status, 2, "{said}");
    assert!(said.contains("no demo mode"), "{said}");

    std::fs::write(home.0.join("studio.json"), b"{}").unwrap();
    let (status, said) = output(&home.0, &["config", "import"]);
    assert_eq!(status, 1, "{said}");
    assert!(said.contains("make a backup"), "{said}");
}
