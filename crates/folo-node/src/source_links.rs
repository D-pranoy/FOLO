//! The controller's side of remote sources (RB-16 steps 1 and 3, ADR-0040):
//! it issues invites, answers the Noise handshake, pins a source's key when
//! its invite's proof is right, and keeps the links of paired sources, whose
//! messages `folo-supervisor` handles as it does the engine's. No code, secret or proof is ever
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
use folo_pairing::fragment::{Assembler, split};
use folo_pairing::invite::{Invite, Invites, IssueError, address};
use folo_pairing::noise::{Channel, respond};
use folo_protocol::clamp::clamp;
use folo_store::{Doc, StoreError};
use folo_supervisor::config::LOCAL_SOURCE;
use folo_supervisor::config::source_config;
use folo_supervisor::link::{HANDSHAKE_TIMEOUT, REMOTE_VERSIONS as VERSIONS};
use folo_supervisor::{LinkReader, LinkWriter, SourceLink, SplitSocket};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};
use tokio::time::timeout;

use crate::api::{self, Refused, SOURCES};
use crate::cli::SHARED_ADDRESSES;
use crate::join_requests;
use crate::node::Node;
use crate::server::{self, error};
use crate::switching;
use crate::zones;

/// How often a link checks its source is still paired.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// Other machines' connections in the handshake at once (ADR-0040 D8).
const HANDSHAKES: usize = 16;
/// How many of them one address may have, and one IPv6 /64 network, whose
/// addresses one machine can use as it likes (ADR-0041 D2).
const HANDSHAKES_PER_ADDRESS: usize = 4;
const HANDSHAKES_PER_NETWORK: usize = 12;
/// `InviteRequest` in specs/schema/api.json: the default, least and most.
const USES: (u64, u64, u64) = (1, 1, 64);
const TTL_S: (u64, u64, u64) = (600, 60, 86_400);

/// The invites, and the links of paired sources.
pub struct SourceLinks {
    invites: Invites,
    links: Mutex<Links>,
    /// The paired sources' links in the order of `sources.json`, linked or not.
    /// The output step reads them 60 times a second: held for a moment only.
    remotes: Mutex<Vec<(String, SourceLink)>>,
    /// Held while the configurations are made, so an older one can't win.
    configuring: Mutex<()>,
    /// Addresses with connections in the handshake, oldest first.
    handshakes: Arc<Mutex<Handshakes>>,
    /// Whether many machines may share an address ([`SHARED_ADDRESSES`]).
    shared_addresses: bool,
    /// Held while a source is paired or unpaired, disk included, and while a
    /// restore replaces the documents: one at a time.
    pairing: Mutex<()>,
    stopping: watch::Sender<bool>,
    /// The join requests that wait for approval (ADR-0045).
    pub requests: join_requests::JoinRequests,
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
            remotes: Mutex::default(),
            configuring: Mutex::default(),
            handshakes: Arc::default(),
            shared_addresses: SHARED_ADDRESSES,
            pairing: Mutex::default(),
            stopping: watch::Sender::new(false),
            requests: join_requests::JoinRequests::default(),
        }
    }
}

impl SourceLinks {
    fn lock(&self) -> MutexGuard<'_, Links> {
        self.links.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn remotes(&self) -> MutexGuard<'_, Vec<(String, SourceLink)>> {
        self.remotes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The paired sources' links.
    #[must_use]
    pub fn links(&self) -> Vec<(String, SourceLink)> {
        self.remotes().clone()
    }

    /// A paired source's link.
    #[must_use]
    pub fn link(&self, id: &str) -> Option<SourceLink> {
        let remotes = self.remotes();
        let found = remotes.iter().find(|(own, _)| own == id);
        found.map(|(_, link)| link.clone())
    }

