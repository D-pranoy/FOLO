//! The source's side of pairing (RB-16 steps 2 and 3, ADR-0040): `folo join`
//! and `FOLO_JOIN`, the dial to the controller with the Noise handshake, the
//! controller's pinned key, and reconnecting with backoff. The invite's code
//! never goes to the log or into an error.

use std::collections::HashMap;
use std::io::{BufRead as _, IsTerminal as _, Read as _};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_discovery::Network;
use folo_identity::{Identity, fingerprint, node_id};
use folo_pairing::invite::{Invite, InviteError, MAX_CODE, MAX_NAME, Secret, is_address};
use folo_pairing::noise::{Channel, Initiator, MAX_MESSAGE};
use folo_store::StoreError;
use folo_supervisor::link::{HANDSHAKE_TIMEOUT, REMOTE_VERSIONS as VERSIONS, SUBPROTOCOL};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::handshake::client::Request as ClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Bytes, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::asking::Asking;
use crate::cli::{EXIT_FAILED, EXIT_NOT_HERE, EXIT_OK, LocationArgs};
use crate::found::Search;
use crate::node::Node;
use crate::providers::SecretsFile;
use crate::server::error;
use crate::{api, client, discovery, lock, source_session, status, switching};

/// Reconnecting (docs/specs/source-link.md#transport): the first delay, which
/// doubles up to the longest; each is cut by up to a quarter at random.
const BACKOFF: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(60));
const JITTER: f64 = 0.25;
/// How long `POST /system/join` waits for the outcome.
const JOIN_WAIT: Duration = Duration::from_secs(10);
/// How long closing a link in good order may take.
const SAY_GOODBYE: Duration = Duration::from_secs(1);

pub(crate) type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How the link to the controller is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    /// There is no controller to link to.
    Idle,
    Connecting,
    Connected,
    /// The controller refused this node.
    Rejected,
}

/// How [`Joiner::pair_once`] ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PairedOnce {
    Paired,
    Rejected,
    /// Nobody answered as the invite's controller in time, and why.
    Unreachable(String),
}

/// Why a join didn't start.
#[derive(Debug)]
pub enum JoinError {
    Invite(InviteError),
    /// The source has another owner, by this id.
    Paired(String),
    Store(StoreError),
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invite(error) => error.fmt(f),
            Self::Paired(id) => write!(
                f,
                "this source is paired with another controller, {}; `folo pair reset` makes it forget that one",
                fingerprint(id)
            ),
            Self::Store(error) => error.fmt(f),
        }
    }
}

/// The controller to dial, and how to introduce ourselves.
pub(crate) struct Target {
    pub key: [u8; 32],
    pub name: String,
    pub addresses: Vec<String>,
    /// The waiting invite's code and secret; without one, the node is paired.
    pub invite: Option<(String, Secret)>,
    /// The first address was found by a search, and isn't stored yet.
    pub moved: bool,
}

impl Target {
    /// The waiting invite, else the owner.
    fn of(secrets: &Value) -> Option<Self> {
        let pairing = &secrets["pairing"];
        if let Some(code) = pairing["invite"].as_str()
            && let Ok(invite) = Invite::parse(code)
        {
            return Some(Self::invited(code, invite));
        }
        let owner = &pairing["owner"];
        let key = URL_SAFE_NO_PAD.decode(owner["public_key"].as_str()?).ok()?;
        let addresses = owner["addresses"].as_array()?.iter();
        let addresses = addresses
            .filter_map(Value::as_str)
            .filter(|a| is_address(a));
        Some(Self {
            key: key.try_into().ok()?,
            name: owner["name"].as_str().unwrap_or_default().to_owned(),
            addresses: addresses.map(str::to_owned).collect(),
            invite: None,
            moved: false,
        })
    }

    /// The controller of an invite, with the code it was read from.
    pub fn invited(code: &str, invite: Invite) -> Self {
        Self {
            key: invite.public_key,
            name: invite.name,
            addresses: invite.addresses,
            invite: Some((code.to_owned(), invite.secret)),
            moved: false,
        }
    }

    pub fn id(&self) -> String {
        node_id(&self.key)
    }

    pub fn as_owner(&self) -> Value {
        json!({
            "id": self.id(),
            "name": self.name,
            "public_key": URL_SAFE_NO_PAD.encode(self.key),
            "addresses": self.addresses,
        })
    }
}

/// The most addresses kept of the controller (secrets.json).
const MAX_ADDRESSES: usize = 32;

/// How long the addresses of one search are tried in all: before the known ones
/// get their turn again, or before a request to join ends (ADR-0058 D6).
pub(crate) const FOUND_TIME: Duration = Duration::from_secs(10);
/// The same with the time lost to those who proved the key and then failed. No
/// new dial starts after it.
const FOUND_LIMIT: Duration = Duration::from_secs(30);
/// Found addresses are dialled side by side, each this long after the one before.
const FOUND_APART: Duration = Duration::from_millis(100);

/// A link that ends sooner than this counts against its address.
const SHORT_LINK: Duration = Duration::from_secs(30);
/// So many short links in a row put an address behind the others. One is most
/// often a restart.
const SHORT_LINKS: u32 = 2;
/// How long an address stays behind the others after the last time.
const DOUBT_TIME: Duration = Duration::from_secs(600);

/// The addresses that proved the controller's key and then let the source down,
/// with how often and when last. Someone who passes a connection on to the
/// controller can do that, so these are tried after all others. Only in memory:
/// the pairing keeps its addresses and their order.
#[derive(Default)]
struct Doubts(HashMap<String, (u32, Instant)>);

impl Doubts {
    fn add(&mut self, address: &str, times: u32, now: Instant) {
        self.0
            .retain(|_, (_, last)| now.duration_since(*last) < DOUBT_TIME);
        let (count, last) = self.0.entry(address.to_owned()).or_insert((0, now));
        *count = count.saturating_add(times);
        *last = now;
    }

    fn holds(&self, address: &str, now: Instant) -> bool {
        self.0.get(address).is_some_and(|(count, last)| {
            *count >= SHORT_LINKS && now.duration_since(*last) < DOUBT_TIME
        })
    }
}

/// A connection on which the controller has proved its key.
pub(crate) type Proven = (Socket, Channel);

/// Where a search found the controller.
pub(crate) struct Found {
    /// The address as the search gave it, perhaps with a name.
    given: String,
    /// The IP address and port that were dialled. Only this is kept: the name
    /// could lead elsewhere next time.
    pub address: String,
    pub proven: Proven,
}

/// How one dial ended.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// No link was made, and why.
    Unreachable(String),
    /// The controller itself said no.
    Rejected,
    /// A link was made, and lost.
    Lost,
}

/// How a round of dials ended that reached the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reached {
    /// It was linked, and the link was lost.
    Linked,
    Refused,
}

/// Whose configurations the source takes.
#[derive(Default)]
struct Trusted {
    key: Option<[u8; 32]>,
    /// How often the source let a controller go. A link made for a pairing
    /// that was read before the last time isn't trusted.
    departures: u64,
}

/// The source's link to its controller.
pub struct Joiner {
    secrets: Arc<SecretsFile>,
    identity: Arc<Identity>,
    name: String,
    /// Counts the invites given, so the link starts over with the newest.
    joins: watch::Sender<u64>,
    /// The state, and the invite count it is about.
    state: watch::Sender<(u64, LinkState)>,
    /// The key of the controller this source takes configurations from now
    /// (ADR-0056 D10): the linked one, until it lets the source go.
    trusted: Mutex<Trusted>,
    /// The request to join without an invite (ADR-0045).
    pub(crate) asking: Asking,
    /// Looking for controllers to ask (ADR-0058).
    pub(crate) search: Search,
    doubts: Mutex<Doubts>,
}

