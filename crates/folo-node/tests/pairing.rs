//! Pairing by invite end to end (RB-16 steps 1 to 3, ADR-0040): `folo`
//! processes on loopback, each with a home and port of its own, and a client
//! made here for what a `folo` never sends.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use folo_identity::Identity;
use folo_node::client;
use folo_pairing::invite::Invite;
use folo_pairing::noise::{Channel, Initiator};
use folo_protocol::generated::{JoinResult, Welcome};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const FOLO: &str = env!("CARGO_BIN_EXE_folo");
const WAIT: Duration = Duration::from_secs(60);

/// A fresh home, removed afterwards.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("folo-pairing-{}", folo_store::new_id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.0.join("logs").join("folo.log")).unwrap_or_default()
    }

    fn secrets(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.0.join("secrets.json")).unwrap()).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// `folo` in `home` without the caller's `FOLO_*` variables, and without a
/// `PATH`, so that it finds no effect engine.
fn folo(home: &Path) -> Command {
    let mut command = Command::new(FOLO);
    command.arg("--home").arg(home).current_dir(home);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("FOLO_") {
            command.env_remove(name);
        }
    }
    command.env("PATH", "").stdin(Stdio::null());
    command
}

/// A running node, killed on drop.
struct Node {
    process: Child,
    port: u16,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Node {
    fn spawn(home: &Home, role: &str, port: u16, variables: &[(&str, &str)]) -> Self {
        let process = folo(&home.0)
            .args(["run", "--role", role, "--port", &port.to_string()])
            .args([
                "--local-source",
                "off",
                "--discovery",
                "off",
                "--log-level",
                "debug",
            ])
            .envs(variables.iter().copied())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self { process, port }
    }

    fn start(home: &Home, role: &str, port: u16, variables: &[(&str, &str)]) -> Self {
        let node = Self::spawn(home, role, port, variables);
        assert!(
            node.is_the_one_that_answers(home),
            "another node has port {port}"
        );
        node
    }

    /// A node on any free port.
    fn anywhere(home: &Home, role: &str) -> Self {
        loop {
            let node = Self::spawn(home, role, free_port(), &[]);
            if node.is_the_one_that_answers(home) {
                return node;
            }
        }
    }

    /// Whether this node is the one that answers on its port. A test picks a free
    /// port and lets go of it, so another test's node can have taken it: this one
    /// ends then, and the test would talk to the other without noticing.
    fn is_the_one_that_answers(&self, home: &Home) -> bool {
        let folder = home.0.file_name().unwrap().to_string_lossy();
        until("the node answers", || {
            client::request(self.port, "GET", "/api/v1/health", None).is_ok()
        });
        let (_, status) = self.call("GET", "/system/status", &Value::Null);
        status["home"].as_str().unwrap().ends_with(&*folder)
    }

    fn controller(home: &Home) -> Self {
        Self::anywhere(home, "controller")
    }

    fn source(home: &Home) -> Self {
        Self::anywhere(home, "source")
    }

    fn call(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let body = (method != "GET").then(|| body.to_string());
        let path = format!("/api/v1{path}");
        let (status, answer) = client::request(self.port, method, &path, body.as_deref()).unwrap();
        (status, serde_json::from_str(&answer).unwrap_or(Value::Null))
    }

    fn invite(&self, request: &Value) -> String {
        let (status, invite) = self.call("POST", "/sources/invites", request);
        assert_eq!(status, 201, "{invite}");
        invite["code"].as_str().unwrap().to_owned()
    }

    fn sources(&self) -> Vec<Value> {
        let (_, document) = self.call("GET", "/sources", &Value::Null);
        document["sources"].as_array().unwrap().clone()
    }

    fn status(&self) -> Value {
        self.call("GET", "/system/status", &Value::Null).1
    }

    fn join(&self, home: &Home, code: &str) -> Output {
        // On standard input, as people should
        let port = self.port.to_string();
        let mut command = folo(&home.0);
        command.args(["join", "--port", &port]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{code}").unwrap();
        drop(input);
        child.wait_with_output().unwrap()
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How often a source linked, by the controller's log.
fn links(controller: &Home) -> usize {
    controller.log().matches(" linked\"").count()
}

/// Neither a code nor its secret is in the log.
fn assert_no_secret(home: &Home, code: &str) {
    let secret = code.split("&s=").nth(1).unwrap().split('&').next().unwrap();
    let log = home.log();
    assert_ne!(log, "");
    // The messages don't repeat what they found
    assert!(!log.contains(secret), "the log holds an invite's secret");
    assert!(!log.contains("folo://join"), "the log holds a code");
}

#[test]
fn a_source_joins_by_invite_once_and_links_again_after_a_loss() {
    let (controller_home, source_home, late_home) = (Home::new(), Home::new(), Home::new());
    let controller = Node::controller(&controller_home);
    let source = Node::source(&source_home);
    let code = controller.invite(&json!({}));

    let joined = source.join(&source_home, &code);
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    assert!(String::from_utf8_lossy(&joined.stdout).starts_with("paired with"));
    let status = source.status();
    let sources = controller.sources();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0]["id"], status["id"]);
    assert_eq!(sources[0]["role"], "owner");
    assert_eq!(status["pairing"]["owner"], controller.status()["id"]);
    assert_eq!(controller.status()["pairing"]["sources"], 1);
    let secrets = source_home.secrets();
    assert!(
        secrets["pairing"].get("invite").is_none(),
        "the used invite is gone"
    );
    assert_eq!(sources[0]["public_key"], secrets["identity"]["public_key"]);

    // The pinned key isn't a client's to change
    let path = format!("/sources/{}", sources[0]["id"].as_str().unwrap());
    let (status, put) = controller.call("PUT", &path, &json!({"name": "TV", "public_key": "AAAA"}));
    assert_eq!((status, &put["name"]), (200, &json!("TV")));
    assert_eq!(put["public_key"], sources[0]["public_key"]);

    // The same invite again, from another machine
    let late = Node::source(&late_home);
    let refused = late.join(&late_home, &code);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("refused the invite"));
    assert_eq!(controller.sources().len(), 1);
    assert_eq!(late.status()["pairing"]["owner"], "");
    until("the late source drops the invite", || {
        late_home.secrets()["pairing"].get("invite").is_none()
    });

    // The controller goes away and comes back
    assert_eq!(links(&controller_home), 1);
    let port = controller.port;
    drop(controller);
    let controller = Node::start(&controller_home, "controller", port, &[]);
    until("the source links again", || links(&controller_home) == 2);

    // A source taken out of sources.json loses its link, and isn't let in again
    std::fs::write(controller_home.0.join("sources.json"), "{}").unwrap();
    assert_eq!(controller.call("POST", "/system/reload", &json!({})).0, 200);
    until("the link ends", || {
        controller_home.log().contains("isn't paired any more")
    });
    until("the source is refused", || {
        controller_home.log().contains("it isn't paired\"")
    });
    assert_eq!(controller.sources().len(), 0);

    // It can be paired again by its owner's new invite
    let again = controller.invite(&json!({}));
    let joined = source.join(&source_home, &again);
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    assert_eq!(controller.sources().len(), 1);
    for (home, code) in [
        (&controller_home, &code),
        (&source_home, &code),
        (&late_home, &code),
        (&controller_home, &again),
        (&source_home, &again),
    ] {
        assert_no_secret(home, code);
    }
}

/// A source whose controller is gone for good forgets it at the machine, and
/// keeps its identity.
#[test]
fn pair_reset_lets_a_source_join_another_controller() {
    let (lost_home, new_home, source_home) = (Home::new(), Home::new(), Home::new());
    let reset = || {
        let output = folo(&source_home.0)
            .args(["pair", "reset"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.code(), said)
    };
    assert_eq!(reset().0, Some(0), "nothing to forget");
    assert_eq!(
        std::fs::read_dir(&source_home.0).unwrap().count(),
        0,
        "or to make"
    );

    let lost = Node::controller(&lost_home);
    let source = Node::source(&source_home);
    let joined = source.join(&source_home, &lost.invite(&json!({})));
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    let id = source.status()["id"].clone();
    until("the configuration is kept", || {
        source_home.0.join("source-config.json").exists()
    });
    drop(lost);
    let new = Node::controller(&new_home);
    let refused = source.join(&source_home, &new.invite(&json!({})));
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("folo pair reset"));

    assert_eq!(reset().0, Some(3), "not while the node runs");
    drop(source);
    let kept = source_home.0.join("source-config.json");
    assert!(kept.exists(), "what the lost controller sent");
    let (status, said) = reset();
    assert_eq!(status, Some(0));
    assert!(said.starts_with("forgot controller"), "{said}");
    assert!(!kept.exists());
    assert!(source_home.secrets().get("pairing").is_none());
    assert_eq!(reset(), (Some(0), "not paired\n".into()));

    let source = Node::source(&source_home);
    assert_eq!(source.status()["id"], id);
    let joined = source.join(&source_home, &new.invite(&json!({})));
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    assert_eq!(new.sources()[0]["id"], id);
}

/// Unpairing lasts: over a restart too, and until a new invite.
#[test]
fn unpaired_sources_and_cancelled_invites_are_out() {
    let (controller_home, source_home) = (Home::new(), Home::new());
    let controller = Node::controller(&controller_home);
    let source = Node::source(&source_home);
    let delete = |node: &Node, path: &str| {
        let (status, body) = node.call("DELETE", path, &json!({}));
        (status, body["error"]["code"].clone())
    };
    let missing = (404, json!("not_found"));

    let cancelled = controller.invite(&json!({"uses": 2}));
    let (_, listed) = controller.call("GET", "/sources/invites", &Value::Null);
    assert_eq!(
        (listed[0]["uses"].as_u64(), listed[1].is_null()),
        (Some(2), true)
    );
    assert_eq!(listed[0].as_object().unwrap().len(), 3, "no code");
    let invite = format!("/sources/invites/{}", listed[0]["id"].as_str().unwrap());
    assert_eq!(delete(&controller, &invite).0, 204);
    assert_eq!(delete(&controller, &invite), missing);
    let refused = source.join(&source_home, &cancelled);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");

    let code = controller.invite(&json!({}));
    let joined = source.join(&source_home, &code);
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    let (_, none) = controller.call("GET", "/sources/invites", &Value::Null);
    assert_eq!(none, json!([]), "used up");
    let paired = format!("/sources/{}", source.status()["id"].as_str().unwrap());
    // Away, so that nobody tells it (ADR-0056 D7): it comes back and tries
    drop(source);
    assert_eq!(delete(&controller, &paired).0, 204);
    let stored = std::fs::read(controller_home.0.join("sources.json")).unwrap();
    let stored: Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(stored["sources"], json!([]), "on disk with the answer");
    assert_eq!(delete(&controller, &paired), missing);
    assert_eq!(
        delete(&controller, "/sources/local"),
        (409, json!("not_paired"))
    );
    let source = Node::source(&source_home);
    until("the source is refused", || {
        controller_home.log().contains("it isn't paired\"")
    });
    let owner = &source.status()["pairing"]["owner"];
    assert_eq!(*owner, controller.status()["id"], "it keeps its side");

    let port = controller.port;
    drop(controller);
    let controller = Node::start(&controller_home, "controller", port, &[]);
    let refusals = || controller_home.log().matches("it isn't paired\"").count();
    let before = refusals();
    until("it is refused after a restart too", || refusals() > before);
    assert_eq!(controller.sources().len(), 0);
    assert_eq!(links(&controller_home), 1);
}

/// A controller that can't save a pairing doesn't promise it: the source and
/// the invite wait, and pair once it can (ADR-0041 D3).
#[test]
fn a_pairing_that_cant_be_saved_is_not_promised() {
    let (controller_home, source_home) = (Home::new(), Home::new());
    let controller = Node::controller(&controller_home);
    let source = Node::source(&source_home);
    let code = controller.invite(&json!({}));
    // A folder where the document goes makes every write of it fail
    let document = controller_home.0.join("sources.json");
    std::fs::create_dir(&document).unwrap();
    std::fs::write(document.join("full"), "").unwrap();
    let (status, result) = source.call("POST", "/system/join", &json!({"code": code}));
    assert_eq!((status, &result["state"]), (200, &json!("connecting")));
    assert!(controller_home.log().contains("the pairing can't be saved"));
    assert_eq!(controller.sources().len(), 0);
    assert_eq!(links(&controller_home), 0);
    assert_eq!(source_home.secrets()["pairing"]["invite"], code.as_str());

    // Only that document matters: another one that can't be written doesn't
    let other = controller_home.0.join("zones.json");
    let _ = std::fs::remove_file(&other);
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("full"), "").unwrap();
    assert_eq!(
        controller.call("POST", "/zones", &json!({"name": "A"})).0,
        201
    );
    std::fs::remove_dir_all(&document).unwrap();
    until("the source pairs with the same invite", || {
        controller.sources().len() == 1 && links(&controller_home) == 1
    });
    assert!(document.is_file());
    assert_no_secret(&controller_home, &code);
}

