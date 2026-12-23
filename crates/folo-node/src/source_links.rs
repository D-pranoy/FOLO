//! The controller's side of remote sources (RB-16 steps 1 and 3, ADR-0040):
//! it issues invites, answers the Noise handshake, pins a source's key when
//! its invite's proof is right, and keeps the links of paired sources. What
//! goes over a link comes with RB-16 step 5. No code, secret or proof is ever
//! logged.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_identity::{fingerprint, node_id};
use folo_pairing::invite::{Invite, Invites, IssueError, address};
use folo_pairing::noise::{Channel, respond};
use folo_protocol::clamp::clamp;
use folo_store::{Doc, StoreError};
use folo_supervisor::config::LOCAL_SOURCE;
use folo_supervisor::link::{HANDSHAKE_TIMEOUT, VERSIONS};
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot, watch};
use tokio::time::timeout;

use crate::api::{self, Refused, SOURCES};
use crate::node::Node;
use crate::server::{self, error};

/// A link on which nothing arrived for this long is closed (ADR-0040 D7).
pub const LINK_TIMEOUT: Duration = Duration::from_secs(15);
/// How often a link checks its source is still paired.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// Other machines' connections in the handshake at once (ADR-0040 D8).
const HANDSHAKES: usize = 16;
/// `InviteRequest` in specs/schema/api.json: the default, least and most.
const USES: (u64, u64, u64) = (1, 1, 64);
const TTL_S: (u64, u64, u64) = (600, 60, 86_400);

/// The invites, and the links of paired sources.
pub struct SourceLinks {
    invites: Invites,
    links: Mutex<Links>,
    /// Held while a source is paired or unpaired, disk included, and while a
    /// restore replaces the documents: one at a time.
    pairing: Mutex<()>,
    handshakes: Arc<Semaphore>,
    stopping: watch::Sender<bool>,
}

#[derive(Default)]
struct Links {
    next: u64,
    /// Source id: its link's number, and what ends the link when dropped.
    open: HashMap<String, (u64, oneshot::Sender<()>)>,
}

impl Default for SourceLinks {
    fn default() -> Self {
        Self {
            invites: Invites::default(),
            links: Mutex::default(),
            pairing: Mutex::default(),
            handshakes: Arc::new(Semaphore::new(HANDSHAKES)),
            stopping: watch::Sender::new(false),
        }
    }
}

impl SourceLinks {
    fn lock(&self) -> MutexGuard<'_, Links> {
        self.links.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps the pairings as they are until it is dropped. It is held over
    /// file writes, so take it off the async threads.
    pub fn pairing(&self) -> MutexGuard<'_, ()> {
        self.pairing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the source `id` is linked now.
    #[must_use]
    pub fn linked(&self, id: &str) -> bool {
        self.lock().open.contains_key(id)
    }