    /// Gives every paired source its configuration from the documents, and
    /// forgets those that aren't paired any more.
    pub fn configure(&self, node: &Node) {
        let _order = self
            .configuring
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let zones = zones::with_effective(&node.store.get(Doc::Zones));
        let show = node.store.get(Doc::Show);
        let sources = node.store.get(Doc::Sources);
        let mut before = self.links();
        let mut remotes = Vec::new();
        for source in api::list(&sources, SOURCES) {
            let id = source["id"].as_str().unwrap_or_default();
            let key = source["public_key"].as_str().unwrap_or_default();
            if id == LOCAL_SOURCE || key.is_empty() {
                continue;
            }
            let known = before.iter().position(|(own, _)| own == id);
            let link = known.map_or_else(
                || {
                    let peer = format!("source {}", fingerprint(id));
                    node.supervisor.for_remote(peer)
                },
                |at| before.swap_remove(at).1,
            );
            let wanted = node.live.wanted(id);
            link.set_config(Some(source_config(&zones, &show, &sources, id, wanted)));
            remotes.push((id.to_owned(), link));
        }
        *self.remotes() = remotes;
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

    /// A place among the handshakes of other machines for one at `address`,
    /// while there is one and the address doesn't have its share already.
    /// Where addresses are shared, a newcomer over the share takes the place of
    /// the address's oldest instead, whose [`Evicted`] completes: a source is
    /// done in a moment, so the oldest is the one that only waits (ADR-0055 D11).
    #[must_use]
    pub fn handshake_turn(&self, address: IpAddr) -> Option<(Turn, Evicted)> {
        let address = address.to_canonical();
        let mut taken = lock_turns(&self.handshakes);
        let own = taken.open.get(&address).map_or(0, Vec::len);
        if self.shared_addresses && own >= HANDSHAKES_PER_ADDRESS {
            let oldest = taken.open.get_mut(&address).map(|own| own.remove(0));
            if let Some((_, evict)) = oldest {
                let _ = evict.send(());
            }
        }
        let own = taken.open.get(&address).map_or(0, Vec::len);
        let all: usize = taken.open.values().map(Vec::len).sum();
        let near = taken
            .open
            .iter()
            .filter(|(a, _)| same_network(**a, address));
        let near: usize = near.map(|(_, places)| places.len()).sum();
        if own >= HANDSHAKES_PER_ADDRESS || near >= HANDSHAKES_PER_NETWORK || all >= HANDSHAKES {
            return None;
        }
        let (evict, evicted) = oneshot::channel();
        taken.next += 1;
        let number = taken.next;
        taken.open.entry(address).or_default().push((number, evict));
        let turn = Turn {
            address,
            number,
            taken: Arc::clone(&self.handshakes),
        };
        Some((turn, Evicted(evicted)))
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

/// The connections of other machines that are in the handshake.
#[derive(Default)]
struct Handshakes {
    next: u64,
    /// By address, oldest first: each one's number, and what evicts it.
    open: HashMap<IpAddr, Vec<(u64, oneshot::Sender<()>)>>,
}

/// A place among the handshakes, free again when dropped.
pub struct Turn {
    address: IpAddr,
    number: u64,
    taken: Arc<Mutex<Handshakes>>,
}

/// Tells a connection in the handshake that a newer one took its place.
pub struct Evicted(oneshot::Receiver<()>);

impl Evicted {
    /// Completes when that happens; never once the handshake is done, which
    /// gives the place back.
    pub async fn wait(&mut self) {
        if (&mut self.0).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut taken = lock_turns(&self.taken);
        if let Some(own) = taken.open.get_mut(&self.address) {
            own.retain(|(number, _)| *number != self.number);
            if own.is_empty() {
                taken.open.remove(&self.address);
            }
        }
    }
}

fn lock_turns(taken: &Mutex<Handshakes>) -> MutexGuard<'_, Handshakes> {
    taken.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether two addresses are in one IPv6 /64 network.
fn same_network(a: IpAddr, b: IpAddr) -> bool {
    match (a, b) {
        (IpAddr::V6(a), IpAddr::V6(b)) => u128::from(a) >> 64 == u128::from(b) >> 64,
        _ => false,
    }
}

pub(crate) fn unix_now() -> u64 {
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

/// `GET /system/identity`: what a person at a source types to ask this
/// controller, or compares (ADR-0058 D8). None of it is secret.
pub async fn identity(State(node): State<Arc<Node>>) -> Response {
    if node.role != "controller" {
        return not_a_controller(StatusCode::CONFLICT);
    }
    Json(json!({
        "id": node.id,
        "fingerprint": fingerprint(&node.id),
        "public_key": node.identity.public_key(),
        "name": folo_discovery::claimed_name(&node.name),
        "addresses": addresses(&node),
    }))
    .into_response()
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
    switching::release(&node, &id).await;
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

/// Forgets the key of a source that was handed over, and ends its link. Its
/// settings stay (ADR-0056 D11).
///
/// # Errors
///
/// When `sources.json` can't be written yet.
pub(crate) fn forget_key(node: &Node, id: &str) -> Result<(), StoreError> {
    let _pairing = node.sources.pairing();
    unpin(node, id, Some(&json!("")));
    node.sources.end(id);
    node.store.save(Doc::Sources)
}

/// Whether `sources.json` pins this key for the source `id`.
fn paired(node: &Node, id: &str, key: &str) -> bool {
    let document = node.store.get(Doc::Sources);
    api::find(&document, SOURCES, id).is_some_and(|source| source["public_key"] == key)
}

/// Pins a source's key: a new source, or the one with its id. Returns the
/// key that one had.
fn pin(node: &Node, id: &str, key: &str, name: &str) -> Result<Option<Value>, Refused> {
    let mut before = None;
    node.store.update(Doc::Sources, |document| {
        let mut all = api::list(document, SOURCES).to_vec();
        if let Some(known) = all.iter_mut().find(|source| source["id"] == id) {
            before = Some(known["public_key"].clone());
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
    Ok(before)
}

/// Gives a source the key it had, or none (""), or takes it out: for a pin that
/// couldn't be saved, and for one handed over.
fn unpin(node: &Node, id: &str, before: Option<&Value>) {
    let undone = node.store.update(Doc::Sources, |document| {
        let mut all = api::list(document, SOURCES).to_vec();
        match before {
            Some(key) => {
                for source in all.iter_mut().filter(|source| source["id"] == id) {
                    source["public_key"] = key.clone();
                }
            }
            None => all.retain(|source| source["id"] != id),
        }
        Ok::<_, StoreError>(api::with_list(document, SOURCES, all))
    });
    if let Err(why) = undone {
        log::error!("the pairing can't be taken back: {why}");
    }
    api::written(node, Doc::Sources);
}

/// Why a source isn't let in. The reasons are for the log only and hold
/// nothing the source sent.
pub(crate) enum Refusal {
    /// It is told `rejected`, and gives an invite up.
    Rejected(String),
    /// It gets no answer, and tries again (ADR-0041 D3).
    Later(String),
}

impl From<&str> for Refusal {
    fn from(why: &str) -> Self {
        Self::Rejected(why.to_owned())
    }
}

/// Pairs a source, on disk before it hears of it, so neither side forgets
/// alone; what can't be saved is taken back. One at a time, so taking one
/// pairing back never touches another of the same source.
pub(crate) fn pair(node: &Node, id: &str, key: &str, name: &str) -> Result<(), Refusal> {
    // A controller that may be none in a moment takes no new source: two that
    // join each other would both end as sources (ADR-0056 D1)
    if node.switching.taken() {
        return Err(Refusal::Later("this node is changing its role".into()));
    }
    let _pairing = node.sources.pairing();
    let before = pin(node, id, key, name)
        .map_err(|_| Refusal::from("sources.json can't take another source"))?;
    node.store.save(Doc::Sources).map_err(|why| {
        unpin(node, id, before.as_ref());
        Refusal::Later(format!("the pairing can't be saved: {why}"))
    })
}

/// A source's payload, checked: the link's version, or why it is refused.
async fn admit(node: &Arc<Node>, channel: &Channel, hello: &[u8]) -> Result<&'static str, Refusal> {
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
            let done = tokio::task::spawn_blocking(paired).await;
            if let Err(refusal) =
                done.unwrap_or_else(|_| Err(Refusal::Later("the pairing failed".into())))
            {
                invites.give_back(&redeemed);
                return Err(refusal);
            }
            log::info!("paired source {} by invite", fingerprint(&id));
            Ok(version)
        }
        _ => Err("an unknown purpose".into()),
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

pub(crate) async fn send(socket: &mut WebSocket, bytes: Vec<u8>) -> bool {
    let sending = socket.send(Message::Binary(bytes.into()));
    matches!(timeout(HANDSHAKE_TIMEOUT, sending).await, Ok(Ok(())))
}

/// The handshake; returns the channel and the source's id once it is `ok`.
async fn handshake(
    node: &Arc<Node>,
    socket: &mut WebSocket,
    first: &[u8],
    address: IpAddr,
    turn: &mut Option<Turn>,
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
    let said: Value = serde_json::from_slice(&hello).unwrap_or_default();
    if said["purpose"]["kind"] == "join_request" {
        return join_requests::serve(node, socket, channel, &said, address, turn).await;
    }
    let id = node_id(channel.remote_key());
    let admitted = admit(node, &channel, &hello).await;
    let welcome = match &admitted {
        Ok(version) => json!({"version": version, "result": "ok"}),
        Err(Refusal::Rejected(why)) => {
            log::warn!("refused source {}: {why}", fingerprint(&id));
            json!({"version": VERSIONS[0], "result": "rejected"})
        }
        Err(Refusal::Later(why)) => {
            log::error!("source {} has to try again: {why}", fingerprint(&id));
            return None;
        }
    };
    let welcome = channel.seal(welcome.to_string().as_bytes()).ok()?;
    let sent = send(socket, welcome).await;
    if sent && admitted.is_ok() {
        node.updates
            .linked(&id, &said["node"]["version"], &said["version"]);
    }
    (sent && admitted.is_ok()).then_some((channel, id))
}

/// Serves a source's connection, whose first message was `first`.
pub async fn serve(
    node: Arc<Node>,
    mut socket: WebSocket,
    first: &[u8],
    address: IpAddr,
    turn: Option<(Turn, Evicted)>,
) {
    if node.role != "controller" {
        log::warn!("refused a source: this node is a source itself");
        return;
    }
    let mut stopping = node.sources.stopping.subscribe();
    let (mut turn, mut evicted) = turn.unzip();
    let done = tokio::select! {
        done = handshake(&node, &mut socket, first, address, &mut turn) => done,
        _ = stopping.wait_for(|stop| *stop) => None,
        () = until_evicted(evicted.as_mut()) => None,
    };
    drop(turn);
    if let Some((channel, id)) = done {
        let (number, replaced) = node.sources.open(&id);
        log::info!("source {} linked", fingerprint(&id));
        let key = URL_SAFE_NO_PAD.encode(channel.remote_key());
        let why = tokio::select! {
            why = session(&node, &mut socket, channel, &id) => why,
            () = until_unpaired(&node, &id, &key) => "it isn't paired any more",
            _ = replaced => "it linked again or was unpaired",
            _ = stopping.wait_for(|stop| *stop) => "the node is stopping",
        };
        node.sources.close(&id, number);
        log::info!("source {} unlinked: {why}", fingerprint(&id));
    }
    let _ = timeout(CHECK_EVERY, socket.send(Message::Close(None))).await;
}

/// Completes when a connection in the handshake loses its place.
pub async fn until_evicted(evicted: Option<&mut Evicted>) {
    match evicted {
        Some(evicted) => evicted.wait().await,
        None => std::future::pending().await,
    }
}

/// Completes once `sources.json` doesn't pin this key for the source any more.
async fn until_unpaired(node: &Node, id: &str, key: &str) {
    let mut check = tokio::time::interval(CHECK_EVERY);
    loop {
        check.tick().await;
        if !paired(node, id, key) {
            return;
        }
    }
}

/// A linked source, until the link ends; returns why it did.
async fn session(node: &Node, socket: &mut WebSocket, channel: Channel, id: &str) -> &'static str {
    let Some(link) = node.sources.link(id) else {
        return "it isn't paired any more";
    };
    link.serve(Encrypted { socket, channel }).await;
    "the connection ended"
}

/// A source's connection as the link sees it: whole messages, decrypted.
struct Encrypted<'a> {
    socket: &'a mut WebSocket,
    channel: Channel,
}

/// Both halves use the channel, each for a moment at a time.
type SharedChannel = Arc<Mutex<Channel>>;

fn channel_of(shared: &SharedChannel) -> MutexGuard<'_, Channel> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

struct EncryptedReader<'a> {
    stream: SplitStream<&'a mut WebSocket>,
    channel: SharedChannel,
    assembler: Assembler,
}

struct EncryptedWriter<'a> {
    sink: SplitSink<&'a mut WebSocket, Message>,
    channel: SharedChannel,
}

impl<'a> SplitSocket for Encrypted<'a> {
    type Reader = EncryptedReader<'a>;
    type Writer = EncryptedWriter<'a>;

    fn split(self) -> (Self::Reader, Self::Writer) {
        let (sink, stream) = self.socket.split();
        let channel = Arc::new(Mutex::new(self.channel));
        let reader = EncryptedReader {
            stream,
            channel: Arc::clone(&channel),
            assembler: Assembler::default(),
        };
        (reader, EncryptedWriter { sink, channel })
    }
}

impl LinkReader for EncryptedReader<'_> {
    /// The next message. A heartbeat comes as an empty one, and so does a
    /// fragment with more to follow: both show that the source is there.
    /// WebSocket pings don't (ADR-0041 D1).
    async fn recv(&mut self) -> Option<folo_supervisor::Message> {
        loop {
            match self.stream.next().await?.ok()? {
                Message::Binary(bytes) => {
                    let opened = channel_of(&self.channel).open(&bytes);
                    let Ok(plaintext) = opened else {
                        log::warn!("closing a source's link: a message didn't decrypt");
                        return None;
                    };
                    let Ok(message) = self.assembler.push(plaintext) else {
                        log::warn!("closing a source's link: its fragments don't fit together");
                        return None;
                    };
                    let message = message.unwrap_or_default();
                    return Some(folo_supervisor::Message::Binary(message));
                }
                Message::Ping(_) | Message::Pong(_) => {}
                Message::Text(_) | Message::Close(_) => return None,
            }
        }
    }
}

impl LinkWriter for EncryptedWriter<'_> {
    async fn send(&mut self, message: folo_supervisor::Message) -> bool {
        let folo_supervisor::Message::Binary(message) = message else {
            return false;
        };
        let Some(parts) = split(&message) else {
            log::error!("a message to a source is longer than the link takes");
            return false;
        };
        for part in parts {
            let sealed = channel_of(&self.channel).seal(&part);
            let Ok(sealed) = sealed else {
                return false;
            };
            let sending = self.sink.send(Message::Binary(sealed.into()));
            if !matches!(timeout(HANDSHAKE_TIMEOUT, sending).await, Ok(Ok(()))) {
                return false;
            }
        }
        true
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
        let links = SourceLinks {
            shared_addresses: false,
            ..SourceLinks::default()
        };
        let turn = |address: &str| links.handshake_turn(address.parse().unwrap());
        // One address gets its share only, however it is written
        let mut own: Vec<_> = (0..HANDSHAKES_PER_ADDRESS)
            .map(|_| turn("10.0.0.1").unwrap())
            .collect();
        assert!(turn("10.0.0.1").is_none() && turn("::ffff:10.0.0.1").is_none());
        own.pop();
        own.push(turn("10.0.0.1").unwrap());
        // Neighbours in an IPv6 network have shares of their own, but one
        // machine that takes many addresses can't have every place
        for host in 0..HANDSHAKES_PER_NETWORK / HANDSHAKES_PER_ADDRESS {
            let address = format!("fd00::{}", host + 1);
            own.extend((0..HANDSHAKES_PER_ADDRESS).map(|_| turn(&address).unwrap()));
            assert!(turn(&address).is_none());
        }
        assert!(turn("fd00::ffff").is_none());
        // And all together no more than there are
        assert_eq!(own.len(), HANDSHAKES);
        assert!(turn("10.0.2.1").is_none());
        own.clear();
        assert!(lock_turns(&links.handshakes).open.is_empty());
    }

    /// Behind a container network's gateway a stranger that only holds
    /// connections open can't keep the paired sources out.
    #[tokio::test]
    async fn a_newcomer_at_a_shared_address_takes_the_oldest_place() {
        let links = SourceLinks {
            shared_addresses: true,
            ..SourceLinks::default()
        };
        let turn = || links.handshake_turn("172.18.0.1".parse().unwrap()).unwrap();
        let mut idle: Vec<_> = (0..HANDSHAKES_PER_ADDRESS).map(|_| turn()).collect();
        let (source, mut evicted) = turn();
        let soon = Duration::from_secs(10);
        timeout(soon, idle[0].1.wait())
            .await
            .expect("the oldest goes");
        let count = || {
            lock_turns(&links.handshakes)
                .open
                .values()
                .map(Vec::len)
                .sum::<usize>()
        };
        assert_eq!(count(), HANDSHAKES_PER_ADDRESS);
        // The one that went gives nothing back that isn't its own
        drop(idle.remove(0));
        assert_eq!(count(), HANDSHAKES_PER_ADDRESS);
        // A handshake that is done isn't evicted by giving its place back
        drop(source);
        assert_eq!(count(), HANDSHAKES_PER_ADDRESS - 1);
        let waited = timeout(Duration::from_millis(50), evicted.wait()).await;
        assert!(waited.is_err());
    }
}
