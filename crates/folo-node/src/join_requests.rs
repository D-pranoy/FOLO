//! The controller's side of join requests (RB-16 step 4, ADR-0045): it answers
//! a source that has no invite with a nonce, lists the request once the source
//! has revealed its own, and pairs it when an admin has approved the code and a
//! person at the source has confirmed it. Anything out of order ends the link.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_discovery::{claimed_name, plain};
use folo_identity::{fingerprint, node_id};
use folo_pairing::noise::Channel;
use folo_pairing::request::{Attempts, Nonce, Place, REQUEST_TTL, REVEAL_TIMEOUT, code, decode};
use folo_supervisor::link::{REMOTE_HEARTBEAT, REMOTE_TIMEOUT, REMOTE_VERSIONS};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::time::{Instant as Moment, sleep_until, timeout_at};

use crate::api::{self, Refused};
use crate::node::Node;
use crate::server::error;
use crate::source_links::{Refusal, Turn, not_a_controller, pair, send, unix_now};

/// What the admin said of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Waiting,
    Approved,
    Rejected,
}

/// A request both people can compare the code of.
struct Listed {
    id: String,
    node: Value,
    code: String,
    expires: u64,
    /// The person at the source has confirmed the code.
    confirmed: bool,
    decision: watch::Sender<Decision>,
}

/// The requests, and how many attempts there may be.
#[derive(Default)]
pub struct JoinRequests {
    attempts: Attempts,
    listed: Mutex<Vec<Listed>>,
}

impl JoinRequests {
    fn lock(&self) -> MutexGuard<'_, Vec<Listed>> {
        self.listed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The node ids of the sources that wait.
    #[must_use]
    pub fn sources(&self) -> Vec<String> {
        let listed = self.lock();
        let ids = listed.iter().filter_map(|r| r.node["id"].as_str());
        ids.map(str::to_owned).collect()
    }
}

/// Takes a request off the list when its link ends, however it ends (D7).
struct Unlist<'a> {
    requests: &'a JoinRequests,
    id: String,
}

impl Drop for Unlist<'_> {
    fn drop(&mut self) {
        self.requests.lock().retain(|r| r.id != self.id);
    }
}

// ---------------------------------------------------------------- the link

/// The next message, decrypted; `None` ends the link.
async fn next(socket: &mut WebSocket, channel: &mut Channel) -> Option<Vec<u8>> {
    loop {
        match socket.recv().await?.ok()? {
            Message::Binary(bytes) => return channel.open(&bytes).ok(),
            Message::Ping(_) | Message::Pong(_) => {}
            Message::Text(_) | Message::Close(_) => return None,
        }
    }
}

async fn say(socket: &mut WebSocket, channel: &mut Channel, what: &Value) -> bool {
    let Ok(sealed) = channel.seal(what.to_string().as_bytes()) else {
        return false;
    };
    send(socket, sealed).await
}

/// The value of an object's only key; `None` for anything else.
fn only<'a>(message: &'a Value, key: &str) -> Option<&'a Value> {
    let object = message.as_object().filter(|object| object.len() == 1)?;
    object.get(key)
}

/// The commitment of a join request's purpose, exactly as specified.
fn commitment_of(purpose: &Value) -> Option<[u8; 32]> {
    let fields = purpose.as_object().filter(|fields| fields.len() == 2)?;
    decode(fields.get("commitment")?.as_str()?)
}

/// What the source says of itself, for the list: shown to people, so cleaned as
/// a found controller's name is (ADR-0058 D3, D4) and within the contract's
/// lengths.
fn summary(hello: &Value, id: &str) -> Value {
    let said = |key: &str| hello["node"][key].as_str().unwrap_or_default();
    let text = |key: &str, length: usize| plain(said(key)).chars().take(length).collect::<String>();
    json!({
        "id": id,
        "name": claimed_name(said("name")),
        "version": text("version", 32),
        "platform": text("platform", 64),
    })
}