/// While `sources.json` can't be written, unpairing says so each time it is
/// asked: the disk still has the key, and a crash would bring the source back.
#[test]
fn unpairing_isnt_done_before_it_is_on_disk() {
    let (controller_home, source_home) = (Home::new(), Home::new());
    let controller = Node::controller(&controller_home);
    let source = Node::source(&source_home);
    let joined = source.join(&source_home, &controller.invite(&json!({})));
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    let path = format!("/sources/{}", source.status()["id"].as_str().unwrap());
    let delete = || controller.call("DELETE", &path, &json!({})).0;
    // A folder where the document goes makes every write of it fail
    let document = controller_home.0.join("sources.json");
    std::fs::remove_file(&document).unwrap();
    std::fs::create_dir(&document).unwrap();
    std::fs::write(document.join("full"), "").unwrap();
    assert_eq!((delete(), delete()), (500, 500));
    assert_eq!(controller.sources().len(), 0, "out already");
    std::fs::remove_dir_all(&document).unwrap();
    assert_eq!(delete(), 404);
    let stored: Value = serde_json::from_slice(&std::fs::read(&document).unwrap()).unwrap();
    assert_eq!(stored["sources"], json!([]));
}

/// Sends a request with a body of bytes; returns the status and the body.
fn raw(port: u16, head: &str, body: &[u8]) -> (String, Vec<u8>) {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let length = body.len();
    let head = format!(
        "{head} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/zip\r\nContent-Length: {length}\r\n\r\n"
    );
    std::io::Write::write_all(&mut stream, head.as_bytes()).unwrap();
    std::io::Write::write_all(&mut stream, body).unwrap();
    let mut answer = Vec::new();
    std::io::Read::read_to_end(&mut stream, &mut answer).unwrap();
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let status = String::from_utf8_lossy(&answer[9..12]).into_owned();
    (status, answer.split_off(end))
}

