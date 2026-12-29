//! A source's link to its controller once it is up (RB-16 step 5, ADR-0043):
//! the node takes the controller's configuration for its effect engine,
//! answers the controller's requests, and passes on the newest of what the
//! engine sent.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use folo_pairing::fragment::{Assembler, split};
use folo_pairing::noise::Channel;
use folo_protocol::clamp::clamp;
use folo_supervisor::link::{REMOTE_HEARTBEAT, REMOTE_TIMEOUT};
use folo_supervisor::{RequestError, RpcError, WORKER, WorkerState};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::api::with_screens;
use crate::local_ingest::LocalFrames;
use crate::node::Node;
use crate::switching;
use crate::updates::{
    self,
    link::{Owned, Reported},
};

/// What the engine sent is passed on at most this often.
const PASS_ON_EVERY: Duration = Duration::from_micros(16_667);
/// How long the controller has to take a part of a message.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the answer to the last request on a link has to go out.
const LAST_WORD: Duration = Duration::from_millis(500);
/// How often the node sends `status` while its engine isn't linked.
const STATUS_EVERY: Duration = Duration::from_secs(1);
/// Message type bytes (docs/specs/source-link.md#messages-inside-the-noise-channel).
const TYPE_RPC: u8 = 0x01;
pub(crate) const TYPE_SURFACE: u8 = 0x02;
/// JSON-RPC errors.
pub(crate) const METHOD_NOT_FOUND: i64 = -32601;
pub(crate) const INVALID_PARAMS: i64 = -32602;
pub(crate) const NOT_AVAILABLE: i64 = -32000;

/// The link, until it ends; returns why it did. It reads while it sends: with
/// the controller sending a large configuration and this end its frames, both
/// would wait for the other to read otherwise.
pub(crate) async fn session<T: AsyncRead + AsyncWrite + Unpin>(
    node: &Arc<Node>,
    socket: &mut WebSocketStream<T>,
    channel: &mut Channel,
) -> &'static str {
    let (mut writer, mut reader) = socket.split();
    let (answers, mut answered) = mpsc::unbounded_channel::<Vec<u8>>();
    let (configs, arriving) = mpsc::unbounded_channel();
    let (ready, mut configured) = mpsc::unbounded_channel();
    // Ends with the session, which holds the other end
    tokio::spawn(clamp_in_turn(arriving, ready));
    let mut link = Link {
        node,
        channel,
        assembler: Assembler::default(),
        answers,
        configs,
        newest: Newest::default(),
        queue: VecDeque::new(),
        last_seen: Instant::now(),
    };
    let mut heartbeat = interval(REMOTE_HEARTBEAT);
    let mut status = interval(STATUS_EVERY);
    let mut pass_on = interval(PASS_ON_EVERY);
    let mut reported = Reported::default();
    let _owned = Owned(&node.updates);
    pass_on.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        // What waits goes out first, in order: frames under one numbering
        // never pass the answer that ends it
        if let Some(part) = link.queue.pop_front() {
            let Ok(sealed) = link.channel.seal(&part) else {
                return "a message can't be encrypted";
            };
            let sending = timeout(SEND_TIMEOUT, writer.send(Message::binary(sealed)));
            tokio::pin!(sending);
            loop {
                tokio::select! {
                    sent = &mut sending => {
                        if matches!(sent, Ok(Ok(()))) {
                            break;
                        }
                        return "the connection ended";
                    }
                    message = reader.next() => if let Err(why) = link.take(message) {
                        return why;
                    }
                }
            }
            continue;
        }
        tokio::select! {
            message = reader.next() => if let Err(why) = link.take(message) {
                return why;
            },
            Some(answer) = answered.recv() => link.queue(&answer),
            // Taken and answered in one go, after every frame that waited:
            // none rendered under the old one goes out after the answer
            Some((id, config)) = configured.recv() => {
                let key = link.channel.remote_key();
                let result = config.and_then(|(revision, config)| {
                    let taken = node.joiner.if_trusted(key, || {
                        // Kept with the key the handshake proved (ADR-0051 D2)
                        node.kept.keep(key, revision, &config);
                        node.take_config(config);
                    });
                    if !taken {
                        return Err(refusal(NOT_AVAILABLE, "this source has left"));
                    }
                    link.newest.configured = true;
                    Ok(json!({}))
                });
                link.queue(&answer(&id, result));
            }
            _ = pass_on.tick() => {
                for message in link.newest.take(node) {
                    link.queue(&message);
                }
            }
            _ = status.tick() => {
                if let Some(status) = own_status(node) {
                    link.queue(&status);
                }
                for (method, params) in node.updates.reports(node, &mut reported) {
                    link.queue(&notification(method, &params));
                }
            }
            _ = heartbeat.tick() => link.queue(&[]),
            () = sleep_until(link.last_seen + REMOTE_TIMEOUT) => {
                return "nothing arrived for too long";
            }
        }
    }
}