/// Serves a join request whose hello has just been read. Returns the source's
/// link once it is paired and has been told so.
pub async fn serve(
    node: &Arc<Node>,
    socket: &mut WebSocket,
    mut channel: Channel,
    hello: &Value,
    address: IpAddr,
    turn: &mut Option<Turn>,
) -> Option<(Channel, String)> {
    let key = *channel.remote_key();
    let id = node_id(&key);
    let who = fingerprint(&id);
    match wait(node, socket, &mut channel, hello, address, turn).await {
        Ok(()) => {
            log::info!("paired source {who} by join request");
            Some((channel, id))
        }
        Err(why) => {
            log::warn!("the join request of source {who} ended: {why}");
            None
        }
    }
}

/// A request whose two sides are bound to their nonces.
struct Bound {
    _place: Place,
    started: Moment,
    expires: u64,
    code: String,
}

/// The payload that ends a request, or finishes it.
fn payload(result: &str) -> Value {
    json!({"version": REMOTE_VERSIONS[0], "result": result})
}

/// The exchange of ADR-0045 D1 to D8; an error is why nothing was paired.
async fn wait(
    node: &Arc<Node>,
    socket: &mut WebSocket,
    channel: &mut Channel,
    hello: &Value,
    address: IpAddr,
    turn: &mut Option<Turn>,
) -> Result<(), String> {
    let requests = &node.sources.requests;
    let key = *channel.remote_key();
    let id = node_id(&key);
    let bound = bind(requests, socket, channel, hello, address).await?;
    // It waits for people now: strangers in the handshake need the place
    drop(turn.take());
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(|e| format!("no random bytes: {e}"))?;
    let listed = Unlist {
        requests,
        id: URL_SAFE_NO_PAD.encode(random),
    };
    let summary = summary(hello, &id);
    let name = summary["name"].as_str().unwrap_or_default().to_owned();
    let (decision, mut decided) = watch::channel(Decision::Waiting);
    requests.lock().push(Listed {
        id: listed.id.clone(),
        node: summary,
        code: bound.code,
        expires: bound.expires,
        confirmed: false,
        decision,
    });
    log::info!(
        "source {} asks to join: compare the codes on both screens",
        fingerprint(&id)
    );
    both_people(
        &listed,
        (bound.started, bound.expires),
        socket,
        channel,
        &mut decided,
    )
    .await?;
    // The clock behind `started` may stand still while the computer sleeps
    if unix_now() >= bound.expires {
        return Err("it expired".into());
    }
    // Off the list before it is paired, so it can't be rejected half way
    drop(listed);
    if *decided.borrow() != Decision::Approved {
        say(socket, channel, &payload("rejected")).await;
        return Err("it was rejected".into());
    }
    let (pairing, key) = (Arc::clone(node), URL_SAFE_NO_PAD.encode(key));
    let paired = move || pair(&pairing, &id, &key, &name);
    match tokio::task::spawn_blocking(paired).await {
        Ok(Ok(())) => {}
        // Not saved, or no room: no `ok`, and the source keeps nothing either
        Ok(Err(Refusal::Rejected(why) | Refusal::Later(why))) => return Err(why),
        Err(_) => return Err("the pairing failed".into()),
    }
    if !say(socket, channel, &payload("ok")).await {
        return Err("it is paired here, but the connection ended before it was told".into());
    }
    Ok(())
}