/// A restore that couldn't move its files is finished at the next start. What
/// has been unpaired by then stays so.
#[test]
fn finishing_a_restore_lets_no_unpaired_source_in() {
    let (controller_home, source_home) = (Home::new(), Home::new());
    let controller = Node::controller(&controller_home);
    let source = Node::source(&source_home);
    let joined = source.join(&source_home, &controller.invite(&json!({})));
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    let path = format!("/sources/{}", source.status()["id"].as_str().unwrap());
    let (_, backup) = raw(controller.port, "GET /api/v1/system/backup", b"");
    // A folder where the zones go makes their move fail, and the rest waits
    let zones = controller_home.0.join("zones.json");
    let _ = std::fs::remove_file(&zones);
    std::fs::create_dir(&zones).unwrap();
    std::fs::write(zones.join("full"), "").unwrap();
    let (status, _) = raw(controller.port, "POST /api/v1/system/restore", &backup);
    assert_eq!(status, "204");
    assert!(controller_home.0.join("restore.pending").exists());
    std::fs::remove_dir_all(&zones).unwrap();
    assert_eq!(controller.sources().len(), 1, "still paired");
    // Away, so that nobody tells it
    drop(source);
    assert_eq!(controller.call("DELETE", &path, &json!({})).0, 204);
    let _source = Node::source(&source_home);

    let (port, linked) = (controller.port, links(&controller_home));
    drop(controller);
    let controller = Node::start(&controller_home, "controller", port, &[]);
    assert!(!controller_home.0.join("restore.pending").exists());
    assert!(zones.is_file(), "the restore is finished");
    assert_eq!(controller.sources().len(), 0);
    let refusals = || controller_home.log().matches("it isn't paired\"").count();
    let before = refusals();
    until("the source is refused", || refusals() > before);
    assert_eq!(links(&controller_home), linked);
}