impl Joiner {
    #[must_use]
    pub fn new(secrets: Arc<SecretsFile>, identity: Arc<Identity>, name: &str) -> Self {
        Self {
            secrets,
            identity,
            name: name.chars().take(MAX_NAME).collect(),
            joins: watch::Sender::new(0),
            state: watch::Sender::new((0, LinkState::Idle)),
            trusted: Mutex::default(),
            asking: Asking::default(),
            search: Search::default(),
            doubts: Mutex::default(),
        }
    }

    /// Keeps an invite and starts using it.
    ///
    /// # Errors
    ///
    /// [`JoinError`]; nothing changes then.
    pub fn join(&self, code: &str) -> Result<(Invite, u64), JoinError> {
        let code = code.trim();
        let invite = Invite::parse(code).map_err(JoinError::Invite)?;
        let mut other = None;
        let stored = self.secrets.update(|secrets| {
            let owner = secrets["pairing"]["owner"]["id"].as_str();
            match owner {
                Some(id) if !id.is_empty() && id != invite.controller_id() => {
                    other = Some(id.to_owned());
                }
                _ => set(secrets, "invite", json!(code)),
            }
        });
        stored.map_err(JoinError::Store)?;
        if let Some(id) = other {
            return Err(JoinError::Paired(id));
        }
        self.joins.send_modify(|count| *count += 1);
        Ok((invite, *self.joins.borrow()))
    }

    /// Uses `FOLO_JOIN`'s invite, unless the source has an owner: false then.
    ///
    /// # Errors
    ///
    /// [`JoinError`]
    pub fn join_from_environment(&self, code: &str) -> Result<bool, JoinError> {
        let secrets = self.secrets.try_read().map_err(JoinError::Store)?;
        let owner = secrets["pairing"]["owner"]["id"].as_str();
        if owner.is_some_and(|id| !id.is_empty()) {
            return Ok(false);
        }
        self.join(code).map(|_| true)
    }

    fn trusted(&self) -> MutexGuard<'_, Trusted> {
        self.trusted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How often the source let a controller go, to be read before the pairing
    /// that [`trust`](Self::trust) is about.
    pub(crate) fn departures(&self) -> u64 {
        self.trusted().departures
    }

    /// Takes configurations from the controller with `key`, and from no other;
    /// false when the source has let a controller go since `departures` was read.
    pub(crate) fn trust(&self, key: &[u8; 32], departures: u64) -> bool {
        let mut trusted = self.trusted();
        let same = trusted.departures == departures;
        if same {
            trusted.key = Some(*key);
        }
        same
    }

    /// Takes no configuration from anyone until the next link, and refuses
    /// links for a pairing read before now. A configuration being taken now is
    /// taken first.
    pub(crate) fn trust_nobody(&self) {
        let mut trusted = self.trusted();
        trusted.key = None;
        trusted.departures += 1;
    }

    /// Does `act` only while the controller with `key` is trusted, which can't
    /// change meanwhile; false when it isn't. Keep `act` short.
    pub(crate) fn if_trusted(&self, key: &[u8; 32], act: impl FnOnce()) -> bool {
        let trusted = self.trusted();
        let is = trusted.key.as_ref() == Some(key);
        if is {
            act();
        }
        is
    }

    /// Reads the pairing again and links by it.
    pub(crate) fn start_over(&self) {
        self.joins.send_modify(|count| *count += 1);
    }

    /// Waits for the outcome of the invite numbered `join`.
    async fn outcome(&self, join: u64) -> LinkState {
        let mut state = self.state.subscribe();
        let settled = state.wait_for(|(about, state)| {
            *about > join
                || *about == join && matches!(state, LinkState::Connected | LinkState::Rejected)
        });
        match timeout(JOIN_WAIT, settled).await {
            Ok(Ok(settled)) if settled.0 == join => settled.1,
            _ => LinkState::Connecting,
        }
    }

    /// Keeps the link to the controller until `halted`, in the source role.
    pub async fn run(node: Arc<Node>, mut halted: watch::Receiver<bool>) {
        if node.role != "source" {
            return;
        }
        let joiner = &node.joiner;
        let mut joins = joiner.joins.subscribe();
        loop {
            let join = *joins.borrow_and_update();
            tokio::select! {
                () = joiner.keep_link(&node, join) => {}
                _ = joins.changed() => {}
                _ = halted.wait_for(|halt| *halt) => return,
            }
        }
    }

    /// Notes that an address proved the key and then let the source down.
    fn doubt(&self, address: &str, times: u32) {
        let mut doubts = self.doubts.lock().unwrap_or_else(PoisonError::into_inner);
        doubts.add(address, times, Instant::now());
    }

    /// Notes how long the link at an address lasted.
    fn lasted(&self, address: &str, time: Duration) {
        if time < SHORT_LINK {
            self.doubt(address, 1);
        } else {
            let mut doubts = self.doubts.lock().unwrap_or_else(PoisonError::into_inner);
            doubts.0.remove(address);
        }
    }

    /// Whether an address is tried after the others.
    fn doubted(&self, address: &str) -> bool {
        let doubts = self.doubts.lock().unwrap_or_else(PoisonError::into_inner);
        doubts.holds(address, Instant::now())
    }

    /// Changes the stored pairing, off the async threads.
    async fn store(&self, change: impl FnOnce(&mut Value) + Send + 'static) {
        let secrets = Arc::clone(&self.secrets);
        let stored = tokio::task::spawn_blocking(move || secrets.update(change)).await;
        if let Ok(Err(why)) = stored {
            log::error!("the pairing can't be saved: {why}");
        }
    }

    /// The controller to dial, `None` without one.
    ///
    /// # Errors
    ///
    /// When `secrets.json` can't be read, which says nothing about the pairing.
    async fn target(&self) -> Result<Option<Target>, String> {
        let secrets = Arc::clone(&self.secrets);
        let read = tokio::task::spawn_blocking(move || secrets.try_read()).await;
        match read {
            Ok(Ok(secrets)) => Ok(Target::of(&secrets)),
            Ok(Err(why)) => Err(why.to_string()),
            Err(_) => Err("the read failed".into()),
        }
    }

