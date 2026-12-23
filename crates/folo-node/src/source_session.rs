//! A source's link to its controller once it is up (RB-16 step 5, ADR-0043):
//! the node takes the controller's configuration for its effect engine,
//! answers the controller's requests, and passes on the newest of what the
//! engine sent.

use std::sync::Arc;
use std::time::Duration;

use folo_pairing::fragment::{Assembler, split};
use folo_pairing::noise::Channel;
use folo_protocol::clamp::clamp;
use folo_supervisor::link::{REMOTE_HEARTBEAT, REMOTE_TIMEOUT};
use folo_supervisor::{RequestError, RpcError, WORKER, WorkerState};
use futures_util::StreamExt as _;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, interval};
use tokio_tungstenite::tungstenite::Message;

use crate::api::with_screens;
use crate::join::{Socket, send};
use crate::node::Node;

/// What the engine sent is passed on at most this often.
const PASS_ON_EVERY: Duration = Duration::from_micros(16_667);
/// How often the node sends `status` while its engine isn't linked.
const STATUS_EVERY: Duration = Duration::from_secs(1);
/// Message type bytes (docs/specs/source-link.md#messages-inside-the-noise-channel).
const TYPE_RPC: u8 = 0x01;
const TYPE_SURFACE: u8 = 0x02;
/// JSON-RPC errors.
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const NOT_AVAILABLE: i64 = -32000;

/// The link, until it ends; returns why it did.
pub(crate) async fn session(
    node: &Arc<Node>,
    socket: &mut Socket,
    channel: &mut Channel,
) -> &'static str {
    let (answers, mut answered) = mpsc::unbounded_channel::<Vec<u8>>();
    let mut assembler = Assembler::default();
    let mut newest = Newest::default();
    let mut last_seen = Instant::now();
    let mut heartbeat = interval(REMOTE_HEARTBEAT);
    let mut status = interval(STATUS_EVERY);
    let mut pass_on = interval(PASS_ON_EVERY);
    pass_on.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let messages = tokio::select! {
            message = socket.next() => {
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    _ => return "the controller closed it",
                };
                let Ok(plaintext) = channel.open(&bytes) else {
                    return "a message didn't decrypt";
                };
                // Only this shows that the controller is there (ADR-0041 D1)
                last_seen = Instant::now();
                match assembler.push(plaintext) {
                    Ok(Some(message)) => receive(node, &message, &answers, &mut newest),
                    Ok(None) => continue,
                    Err(_) => return "its fragments don't fit together",
                }
            }
            Some(answer) = answered.recv() => vec![answer],
            _ = pass_on.tick() => newest.take(node),
            _ = status.tick() => own_status(node).into_iter().collect(),
            _ = heartbeat.tick() => {
                if last_seen.elapsed() > REMOTE_TIMEOUT {
                    return "nothing arrived for too long";
                }
                vec![Vec::new()]
            }
        };
        for message in messages {
            let Some(parts) = split(&message) else {
                log::error!("dropped a message longer than the source link takes");
                continue;
            };
            for part in parts {
                let Ok(sealed) = channel.seal(&part) else {
                    return "a message can't be encrypted";
                };
                if send(socket, sealed).await.is_err() {
                    return "the connection ended";
                }
            }
        }
    }
}

fn rpc(body: &Value) -> Vec<u8> {
    let mut out = vec![TYPE_RPC];
    out.extend_from_slice(body.to_string().as_bytes());
    out
}

fn answer(id: &Value, result: Result<Value, RpcError>) -> Vec<u8> {
    rpc(&match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(RpcError { code, message }) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    })
}

fn refusal(code: i64, message: &str) -> RpcError {
    RpcError {
        code,
        message: message.to_owned(),
    }
}

/// Handles a message of the controller. The configuration is taken and
/// answered here, before any frame rendered under it can go out; the engine's
/// answers come through `answers` when they're ready.
fn receive(
    node: &Arc<Node>,
    message: &[u8],
    answers: &mpsc::UnboundedSender<Vec<u8>>,
    newest: &mut Newest,
) -> Vec<Vec<u8>> {
    let Some((&TYPE_RPC, body)) = message.split_first() else {
        return Vec::new();
    };
    let Ok(mut request) = serde_json::from_slice::<Value>(body) else {
        log::warn!("ignored a message of the controller that isn't JSON");
        return Vec::new();
    };
    let (Some(method), Some(id)) = (request["method"].as_str(), request.get("id")) else {
        return Vec::new();
    };
    let (method, id) = (method.to_owned(), id.clone());
    let params = request["params"].take();
    if method == "config.apply" {
        let result = config_of(&params).map(|config| {
            log::debug!(
                "took configuration {} from the controller",
                params["revision"]
            );
            node.take_config(config);
            newest.configured = true;
            json!({})
        });
        return vec![answer(&id, result)];
    }
    let (node, answers) = (Arc::clone(node), answers.clone());
    tokio::spawn(async move {
        let result = call(&node, &method, params).await;
        let _ = answers.send(answer(&id, result));
    });
    Vec::new()
}

/// `config.apply`'s params as the engine gets them: clamped, without the
/// revision, which this node's own link gives it.
fn config_of(params: &Value) -> Result<Value, RpcError> {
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
    if let Some(config) = config.as_object_mut() {
        config.remove("revision");
    }
    Ok(config)
}

/// A request's result, from the engine.
async fn call(node: &Node, method: &str, params: Value) -> Result<Value, RpcError> {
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
}

impl Newest {
    /// What the engine sent since the last time, the newest of each, in the
    /// order it came.
    fn take(&mut self, node: &Node) -> Vec<Vec<u8>> {
        if !self.configured || !node.supervisor.linked() {
            return Vec::new();
        }
        let since = self.update;
        let (mut messages, update) = node.supervisor.received(|received| {
            let mut out: Vec<(u64, Vec<u8>)> = Vec::new();
            let notify = |method: &str, params: &Value| {
                rpc(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
            };
            for (method, sent) in &received.notifications {
                if sent.update > since {
                    out.push((sent.update, notify(method, &sent.value)));
                }
            }
            for sent in received.levels.values().filter(|sent| sent.update > since) {
                out.push((sent.update, notify("levels", &sent.value)));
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
        let config = config_of(&params).unwrap();
        assert!(config.get("revision").is_none());
        assert_eq!(config["surfaces"], json!([]));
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