/// What a session keeps between messages.
struct Link<'a> {
    node: &'a Arc<Node>,
    channel: &'a mut Channel,
    assembler: Assembler,
    /// Where the engine's answers come back.
    answers: mpsc::UnboundedSender<Vec<u8>>,
    /// Where configurations go to be checked.
    configs: mpsc::UnboundedSender<(Value, Value)>,
    newest: Newest,
    /// Plaintexts on their way to the controller.
    queue: VecDeque<Vec<u8>>,
    last_seen: Instant,
}

impl Link<'_> {
    fn queue(&mut self, message: &[u8]) {
        match split(message) {
            Some(parts) => self.queue.extend(parts),
            None => log::error!("dropped a message longer than the source link takes"),
        }
    }

    /// Takes what arrived; an error is why the link ends.
    fn take(
        &mut self,
        message: Option<Result<Message, tungstenite::Error>>,
    ) -> Result<(), &'static str> {
        let bytes = match message {
            Some(Ok(Message::Binary(bytes))) => bytes,
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => return Ok(()),
            _ => return Err("the controller closed it"),
        };
        let opened = self.channel.open(&bytes);
        let plaintext = opened.map_err(|_| "a message didn't decrypt")?;
        // Only this shows that the controller is there (ADR-0041 D1)
        self.last_seen = Instant::now();
        let whole = self.assembler.push(plaintext);
        if let Some(message) = whole.map_err(|_| "its fragments don't fit together")? {
            let from = *self.channel.remote_key();
            receive(self.node, from, &message, &self.answers, &self.configs);
        }
        Ok(())
    }
}

pub(crate) fn rpc(body: &Value) -> Vec<u8> {
    let mut out = vec![TYPE_RPC];
    out.extend_from_slice(body.to_string().as_bytes());
    out
}

fn notification(method: &str, params: &Value) -> Vec<u8> {
    rpc(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
}

fn answer(id: &Value, result: Result<Value, RpcError>) -> Vec<u8> {
    rpc(&match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(RpcError { code, message }) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    })
}

pub(crate) fn refusal(code: i64, message: &str) -> RpcError {
    RpcError {
        code,
        message: message.to_owned(),
    }
}

/// A `config.apply`'s id, and its configuration once checked.
type Checked = (Value, Result<(u64, Value), RpcError>);

/// Checks configurations one after the other. A large one takes a while, which
/// no async thread should be held up for.
async fn clamp_in_turn(
    mut arriving: mpsc::UnboundedReceiver<(Value, Value)>,
    ready: mpsc::UnboundedSender<Checked>,
) {
    while let Some((id, params)) = arriving.recv().await {
        let checked = tokio::task::spawn_blocking(move || config_of(&params)).await;
        let failed = |_| {
            Err(refusal(
                INVALID_PARAMS,
                "the configuration can't be checked",
            ))
        };
        if ready.send((id, checked.unwrap_or_else(failed))).is_err() {
            return;
        }
    }
}