/// Commitment, nonce, reveal (D1): after this neither side, nor anyone in
/// between, can change the code.
async fn bind(
    requests: &JoinRequests,
    socket: &mut WebSocket,
    channel: &mut Channel,
    hello: &Value,
    address: IpAddr,
) -> Result<Bound, String> {
    let (key, hash) = (*channel.remote_key(), *channel.handshake_hash());
    let mut offered = hello["version"].as_array().into_iter().flatten();
    if !offered.any(|own| own == REMOTE_VERSIONS[0]) {
        return Err("it speaks no version with join requests".into());
    }
    if hello["node"]["id"] != node_id(&key).as_str() {
        return Err("it names another node id than its key's".into());
    }
    let commitment = commitment_of(&hello["purpose"]).ok_or("it sent no commitment")?;
    let nonce = Nonce::generate().map_err(|e| format!("no random bytes: {e}"))?;
    // From here on the attempt counts, whatever the source does next (D4)
    let place = match requests.attempts.take(&key, address, Instant::now()) {
        Ok(place) => place,
        Err(full) => {
            say(socket, channel, &payload("rejected")).await;
            return Err(format!("there is no room for it ({full:?})"));
        }
    };
    let (started, expires) = (Moment::now(), unix_now() + REQUEST_TTL.as_secs());
    let mut pending = payload("pending");
    pending["nonce"] = json!(nonce.text());
    if !say(socket, channel, &pending).await {
        return Err("the connection ended".into());
    }
    let revealed = timeout_at(Moment::now() + REVEAL_TIMEOUT, async {
        loop {
            match next(socket, channel).await {
                Some(message) if message.is_empty() => {}
                message => return message,
            }
        }
    });
    let revealed = revealed.await.map_err(|_| "it revealed nothing in time")?;
    let revealed = revealed.ok_or("the connection ended")?;
    let revealed: Value = serde_json::from_slice(&revealed).unwrap_or_default();
    let theirs = only(&revealed, "nonce").and_then(Value::as_str);
    let theirs = theirs.and_then(Nonce::parse);
    let theirs = theirs.ok_or("its message isn't a nonce")?;
    if !theirs.opens(&commitment, &hash) {
        return Err("its nonce doesn't fit its commitment".into());
    }
    Ok(Bound {
        _place: place,
        started,
        expires,
        code: code(&hash, &theirs, &nonce),
    })
}

/// Waits until the admin has approved the request and the person at the source
/// has confirmed it (D6), in either order.
async fn both_people(
    listed: &Unlist<'_>,
    (started, expires): (Moment, u64),
    socket: &mut WebSocket,
    channel: &mut Channel,
    decided: &mut watch::Receiver<Decision>,
) -> Result<(), String> {
    let mut confirmed = false;
    let mut last_seen = Moment::now();
    let mut heartbeat = tokio::time::interval(REMOTE_HEARTBEAT);
    while !(confirmed && *decided.borrow() == Decision::Approved) {
        tokio::select! {
            message = next(socket, channel) => {
                let message = message.ok_or("the connection ended")?;
                last_seen = Moment::now();
                if message.is_empty() {
                    continue;
                }
                let message: Value = serde_json::from_slice(&message).unwrap_or_default();
                if confirmed || only(&message, "confirmed") != Some(&json!(true)) {
                    return Err("a message out of order".into());
                }
                confirmed = true;
                let mut all = listed.requests.lock();
                for request in all.iter_mut().filter(|r| r.id == listed.id) {
                    request.confirmed = true;
                }
            }
            changed = decided.changed() => {
                if changed.is_err() || *decided.borrow() == Decision::Rejected {
                    say(socket, channel, &payload("rejected")).await;
                    return Err("it was rejected".into());
                }
            }
            _ = heartbeat.tick() => {
                if unix_now() >= expires {
                    return Err("it expired".into());
                }
                let sealed = channel.seal(&[]).map_err(|e| e.to_string())?;
                if !send(socket, sealed).await {
                    return Err("the connection ended".into());
                }
            }
            () = sleep_until(started + REQUEST_TTL) => return Err("it expired".into()),
            () = sleep_until(last_seen + REMOTE_TIMEOUT) => {
                return Err("it sent nothing for too long".into());
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the API

/// `GET /sources/join-requests` (docs/specs/client-api.md#join-requests).
pub async fn list(State(node): State<Arc<Node>>) -> Json<Value> {
    let requests: Vec<Value> = node
        .sources
        .requests
        .lock()
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "node": r.node,
                "verification_code": r.code,
                "expires": r.expires,
                "confirmed": r.confirmed,
                "approved": *r.decision.borrow() == Decision::Approved,
            })
        })
        .collect();
    let mut answer = json!({"requests": requests});
    if let Some(wait) = node.sources.requests.attempts.wait(Instant::now()) {
        answer["limited_until"] = json!(unix_now() + wait.as_secs().max(1));
    }
    Json(answer)
}

/// The code a person compared: `{"verification_code": "123456"}`.
pub(crate) fn compared(body: api::Body) -> Result<String, api::Refusal> {
    let body = api::read_json(body)?;
    let code = only(&body, "verification_code").and_then(Value::as_str);
    let code = code.filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit()));
    code.map(str::to_owned).ok_or_else(|| {
        let why = "the body must be {\"verification_code\": \"<6 digits>\"}";
        Box::new(error(StatusCode::BAD_REQUEST, "bad_body", why))
    })
}