    /// A place among the handshakes of other machines, while there is one.
    #[must_use]
    pub fn handshake_turn(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.handshakes).try_acquire_owned().ok()
    }

    /// Ends every link, when the node stops.
    pub fn stop(&self) {
        self.stopping.send_replace(true);
    }

    /// Registers a link; the source's older one ends, as its sender drops.
    fn open(&self, id: &str) -> (u64, oneshot::Receiver<()>) {
        let (replace, replaced) = oneshot::channel();
        let mut links = self.lock();
        links.next += 1;
        let number = links.next;
        links.open.insert(id.to_owned(), (number, replace));
        (number, replaced)
    }

    /// Ends the link of a source that was unpaired, as its sender drops.
    fn end(&self, id: &str) {
        self.lock().open.remove(id);
    }

    fn close(&self, id: &str, number: u64) {
        let mut links = self.lock();
        if links.open.get(id).is_some_and(|(open, _)| *open == number) {
            links.open.remove(id);
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The answer to what only a controller does.
#[must_use]
pub fn not_a_controller(status: StatusCode) -> Response {
    error(status, "not_a_controller", "this node is a source")
}

// ---------------------------------------------------------------- invites

/// A whole number of an invite request within its limits.
fn limited(body: &Value, key: &str, limits: (u64, u64, u64)) -> Option<u64> {
    let (default, least, most) = limits;
    let Some(value) = body.get(key) else {
        return Some(default);
    };
    // JSON Schema's integers include 5.0
    let number = value.as_f64().filter(|n| n.fract() == 0.0)?;
    (least..=most).find(|n| {
        #[allow(clippy::cast_precision_loss)] // the limits are far below 2^52
        let n = *n as f64;
        n.total_cmp(&number).is_eq()
    })
}

/// An invite request's uses and lifetime.
fn request_of(body: &Value) -> Option<(u32, Duration)> {
    let known = |key: &String| key == "uses" || key == "ttl_s";
    if !body.as_object()?.keys().all(known) {
        return None;
    }
    let uses = u32::try_from(limited(body, "uses", USES)?).ok()?;
    Some((uses, Duration::from_secs(limited(body, "ttl_s", TTL_S)?)))
}

/// `409`: remote access is on, and no name or address is allowed.
pub(crate) fn no_address() -> Response {
    error(
        StatusCode::CONFLICT,
        "no_address",
        "add this machine's name or address to remote_access.allowed_hosts first",
    )
}

/// Where sources and clients reach this node: the names its Host check accepts
/// (ADR-0040 D4), the configured ones first (ADR-0044 D10).
pub(crate) fn addresses(node: &Node) -> Vec<String> {
    let port = node.listen.port();
    let settings = node.settings();
    let remote = &settings.settings.remote_access;
    if !remote.enabled {
        return address("127.0.0.1", port).into_iter().collect();
    }
    let configured = remote.allowed_hosts.iter();
    let mut hosts: Vec<String> = configured.map(|host| host.to_string()).collect();
    hosts.push(server::local_name(&node.name));
    hosts.extend(lan_address(node.listen.ip()).map(|ip| ip.to_string()));
    let mut addresses: Vec<String> = Vec::new();
    for address in hosts.iter().filter_map(|host| address(host, port)) {
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    addresses
}

/// This machine's private address: the one it listens on or, listening on
/// all, the one its default route leaves from. Connecting a UDP socket only
/// picks the route: nothing is sent.
fn lan_address(listen: IpAddr) -> Option<IpAddr> {
    let ip = if listen.is_unspecified() {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        // TEST-NET-1 (RFC 5737): no machine has it
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
        socket.local_addr().ok()?.ip()
    } else {
        listen
    };
    server::private(ip).then_some(ip)
}

/// `POST /sources/invites` (docs/specs/client-api.md#source-invites-and-joining).
pub async fn create_invite(State(node): State<Arc<Node>>, body: api::Body) -> Response {
    if node.role != "controller" {
        return not_a_controller(StatusCode::CONFLICT);
    }
    let body = match body {
        Ok(bytes) if bytes.is_empty() => json!({}),
        body => match api::read_json(body) {
            Ok(body) => body,
            Err(refused) => return *refused,
        },
    };
    let Some((uses, ttl)) = request_of(&body) else {
        let why = "uses must be a whole number from 1 to 64, and ttl_s one from 60 to 86400";
        return error(StatusCode::BAD_REQUEST, "bad_body", why);
    };
    let addresses = addresses(&node);
    if addresses.is_empty() {
        return no_address();
    }
    let issued = node
        .sources
        .invites
        .issue(uses, ttl, Instant::now(), unix_now());
    let new = match issued {
        Ok(new) => new,
        Err(IssueError::Full) => return Refused::Full.response(),
        Err(IssueError::Random) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "the operating system gave no random bytes",
            );
        }
    };
    log::info!(
        "issued source invite {} for {uses} use(s), valid for {} s",
        new.id,
        ttl.as_secs()
    );
    let invite = Invite {
        public_key: *node.identity.public_key_bytes(),
        addresses,
        secret: new.secret,
        expires: new.expires,
        name: node.name.clone(),
    };
    let code = invite.code();
    let body = json!({"id": new.id, "code": code.as_str(), "expires": new.expires});
    (StatusCode::CREATED, Json(body)).into_response()
}

/// `GET /sources/invites`: the invites that can still be used, without codes.
pub async fn invites(State(node): State<Arc<Node>>) -> Json<Value> {
    let outstanding = node.sources.invites.outstanding(Instant::now(), unix_now());
    let list = outstanding
        .iter()
        .map(|i| json!({"id": i.id, "uses": i.uses, "expires": i.expires}));
    Json(list.collect())
}

/// `DELETE /sources/invites/{id}`: cancels an invite.
pub async fn cancel_invite(State(node): State<Arc<Node>>, Path(id): Path<String>) -> Response {
    let invites = &node.sources.invites;
    if !invites.cancel(&id, Instant::now(), unix_now()) {
        return Refused::NotFound.response();
    }
    log::info!("cancelled source invite {id}");
    StatusCode::NO_CONTENT.into_response()
}

// ---------------------------------------------------------------- pairing

/// `DELETE /sources/{id}`: unpairs a source. Its key is forgotten, on disk
/// too before the answer, and its link ends at once. The node's own engine
/// isn't a paired source.
pub async fn unpair(State(node): State<Arc<Node>>, Path(id): Path<String>) -> Response {
    if id == LOCAL_SOURCE {
        return error(
            StatusCode::CONFLICT,
            "not_paired",
            "the local source isn't a paired one",
        );
    }
    let done = tokio::task::spawn_blocking(move || unpair_now(&node, &id)).await;
    done.unwrap_or_else(|_| {
        let why = "the source can't be unpaired";
        error(StatusCode::INTERNAL_SERVER_ERROR, "internal", why)
    })
}

fn unpair_now(node: &Node, id: &str) -> Response {
    let _pairing = node.sources.pairing();
    let answer = api::delete_item(node, SOURCES, id);
    if answer.status() == StatusCode::NO_CONTENT {
        node.sources.end(id);
        log::info!("unpaired source {id}");
    }
    // Also when it is gone already: the disk may still have it, after an
    // unpairing that couldn't be saved
    if let Err(why) = node.store.save(Doc::Sources) {
        log::error!("sources.json can't be written yet: {why}");
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the source is unpaired, but this isn't saved yet: try again",
        );
    }
    answer
}