/// Handles a message of the controller with the key `from`. A configuration goes to be checked;
/// the engine's answers come through `answers` when they're ready.
fn receive(
    node: &Arc<Node>,
    from: [u8; 32],
    message: &[u8],
    answers: &mpsc::UnboundedSender<Vec<u8>>,
    configs: &mpsc::UnboundedSender<(Value, Value)>,
) {
    let Some((&TYPE_RPC, body)) = message.split_first() else {
        return;
    };
    let Ok(mut request) = serde_json::from_slice::<Value>(body) else {
        log::warn!("ignored a message of the controller that isn't JSON");
        return;
    };
    let (Some(method), Some(id)) = (request["method"].as_str(), request.get("id")) else {
        return;
    };
    let (method, id) = (method.to_owned(), id.clone());
    let params = request["params"].take();
    if method == "config.apply" {
        let _ = configs.send((id, params));
        return;
    }
    if method.starts_with("update.") {
        // At once, so that they count in the order they came
        let mut result = Err(refusal(NOT_AVAILABLE, "this source has left"));
        // An owner that was left approves nothing any more
        node.joiner.if_trusted(&from, || {
            result = updates::link::answer(node, &method, &params);
        });
        let _ = answers.send(answer(&id, result));
        return;
    }
    let (node, answers) = (Arc::clone(node), answers.clone());
    tokio::spawn(async move {
        let moved = match method.as_str() {
            "pair.with" => switching::pair_with(&node, &from, &params).await,
            "pair.remove" => switching::pair_remove(&node, &from, &params).await,
            _ => {
                let result = if node.joiner.if_trusted(&from, || ()) {
                    call(&node, &method, params).await
                } else {
                    Err(refusal(NOT_AVAILABLE, "this source has left"))
                };
                let _ = answers.send(answer(&id, result));
                return;
            }
        };
        let left = moved.as_ref().ok().copied();
        let _ = answers.send(answer(&id, moved.map(|_| json!({}))));
        if let Some(left) = left {
            // The answer goes out first
            tokio::time::sleep(LAST_WORD).await;
            switching::move_on(&node, left);
        }
    });
}

/// `config.apply`'s revision, and its params as the engine gets them: clamped,
/// without the revision, which this node's own link gives it.
pub(crate) fn config_of(params: &Value) -> Result<(u64, Value), RpcError> {
    let lists = [
        &params["surfaces"],
        &params["scenes"],
        &params["publish"]["surfaces"],
    ];
    if !lists.iter().all(|list| list.is_array()) {
        return Err(refusal(INVALID_PARAMS, "not a configuration"));
    }
    let mut config = clamp("ConfigApplyParams", params, &mut folo_store::new_id)
        .map_err(|error| refusal(INVALID_PARAMS, &error.to_string()))?;
    let revision = config
        .as_object_mut()
        .and_then(|config| config.remove("revision"));
    let revision = revision.and_then(|revision| revision.as_u64());
    Ok((revision.unwrap_or_default(), config))
}

/// A request's result, from the engine.
async fn call(node: &Arc<Node>, method: &str, params: Value) -> Result<Value, RpcError> {
    match method {
        "inputs.list" | "media.control" | "media.art" => {}
        "restart" if params["component"] == "engine" => {}
        "restart" => return Err(refusal(INVALID_PARAMS, "only the engine can be restarted")),
        _ => return Err(refusal(METHOD_NOT_FOUND, "method not found")),
    }
    let result = node.supervisor.request(method, params).await;
    match result {
        Ok(inputs) if method == "inputs.list" => Ok(with_screens(node, inputs).await),
        Ok(result) => Ok(result),
        Err(RequestError::Rpc(error)) => Err(error),
        Err(RequestError::Offline | RequestError::Timeout) => {
            Err(refusal(NOT_AVAILABLE, "the effect engine doesn't answer"))
        }
    }
}

/// `status` while the engine isn't linked to send it (ADR-0043 D4).
fn own_status(node: &Node) -> Option<Vec<u8>> {
    if node.supervisor.linked() {
        return None;
    }
    let worker = node.supervisor.status().state;
    let state = match worker {
        WorkerState::Failed | WorkerState::Stopped => "degraded",
        WorkerState::Starting | WorkerState::Running => "starting",
    };
    let params =
        json!({"state": state, "workers": {WORKER: worker.name()}, "inputs": {}, "errors": []});
    Some(rpc(
        &json!({"jsonrpc": "2.0", "method": "status", "params": params}),
    ))
}

/// What has been passed on of what the engine sent.
#[derive(Default)]
struct Newest {
    /// This link's first `config.apply` was taken.
    configured: bool,
    /// The newest update passed on.
    update: u64,
    /// The local programs' frames, in place of the engine's (ADR-0050 D20).
    local: LocalFrames,
}

impl Newest {
    /// What the engine sent since the last time, the newest of each, in the
    /// order it came, with the local programs' frames for the surfaces they feed.
    fn take(&mut self, node: &Node) -> Vec<Vec<u8>> {
        if !self.configured {
            return Vec::new();
        }
        let chosen = self.local.choose(node);
        let linked = node.supervisor.linked();
        let engine = if linked {
            self.engine(node, !chosen.is_empty())
        } else {
            Vec::new()
        };
        self.local.merge(engine, &chosen, linked)
    }