    /// Dials the controller again and again; never returns, so that only a new
    /// invite or the node's end stops it.
    async fn keep_link(&self, node: &Arc<Node>, join: u64) {
        let mut attempt = 0;
        loop {
            // Before the pairing is read: see `trust`
            let departures = self.departures();
            let target = match self.target().await {
                Ok(Some(target)) => target,
                Ok(None) => {
                    self.state.send_replace((join, LinkState::Idle));
                    return std::future::pending().await;
                }
                Err(why) => {
                    log::error!("the pairing can't be read, trying again: {why}");
                    tokio::time::sleep(delay(attempt)).await;
                    attempt += 1;
                    continue;
                }
            };
            if self.state.borrow().1 != LinkState::Rejected || target.invite.is_some() {
                self.state.send_replace((join, LinkState::Connecting));
            }
            let controller = fingerprint(&target.id());
            let turn = (join, departures);
            let known = target.addresses.iter();
            let (doubted, known): (Vec<_>, Vec<_>) = known.partition(|a| self.doubted(a));
            let mut ended = self.dial_known(node, &target, &known, turn).await;
            // It may have another address now. Not at once: most often it only restarts
            let search = attempt > 0 || !doubted.is_empty();
            if ended.is_none() && search && node.settings().settings.discovery.enabled {
                let found = discovery::addresses_of(target.key, &target.addresses).await;
                ended = self.dial_found(node, &target, found, turn).await;
            }
            if ended.is_none() {
                ended = self.dial_known(node, &target, &doubted, turn).await;
            }
            match ended {
                Some(Reached::Linked) => {
                    log::info!("the link to controller {controller} ended");
                    attempt = 0;
                }
                Some(Reached::Refused) => {
                    if target.invite.is_some() {
                        log::error!(
                            "controller {controller} refused the invite: it was used, has expired or isn't known"
                        );
                    } else {
                        log::warn!(
                            "controller {controller} refused this source: it isn't paired there any more"
                        );
                    }
                    self.state.send_replace((join, LinkState::Rejected));
                    // It said so inside the channel, as the holder of the
                    // pinned key: this source isn't its any more (ADR-0051 D6)
                    let unpaired = Arc::clone(node);
                    let forget = move || unpaired.forget_config();
                    let _ = tokio::task::spawn_blocking(forget).await;
                }
                None => {}
            }
            let delay = delay(attempt);
            attempt += 1;
            log::debug!("linking again in {:.1} s", delay.as_secs_f64());
            tokio::time::sleep(delay).await;
        }
    }

    /// Dials known addresses one after another, until one is the controller's.
    async fn dial_known(
        &self,
        node: &Arc<Node>,
        target: &Target,
        addresses: &[&String],
        turn: (u64, u64),
    ) -> Option<Reached> {
        for address in addresses {
            let ended = self.reached(node, target, address, turn, None).await;
            if ended.is_some() {
                return ended;
            }
        }
        None
    }

    /// Dials the addresses a search found, until one is the controller's. All
    /// are dialled side by side and for a limited time, so one that stays silent
    /// holds up no other. The controller's address is kept, before those known
    /// already, once the handshake has proved the pinned key there; what else
    /// was found isn't.
    async fn dial_found(
        &self,
        node: &Arc<Node>,
        target: &Target,
        found: Vec<String>,
        turn: (u64, u64),
    ) -> Option<Reached> {
        let limit = Instant::now() + FOUND_LIMIT;
        let mut until = Instant::now() + FOUND_TIME;
        let mut left = found;
        left.sort_by_key(|address| self.doubted(address));
        while let Some(found) = first_proven(node, target, &left, until.min(limit)).await {
            let proven_at = Instant::now();
            left.retain(|other| *other != found.given);
            let address = found.address;
            let mut addresses = vec![address.clone()];
            let known = target.addresses.iter().filter(|known| **known != address);
            addresses.extend(known.cloned());
            addresses.truncate(MAX_ADDRESSES);
            let moved = Target {
                key: target.key,
                name: target.name.clone(),
                addresses,
                invite: target.invite.clone(),
                moved: true,
            };
            let ended = self
                .reached(node, &moved, &address, turn, Some(found.proven))
                .await;
            if ended.is_some() {
                return ended;
            }
            // Someone who passes the handshake on and then says nothing goes last
            // in the next search, and doesn't use up the time of the others
            self.doubt(&found.given, SHORT_LINKS);
            self.doubt(&address, SHORT_LINKS);
            until += proven_at.elapsed();
        }
        None
    }

    /// Dials one address, unless it is `proven` already; `None` when the
    /// controller isn't there.
    async fn reached(
        &self,
        node: &Arc<Node>,
        target: &Target,
        address: &str,
        turn: (u64, u64),
        proven: Option<Proven>,
    ) -> Option<Reached> {
        match self.dial(node, target, address, turn, proven).await {
            Ended::Lost => Some(Reached::Linked),
            Ended::Rejected => Some(Reached::Refused),
            Ended::Unreachable(why) => {
                let controller = fingerprint(&target.id());
                log::warn!("controller {controller} at {address}: {why}");
                None
            }
        }
    }

    /// One address: with the invite while there is one, and then as a paired
    /// source should the controller refuse it, in case it had paired this node
    /// and its answer was lost (ADR-0040 D5).
    async fn dial(
        &self,
        node: &Arc<Node>,
        target: &Target,
        address: &str,
        turn: (u64, u64),
        proven: Option<Proven>,
    ) -> Ended {
        let Some((code, secret)) = &target.invite else {
            return self.link(node, target, address, None, turn, proven).await;
        };
        let ended = self
            .link(node, target, address, Some(secret), turn, proven)
            .await;
        if ended != Ended::Rejected {
            return ended;
        }
        let ended = self.link(node, target, address, None, turn, None).await;
        if ended == Ended::Rejected {
            let code = code.clone();
            self.store(move |secrets| forget_invite(secrets, &code))
                .await;
        }
        ended
    }

    /// One connection: the handshake, and the link until it ends. `turn` is the
    /// invite count it is about, and the [`departures`](Self::departures) from
    /// before `target` was read.
    async fn link(
        &self,
        node: &Arc<Node>,
        target: &Target,
        address: &str,
        invite: Option<&Secret>,
        (join, departures): (u64, u64),
        proven: Option<Proven>,
    ) -> Ended {
        let introduced = self.introduce(target, address, invite, proven).await;
        let (mut socket, mut channel, version) = match introduced {
            Ok(linked) => linked,
            Err(ended) => return ended,
        };
        if let Some((code, _)) = &target.invite {
            let (owner, code) = (target.as_owner(), code.clone());
            let given_up = Arc::new(AtomicBool::new(false));
            let another = Arc::new(AtomicBool::new(false));
            let (told, new) = (Arc::clone(&given_up), Arc::clone(&another));
            self.store(move |secrets| {
                // Forgotten, or handed over, while the controller was answering
                if secrets["pairing"]["invite"] != code.as_str() {
                    told.store(true, Ordering::Relaxed);
                    return;
                }
                new.store(switching::set_owner(secrets, owner), Ordering::Relaxed);
                forget_invite(secrets, &code);
            })
            .await;
            if given_up.load(Ordering::Relaxed) {
                return Ended::Lost;
            }
            if another.load(Ordering::Relaxed) {
                node.forget_consent();
            }
        } else if target.moved {
            let (id, addresses) = (target.id(), target.addresses.clone());
            self.store(move |secrets| {
                // Unless it has been released, or has another owner, meanwhile
                if let Some(owner) = secrets.pointer_mut("/pairing/owner")
                    && owner["id"] == id
                {
                    owner["addresses"] = json!(addresses);
                }
            })
            .await;
        }
        // Closed is looked at first: whoever leaves closes, and then lets go
        if node.switching.closed() || !self.trust(&target.key, departures) {
            return Ended::Lost;
        }
        log::info!(
            "linked to controller {} at {address} (source link {version})",
            fingerprint(&target.id())
        );
        self.state.send_replace((join, LinkState::Connected));
        // However this ends, also when it is cut off
        let _resting = RestsAtTheEnd(node);
        if let Some(kept) = node.kept.newest(&target.key) {
            // At once: the controller's own follows, and replaces it
            self.if_trusted(&target.key, || node.take_config(kept));
        }
        let linked = Instant::now();
        let why = source_session::session(node, &mut socket, &mut channel).await;
        log::info!("the controller's link: {why}");
        self.lasted(address, linked.elapsed());
        self.state.send_replace((join, LinkState::Connecting));
        Ended::Lost
    }