/// Whether `sources.json` pins this key for the source `id`.
fn paired(node: &Node, id: &str, key: &str) -> bool {
    let document = node.store.get(Doc::Sources);
    api::find(&document, SOURCES, id).is_some_and(|source| source["public_key"] == key)
}

/// Pins a source's key: a new source, or the one with its id.
fn pin(node: &Node, id: &str, key: &str, name: &str) -> Result<(), Refused> {
    node.store.update(Doc::Sources, |document| {
        let mut all = api::list(document, SOURCES).to_vec();
        if let Some(known) = all.iter_mut().find(|source| source["id"] == id) {
            known["public_key"] = json!(key);
        } else if all.len() >= api::room(SOURCES) {
            return Err(Refused::Full);
        } else {
            let source = json!({"id": id, "name": name, "role": "owner", "public_key": key});
            let source = clamp(SOURCES.definition, &source, &mut folo_store::new_id);
            all.push(source.map_err(|e| StoreError::Structural {
                file: Doc::Sources.file().into(),
                why: e.to_string(),
            })?);
        }
        Ok(api::with_list(document, SOURCES, all))
    })?;
    api::written(node, Doc::Sources);
    Ok(())
}

/// Pairs a source, on disk before it hears of it, so neither side forgets alone.
fn pair(node: &Node, id: &str, key: &str, name: &str) -> Result<(), Refused> {
    let _pairing = node.sources.pairing();
    pin(node, id, key, name)?;
    if let Err(why) = node.store.save(Doc::Sources) {
        log::error!("the new source isn't saved yet: {why}");
    }
    Ok(())
}