/// A backup from before an unpairing gives the source its settings back, not
/// its access. A source that is still paired stays so.
#[test]
fn a_restore_lets_no_unpaired_source_in() {
    let homes = [Home::new(), Home::new(), Home::new()];
    let controller = Node::controller(&homes[0]);
    let (gone, kept) = (Node::source(&homes[1]), Node::source(&homes[2]));
    for (source, home) in [(&gone, &homes[1]), (&kept, &homes[2])] {
        let joined = source.join(home, &controller.invite(&json!({})));
        assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    }
    let id = gone.status()["id"].clone();
    let path = format!("/sources/{}", id.as_str().unwrap());
    let named = json!({"name": "Attic"});
    assert_eq!(controller.call("PUT", &path, &named).0, 200);
    let (status, backup) = raw(controller.port, "GET /api/v1/system/backup", b"");
    assert_eq!(status, "200");
    // Away, so that nobody tells it
    drop(gone);
    assert_eq!(controller.call("DELETE", &path, &json!({})).0, 204);
    let linked = links(&homes[0]);
    let gone = Node::source(&homes[1]);

    let (status, _) = raw(controller.port, "POST /api/v1/system/restore", &backup);
    assert_eq!(status, "204");
    let sources = controller.sources();
    let of = |id: &Value| sources.iter().find(|s| s["id"] == *id).unwrap();
    assert_eq!(
        (&of(&id)["name"], &of(&id)["public_key"]),
        (&json!("Attic"), &json!(""))
    );
    assert_ne!(of(&kept.status()["id"])["public_key"], "");
    assert_eq!(controller.status()["pairing"]["sources"], 1);
    let refusals = || homes[0].log().matches("it isn't paired\"").count();
    let before = refusals();
    until("the unpaired source is refused still", || {
        refusals() > before
    });
    assert_eq!(links(&homes[0]), linked);

    // A new invite pairs it again, under its settings
    let joined = gone.join(&homes[1], &controller.invite(&json!({})));
    assert_eq!(joined.status.code(), Some(0), "{joined:?}");
    let (_, again) = controller.call("GET", &path, &Value::Null);
    assert_eq!(again["name"], "Attic");
    assert_ne!(again["public_key"], "");
}

