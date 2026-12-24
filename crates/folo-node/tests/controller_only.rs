//! The controller-only build of the Docker image (ADR-0055 D1, RB-22 step 1):
//! `cargo test -p folo-node --no-default-features --test controller_only`.
#![cfg(not(feature = "local-source"))]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use folo_node::client;
use serde_json::Value;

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
struct Running(Child);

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
    let port = free_port();
    let port_text = port.to_string();
    let health = || folo(&home.0, &["health", "--port", &port_text]).output();
    assert_eq!(health().unwrap().status.code(), Some(1));

    // Even when a setting asks for the local source
    let node = folo(&home.0, &["--port", &port_text])
        .env("FOLO_LOCAL_SOURCE_ENABLED", "on")
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _node = Running(node);
    let deadline = Instant::now() + Duration::from_secs(60);
    while health().unwrap().status.code() != Some(0) {
        assert!(Instant::now() < deadline, "the node doesn't start");
        std::thread::sleep(Duration::from_millis(100));
    }

    let get = |path: &str| client::request(port, "GET", &format!("/api/v1{path}"), None).unwrap();
    let status: Value = serde_json::from_str(&get("/system/status").1).unwrap();
    assert_eq!(status["role"], "controller");
    for worker in ["folo-source", "folo-capture"] {
        assert_eq!(status["workers"][worker]["state"], "stopped", "{status}");
        assert_eq!(status["workers"][worker]["restarts"], 0, "{status}");
    }
    assert_eq!(get("/sources/local").0, 404);

    let log = std::fs::read_to_string(home.0.join("logs/folo.log")).unwrap();
    assert!(log.contains("local_source.enabled is ignored"), "{log}");

    // The first start says how to go on; the key is in no log (ADR-0055 D5)
    assert!(
        log.contains("docker exec <container> folo token show"),
        "{log}"
    );
    assert!(log.contains("remote access is off"), "{log}");
    let shown = folo(&home.0, &["token", "show"]).output().unwrap();
    let key = String::from_utf8(shown.stdout).unwrap();
    assert!(key.starts_with("folo_c_"), "a key");
    assert!(!log.contains(key.trim()) && !log.contains("folo_c_"));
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