    /// Dials `address` and says what for: with the invite's secret, or as a
    /// paired source without one. The link is up when the controller says `ok`.
    async fn introduce(
        &self,
        target: &Target,
        address: &str,
        invite: Option<&Secret>,
        proven: Option<Proven>,
    ) -> Result<(Socket, Channel, String), Ended> {
        let (mut socket, mut channel) = if let Some(proven) = proven {
            proven
        } else {
            let connected = self.connect(target, address).await;
            connected.map_err(Ended::Unreachable)?
        };
        let purpose = invite.map_or_else(
            || json!({"kind": "connect"}),
            |secret| json!({"kind": "invite", "proof": secret.proof(channel.handshake_hash())}),
        );
        let hello = self.hello(&purpose);
        let welcome = exchange(&mut socket, &mut channel, &hello).await;
        let welcome = welcome.map_err(Ended::Unreachable)?;
        let version = welcome["version"].as_str().unwrap_or_default();
        match welcome["result"].as_str() {
            Some("ok") if VERSIONS.contains(&version) => Ok((socket, channel, version.to_owned())),
            Some("rejected") => Err(Ended::Rejected),
            _ => Err(Ended::Unreachable(
                "it answered with something unknown".into(),
            )),
        }
    }

    /// Pairs this node with an invite's controller within `within`, and keeps
    /// nothing here: that is the caller's, once the controller has it on disk
    /// (ADR-0056 D1, D10). A code whose `ok` was lost works again (ADR-0040 D5).
    pub(crate) async fn pair_once(&self, target: &Target, within: Duration) -> PairedOnce {
        let Some((_, secret)) = &target.invite else {
            return PairedOnce::Rejected;
        };
        let why = Mutex::new("the invite has no address".to_owned());
        let trying = async {
            loop {
                for address in &target.addresses {
                    let mut ended = self.introduce(target, address, Some(secret), None).await;
                    if matches!(ended, Err(Ended::Rejected)) {
                        ended = self.introduce(target, address, None, None).await;
                    }
                    match ended {
                        Ok((mut socket, ..)) => {
                            // It has paired this node: closing takes no part of the time
                            tokio::spawn(async move {
                                let _ = timeout(SAY_GOODBYE, socket.close(None)).await;
                            });
                            return PairedOnce::Paired;
                        }
                        Err(Ended::Rejected) => return PairedOnce::Rejected,
                        Err(Ended::Unreachable(this)) => {
                            log::warn!(
                                "controller {} at {address}: {this}",
                                fingerprint(&target.id())
                            );
                            *why.lock().unwrap_or_else(PoisonError::into_inner) = this;
                        }
                        Err(Ended::Lost) => {}
                    }
                }
                tokio::time::sleep(BACKOFF.0).await;
            }
        };
        let paired = timeout(within, trying).await;
        paired.unwrap_or_else(|_| {
            PairedOnce::Unreachable(why.into_inner().unwrap_or_else(PoisonError::into_inner))
        })
    }

    /// Dials `address` and finishes the Noise handshake, which only the holder
    /// of the pinned key can.
    pub(crate) async fn connect(
        &self,
        target: &Target,
        address: &str,
    ) -> Result<(Socket, Channel), String> {
        let (request, config) = opening(address)?;
        let dialled = tokio_tungstenite::connect_async_with_config(request, Some(config), true);
        let (socket, _) = timeout(HANDSHAKE_TIMEOUT, dialled)
            .await
            .map_err(|_| "it didn't answer in time")?
            .map_err(|error| error.to_string())?;
        self.handshake(socket, &target.key).await
    }

    /// [`connect`](Self::connect) for an address that a search found, which
    /// anyone can have sent: only to what [`discovery::places`] leaves of it and
    /// isn't `known`. With the address that was dialled.
    async fn connect_found<F>(
        &self,
        key: &[u8; 32],
        address: &str,
        known: &[String],
        network: Network,
        look_up: impl FnOnce(String) -> F,
    ) -> Result<(String, Proven), String>
    where
        F: Future<Output = std::io::Result<Vec<IpAddr>>>,
    {
        let dialled = async {
            let mut places = discovery::places(address, network, look_up).await?;
            // Those have their own turn, before or after the search
            places.retain(|place| !known.contains(&place.to_string()));
            if places.is_empty() {
                return Err("it leads only to addresses known already".into());
            }
            let stream = TcpStream::connect(&places[..]).await;
            let stream = stream.map_err(|error| error.to_string())?;
            stream.set_nodelay(true).map_err(|e| e.to_string())?;
            let place = stream.peer_addr().map_err(|e| e.to_string())?.to_string();
            let (request, config) = opening(&place)?;
            let stream = MaybeTlsStream::Plain(stream);
            tokio_tungstenite::client_async_with_config(request, stream, Some(config))
                .await
                .map(|(socket, _)| (place, socket))
                .map_err(|error| error.to_string())
        };
        let (place, socket) = timeout(HANDSHAKE_TIMEOUT, dialled)
            .await
            .map_err(|_| "it didn't answer in time")??;
        Ok((place, self.handshake(socket, key).await?))
    }

    /// The Noise handshake with whoever holds the private half of `key`.
    async fn handshake(&self, mut socket: Socket, key: &[u8; 32]) -> Result<Proven, String> {
        let (initiator, first) =
            Initiator::start(self.identity.secret_key(), key).map_err(|error| error.to_string())?;
        send(&mut socket, first).await?;
        let not_it = "it isn't the controller this source trusts, or it refused the handshake";
        let answer = next(&mut socket).await.map_err(|_| not_it)?;
        let channel = initiator.finish(&answer).map_err(|_| not_it)?;
        Ok((socket, channel))
    }

    /// The source's handshake payload.
    pub(crate) fn hello(&self, purpose: &Value) -> Value {
        json!({
            "version": VERSIONS,
            "node": {
                "id": self.identity.node_id(),
                "name": self.name,
                "version": env!("CARGO_PKG_VERSION"),
                "platform": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            },
            "purpose": purpose,
        })
    }
}

/// The request that opens the source link at `address`, and the socket's limits.
fn opening(address: &str) -> Result<(ClientRequest, WebSocketConfig), String> {
    let mut request = format!("ws://{address}/api/v1/source-link")
        .into_client_request()
        .map_err(|_| "it isn't an address")?;
    let subprotocol = SUBPROTOCOL.parse().map_err(|_| "no subprotocol")?;
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", subprotocol);
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    Ok((request, config))
}

/// Dials these addresses, which a search found, side by side: the first where
/// the handshake proves the controller's key, with its connection. `None` when
/// there is none by `until`.
pub(crate) async fn first_proven(
    node: &Arc<Node>,
    target: &Target,
    addresses: &[String],
    until: Instant,
) -> Option<Found> {
    let mut dials = JoinSet::new();
    let mut wait = Duration::ZERO;
    let (key, known) = (target.key, Arc::new(target.addresses.clone()));
    for address in addresses {
        let (node, given) = (Arc::clone(node), address.clone());
        let known = Arc::clone(&known);
        dials.spawn(async move {
            tokio::time::sleep(wait).await;
            let (joiner, network) = (&node.joiner, discovery::NETWORK);
            let dialled = joiner.connect_found(&key, &given, &known, network, discovery::look_up);
            match dialled.await {
                Ok((address, proven)) => Some(Found {
                    given,
                    address,
                    proven,
                }),
                Err(why) => {
                    log::info!("the controller isn't at {given}: {why}");
                    None
                }
            }
        });
        wait += FOUND_APART;
    }
    let first = async {
        while let Some(dialled) = dials.join_next().await {
            if let Ok(Some(proven)) = dialled {
                return Some(proven);
            }
        }
        None
    };
    // Dropping the set ends the dials that are left
    timeout_at(until, first).await.ok().flatten()
}