#[test]
fn another_controller_at_the_same_address_is_never_trusted() {
    let (controller_home, impostor_home, source_home) = (Home::new(), Home::new(), Home::new());
    let controller = Node::controller(&controller_home);
    let code = controller.invite(&json!({}));
    // FOLO_JOIN pairs at the start, and is ignored once there is an owner
    let source_port = free_port();
    let join = [("FOLO_JOIN", code.as_str())];
    let source = Node::start(&source_home, "source", source_port, &join);
    until("the source is paired", || controller.sources().len() == 1);
    let owner = controller.status()["id"].clone();
    until("the source knows its owner", || {
        source.status()["pairing"]["owner"] == owner
    });
    drop(source);
    let source = Node::start(&source_home, "source", source_port, &join);
    until("the source links again", || links(&controller_home) == 2);
    assert!(source_home.log().contains("FOLO_JOIN is ignored"));

    let port = controller.port;
    drop(controller);
    let impostor = Node::start(&impostor_home, "controller", port, &[]);
    until("the source refuses the impostor", || {
        source_home
            .log()
            .contains("isn't the controller this source trusts")
    });
    assert_eq!(impostor.sources().len(), 0);
    assert_eq!(links(&impostor_home), 0);
    assert_eq!(source.status()["pairing"]["owner"], owner);

    // Nor does an invite from another controller replace the owner
    let other = impostor.invite(&json!({}));
    let (status, refused) = source.call("POST", "/system/join", &json!({"code": other}));
    assert_eq!(
        (status, &refused["error"]["code"]),
        (409, &json!("already_paired"))
    );
    assert_eq!(source.status()["pairing"]["owner"], owner);
    assert_no_secret(&source_home, &code);
    assert_no_secret(&source_home, &other);
}