/// A source's payload, checked: the link's version, or why it is refused.
/// Refusals are for the log only and hold nothing the source sent but its id.
async fn admit(node: &Arc<Node>, channel: &Channel, hello: &[u8]) -> Result<&'static str, String> {
    let hello: Value = serde_json::from_slice(hello).map_err(|_| "its hello isn't JSON")?;
    let offered = hello["version"].as_array().into_iter().flatten();
    let offered: Vec<&str> = offered.filter_map(Value::as_str).collect();
    let version = VERSIONS
        .into_iter()
        .find(|version| offered.contains(version))
        .ok_or("no common source link version")?;
    let id = node_id(channel.remote_key());
    if hello["node"]["id"] != id.as_str() {
        return Err("it names another node id than its key's".into());
    }
    let key = URL_SAFE_NO_PAD.encode(channel.remote_key());
    let purpose = &hello["purpose"];
    match purpose["kind"].as_str() {
        Some("connect") if paired(node, &id, &key) => Ok(version),
        Some("connect") => Err("it isn't paired".into()),
        Some("invite") => {
            let proof = purpose["proof"].as_str().unwrap_or_default();
            let invites = &node.sources.invites;
            let redeemed = invites
                .redeem(proof, channel.handshake_hash(), Instant::now(), unix_now())
                .ok_or("no usable invite has its proof")?;
            let name = hello["node"]["name"].as_str().unwrap_or_default();
            let (pairing, own, name) = (Arc::clone(node), id.clone(), name.to_owned());
            let paired = move || pair(&pairing, &own, &key, &name);
            if !matches!(tokio::task::spawn_blocking(paired).await, Ok(Ok(()))) {
                invites.give_back(&redeemed);
                return Err("sources.json can't take another source".into());
            }
            log::info!("paired source {} by invite", fingerprint(&id));
            Ok(version)
        }
        _ => Err("only the purposes connect and invite are served".into()),
    }
}

/// The next binary message, within the handshake's time.
async fn next(socket: &mut WebSocket) -> Option<Vec<u8>> {
    timeout(HANDSHAKE_TIMEOUT, async {
        loop {
            match socket.recv().await?.ok()? {
                Message::Binary(bytes) => return Some(bytes.to_vec()),
                Message::Ping(_) | Message::Pong(_) => {}
                Message::Text(_) | Message::Close(_) => return None,
            }
        }
    })
    .await
    .ok()?
}

async fn send(socket: &mut WebSocket, bytes: Vec<u8>) -> bool {
    let sending = socket.send(Message::Binary(bytes.into()));
    matches!(timeout(HANDSHAKE_TIMEOUT, sending).await, Ok(Ok(())))
}

/// The handshake; returns the channel and the source's id once it is `ok`.
async fn handshake(
    node: &Arc<Node>,
    socket: &mut WebSocket,
    first: &[u8],
) -> Option<(Channel, String)> {
    let Ok((mut channel, answer)) = respond(node.identity.secret_key(), first) else {
        log::warn!("refused a source: its handshake isn't for this controller's key");
        return None;
    };
    if !send(socket, answer).await {
        return None;
    }
    // Until this message decrypts, the first one may have been a replay
    let hello = next(socket).await?;
    let Ok(hello) = channel.open(&hello) else {
        log::warn!("refused a source: its hello doesn't decrypt");
        return None;
    };
    let id = node_id(channel.remote_key());
    let admitted = admit(node, &channel, &hello).await;
    let welcome = match &admitted {
        Ok(version) => json!({"version": version, "result": "ok"}),
        Err(why) => {
            log::warn!("refused source {}: {why}", fingerprint(&id));
            json!({"version": VERSIONS[0], "result": "rejected"})
        }
    };
    let welcome = channel.seal(welcome.to_string().as_bytes()).ok()?;
    let sent = send(socket, welcome).await;
    (sent && admitted.is_ok()).then_some((channel, id))
}