/// Without a link to its controller a source captures nothing (ADR-0051 D1).
struct RestsAtTheEnd<'a>(&'a Node);

impl Drop for RestsAtTheEnd<'_> {
    fn drop(&mut self) {
        self.0.rest();
    }
}

/// Sets a key of the stored pairing.
fn set(secrets: &mut Value, key: &str, value: Value) {
    if !secrets["pairing"].is_object() {
        secrets["pairing"] = json!({});
    }
    secrets["pairing"][key] = value;
}

/// Drops the waiting invite, unless a newer one took its place.
fn forget_invite(secrets: &mut Value, code: &str) {
    if secrets["pairing"]["invite"] == code
        && let Some(pairing) = secrets["pairing"].as_object_mut()
    {
        pairing.remove("invite");
    }
}

/// The delay before dial number `attempt` (0 first).
fn delay(attempt: u32) -> Duration {
    let full = BACKOFF
        .0
        .saturating_mul(1 << attempt.min(16))
        .min(BACKOFF.1);
    let mut byte = [0; 1];
    let random = getrandom::fill(&mut byte).map_or(0.0, |()| f64::from(byte[0]) / 255.0);
    full.mul_f64(1.0 - JITTER * random)
}

pub(crate) async fn send(socket: &mut Socket, bytes: Vec<u8>) -> Result<(), String> {
    match timeout(HANDSHAKE_TIMEOUT, socket.send(Message::binary(bytes))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err("the connection ended".into()),
    }
}

/// The next binary message, within the handshake's time.
async fn next(socket: &mut Socket) -> Result<Bytes, String> {
    let reading = async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Binary(bytes))) => return Ok(bytes),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return Err("the connection ended".to_owned()),
            }
        }
    };
    let read = timeout(HANDSHAKE_TIMEOUT, reading).await;
    read.unwrap_or_else(|_| Err("it didn't answer in time".into()))
}

/// Sends the hello and reads the controller's payload, both in the channel.
pub(crate) async fn exchange(
    socket: &mut Socket,
    channel: &mut Channel,
    hello: &Value,
) -> Result<Value, String> {
    let sealed = channel.seal(hello.to_string().as_bytes());
    send(socket, sealed.map_err(|error| error.to_string())?).await?;
    let welcome = channel
        .open(&next(socket).await?)
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(&welcome).map_err(|_| "its answer isn't JSON".into())
}

// ---------------------------------------------------------------- the API and the command

/// A `JoinController`: the code, and whether a controller may become a source.
fn join_of(body: &Value) -> Option<(String, bool)> {
    let fields = body.as_object()?;
    if !fields.keys().all(|k| k == "code" || k == "become_source") {
        return None;
    }
    let become_source = match fields.get("become_source") {
        None => false,
        Some(value) => value.as_bool()?,
    };
    Some((fields.get("code")?.as_str()?.to_owned(), become_source))
}

/// `POST /system/join` (docs/specs/client-api.md#source-invites-and-joining).
pub async fn join(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    body: api::Body,
) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let Some((code, become_source)) = join_of(&body) else {
        let why =
            "the body must be {\"code\": \"folo://join?...\"}, with \"become_source\" or without";
        return error(StatusCode::BAD_REQUEST, "bad_body", why);
    };
    if node.role != "source" && become_source {
        return switching::become_source(node, code).await;
    }
    if node.role != "source" {
        return error(
            StatusCode::CONFLICT,
            "not_a_source",
            "this node is a controller: start it with --role source to join another",
        );
    }
    let joining = Arc::clone(&node);
    let joined = tokio::task::spawn_blocking(move || joining.joiner.join(&code)).await;
    let (invite, join) = match joined {
        Ok(Ok(joined)) => joined,
        Ok(Err(refused)) => {
            let (status, code) = match &refused {
                JoinError::Invite(_) => (StatusCode::BAD_REQUEST, "bad_invite"),
                JoinError::Paired(_) => (StatusCode::CONFLICT, "already_paired"),
                JoinError::Store(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
            };
            return error(status, code, &refused.to_string());
        }
        Err(_) => {
            let why = "the invite can't be kept";
            return error(StatusCode::INTERNAL_SERVER_ERROR, "internal", why);
        }
    };
    let state = match node.joiner.outcome(join).await {
        LinkState::Connected => "connected",
        LinkState::Rejected => "rejected",
        LinkState::Idle | LinkState::Connecting => "connecting",
    };
    let controller = json!({"id": invite.controller_id(), "name": invite.name});
    Json(json!({"controller": controller, "state": state})).into_response()
}

