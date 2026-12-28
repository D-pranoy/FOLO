//! Join requests end to end (RB-16 step 4, ADR-0045): `folo` processes on
//! loopback, a client made here for what an honest source never sends, and a
//! controller made here for what an honest controller never says.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_identity::Identity;
use folo_node::client;
use folo_pairing::noise::{Channel, Initiator, respond};
use folo_pairing::request::{Nonce, code};
use folo_protocol::generated::{AskedController, ControllerIdentity, Hello, JoinRequests, Welcome};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const SUBPROTOCOL: &str = "folo.source-link.v1";
const WAIT: Duration = Duration::from_secs(60);

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("folo-asking-{}", folo_store::new_id()));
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
    /// A node on any free port.
    fn start(home: &Home, role: &str) -> Self {
        loop {
            let node = Self::spawn(home, role);
            if node.is_the_one_that_answers(home) {
                return node;
            }
        }
    }

    fn spawn(home: &Home, role: &str) -> Self {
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
        let process = command
            .args(["run", "--role", role, "--port", &port.to_string()])
            .args([
                "--local-source",
                "off",
                "--discovery",
                "off",
                "--log-level",
                "debug",
            ])
            .env("PATH", "")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self { process, port }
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

    fn call(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let body = (method != "GET").then(|| body.to_string());
        let path = format!("/api/v1{path}");
        let (status, answer) = client::request(self.port, method, &path, body.as_deref()).unwrap();
        (status, serde_json::from_str(&answer).unwrap_or(Value::Null))
    }

    /// Runs `folo <args>` for this node: its exit status, and what it printed.
    fn command(&self, home: &Home, args: &[&str]) -> (i32, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_folo"));
        command.arg("--home").arg(&home.0).current_dir(&home.0);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("FOLO_") {
                command.env_remove(name);
            }
        }
        command.args(args).args(["--port", &self.port.to_string()]);
        let output = command.stdin(Stdio::null()).output().unwrap();
        let text = [output.stdout, output.stderr].concat();
        let text = String::from_utf8(text).unwrap();
        (output.status.code().unwrap(), text)
    }

    fn requests(&self) -> Vec<Value> {
        let (status, body) = self.call("GET", "/sources/join-requests", &Value::Null);
        assert_eq!(status, 200);
        serde_json::from_value::<JoinRequests>(body.clone()).expect("JoinRequests");
        body["requests"].as_array().unwrap().clone()
    }

    fn sources(&self) -> usize {
        let (_, document) = self.call("GET", "/sources", &Value::Null);
        document["sources"].as_array().unwrap().len()
    }

    /// This source's own request.
    fn asked(&self) -> Value {
        let (status, body) = self.call("GET", "/system/join-request", &Value::Null);
        assert_eq!(status, 200);
        serde_json::from_value::<AskedController>(body.clone()).expect("an AskedController");
        body
    }

    fn owner(&self) -> Value {
        let (_, status) = self.call("GET", "/system/status", &Value::Null);
        status["pairing"]["owner"].clone()
    }

    fn ask(&self, address: &str, key: &str) -> (u16, Value) {
        let body = json!({"address": address, "public_key": key, "name": "TV"});
        self.call("POST", "/system/join-request", &body)
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A controller, its address and its key.
fn controller(home: &Home) -> (Node, String, String) {
    let node = Node::start(home, "controller");
    let key = home.secrets()["identity"]["public_key"].clone();
    let address = format!("127.0.0.1:{}", node.port);
    (node, address, key.as_str().unwrap().to_owned())
}

#[test]
fn a_source_joins_once_both_people_have_said_so() {
    for approve_first in [true, false] {
        let (controller_home, source_home) = (Home::new(), Home::new());
        let (controller, address, key) = controller(&controller_home);
        let source = Node::start(&source_home, "source");
        assert_eq!(
            source.call("GET", "/system/join-request", &Value::Null).0,
            404
        );
        let (status, asked) = source.ask(&address, &key);
        assert_eq!(
            (status, &asked["state"]),
            (200, &json!("pending")),
            "{asked}"
        );
        until("the request is listed", || controller.requests().len() == 1);
        let request = &controller.requests()[0];
        // The same code, worked out on each side
        assert_eq!(request["verification_code"], asked["verification_code"]);
        assert_eq!(
            (&request["confirmed"], &request["approved"]),
            (&json!(false), &json!(false))
        );
        let shown = json!({"verification_code": asked["verification_code"]});
        let digits: u32 = shown["verification_code"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let other = json!({"verification_code": format!("{:06}", (digits + 1) % 1_000_000)});

        let approval = format!(
            "/sources/join-requests/{}/approve",
            request["id"].as_str().unwrap()
        );
        let refused = |(status, body): (u16, Value)| (status, body["error"]["code"].clone());
        let mismatch = (409, json!("code_mismatch"));
        assert_eq!(
            refused(controller.call("POST", &approval, &other)),
            mismatch
        );
        assert_eq!(
            controller.call("POST", &approval, &json!({})).0,
            400,
            "without the code"
        );
        let confirmation = "/system/join-request/confirm";
        assert_eq!(refused(source.call("POST", confirmation, &other)), mismatch);
        assert_eq!(
            refused(source.ask(&address, &key)),
            (409, json!("request_open"))
        );

        let approve = || assert_eq!(controller.call("POST", &approval, &shown).0, 204);
        let confirm = || assert_eq!(source.call("POST", confirmation, &shown).0, 204);
        if approve_first {
            approve();
        } else {
            confirm();
            until("the controller hears of it", || {
                controller.requests()[0]["confirmed"] == true
            });
        }
        // One person isn't enough, on either side
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!((controller.sources(), source.owner()), (0, json!("")));
        assert!(source_home.secrets().get("pairing").is_none());
        if approve_first {
            confirm();
        } else {
            approve();
        }
        let (_, status) = controller.call("GET", "/system/status", &Value::Null);
        until("the source is paired", || source.owner() == status["id"]);
        assert_eq!(source.asked()["state"], "connected");
        assert_eq!(controller.sources(), 1);
        assert_eq!(controller.requests().len(), 0);
        assert_eq!(
            source_home.secrets()["pairing"]["owner"]["public_key"],
            key.as_str()
        );
        until("it links as a paired source", || {
            controller_home.log().matches(" linked\"").count() >= 2
        });
        assert_eq!(
            refused(source.ask(&address, &key)),
            (409, json!("already_paired"))
        );
    }
}

#[test]
fn a_request_ends_when_someone_says_no() {
    let (controller_home, source_home) = (Home::new(), Home::new());
    let (controller, address, key) = controller(&controller_home);
    let source = Node::start(&source_home, "source");
    // The admin rejects it, even after the person at the source has confirmed
    let (_, asked) = source.ask(&address, &key);
    let shown = json!({"verification_code": asked["verification_code"]});
    until("it is listed", || controller.requests().len() == 1);
    assert_eq!(
        source
            .call("POST", "/system/join-request/confirm", &shown)
            .0,
        204
    );
    let path = format!(
        "/sources/join-requests/{}",
        controller.requests()[0]["id"].as_str().unwrap()
    );
    assert_eq!(
        controller
            .call("POST", &format!("{path}/reject"), &json!({}))
            .0,
        204
    );
    until("the source hears of it", || {
        source.asked()["state"] == "rejected"
    });
    assert_eq!(
        controller
            .call("POST", &format!("{path}/approve"), &shown)
            .0,
        404
    );

    // The person at the source sees another code: an approval is worth nothing
    let (_, asked) = source.ask(&address, &key);
    assert_ne!(
        asked["verification_code"], shown["verification_code"],
        "a new code"
    );
    let shown = json!({"verification_code": asked["verification_code"]});
    until("it is listed", || controller.requests().len() == 1);
    let path = format!(
        "/sources/join-requests/{}/approve",
        controller.requests()[0]["id"].as_str().unwrap()
    );
    assert_eq!(controller.call("POST", &path, &shown).0, 204);
    assert_eq!(
        source.call("DELETE", "/system/join-request", &json!({})).0,
        204
    );
    until("the dropped link ends the request", || {
        controller.requests().is_empty()
    });
    assert_eq!((controller.sources(), source.owner()), (0, json!("")));
    assert!(source_home.secrets().get("pairing").is_none());

    // Each role has its own side, and a source is asked for by its address
    assert_eq!(controller.ask(&address, &key).0, 409);
    assert_eq!(source.ask("nonsense", &key).0, 400);
    // Another machine's key at this address is never trusted
    let wrong = URL_SAFE_NO_PAD.encode(Identity::generate().unwrap().public_key_bytes());
    assert_eq!(source.ask(&address, &wrong).1["state"], "failed");
}

/// What a person types from the controller's screen (ADR-0058 D8), and what a
/// search can't lead to (D6).
#[test]
fn a_source_asks_with_what_the_controller_shows() {
    let homes = [Home::new(), Home::new()];
    let (controller, address, key) = controller(&homes[0]);
    let source = Node::start(&homes[1], "source");
    let (status, identity) = controller.call("GET", "/system/identity", &Value::Null);
    assert_eq!(status, 200);
    serde_json::from_value::<ControllerIdentity>(identity.clone()).expect("a ControllerIdentity");
    let id = identity["id"].as_str().unwrap();
    assert_eq!(identity["public_key"], key.as_str());
    assert_eq!(identity["fingerprint"], folo_identity::fingerprint(id));
    assert_eq!(identity["addresses"], json!([address]));
    let refused = |(status, body): (u16, Value)| (status, body["error"]["code"].clone());
    assert_eq!(
        refused(source.call("GET", "/system/identity", &Value::Null)),
        (409, json!("not_a_controller"))
    );
    // These sources run with `--discovery off`: nothing reaches the LAN
    assert_eq!(
        refused(source.call("POST", "/system/controllers/discover", &json!({}))),
        (409, json!("discovery_off"))
    );

    // The commands give what the API gives, and `ask` wants a person to look
    let printed = controller.command(&homes[0], &["identity"]);
    assert_eq!(printed.0, 0, "{printed:?}");
    assert!(printed.1.contains(&folo_identity::fingerprint(id)));
    assert!(printed.1.contains(&key) && printed.1.contains(&address));
    let printed = controller.command(&homes[0], &["identity", "--json"]);
    assert_eq!(serde_json::from_str::<Value>(&printed.1).unwrap(), identity);
    let (code, printed) = source.command(&homes[1], &["controllers"]);
    assert!(code == 1 && printed.contains("turned off"), "{printed}");
    let asking = ["ask", "--address", &address, "--public-key", &key];
    let (code, printed) = source.command(&homes[1], &asking);
    assert!(
        code == 1 && printed.contains("needs a terminal"),
        "{printed}"
    );
    assert_eq!(
        source.call("GET", "/system/join-request", &Value::Null).0,
        404
    );

    // A search can't lead to programs on this computer itself: none is dialled
    let trap = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let inside = trap.local_addr().unwrap().to_string();
    for others in [json!([]), json!([inside])] {
        let body = json!({"address": inside, "addresses": others, "public_key": key});
        let (status, asked) = source.call("POST", "/system/join-request", &body);
        assert_eq!(
            (status, &asked["state"]),
            (200, &json!("failed")),
            "{asked}"
        );
        assert!(trap.accept().is_err(), "somebody came");
    }

    // What a person typed is dialled as it is
    let body = json!({"address": address, "public_key": key});
    let (status, asked) = source.call("POST", "/system/join-request", &body);
    assert_eq!(
        (status, &asked["state"]),
        (200, &json!("pending")),
        "{asked}"
    );
    assert_eq!(asked["controller"]["id"], id);
    until("the request is listed", || controller.requests().len() == 1);
    let shown = json!({"verification_code": asked["verification_code"]});
    let approval = format!(
        "/sources/join-requests/{}/approve",
        controller.requests()[0]["id"].as_str().unwrap()
    );
    assert_eq!(controller.call("POST", &approval, &shown).0, 204);
    let confirmation = "/system/join-request/confirm";
    assert_eq!(source.call("POST", confirmation, &shown).0, 204);
    until("the source is paired", || source.owner() == id);
    let owner = &homes[1].secrets()["pairing"]["owner"];
    assert_eq!(owner["addresses"], json!([address]));
}

// ---------------------------------------------------------------- a source of our own

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Asker {
    socket: Socket,
    channel: Channel,
}

impl Asker {
    async fn dial(port: u16, me: &Identity, key: &str) -> Self {
        let url = format!("ws://127.0.0.1:{port}/api/v1/source-link");
        let mut request = url.into_client_request().unwrap();
        let headers = request.headers_mut();
        headers.insert("Sec-WebSocket-Protocol", SUBPROTOCOL.parse().unwrap());
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let key: [u8; 32] = URL_SAFE_NO_PAD.decode(key).unwrap().try_into().unwrap();
        let (initiator, first) = Initiator::start(me.secret_key(), &key).unwrap();
        socket.send(Message::binary(first)).await.unwrap();
        let Some(Ok(Message::Binary(answer))) = socket.next().await else {
            panic!("no Noise message");
        };
        let channel = initiator.finish(&answer).unwrap();
        Self { socket, channel }
    }

    async fn say(&mut self, what: &Value) {
        let sealed = self.channel.seal(what.to_string().as_bytes()).unwrap();
        let _ = self.socket.send(Message::binary(sealed)).await;
    }

    /// The next message past the heartbeats; `None` once the link is closed.
    async fn hear(&mut self) -> Option<Value> {
        let read = tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                match self.socket.next().await {
                    Some(Ok(Message::Binary(bytes))) => {
                        let message = self.channel.open(&bytes).unwrap();
                        if !message.is_empty() {
                            return serde_json::from_slice(&message).ok();
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => return None,
                }
            }
        });
        read.await.expect("an answer or the end")
    }

    async fn hello(&mut self, me: &Identity, purpose: &Value) {
        let node = json!({"id": me.node_id(), "name": "Test", "version": "0", "platform": "test"});
        self.say(&json!({"version": ["1.6"], "node": node, "purpose": purpose}))
            .await;
    }

    /// Asks as an honest source does, up to the controller's nonce.
    async fn ask(port: u16, me: &Identity, key: &str) -> (Self, Nonce, Value) {
        let mut asker = Self::dial(port, me, key).await;
        let nonce = Nonce::generate().unwrap();
        let commitment = nonce.commitment(asker.channel.handshake_hash());
        let purpose = json!({"kind": "join_request", "commitment": commitment});
        asker.hello(me, &purpose).await;
        let answer = asker.hear().await.expect("an answer");
        serde_json::from_value::<Welcome>(answer.clone()).expect("a Welcome");
        (asker, nonce, answer)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_breaks_the_order_gets_nowhere() {
    let home = Home::new();
    let (controller, _, key) = controller(&home);
    let me = Identity::generate().unwrap();
    let bytes = |length: usize| URL_SAFE_NO_PAD.encode(vec![7; length]);

    // A hello that isn't in order gets no answer, and doesn't count
    for purpose in [
        json!({"kind": "join_request"}),
        json!({"kind": "join_request", "commitment": bytes(31)}),
        json!({"kind": "join_request", "commitment": bytes(33)}),
        json!({"kind": "join_request", "commitment": bytes(32), "more": 1}),
    ] {
        let mut asker = Asker::dial(controller.port, &me, &key).await;
        asker.hello(&me, &purpose).await;
        assert_eq!(asker.hear().await, None, "{purpose}");
    }

    // After the nonce: each of these ends the link, and nothing is listed
    let honest = json!(null);
    for bad in [
        vec![json!({"nonce": bytes(32)})],
        vec![json!({"nonce": bytes(31)})],
        vec![json!({"nonce": bytes(33)})],
        vec![json!({"confirmed": true})],
        vec![honest.clone(), honest.clone()],
        vec![
            honest.clone(),
            json!({"confirmed": true}),
            json!({"confirmed": true}),
        ],
        vec![
            honest.clone(),
            json!({"jsonrpc": "2.0", "method": "status"}),
        ],
        // Nothing at all: the reveal has 5 s
        vec![],
    ] {
        let (mut asker, nonce, answer) = Asker::ask(controller.port, &me, &key).await;
        assert_eq!(answer["result"], "pending", "{bad:?}");
        assert!(
            answer.get("verification_code").is_none(),
            "no code goes over the link"
        );
        for message in &bad {
            let reveal = json!({"nonce": nonce.text()});
            asker
                .say(if message.is_null() { &reveal } else { message })
                .await;
        }
        assert_eq!(asker.hear().await, None, "{bad:?}");
    }
    until("nothing is left on the list", || {
        controller.requests().is_empty()
    });
    assert_eq!(controller.sources(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn aborted_attempts_use_up_the_limit_and_requests_dont_replace_each_other() {
    let home = Home::new();
    let (controller, _, key) = controller(&home);
    let first = Identity::generate().unwrap();
    let (mut asker, nonce, answer) = Asker::ask(controller.port, &first, &key).await;
    asker.say(&json!({"nonce": nonce.text()})).await;
    until("it is listed", || controller.requests().len() == 1);
    let theirs = Nonce::parse(answer["nonce"].as_str().unwrap()).unwrap();
    let expected = code(asker.channel.handshake_hash(), &nonce, &theirs);
    let listed = controller.requests()[0].clone();
    assert_eq!(listed["verification_code"], expected.as_str());
    // The same source again: the one on screen stays
    let (_, _, second) = Asker::ask(controller.port, &first, &key).await;
    assert_eq!(second["result"], "rejected");
    assert_eq!(controller.requests(), [listed]);

    // Someone who drops every link whose code doesn't fit
    for _ in 1..10 {
        let me = Identity::generate().unwrap();
        let (_, _, answer) = Asker::ask(controller.port, &me, &key).await;
        assert_eq!(answer["result"], "pending");
        until("its place is free again", || {
            home.log().matches("the connection ended").count() > 0
        });
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    let me = Identity::generate().unwrap();
    let (mut late, _, answer) = Asker::ask(controller.port, &me, &key).await;
    assert_eq!(answer["result"], "rejected");
    assert_eq!(late.hear().await, None);
    let (_, body) = controller.call("GET", "/sources/join-requests", &Value::Null);
    assert!(body["limited_until"].as_u64().is_some(), "{body}");
    // Invites don't depend on it
    assert_eq!(
        controller.call("POST", "/sources/invites", &json!({})).0,
        201
    );
    // Nor does the request that came before
    assert_eq!(controller.requests().len(), 1);
    drop(asker);
    until("a dropped link ends it", || {
        controller.requests().is_empty()
    });
}

// ---------------------------------------------------------------- a controller of our own

type Accepted = WebSocketStream<TcpStream>;

/// Accepts one source and reads its hello.
async fn accept(listener: &tokio::net::TcpListener, me: &Identity) -> (Accepted, Channel) {
    let (stream, _) = listener.accept().await.unwrap();
    #[allow(clippy::result_large_err)] // the callback's own type
    let agree = |_: &Request, mut response: Response| {
        let headers = response.headers_mut();
        headers.insert("Sec-WebSocket-Protocol", SUBPROTOCOL.parse().unwrap());
        Ok(response)
    };
    let mut socket = tokio_tungstenite::accept_hdr_async(stream, agree)
        .await
        .unwrap();
    let Some(Ok(Message::Binary(first))) = socket.next().await else {
        panic!("no Noise message");
    };
    let (mut channel, answer) = respond(me.secret_key(), &first).unwrap();
    socket.send(Message::binary(answer)).await.unwrap();
    let Some(Ok(Message::Binary(hello))) = socket.next().await else {
        panic!("no hello");
    };
    let hello: Value = serde_json::from_slice(&channel.open(&hello).unwrap()).unwrap();
    serde_json::from_value::<Hello>(hello.clone()).expect("a Hello");
    (socket, channel)
}

async fn tell(socket: &mut Accepted, channel: &mut Channel, what: &Value) {
    let sealed = channel.seal(what.to_string().as_bytes()).unwrap();
    let _ = socket.send(Message::binary(sealed)).await;
}

fn pending_with_a_nonce() -> Value {
    let nonce = Nonce::generate().unwrap().text();
    json!({"version": "1.6", "result": "pending", "nonce": nonce})
}

/// Accepts one source and says `script` to it: before its reveal when `early`,
/// else after it.
async fn dishonest(
    listener: Arc<tokio::net::TcpListener>,
    me: Arc<Identity>,
    early: bool,
    script: Value,
) {
    let (mut socket, mut channel) = accept(&listener, &me).await;
    if !early {
        tell(&mut socket, &mut channel, &pending_with_a_nonce()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    tell(&mut socket, &mut channel, &script).await;
    // Until the source closes the link
    while let Some(Ok(_)) = socket.next().await {}
}

/// Accepts one source and says `ok` as soon as it hears `confirmed`, as someone
/// in between would.
async fn hasty(listener: Arc<tokio::net::TcpListener>, me: Arc<Identity>) {
    let (mut socket, mut channel) = accept(&listener, &me).await;
    tell(&mut socket, &mut channel, &pending_with_a_nonce()).await;
    while let Some(Ok(message)) = socket.next().await {
        let Message::Binary(bytes) = message else {
            continue;
        };
        if channel.open(&bytes).unwrap() == br#"{"confirmed":true}"# {
            let ok = json!({"version": "1.6", "result": "ok"});
            tell(&mut socket, &mut channel, &ok).await;
        }
    }
}

/// J1 of the review of #152: 204 means that nothing is kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_says_whether_it_came_in_time() {
    let me = Arc::new(Identity::generate().unwrap());
    let key = URL_SAFE_NO_PAD.encode(me.public_key_bytes());
    // Before the confirmation, right after it, and once the controller is the owner
    for wait in [None, Some(0), Some(1), Some(3), Some(8), Some(1500)] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let controller = tokio::spawn(hasty(Arc::new(listener), Arc::clone(&me)));
        tokio::task::block_in_place(|| {
            let home = Home::new();
            let source = Node::start(&home, "source");
            let (_, asked) = source.ask(&address, &key);
            assert_eq!(asked["state"], "pending", "{asked}");
            let shown = json!({"verification_code": asked["verification_code"]});
            if let Some(wait) = wait {
                let confirmation = "/system/join-request/confirm";
                assert_eq!(source.call("POST", confirmation, &shown).0, 204);
                std::thread::sleep(Duration::from_millis(wait));
            }
            let (status, body) = source.call("DELETE", "/system/join-request", &json!({}));
            // Whatever was under way is over by then
            std::thread::sleep(Duration::from_millis(500));
            let kept = source.owner() != "";
            match status {
                204 => {
                    assert!(!kept, "{wait:?}: cancelled, but the controller is kept");
                    assert!(home.secrets().get("pairing").is_none(), "{wait:?}");
                    assert_eq!(
                        source.call("GET", "/system/join-request", &Value::Null).0,
                        404
                    );
                }
                409 => {
                    assert_eq!(body["error"]["code"], "already_paired");
                    assert!(kept, "{wait:?}: too late, but nothing is kept");
                    assert_eq!(source.asked()["state"], "connected");
                }
                other => panic!("{other}: {body}"),
            }
            match wait {
                None => assert_eq!(status, 204),
                Some(1500) => assert_eq!(status, 409),
                Some(_) => {}
            }
        });
        controller.abort();
    }
}

/// J2 of the review of #152: the controller's place is free at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_before_the_first_answer_drops_the_link() {
    let home = Home::new();
    let source = Node::start(&home, "source");
    let me = Identity::generate().unwrap();
    let key = URL_SAFE_NO_PAD.encode(me.public_key_bytes());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let source = Arc::new(source);
    let asking = Arc::clone(&source);
    let asked = tokio::task::spawn_blocking(move || asking.ask(&address, &key));
    // Its hello has arrived, and gets no answer
    let (mut socket, _channel) = accept(&listener, &me).await;
    let status =
        tokio::task::block_in_place(|| source.call("DELETE", "/system/join-request", &json!({})).0);
    assert_eq!(status, 204);
    let closed = async { while let Some(Ok(_)) = socket.next().await {} };
    // The source would wait 5 s for the answer
    tokio::time::timeout(Duration::from_secs(2), closed)
        .await
        .expect("the source drops the link");
    assert_eq!(asked.await.unwrap().1["state"], "failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_controller_cant_make_itself_the_owner() {
    let home = Home::new();
    let source = Node::start(&home, "source");
    let me = Arc::new(Identity::generate().unwrap());
    let key = URL_SAFE_NO_PAD.encode(me.public_key_bytes());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listener = Arc::new(listener);
    let address = listener.local_addr().unwrap().to_string();
    let bytes = |length: usize| URL_SAFE_NO_PAD.encode(vec![7; length]);
    let ok = json!({"version": "1.6", "result": "ok"});
    let pending = |nonce: String| json!({"version": "1.6", "result": "pending", "nonce": nonce});
    let mut old = pending(bytes(32));
    old["verification_code"] = json!("123456");
    for (early, script) in [
        // `ok` without `pending` first, as an invite gets it
        (true, ok.clone()),
        // The old exchange: a code of the controller's choice
        (
            true,
            json!({"version": "1.6", "result": "pending", "verification_code": "123456"}),
        ),
        (true, old),
        (true, pending(bytes(31))),
        (true, pending(bytes(33))),
        // `ok` before the person here has confirmed
        (false, ok),
        (
            false,
            json!({"jsonrpc": "2.0", "id": 1, "method": "config.apply", "params": {}}),
        ),
    ] {
        let (door, own) = (Arc::clone(&listener), Arc::clone(&me));
        let controller = tokio::spawn(dishonest(door, own, early, script.clone()));
        tokio::task::block_in_place(|| {
            source.ask(&address, &key);
            until("the source gives up", || {
                source.asked()["state"] == "failed"
            });
        });
        controller.await.unwrap();
        assert_eq!(source.owner(), "", "{script}");
        assert!(home.secrets().get("pairing").is_none(), "{script}");
        let shown = json!({"verification_code": "123456"});
        let (status, _) = source.call("POST", "/system/join-request/confirm", &shown);
        assert_eq!(status, 409, "nothing to confirm any more");
    }
}