    /// What the engine sent since the last time. While local programs send,
    /// its activity is left out: the node reports the source's itself.
    fn engine(&mut self, node: &Node, programs: bool) -> Vec<Vec<u8>> {
        let since = self.update;
        let (mut messages, update) = node.supervisor.received(|received| {
            let mut out: Vec<(u64, Vec<u8>)> = Vec::new();
            for (method, sent) in &received.notifications {
                if sent.update > since && !(programs && method == "activity") {
                    out.push((sent.update, notification(method, &sent.value)));
                }
            }
            for sent in received.levels.values().filter(|sent| sent.update > since) {
                out.push((sent.update, notification("levels", &sent.value)));
            }
            for ((kind, _), sent) in &received.frames {
                if sent.update > since {
                    let mut message = Vec::with_capacity(sent.value.len() + 1);
                    message.push(*kind);
                    message.extend_from_slice(&sent.value);
                    out.push((sent.update, message));
                }
            }
            (out, received.updates)
        });
        self.update = update;
        messages.sort_by_key(|(update, message)| {
            // A frame says more when the activity it goes with is known
            (message.first() == Some(&TYPE_SURFACE), *update)
        });
        messages.into_iter().map(|(_, message)| message).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_configurations_are_taken_as_such() {
        for bad in [
            json!(null),
            json!({}),
            json!({"surfaces": [], "scenes": []}),
        ] {
            assert_eq!(config_of(&bad).unwrap_err().code, INVALID_PARAMS, "{bad}");
        }
        let params = json!({"revision": 7, "inputs": {}, "surfaces": [], "scenes": [],
            "publish": {"surfaces": [], "signals": [], "levels": []}});
        let (revision, config) = config_of(&params).unwrap();
        assert_eq!(revision, 7);
        assert!(config.get("revision").is_none());
        assert_eq!(config["surfaces"], json!([]));
    }

    /// The controller sends a large message and reads nothing until it is out,
    /// over a connection that holds a few bytes: this end has to read while its
    /// own `status` is stuck.
    #[tokio::test]
    async fn a_session_reads_while_it_sends() {
        use folo_identity::Identity;
        use folo_pairing::noise::{Initiator, respond};
        use tokio_tungstenite::tungstenite::protocol::Role;

        let dir = std::env::temp_dir().join(format!("folo-duplex-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let controller = Identity::generate().unwrap();
        let (initiator, first) =
            Initiator::start(node.identity.secret_key(), controller.public_key_bytes()).unwrap();
        let (mut theirs, answer) = respond(controller.secret_key(), &first).unwrap();
        let mut ours = initiator.finish(&answer).unwrap();
        assert!(
            node.joiner
                .trust(controller.public_key_bytes(), node.joiner.departures())
        );
        let (near, far) = tokio::io::duplex(64);
        let mut near = WebSocketStream::from_raw_socket(near, Role::Client, None).await;
        let mut far = WebSocketStream::from_raw_socket(far, Role::Server, None).await;
        let request = json!({"jsonrpc": "2.0", "id": 9, "method": "packs.install",
            "params": {"inline": "x".repeat(300_000)}});
        let peer = async {
            for part in split(&rpc(&request)).unwrap() {
                let sealed = theirs.seal(&part).unwrap();
                far.send(Message::binary(sealed)).await.unwrap();
            }
            loop {
                let Some(Ok(Message::Binary(bytes))) = far.next().await else {
                    panic!("the link ended");
                };
                let message = theirs.open(&bytes).unwrap();
                if message.windows(6).any(|w| w == b"-32601") {
                    return;
                }
            }
        };
        tokio::select! {
            why = session(&node, &mut near, &mut ours) => panic!("{why}"),
            done = timeout(Duration::from_secs(4), peer) => done.expect("the answer"),
        }
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn other_methods_are_refused() {
        let dir = std::env::temp_dir().join(format!("folo-session-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        for (method, params, code) in [
            ("packs.install", json!({}), METHOD_NOT_FOUND),
            ("restart", json!({"component": "node"}), INVALID_PARAMS),
            ("restart", json!({"component": "engine"}), NOT_AVAILABLE),
            ("inputs.list", json!({}), NOT_AVAILABLE),
        ] {
            let refused = call(&node, method, params).await.unwrap_err();
            assert_eq!(refused.code, code, "{method}");
        }
        // Without an engine the node says how things are itself
        let status = own_status(&node).unwrap();
        let status: Value = serde_json::from_slice(&status[1..]).unwrap();
        let params = status["params"].clone();
        serde_json::from_value::<folo_protocol::generated::StatusParams>(params).unwrap();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }
}