/// The code as given, or from standard input without one or with `-`.
fn code_of(given: Option<String>) -> std::io::Result<String> {
    if let Some(code) = given.filter(|code| code != "-") {
        return Ok(code);
    }
    let input = std::io::stdin();
    if input.is_terminal() {
        eprintln!("Paste the invite and press Enter:");
    }
    // A line longer than any code is cut, and refused as no invite
    let mut line = String::new();
    input
        .lock()
        .take(2 * MAX_CODE as u64)
        .read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

/// `folo pair reset`: makes a source forget its controller, that one's
/// configuration (ADR-0051) and any waiting invite, for when the controller can't release it. The node must be stopped,
/// so this takes the rights to its files, which nobody has from afar (ADR-0008
/// D7). 0 when it isn't paired (any more), 1 on a failure, 3 while the node runs.
#[must_use]
pub fn reset_command(location: &LocationArgs) -> u8 {
    let place = match status::place_for(location, None) {
        Ok(place) => place,
        Err(failure) => {
            eprintln!("{}", failure.message);
            return failure.status;
        }
    };
    let folders = &place.folders;
    // Nothing is made in a home or data folder that isn't there
    if !folders.home.is_dir() || !folders.data.join("secrets.json").is_file() {
        println!("not paired: no node has run on {}", folders.home.display());
        if !location.service {
            println!("(for a node that runs as a service, add --service)");
        }
        return EXIT_OK;
    }
    let _lock = match lock::acquire(&folders.lock_file()) {
        Ok(lock) => lock,
        Err(lock::LockError::Held(_)) => {
            eprintln!("a node runs on {}; stop it first", folders.home.display());
            return EXIT_NOT_HERE;
        }
        Err(error) => {
            eprintln!("{error}");
            return EXIT_FAILED;
        }
    };
    // First, so that no failure leaves it without the pairing it belongs to
    if let Err(error) = folo_store::source_config::remove(&folders.data) {
        eprintln!("{error}");
        return EXIT_FAILED;
    }
    let mut forgotten = None;
    let secrets = SecretsFile::in_dir(&folders.data, &folo_store::new_id());
    let reset = secrets.update(|secrets| {
        forgotten = secrets
            .as_object_mut()
            .and_then(|all| all.remove("pairing"));
        // Given for the controller it had (ADR-0056 D14)
        if forgotten.is_some() {
            switching::forget_consent(secrets);
        }
    });
    if let Err(error) = reset {
        eprintln!("{error}");
        return EXIT_FAILED;
    }
    match forgotten {
        None => println!("not paired"),
        Some(pairing) => match pairing["owner"]["id"].as_str() {
            Some(id) => println!(
                "forgot controller {}; unpair this source there too, if it still runs",
                fingerprint(id)
            ),
            None => println!("forgot the invite that was waiting"),
        },
    }
    EXIT_OK
}

/// `folo join [<code>]`: 0 when paired or still trying, 1 when refused or on a
/// failure, 3 when no node runs.
#[must_use]
pub fn command(location: &LocationArgs, port: Option<String>, code: Option<String>) -> u8 {
    let place = match status::place_for(location, port) {
        Ok(place) => place,
        Err(failure) => {
            eprintln!("{}", failure.message);
            return failure.status;
        }
    };
    if lock::holder(&place.folders.lock_file()).is_none() {
        eprintln!(
            "no node runs on {}: start it with `folo --role source` first",
            place.folders.home.display()
        );
        return EXIT_NOT_HERE;
    }
    let code = match code_of(code) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("the invite can't be read: {error}");
            return EXIT_FAILED;
        }
    };
    let body = json!({"code": code}).to_string();
    let answer = client::request(
        status::port_of(&place),
        "POST",
        "/api/v1/system/join",
        Some(&body),
    );
    let (code, answer) = match answer {
        Ok((code, answer)) => (code, serde_json::from_str(&answer).unwrap_or(Value::Null)),
        Err(error) => {
            eprintln!("the node doesn't answer: {error}");
            return EXIT_FAILED;
        }
    };
    if code != 200 {
        let why = answer["error"]["message"].as_str().unwrap_or("it failed");
        eprintln!("the node can't join: {why}");
        return EXIT_FAILED;
    }
    let controller = format!(
        "{} ({})",
        answer["controller"]["name"].as_str().unwrap_or_default(),
        fingerprint(answer["controller"]["id"].as_str().unwrap_or_default())
    );
    match answer["state"].as_str() {
        Some("connected") => println!("paired with {controller}"),
        Some("connecting") => {
            println!("{controller} can't be reached yet; the node keeps trying (see its log)");
        }
        _ => {
            eprintln!("{controller} refused the invite: it was used, has expired or isn't known");
            return EXIT_FAILED;
        }
    }
    EXIT_OK
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::Ordering;

    use folo_protocol::generated::Hello;

    use super::*;

    /// No invite was given, and no controller let go.
    const TURN: (u64, u64) = (0, 0);

    #[test]
    fn delays_double_up_to_a_minute_with_jitter() {
        for (attempt, full) in [(0, 1.0), (1, 2.0), (5, 32.0), (6, 60.0), (40, 60.0)] {
            let delay = delay(attempt).as_secs_f64();
            assert!((full * 0.75..=full).contains(&delay), "{attempt}: {delay}");
        }
    }

    #[tokio::test]
    async fn an_unreadable_secrets_file_is_not_an_unpaired_source() {
        let dir = std::env::temp_dir().join(format!("folo-join-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let (joiner, identity) = (&node.joiner, &node.identity);
        assert!(matches!(joiner.target().await, Ok(None)), "never paired");
        std::fs::write(dir.join("secrets.json"), "{").unwrap();
        assert!(joiner.target().await.is_err());
        assert!(joiner.join_from_environment("folo://join?x").is_err());
        // It keeps trying instead of settling as unpaired
        tokio::select! {
            () = joiner.keep_link(&node, 0) => {}
            () = tokio::time::sleep(Duration::from_millis(300)) => {}
        }
        assert_eq!(joiner.state.borrow().1, LinkState::Idle, "as it began");
        let key = URL_SAFE_NO_PAD.encode(identity.public_key_bytes());
        let owner =
            json!({"id": identity.node_id(), "public_key": key, "addresses": ["127.0.0.1:1"]});
        let whole = json!({"pairing": {"owner": owner}}).to_string();
        std::fs::write(dir.join("secrets.json"), whole).unwrap();
        tokio::select! {
            () = joiner.keep_link(&node, 0) => {}
            _ = async { joiner.state.subscribe().wait_for(|s| s.1 == LinkState::Connecting).await.map(|_| ()) } => {}
        }
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Accepts one source and proves the key of `me` to it; `None` when the source
    /// leaves before that, or pinned another key.
    pub(crate) async fn prove(
        listener: &tokio::net::TcpListener,
        me: &Identity,
    ) -> Option<(tokio_tungstenite::WebSocketStream<TcpStream>, Channel)> {
        use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
        let (stream, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)] // the callback's own type
        let agree = |_: &Request, mut response: Response| {
            let headers = response.headers_mut();
            headers.insert("Sec-WebSocket-Protocol", SUBPROTOCOL.parse().unwrap());
            Ok(response)
        };
        let accepted = tokio_tungstenite::accept_hdr_async(stream, agree).await;
        let mut socket = accepted.ok()?;
        let first = socket.next().await?.ok()?.into_data();
        // A source that pinned another key is noticed here, or by the source
        let (channel, answer) = folo_pairing::noise::respond(me.secret_key(), &first).ok()?;
        socket.send(Message::binary(answer)).await.ok()?;
        Some((socket, channel))
    }

    /// Accepts one source as the owner of `me`, takes it and waits for the end.
    /// Whether it came that far.
    async fn take(listener: &tokio::net::TcpListener, me: &Identity) -> bool {
        let Some((mut socket, mut channel)) = prove(listener, me).await else {
            return false;
        };
        let Some(Ok(hello)) = socket.next().await else {
            return false;
        };
        if channel.open(&hello.into_data()).is_err() {
            return false;
        }
        let welcome = json!({"version": VERSIONS[0], "result": "ok"}).to_string();
        let sealed = channel.seal(welcome.as_bytes()).unwrap();
        socket.send(Message::binary(sealed)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        true
    }

    /// Accepts one source, as [`take`] does.
    async fn controller(listener: tokio::net::TcpListener, me: Identity) {
        take(&listener, &me).await;
    }

    pub(crate) async fn listen() -> (tokio::net::TcpListener, String) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        (listener, address)
    }

    /// Anyone can answer a search: only what the handshake proves is kept.
    #[tokio::test]
    async fn a_found_address_is_kept_once_the_controller_has_proved_its_key() {
        let dir = std::env::temp_dir().join(format!("folo-moved-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let joiner = &node.joiner;
        let me = Identity::generate().unwrap();
        let again = Identity::from_stored(&me.private_key(), &me.public_key()).unwrap();
        let old = "192.0.2.1:8777";
        let owner = json!({
            "id": me.node_id(), "name": "TV", "public_key": me.public_key(), "addresses": [old],
        });
        joiner
            .store(move |secrets| secrets["pairing"] = json!({"owner": owner}))
            .await;
        let stored = || joiner.secrets.try_read().unwrap()["pairing"]["owner"].clone();
        let target = joiner.target().await.unwrap().unwrap();

        // Someone else who answers for that key
        let (door, forged) = listen().await;
        let someone_else = tokio::spawn(controller(door, Identity::generate().unwrap()));
        let ended = joiner
            .dial_found(&node, &target, vec![forged.clone()], TURN)
            .await;
        assert_eq!(ended, None);
        assert_eq!(stored()["addresses"], json!([old]), "nothing is kept");
        someone_else.await.unwrap();

        // The forged answer first, then the real one
        let (door, forged) = listen().await;
        let someone_else = tokio::spawn(controller(door, Identity::generate().unwrap()));
        let (door, moved) = listen().await;
        let key = me.public_key();
        let real = tokio::spawn(controller(door, me));
        let found = vec![forged, moved.clone(), "192.0.2.2:8777".into()];
        let ended = joiner.dial_found(&node, &target, found, TURN).await;
        assert_eq!(ended, Some(Reached::Linked));
        assert_eq!(stored()["addresses"], json!([moved, old]));
        assert_eq!(
            (&stored()["public_key"], &stored()["name"]),
            (&json!(key), &json!("TV"))
        );
        someone_else.await.unwrap();
        real.await.unwrap();

        // Released while it was dialled: nothing comes back
        joiner.store(|secrets| secrets["pairing"] = json!({})).await;
        let (door, late) = listen().await;
        let real = tokio::spawn(controller(door, again));
        joiner.dial_found(&node, &target, vec![late], TURN).await;
        assert_eq!(joiner.secrets.try_read().unwrap()["pairing"], json!({}));
        real.await.unwrap();

        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Those who accept a connection and then say nothing hold up neither the
    /// controller nor the next round with the known addresses.
    #[tokio::test]
    async fn silent_impostors_dont_delay_the_controller() {
        let dir = std::env::temp_dir().join(format!("folo-silent-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let me = Identity::generate().unwrap();
        let target = Target {
            key: *me.public_key_bytes(),
            name: "TV".into(),
            addresses: Vec::new(),
            invite: None,
            moved: false,
        };
        // The operating system accepts for them, and nobody ever answers
        let mut silent = Vec::new();
        let mut found = Vec::new();
        for _ in 0..12 {
            let (door, address) = listen().await;
            silent.push(door);
            found.push(address);
        }
        let started = Instant::now();
        let nobody = node.joiner.dial_found(&node, &target, found.clone(), TURN);
        assert_eq!(nobody.await, None);
        // One by one they would take a minute
        assert!(started.elapsed() < FOUND_TIME + Duration::from_secs(2));

        let (door, real) = listen().await;
        found.push(real);
        let served = tokio::spawn(controller(door, me));
        let started = Instant::now();
        let linked = node.joiner.dial_found(&node, &target, found, TURN).await;
        assert_eq!(linked, Some(Reached::Linked));
        // Behind all of them, and before the first of them is given up
        assert!(
            started.elapsed() < HANDSHAKE_TIMEOUT,
            "{:?}",
            started.elapsed()
        );
        served.await.unwrap();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Someone who passes the handshake on to the controller proves its key too.
    /// Cutting that link only makes the source go on with the other addresses.
    #[tokio::test]
    async fn an_address_that_proves_the_key_and_then_cuts_the_link_isnt_kept() {
        let dir = std::env::temp_dir().join(format!("folo-cut-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let me = Identity::generate().unwrap();
        let old = "127.0.0.1:1";
        let owner = json!({
            "id": me.node_id(), "name": "TV", "public_key": me.public_key(), "addresses": [old],
        });
        node.joiner
            .store(move |secrets| secrets["pairing"] = json!({"owner": owner}))
            .await;
        let target = node.joiner.target().await.unwrap().unwrap();
        let (cutting, relay) = listen().await;
        let (door, real) = listen().await;
        let served = tokio::spawn(async move {
            let proven = prove(&cutting, &me).await;
            assert!(proven.is_some(), "the source got as far as the proof");
            drop(proven);
            // Only now, so that the relay is first. The source may have given up
            // a dial of its first round here
            while !take(&door, &me).await {}
        });
        let found = vec![relay, real.clone()];
        let ended = node.joiner.dial_found(&node, &target, found, TURN).await;
        assert_eq!(ended, Some(Reached::Linked));
        let secrets = node.joiner.secrets.try_read().unwrap();
        assert_eq!(secrets["pairing"]["owner"]["addresses"], json!([real, old]));
        served.await.unwrap();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Waits for a source that gets as far as the proof. It may give dials up.
    async fn proven(
        door: &tokio::net::TcpListener,
        me: &Identity,
    ) -> (tokio_tungstenite::WebSocketStream<TcpStream>, Channel) {
        loop {
            if let Some(proven) = prove(door, me).await {
                return proven;
            }
        }
    }

    /// Two who pass the handshake on to the controller and then say nothing:
    /// each costs the time a welcome may take, together as much as all dials
    /// have, and the controller's turn comes all the same.
    #[tokio::test]
    async fn relays_that_go_silent_dont_use_up_the_controllers_time() {
        let dir = std::env::temp_dir().join(format!("folo-relays-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let me = Identity::generate().unwrap();
        let target = Target {
            key: *me.public_key_bytes(),
            name: "TV".into(),
            addresses: Vec::new(),
            invite: None,
            moved: false,
        };
        let (first, one) = listen().await;
        let (second, two) = listen().await;
        let (door, real) = listen().await;
        let served = tokio::spawn(async move {
            // One after the other, so that the controller is always last
            let silent = (proven(&first, &me).await, proven(&second, &me).await);
            while !take(&door, &me).await {}
            drop(silent);
        });
        let relays = [one.clone(), two.clone()];
        let started = Instant::now();
        let ended = node
            .joiner
            .dial_found(&node, &target, vec![one, two, real], TURN);
        assert_eq!(ended.await, Some(Reached::Linked));
        assert!(started.elapsed() < FOUND_LIMIT, "{:?}", started.elapsed());
        assert!(relays.iter().all(|relay| node.joiner.doubted(relay)));
        served.await.unwrap();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_address_goes_behind_the_others_after_two_short_links_and_for_a_while() {
        let (mut doubts, start) = (Doubts::default(), Instant::now());
        doubts.add("tv:1", 1, start);
        assert!(!doubts.holds("tv:1", start), "most often a restart");
        doubts.add("tv:1", 1, start + Duration::from_secs(5));
        assert!(doubts.holds("tv:1", start + Duration::from_secs(6)));
        assert!(!doubts.holds("tv:2", start));
        let later = start + Duration::from_secs(5) + DOUBT_TIME;
        assert!(!doubts.holds("tv:1", later));
        // What is over is forgotten, so a new count starts
        doubts.add("tv:1", 1, later);
        assert!(!doubts.holds("tv:1", later));
        doubts.add("tv:3", 1, later + DOUBT_TIME);
        assert_eq!(doubts.0.len(), 1);
    }

    /// Someone in between lets the source link and cuts the link, again and
    /// again. The controller is back at an older address, and gets its turn.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_relay_that_keeps_cutting_the_link_goes_behind_the_older_addresses() {
        let dir = std::env::temp_dir().join(format!("folo-cuts-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let toml = "role = \"source\"\n[discovery]\nenabled = false\n";
        let node = crate::node::for_tests(&dir, toml);
        let me = Identity::generate().unwrap();
        let again = Identity::from_stored(&me.private_key(), &me.public_key()).unwrap();
        let (cutting, relay) = listen().await;
        let (door, old) = listen().await;
        let owner = json!({
            "id": me.node_id(), "name": "TV", "public_key": me.public_key(),
            "addresses": [relay, old],
        });
        node.joiner
            .store(move |secrets| secrets["pairing"] = json!({"owner": owner}))
            .await;
        let cutter = tokio::spawn(async move {
            loop {
                take(&cutting, &again).await;
            }
        });
        let (halt, halted) = watch::channel(false);
        let run = tokio::spawn(Joiner::run(Arc::clone(&node), halted));
        // Two short links at the relay, and the pauses after them
        let back = async { while !take(&door, &me).await {} };
        let back = timeout(Duration::from_secs(30), back).await;
        assert!(back.is_ok(), "the older address got no turn");
        assert!(node.joiner.doubted(&relay) && !node.joiner.doubted(&old));
        let secrets = node.joiner.secrets.try_read().unwrap();
        let kept = &secrets["pairing"]["owner"]["addresses"];
        assert_eq!(*kept, json!([relay, old]), "their order is kept");
        halt.send_replace(true);
        run.await.unwrap();
        cutter.abort();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A resolver that whoever answered a search controls: every lookup gives
    /// the next of `answers`, and the last one again after that.
    struct Fickle {
        answers: Vec<Vec<IpAddr>>,
        lookups: std::sync::atomic::AtomicUsize,
    }

    impl Fickle {
        fn new(answers: &[&[&str]]) -> Self {
            let ips = |answer: &&[&str]| answer.iter().map(|ip| ip.parse().unwrap()).collect();
            Self {
                answers: answers.iter().map(ips).collect(),
                lookups: 0.into(),
            }
        }

        fn look_up(&self, _: String) -> std::future::Ready<std::io::Result<Vec<IpAddr>>> {
            let before = self.lookups.fetch_add(1, Ordering::Relaxed);
            let answer = &self.answers[before.min(self.answers.len() - 1)];
            std::future::ready(Ok(answer.clone()))
        }
    }

    /// The name in an answer is dialled only where the LAN rule lets it lead,
    /// and only where the one lookup said.
    #[tokio::test]
    async fn a_found_name_is_dialled_only_where_its_one_lookup_may_lead() {
        let dir = std::env::temp_dir().join(format!("folo-names-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let me = Identity::generate().unwrap();
        let key = *me.public_key_bytes();
        let (door, real) = listen().await;
        let port = real.rsplit(':').next().unwrap().to_owned();
        let name = format!("evil.local:{port}");
        let known = ["127.0.0.1:1".to_owned()];
        let dial = async |network, names: &Fickle| {
            let look_up = |host| names.look_up(host);
            let dialled = node
                .joiner
                .connect_found(&key, &name, &known, network, look_up);
            dialled.await.map(|(place, _)| place)
        };

        // This computer, the internet, or both: nothing is dialled
        for answer in [
            &["127.0.0.1"][..],
            &["203.0.113.9"],
            &["203.0.113.9", "127.0.0.1", "::1"],
        ] {
            let refused = dial(Network::LAN, &Fickle::new(&[answer])).await;
            assert!(refused.unwrap_err().contains("on the LAN"), "{answer:?}");
        }
        let knocked = timeout(Duration::from_millis(200), door.accept()).await;
        assert!(knocked.is_err(), "nobody came to the door");

        // Loopback stands in for the LAN from here on. The public address isn't
        // dialled, and what a second lookup would say doesn't matter
        let served = tokio::spawn(async move { prove(&door, &me).await.is_some() });
        let names = Fickle::new(&[&["203.0.113.9", "127.0.0.1"], &["203.0.113.9"]]);
        assert_eq!(dial(Network::LOOPBACK, &names).await, Ok(real));
        assert_eq!(names.lookups.load(Ordering::Relaxed), 1);
        assert!(served.await.unwrap());

        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What is kept is the address that was dialled, so linking again looks no
    /// name up. `localhost` is the one name that never leaves the computer.
    #[tokio::test]
    async fn a_found_name_is_kept_as_the_address_it_led_to() {
        let dir = std::env::temp_dir().join(format!("folo-kept-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let me = Identity::generate().unwrap();
        let old = "127.0.0.1:1";
        let owner = json!({
            "id": me.node_id(), "name": "TV", "public_key": me.public_key(), "addresses": [old],
        });
        node.joiner
            .store(move |secrets| secrets["pairing"] = json!({"owner": owner}))
            .await;
        let target = node.joiner.target().await.unwrap().unwrap();
        let (door, real) = listen().await;
        let served = tokio::spawn(controller(door, me));
        let found = vec![real.replace("127.0.0.1", "localhost")];
        let ended = node.joiner.dial_found(&node, &target, found, TURN).await;
        assert_eq!(ended, Some(Reached::Linked));
        let secrets = node.joiner.secrets.try_read().unwrap();
        assert_eq!(secrets["pairing"]["owner"]["addresses"], json!([real, old]));
        served.await.unwrap();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The whole way, over mDNS on loopback: the known address is dead, and
    /// someone else answers for the controller's key beside it. Returns the
    /// addresses kept at the end, and the old, the forged and the real one.
    async fn search(enabled: bool) -> (Value, [String; 3]) {
        use folo_discovery::{Advert, Advertiser};
        let dir = std::env::temp_dir().join(format!("folo-search-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let toml = format!("role = \"source\"\n[discovery]\nenabled = {enabled}\n");
        let node = crate::node::for_tests(&dir, &toml);
        let me = Identity::generate().unwrap();
        let (dead, old) = listen().await;
        drop(dead);
        let owner = json!({
            "id": me.node_id(), "name": "TV", "public_key": me.public_key(), "addresses": [old],
        });
        node.joiner
            .store(move |secrets| secrets["pairing"] = json!({"owner": owner}))
            .await;
        let (silent, forged) = listen().await;
        let (door, real) = listen().await;
        let advertise = |address: &str, host: String| {
            let port = address.rsplit(':').next().unwrap().parse().unwrap();
            let advert = Advert {
                public_key: *me.public_key_bytes(),
                api: "1.5.0".into(),
                name: "TV".into(),
                host,
                port,
            };
            Advertiser::start(Network::LOOPBACK, advert).unwrap()
        };
        let id = me.node_id();
        let adverts = [
            advertise(&forged, format!("folo-forged-{id}")),
            advertise(&real, format!("folo-real-{id}")),
        ];
        let served = tokio::spawn(controller(door, me));
        let (halt, halted) = watch::channel(false);
        let run = tokio::spawn(Joiner::run(Arc::clone(&node), halted));
        let kept = || {
            let secrets = node.joiner.secrets.try_read().unwrap();
            secrets["pairing"]["owner"]["addresses"].clone()
        };
        // Twice as long as it takes with the search
        let limit = Duration::from_secs(if enabled { 60 } else { 25 });
        let started = Instant::now();
        while kept() == json!([old]) && started.elapsed() < limit {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        halt.send_replace(true);
        run.await.unwrap();
        let kept = kept();
        served.abort();
        for advert in adverts {
            advert.stop().await;
        }
        drop(silent);
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
        (kept, [old, forged, real])
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_source_searches_once_its_controller_is_gone_unless_that_is_off() {
        let ((found, [old, _, real]), (off, [before, ..])) =
            tokio::join!(search(true), search(false));
        assert_eq!(found, json!([real, old]));
        assert_eq!(off, json!([before]), "it never searched");
    }

    #[test]
    fn hellos_follow_the_contract() {
        let secrets = SecretsFile::in_dir(&std::env::temp_dir(), "abcd1234");
        let identity = Arc::new(Identity::generate().unwrap());
        let joiner = Joiner::new(secrets, identity, &"n".repeat(100));
        let text = "q".repeat(43);
        for purpose in [
            json!({"kind": "connect"}),
            json!({"kind": "invite", "proof": text}),
            json!({"kind": "join_request", "commitment": text}),
        ] {
            serde_json::from_value::<Hello>(joiner.hello(&purpose)).unwrap();
        }
    }
}