/// Serves a source's connection, whose first message was `first`.
pub async fn serve(
    node: Arc<Node>,
    mut socket: WebSocket,
    first: &[u8],
    turn: Option<OwnedSemaphorePermit>,
) {
    if node.role != "controller" {
        log::warn!("refused a source: this node is a source itself");
        return;
    }
    let mut stopping = node.sources.stopping.subscribe();
    let done = tokio::select! {
        done = handshake(&node, &mut socket, first) => done,
        _ = stopping.wait_for(|stop| *stop) => None,
    };
    drop(turn);
    if let Some((channel, id)) = done {
        let (number, replaced) = node.sources.open(&id);
        log::info!("source {} linked", fingerprint(&id));
        let why = tokio::select! {
            why = session(&node, &mut socket, channel, &id) => why,
            _ = replaced => "it linked again or was unpaired",
            _ = stopping.wait_for(|stop| *stop) => "the node is stopping",
        };
        node.sources.close(&id, number);
        log::info!("source {} unlinked: {why}", fingerprint(&id));
    }
    let _ = timeout(CHECK_EVERY, socket.send(Message::Close(None))).await;
}

/// A linked source, until the link ends; returns why it did.
async fn session(
    node: &Node,
    socket: &mut WebSocket,
    mut channel: Channel,
    id: &str,
) -> &'static str {
    let key = URL_SAFE_NO_PAD.encode(channel.remote_key());
    let mut last_seen = tokio::time::Instant::now();
    let mut check = tokio::time::interval(CHECK_EVERY);
    loop {
        tokio::select! {
            message = socket.recv() => {
                let Some(Ok(message)) = message else {
                    return "the connection ended";
                };
                last_seen = tokio::time::Instant::now();
                match message {
                    // Its messages are used from RB-16 step 5 on
                    Message::Binary(bytes) => if channel.open(&bytes).is_err() {
                        return "a message didn't decrypt";
                    },
                    Message::Ping(_) | Message::Pong(_) => {}
                    Message::Text(_) => return "it sent text",
                    Message::Close(_) => return "it closed the link",
                }
            }
            _ = check.tick() => {
                if !paired(node, id, &key) {
                    return "it isn't paired any more";
                }
                if last_seen.elapsed() > LINK_TIMEOUT {
                    return "it sent nothing for too long";
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_requests_have_defaults_and_limits() {
        let of = |body: Value| request_of(&body).map(|(uses, ttl)| (uses, ttl.as_secs()));
        assert_eq!(of(json!({})), Some((1, 600)));
        assert_eq!(of(json!({"uses": 64, "ttl_s": 60.0})), Some((64, 60)));
        for bad in [
            json!([]),
            json!(null),
            json!({"uses": 0}),
            json!({"uses": 65}),
            json!({"uses": 1.5}),
            json!({"uses": "1"}),
            json!({"uses": null}),
            json!({"ttl_s": 59}),
            json!({"ttl_s": 86_401}),
            json!({"other": 1}),
        ] {
            assert_eq!(of(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn a_new_link_replaces_the_old_one_and_the_old_one_cant_close_it() {
        let links = SourceLinks::default();
        let (first, mut replaced) = links.open("a");
        assert!(links.linked("a") && !links.linked("b"));
        let (second, _keep) = links.open("a");
        assert!(
            replaced
                .try_recv()
                .is_err_and(|e| e == oneshot::error::TryRecvError::Closed)
        );
        links.close("a", first);
        assert!(links.linked("a"));
        links.close("a", second);
        assert!(!links.linked("a"));
    }

    #[test]
    fn strangers_get_a_limited_number_of_handshakes() {
        let links = SourceLinks::default();
        let mut turns: Vec<_> = (0..HANDSHAKES).map(|_| links.handshake_turn()).collect();
        assert!(turns.iter().all(Option::is_some));
        assert!(links.handshake_turn().is_none());
        turns.pop();
        assert!(links.handshake_turn().is_some());
    }
}