#[test]
fn each_role_does_its_own_part_and_a_source_stays_on_loopback() {
    let (controller_home, source_home) = (Home::new(), Home::new());
    let controller = Node::controller(&controller_home);
    let remote = [
        ("FOLO_REMOTE_ACCESS_ENABLED", "on"),
        ("FOLO_LISTEN_ADDRESS", "0.0.0.0"),
    ];
    let source = Node::start(&source_home, "source", free_port(), &remote);
    assert_eq!(source.status()["listen"]["address"], "127.0.0.1");

    let refusal = |(status, body): (u16, Value)| (status, body["error"]["code"].clone());
    let invites = |node: &Node, body: Value| refusal(node.call("POST", "/sources/invites", &body));
    assert_eq!(
        invites(&source, json!({})),
        (409, json!("not_a_controller"))
    );
    for bad in [
        json!({"uses": 0}),
        json!({"ttl_s": 1}),
        json!({"more": 1}),
        json!([]),
    ] {
        assert_eq!(invites(&controller, bad), (400, json!("bad_body")));
    }
    let code = controller.invite(&json!({}));
    let join = |node: &Node, body: Value| refusal(node.call("POST", "/system/join", &body));
    assert_eq!(
        join(&controller, json!({"code": code})),
        (409, json!("not_a_source"))
    );
    assert_eq!(
        join(&source, json!({"code": "nonsense"})),
        (400, json!("bad_invite"))
    );
    assert_eq!(join(&source, json!({})), (400, json!("bad_body")));

    // An unreachable controller: the source keeps the invite and keeps trying
    drop(controller);
    let (status, result) = source.call("POST", "/system/join", &json!({"code": code}));
    assert_eq!(status, 200);
    serde_json::from_value::<JoinResult>(result.clone()).expect("a JoinResult");
    assert_eq!(result["state"], "connecting");
    assert_eq!(source_home.secrets()["pairing"]["invite"], code.as_str());
    assert_no_secret(&source_home, &code);

    // Without a node there is nothing to join with
    drop(source);
    let output = folo(&source_home.0).args(["join", &code]).output().unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
}

// ---------------------------------------------------------------- a client of our own

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn dial(port: u16) -> Socket {
    let url = format!("ws://127.0.0.1:{port}/api/v1/source-link");
    let mut request = url.into_client_request().unwrap();
    let subprotocol = "folo.source-link.v1".parse().unwrap();
    let headers = request.headers_mut();
    headers.insert("Sec-WebSocket-Protocol", subprotocol);
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// The next binary message; `None` once the link is closed.
async fn next(socket: &mut Socket) -> Option<Vec<u8>> {
    let read = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Binary(bytes))) => return Some(bytes.to_vec()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    });
    read.await.expect("an answer or the end")
}