/// The answer to a code that isn't the one shown.
pub(crate) fn other_code() -> Response {
    let why = "the request has another code: compare both screens again";
    error(StatusCode::CONFLICT, "code_mismatch", why)
}

/// `POST /sources/join-requests/{id}/approve`: names the request and the code
/// that was compared (D7). The source is paired once its own person confirms.
pub async fn approve(
    State(node): State<Arc<Node>>,
    Path(id): Path<String>,
    body: api::Body,
) -> Response {
    if node.role != "controller" {
        return not_a_controller(StatusCode::CONFLICT);
    }
    let code = match compared(body) {
        Ok(code) => code,
        Err(refused) => return *refused,
    };
    let requests = node.sources.requests.lock();
    let Some(request) = requests.iter().find(|r| r.id == id) else {
        return Refused::NotFound.response();
    };
    if request.code != code {
        return other_code();
    }
    // One that was rejected a moment ago stays so
    request.decision.send_if_modified(|decision| {
        let waiting = *decision == Decision::Waiting;
        if waiting {
            *decision = Decision::Approved;
        }
        waiting
    });
    StatusCode::NO_CONTENT.into_response()
}

/// `POST /sources/join-requests/{id}/reject`.
pub async fn reject(State(node): State<Arc<Node>>, Path(id): Path<String>) -> Response {
    let requests = node.sources.requests.lock();
    let Some(request) = requests.iter().find(|r| r.id == id) else {
        return Refused::NotFound.response();
    };
    request.decision.send_replace(Decision::Rejected);
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_source_calls_itself_is_plain_text() {
        let long = "x".repeat(100);
        let hello = json!({"node": {
            "id": "someone else",
            "name": "Desk\u{202e} PC\u{200b}\n(approved)",
            "version": long,
            "platform": "win\u{1b}[2Jdows",
        }});
        let summary = summary(&hello, "aaaaaaaaaaaaaaaa");
        assert_eq!(summary["id"], "aaaaaaaaaaaaaaaa");
        assert_eq!(summary["name"], "Desk PC (approved)");
        assert_eq!(summary["version"], "x".repeat(32));
        assert_eq!(summary["platform"], "win[2Jdows");
        // Beside its own fingerprint, another one as its name would mislead
        let hello = json!({"node": {"name": "k3xq-2mfa-q7tc-4pzr"}});
        assert_eq!(super::summary(&hello, "aaaaaaaaaaaaaaaa")["name"], "");
    }

    #[test]
    fn messages_have_nothing_but_what_is_specified() {
        assert_eq!(only(&json!({"nonce": 1}), "nonce"), Some(&json!(1)));
        for other in [
            json!({}),
            json!({"nonce": 1, "more": 2}),
            json!([1]),
            json!(null),
        ] {
            assert_eq!(only(&other, "nonce"), None, "{other}");
        }
        let commitment = URL_SAFE_NO_PAD.encode([7; 32]);
        let purpose = json!({"kind": "join_request", "commitment": commitment});
        assert_eq!(commitment_of(&purpose), Some([7; 32]));
        for bad in [
            json!({"kind": "join_request"}),
            json!({"kind": "join_request", "commitment": URL_SAFE_NO_PAD.encode([7; 31])}),
            json!({"kind": "join_request", "commitment": URL_SAFE_NO_PAD.encode([7; 33])}),
            json!({"kind": "join_request", "commitment": commitment, "verification_code": "1"}),
        ] {
            assert_eq!(commitment_of(&bad), None, "{bad}");
        }
    }

    #[test]
    fn what_a_stranger_says_of_itself_is_cut_to_the_contract() {
        let hello = json!({"node": {"id": "fake", "name": format!("TV\n\u{7}{}", "x".repeat(99)), "platform": 5}});
        let node = summary(&hello, "own");
        assert_eq!(node["id"], "own", "from its key");
        let name = node["name"].as_str().unwrap();
        // A line break becomes a space (ADR-0058 D4)
        assert!(name.starts_with("TV x") && name.len() == 64);
        assert_eq!(node["platform"], "");
    }
}
