//! Switching roles end to end (RB-16 step 7, ADR-0056): `folo` processes on
//! loopback, each with a home and port of its own. Their role comes from
//! `node.toml`, because a flag would fix it.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use folo_node::client;
use folo_protocol::generated::{HandedOverSources, JoinResult};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(60);

struct Home(PathBuf);

impl Home {
    fn new(role: &str) -> Self {
        let path = std::env::temp_dir().join(format!("folo-switching-{}", folo_store::new_id()));
        std::fs::create_dir_all(&path).unwrap();
        let settings = format!("# mine\nrole = \"{role}\"\n");
        std::fs::write(path.join("node.toml"), settings).unwrap();
        Self(path)
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }

    fn pairing(&self) -> Option<Value> {
        let secrets: Value = serde_json::from_str(&self.read("secrets.json")).unwrap();
        secrets.get("pairing").cloned()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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
    fn start(home: &Home, flags: &[&str]) -> Self {
        loop {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            let mut command = Command::new(env!("CARGO_BIN_EXE_folo"));
            command.arg("--home").arg(&home.0).current_dir(&home.0);
            for (name, _) in std::env::vars_os() {
                if name.to_string_lossy().starts_with("FOLO_") {
                    command.env_remove(name);
                }
            }
            // Without a `PATH` it finds no effect engine
            command.env("PATH", "").stdin(Stdio::null());
            command.args(["run", "--port", &port.to_string()]);
            command.args(["--local-source", "off"]).args(flags);
            let process = command.stderr(Stdio::null()).spawn().unwrap();
            let node = Self { process, port };
            // Another test's node can have taken the port meanwhile
            until("the node answers", || node.status().is_some());
            let folder = home.0.file_name().unwrap().to_string_lossy();
            let status = node.status().unwrap();
            if status["home"].as_str().unwrap().ends_with(&*folder) {
                return node;
            }
        }
    }

    fn try_call(&self, method: &str, path: &str, body: &Value) -> Option<(u16, Value)> {
        let body = (method != "GET").then(|| body.to_string());
        let path = format!("/api/v1{path}");
        let answer = client::request(self.port, method, &path, body.as_deref());
        let (status, answer) = answer.ok()?;
        Some((status, serde_json::from_str(&answer).unwrap_or(Value::Null)))
    }

    fn call(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        self.try_call(method, path, body).expect("an answer")
    }

    /// `None` while the node starts, or starts over.
    fn status(&self) -> Option<Value> {
        let (status, body) = self.try_call("GET", "/system/status", &Value::Null)?;
        (status == 200).then_some(body)
    }

    fn id(&self) -> Value {
        self.status().unwrap()["id"].clone()
    }

    fn owner(&self) -> Value {
        self.status()
            .map_or(Value::Null, |status| status["pairing"]["owner"].clone())
    }

    fn has_role(&self, role: &str) {
        until(role, || self.status().is_some_and(|s| s["role"] == role));
    }

    fn invite(&self, uses: u64) -> String {
        let (status, invite) = self.call("POST", "/sources/invites", &json!({"uses": uses}));
        assert_eq!(status, 201, "{invite}");
        invite["code"].as_str().unwrap().to_owned()
    }

    fn source(&self, id: &Value) -> Option<Value> {
        let path = format!("/sources/{}", id.as_str().unwrap());
        let (status, source) = self.call("GET", &path, &Value::Null);
        (status == 200).then_some(source)
    }

    /// Whether the source `id` is linked: it answers that it has no engine.
    fn linked(&self, id: &Value) -> bool {
        let path = format!("/sources/{}/inputs", id.as_str().unwrap());
        self.call("GET", &path, &Value::Null).0 != 503
    }

    fn join(&self, code: &str) {
        let (status, joined) = self.call("POST", "/system/join", &json!({"code": code}));
        assert_eq!((status, &joined["state"]), (200, &json!("connected")));
    }

    fn become_source(&self, code: &str) -> (u16, Value) {
        let body = json!({"code": code, "become_source": true});
        self.call("POST", "/system/join", &body)
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn code_of(answer: &(u16, Value)) -> (u16, &str) {
    let code = answer.1["error"]["code"].as_str().unwrap_or_default();
    (answer.0, code)
}

#[test]
fn a_controller_becomes_a_source_and_leaves_again() {
    let homes = [Home::new("controller"), Home::new("controller")];
    let (a, b) = (Node::start(&homes[0], &[]), Node::start(&homes[1], &[]));
    assert_eq!(b.call("POST", "/zones", &json!({"name": "Desk"})).0, 201);
    let (_, zones) = b.call("GET", "/zones", &Value::Null);
    let zones = &zones["zones"];
    let (id, code) = (b.id(), a.invite(1));

    // Never by accident
    let refused = b.call("POST", "/system/join", &json!({"code": code}));
    assert_eq!(code_of(&refused), (409, "not_a_source"));
    let leave = |node: &Node| node.call("POST", "/system/leave", &json!({}));
    assert_eq!(code_of(&leave(&b)), (409, "not_a_source"));

    let (status, joined) = b.become_source(&code);
    assert_eq!((status, &joined["state"]), (200, &json!("connected")));
    serde_json::from_value::<JoinResult>(joined.clone()).unwrap();
    assert_eq!(joined["controller"]["id"], a.id());
    b.has_role("source");
    assert_eq!((b.id(), b.owner()), (id.clone(), a.id()));
    until("it links as a source", || a.linked(&id));
    assert_eq!(homes[1].read("node.toml"), "# mine\nrole = \"source\"\n");
    let (_, dormant) = b.call("GET", "/zones", &Value::Null);
    assert_eq!(&dormant["zones"], zones, "its configuration is kept");

    assert_eq!(leave(&b).0, 204);
    b.has_role("controller");
    assert_eq!(homes[1].pairing(), None);
    assert!(!homes[1].0.join("source-config.json").exists());
    assert_eq!(b.id(), id);
    let (_, again) = b.call("GET", "/zones", &Value::Null);
    assert_eq!(&again["zones"], zones);
    until("the other one sees it go", || !a.linked(&id));
    for home in &homes {
        let secret = code.split("&s=").nth(1).unwrap().split('&').next().unwrap();
        let log = home.read("logs/folo.log");
        assert!(!log.is_empty() && !log.contains(secret), "no secret there");
    }
}

/// Until the other controller has said `ok`, nothing is written and the node
/// stays what it is.
#[test]
fn nothing_changes_unless_the_other_controller_agrees() {
    let homes = [Home::new("controller"), Home::new("controller")];
    let (a, b) = (Node::start(&homes[0], &[]), Node::start(&homes[1], &[]));
    let unchanged = |b: &Node| {
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(b.status().unwrap()["role"], "controller");
        assert_eq!(homes[1].pairing(), None);
        assert_eq!(
            homes[1].read("node.toml"),
            "# mine\nrole = \"controller\"\n"
        );
    };
    let used = a.invite(1);
    let source_home = Home::new("source");
    Node::start(&source_home, &[]).join(&used);
    let refused = b.become_source(&used);
    assert_eq!((refused.0, &refused.1["state"]), (200, &json!("rejected")));
    assert_eq!(
        code_of(&b.become_source("folo://join")),
        (400, "bad_invite")
    );
    assert_eq!(
        code_of(&b.become_source(&b.invite(1))),
        (400, "bad_invite"),
        "its own"
    );
    unchanged(&b);

    // A flag fixes the role: the next start would undo the switch
    let code = a.invite(2);
    drop(b);
    let b = Node::start(&homes[1], &["--role", "controller"]);
    assert_eq!(code_of(&b.become_source(&code)), (409, "overridden"));
    drop(b);

    let b = Node::start(&homes[1], &[]);
    assert!(a.source(&b.id()).is_none(), "it wasn't even asked");
    drop(a);
    assert_eq!(
        code_of(&b.become_source(&code)),
        (504, "controller_unreachable")
    );
    unchanged(&b);
}

#[test]
fn a_controller_hands_its_sources_over_and_is_released() {
    let homes = [Home::new("controller"), Home::new("controller")];
    let source_homes = [Home::new("source"), Home::new("source")];
    let (a, b) = (Node::start(&homes[0], &[]), Node::start(&homes[1], &[]));
    let (here, away) = (
        Node::start(&source_homes[0], &[]),
        Node::start(&source_homes[1], &[]),
    );
    here.join(&b.invite(1));
    away.join(&b.invite(1));
    let (here_id, away_id, b_id) = (here.id(), away.id(), b.id());
    let path = format!("/sources/{}", here_id.as_str().unwrap());
    assert_eq!(b.call("PUT", &path, &json!({"name": "Attic"})).0, 200);
    drop(away);
    until("one source is away", || !b.linked(&away_id));

    let hand_over =
        |node: &Node, code: &str| node.call("POST", "/sources/handover", &json!({"code": code}));
    // An invite that doesn't work moves nobody
    let own = hand_over(&b, &b.invite(1));
    assert_eq!(code_of(&own), (400, "bad_invite"));
    let code = a.invite(1);
    let (_, invites) = a.call("GET", "/sources/invites", &Value::Null);
    let invite = format!("/sources/invites/{}", invites[0]["id"].as_str().unwrap());
    assert_eq!(a.call("DELETE", &invite, &json!({})).0, 204);
    let state = |answer: &Value, id: &Value| {
        let sources = answer["sources"].as_array().unwrap();
        sources.iter().find(|s| s["id"] == *id).unwrap()["state"].clone()
    };
    let (status, refused) = hand_over(&b, &code);
    assert_eq!((status, state(&refused, &here_id)), (200, json!("refused")));
    assert_eq!(here.owner(), b_id);
    assert!(b.linked(&here_id));

    let code = a.invite(3);
    let (status, moved) = hand_over(&b, &code);
    assert_eq!(status, 200, "{moved}");
    serde_json::from_value::<HandedOverSources>(moved.clone()).unwrap();
    assert_eq!(state(&moved, &here_id), "handed_over");
    assert_eq!(state(&moved, &away_id), "offline");
    assert_eq!(here.owner(), a.id());
    until("it links to its new owner", || a.linked(&here_id));
    let left = b.source(&here_id).unwrap();
    assert_eq!(
        (&left["name"], &left["public_key"]),
        (&json!("Attic"), &json!(""))
    );
    assert_ne!(b.source(&away_id).unwrap()["public_key"], "");
    // The old owner has no say any more
    let delete = |node: &Node, id: &Value| {
        let path = format!("/sources/{}", id.as_str().unwrap());
        assert_eq!(node.call("DELETE", &path, &json!({})).0, 204);
    };
    delete(&b, &here_id);
    assert_eq!(here.owner(), a.id());

    let (status, joined) = b.become_source(&code);
    assert_eq!((status, &joined["state"]), (200, &json!("connected")));
    b.has_role("source");
    until("it links", || a.linked(&b_id));

    // Released, the one that was a controller is one again; the other waits
    delete(&a, &b_id);
    b.has_role("controller");
    assert_eq!(homes[1].pairing(), None);
    delete(&a, &here_id);
    until("the source has no owner", || here.owner() == "");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(here.status().unwrap()["role"], "source");
}