/// Waits for the end of a link, past the controller's heartbeats.
async fn ended(socket: &mut Socket) {
    let end = async { while next(socket).await.is_some() {} };
    let end = tokio::time::timeout(Duration::from_secs(4), end).await;
    end.expect("the link ends at once");
}

async fn noise(port: u16, me: &Identity, controller: &[u8; 32]) -> (Socket, Channel, Vec<u8>) {
    let mut socket = dial(port).await;
    let (initiator, first) = Initiator::start(me.secret_key(), controller).unwrap();
    let message = Message::binary(first.clone());
    socket.send(message).await.unwrap();
    let answer = next(&mut socket)
        .await
        .expect("the controller's Noise message");
    (socket, initiator.finish(&answer).unwrap(), first)
}

fn hello(id: &str, purpose: &Value) -> Vec<u8> {
    let node = json!({"id": id, "name": "Test", "version": "0", "platform": "test"});
    let hello = json!({"version": ["1.6"], "node": node, "purpose": purpose});
    hello.to_string().into_bytes()
}

/// Sends a hello and returns the result; a refused link is closed after it.
async fn result(socket: &mut Socket, channel: &mut Channel, hello: &[u8]) -> String {
    let sealed = channel.seal(hello).unwrap();
    socket.send(Message::binary(sealed)).await.unwrap();
    let welcome = channel.open(&next(socket).await.unwrap()).unwrap();
    let welcome: Value = serde_json::from_slice(&welcome).unwrap();
    serde_json::from_value::<Welcome>(welcome.clone()).expect("a Welcome");
    let result = welcome["result"].as_str().unwrap().to_owned();
    if result != "ok" {
        assert_eq!(next(socket).await, None, "closed");
    }
    result
}

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)] // one pairing, step by step
async fn only_a_right_proof_for_this_handshake_pairs() {
    let home = Home::new();
    let controller = Node::controller(&home);
    let port = controller.port;
    let code = controller.invite(&json!({}));
    let invite = Invite::parse(&code).unwrap();
    let key = invite.public_key;
    let me = Identity::generate().unwrap();
    let id = me.node_id();
    let with_proof = |proof: &str| json!({"kind": "invite", "proof": proof});

    // A proof of another secret, one for another handshake, and none
    let (mut socket, mut channel, _) = noise(port, &me, &key).await;
    let guess = with_proof(&"A".repeat(43));
    assert_eq!(
        result(&mut socket, &mut channel, &hello(&id, &guess)).await,
        "rejected"
    );
    let (mut socket, mut channel, _) = noise(port, &me, &key).await;
    let stale = with_proof(&invite.secret.proof(&[0; 32]));
    assert_eq!(
        result(&mut socket, &mut channel, &hello(&id, &stale)).await,
        "rejected"
    );
    for purpose in [
        json!({"kind": "invite"}),
        json!({"kind": "connect"}),
        json!({"kind": "local", "token": ""}),
        json!(null),
    ] {
        let (mut socket, mut channel, _) = noise(port, &me, &key).await;
        let refused = result(&mut socket, &mut channel, &hello(&id, &purpose)).await;
        assert_eq!(refused, "rejected", "{purpose}");
    }
    // The right proof under another node's id: refused without using the invite
    let (mut socket, mut channel, _) = noise(port, &me, &key).await;
    let right = with_proof(&invite.secret.proof(channel.handshake_hash()));
    let other = Identity::generate().unwrap().node_id();
    assert_eq!(
        result(&mut socket, &mut channel, &hello(&other, &right)).await,
        "rejected"
    );
    // A handshake for another key gets no answer
    let mut socket = dial(port).await;
    let (_, first) = Initiator::start(me.secret_key(), me.public_key_bytes()).unwrap();
    socket.send(Message::binary(first)).await.unwrap();
    assert_eq!(next(&mut socket).await, None);
    assert!(controller.sources().is_empty(), "nothing paired so far");

    // The right one pairs, and the invite is used up
    let (mut socket, mut channel, first) = noise(port, &me, &key).await;
    let right = with_proof(&invite.secret.proof(channel.handshake_hash()));
    let recorded = hello(&id, &right);
    assert_eq!(result(&mut socket, &mut channel, &recorded).await, "ok");
    assert_eq!(controller.sources().len(), 1);
    let thief = Identity::generate().unwrap();
    let (mut second, mut theirs, _) = noise(port, &thief, &key).await;
    let used = with_proof(&invite.secret.proof(theirs.handshake_hash()));
    let theft = hello(&thief.node_id(), &used);
    assert_eq!(result(&mut second, &mut theirs, &theft).await, "rejected");

    // Replaying the recorded first message leads nowhere
    let mut replay = dial(port).await;
    replay.send(Message::binary(first)).await.unwrap();
    assert!(next(&mut replay).await.is_some());
    let garbage = channel.seal(&recorded).unwrap();
    replay.send(Message::binary(garbage)).await.unwrap();
    assert_eq!(next(&mut replay).await, None);

    // Paired: `connect` is enough now, and the new link replaces the old one
    let (mut newer, mut newer_channel, _) = noise(port, &me, &key).await;
    let connect = hello(&id, &json!({"kind": "connect"}));
    assert_eq!(result(&mut newer, &mut newer_channel, &connect).await, "ok");
    ended(&mut socket).await;
    // Pings aren't proof that the source is there: without a heartbeat the
    // link ends, though the controller's own heartbeats keep coming
    let started = Instant::now();
    let mut heartbeats = 0;
    let mut requests = Vec::new();
    loop {
        newer.send(Message::Ping(vec![].into())).await.ok();
        match tokio::time::timeout(Duration::from_secs(1), next(&mut newer)).await {
            Ok(Some(message)) => {
                // Its configuration and a check for updates, then heartbeats
                let message = newer_channel.open(&message).unwrap();
                if message.is_empty() {
                    heartbeats += 1;
                } else {
                    let request: Value = serde_json::from_slice(&message[1..]).unwrap();
                    requests.push(request["method"].as_str().unwrap().to_owned());
                }
            }
            Ok(None) => break,
            Err(_) => assert!(started.elapsed() < Duration::from_secs(25), "still open"),
        }
    }
    assert!(started.elapsed() > Duration::from_secs(14));
    assert!(heartbeats >= 3);
    requests.sort();
    assert_eq!(requests, ["config.apply", "update.check"]);

    // A message that doesn't decrypt ends the link at once
    let (mut newer, mut newer_channel, _) = noise(port, &me, &key).await;
    assert_eq!(result(&mut newer, &mut newer_channel, &connect).await, "ok");
    newer.send(Message::binary(vec![0; 40])).await.unwrap();
    ended(&mut newer).await;
    assert_eq!(controller.sources().len(), 1);

    // Unpaired while it is linked, a source that ignores what it is told
    // (`pair.remove`) is cut off all the same, and stays out
    let (mut newer, mut newer_channel, _) = noise(port, &me, &key).await;
    assert_eq!(result(&mut newer, &mut newer_channel, &connect).await, "ok");
    let path = format!("/sources/{id}");
    assert_eq!(controller.call("DELETE", &path, &json!({})).0, 204);
    ended(&mut newer).await;
    let (mut late, mut late_channel, _) = noise(port, &me, &key).await;
    let refused = result(&mut late, &mut late_channel, &connect).await;
    assert_eq!(refused, "rejected");
    assert_eq!(controller.sources().len(), 0);
    assert_no_secret(&home, &code);
}
