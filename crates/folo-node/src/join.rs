//! The source's side of pairing (RB-16 steps 2 and 3, ADR-0040): `folo join`
//! and `FOLO_JOIN`, the dial to the controller with the Noise handshake, the
//! controller's pinned key, and reconnecting with backoff. The invite's code
//! never goes to the log or into an error.

use std::io::{BufRead as _, IsTerminal as _, Read as _};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_identity::{Identity, fingerprint, node_id};
use folo_pairing::invite::{Invite, InviteError, MAX_CODE, MAX_NAME, Secret, is_address};
use folo_pairing::noise::{Channel, Initiator, MAX_MESSAGE};
use folo_store::StoreError;
use folo_supervisor::link::{HANDSHAKE_TIMEOUT, SUBPROTOCOL, VERSIONS};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Bytes, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::cli::{EXIT_FAILED, EXIT_NOT_HERE, EXIT_OK, LocationArgs};
use crate::node::Node;
use crate::providers::SecretsFile;
use crate::server::error;
use crate::source_links::{HEARTBEAT_EVERY, LINK_TIMEOUT};
use crate::{api, client, lock, status};

/// Reconnecting (docs/specs/source-link.md#transport): the first delay, which
/// doubles up to the longest; each is cut by up to a quarter at random.
const BACKOFF: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(60));
const JITTER: f64 = 0.25;
/// How long `POST /system/join` waits for the outcome.
const JOIN_WAIT: Duration = Duration::from_secs(10);
/// The JSON-RPC message type, and the error for a method a source lacks.
const TYPE_RPC: u8 = 0x01;
const METHOD_NOT_FOUND: i64 = -32601;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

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
                "this source is paired with another controller, {}",
                fingerprint(id)
            ),
            Self::Store(error) => error.fmt(f),
        }
    }
}

/// The controller to dial, and how to introduce ourselves.
struct Target {
    key: [u8; 32],
    name: String,
    addresses: Vec<String>,
    /// The waiting invite's code and secret; without one, the node is paired.
    invite: Option<(String, Secret)>,
}

impl Target {
    /// The waiting invite, else the owner.
    fn of(secrets: &Value) -> Option<Self> {
        let pairing = &secrets["pairing"];
        if let Some(code) = pairing["invite"].as_str()
            && let Ok(invite) = Invite::parse(code)
        {
            return Some(Self {
                key: invite.public_key,
                name: invite.name,
                addresses: invite.addresses,
                invite: Some((code.to_owned(), invite.secret)),
            });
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
        })
    }

    fn id(&self) -> String {
        node_id(&self.key)
    }

    fn as_owner(&self) -> Value {
        json!({
            "id": self.id(),
            "name": self.name,
            "public_key": URL_SAFE_NO_PAD.encode(self.key),
            "addresses": self.addresses,
        })
    }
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

/// The source's link to its controller.
pub struct Joiner {
    secrets: Arc<SecretsFile>,
    identity: Arc<Identity>,
    name: String,
    /// Counts the invites given, so the link starts over with the newest.
    joins: watch::Sender<u64>,
    /// The state, and the invite count it is about.
    state: watch::Sender<(u64, LinkState)>,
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
                () = joiner.keep_link(join) => {}
                _ = joins.changed() => {}
                _ = halted.wait_for(|halt| *halt) => return,
            }
        }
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
    async fn keep_link(&self, join: u64) {
        let mut attempt = 0;
        loop {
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
            for address in &target.addresses {
                match self.dial(&target, address, join).await {
                    Ended::Lost => {
                        log::info!("the link to controller {controller} ended");
                        attempt = 0;
                        break;
                    }
                    Ended::Rejected => {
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
                        break;
                    }
                    Ended::Unreachable(why) => {
                        log::warn!("controller {controller} at {address}: {why}");
                    }
                }
            }
            let delay = delay(attempt);
            attempt += 1;
            log::debug!("linking again in {:.1} s", delay.as_secs_f64());
            tokio::time::sleep(delay).await;
        }
    }

    /// One address: with the invite while there is one, and then as a paired
    /// source should the controller refuse it, in case it had paired this node
    /// and its answer was lost (ADR-0040 D5).
    async fn dial(&self, target: &Target, address: &str, join: u64) -> Ended {
        let Some((code, secret)) = &target.invite else {
            return self.link(target, address, None, join).await;
        };
        let ended = self.link(target, address, Some(secret), join).await;
        if ended != Ended::Rejected {
            return ended;
        }
        let ended = self.link(target, address, None, join).await;
        if ended == Ended::Rejected {
            let code = code.clone();
            self.store(move |secrets| forget_invite(secrets, &code))
                .await;
        }
        ended
    }

    /// One connection: the handshake, and the link until it ends.
    async fn link(
        &self,
        target: &Target,
        address: &str,
        invite: Option<&Secret>,
        join: u64,
    ) -> Ended {
        let (mut socket, mut channel) = match self.connect(target, address).await {
            Ok(connected) => connected,
            Err(why) => return Ended::Unreachable(why),
        };
        let hello = self.hello(invite.map(|secret| secret.proof(channel.handshake_hash())));
        let welcome = match exchange(&mut socket, &mut channel, &hello).await {
            Ok(welcome) => welcome,
            Err(why) => return Ended::Unreachable(why),
        };
        let version = welcome["version"].as_str().unwrap_or_default();
        match welcome["result"].as_str() {
            Some("ok") if VERSIONS.contains(&version) => {}
            Some("rejected") => return Ended::Rejected,
            _ => return Ended::Unreachable("it answered with something unknown".into()),
        }
        if let Some((code, _)) = &target.invite {
            let (owner, code) = (target.as_owner(), code.clone());
            self.store(move |secrets| {
                set(secrets, "owner", owner);
                forget_invite(secrets, &code);
            })
            .await;
        }
        log::info!(
            "linked to controller {} at {address} (source link {version})",
            fingerprint(&target.id())
        );
        self.state.send_replace((join, LinkState::Connected));
        let why = session(&mut socket, &mut channel).await;
        log::info!("the controller's link: {why}");
        self.state.send_replace((join, LinkState::Connecting));
        Ended::Lost
    }

    /// Dials `address` and finishes the Noise handshake, which only the holder
    /// of the pinned key can.
    async fn connect(&self, target: &Target, address: &str) -> Result<(Socket, Channel), String> {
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
        let dialled = tokio_tungstenite::connect_async_with_config(request, Some(config), true);
        let (mut socket, _) = timeout(HANDSHAKE_TIMEOUT, dialled)
            .await
            .map_err(|_| "it didn't answer in time")?
            .map_err(|error| error.to_string())?;
        let (initiator, first) = Initiator::start(self.identity.secret_key(), &target.key)
            .map_err(|error| error.to_string())?;
        send(&mut socket, first).await?;
        let not_it = "it isn't the controller this source trusts, or it refused the handshake";
        let answer = next(&mut socket).await.map_err(|_| not_it)?;
        let channel = initiator.finish(&answer).map_err(|_| not_it)?;
        Ok((socket, channel))
    }

    /// The source's handshake payload.
    fn hello(&self, proof: Option<String>) -> Value {
        let purpose = proof.map_or_else(
            || json!({"kind": "connect"}),
            |proof| json!({"kind": "invite", "proof": proof}),
        );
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

async fn send(socket: &mut Socket, bytes: Vec<u8>) -> Result<(), String> {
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
async fn exchange(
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

/// The link, until it ends; returns why it did.
async fn session(socket: &mut Socket, channel: &mut Channel) -> &'static str {
    let mut last_seen = Instant::now();
    let mut heartbeat = tokio::time::interval(HEARTBEAT_EVERY);
    loop {
        let message = tokio::select! {
            message = socket.next() => message,
            () = tokio::time::sleep_until(last_seen + LINK_TIMEOUT) => {
                return "nothing arrived for too long";
            }
            _ = heartbeat.tick() => {
                let Ok(sealed) = channel.seal(&[]) else {
                    return "a heartbeat can't be encrypted";
                };
                if send(socket, sealed).await.is_err() {
                    return "the connection ended";
                }
                continue;
            }
        };
        match message {
            Some(Ok(Message::Binary(bytes))) => {
                let Ok(plaintext) = channel.open(&bytes) else {
                    return "a message didn't decrypt";
                };
                // Only this shows that the controller is there (ADR-0041 D1)
                last_seen = Instant::now();
                let Some(answer) = answer(&plaintext) else {
                    continue;
                };
                let Ok(sealed) = channel.seal(&answer) else {
                    return "an answer can't be encrypted";
                };
                if send(socket, sealed).await.is_err() {
                    return "the connection ended";
                }
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return "the controller closed it",
        }
    }
}

/// The answer to a request: this source has no methods before RB-16 step 5.
fn answer(plaintext: &[u8]) -> Option<Vec<u8>> {
    let (&TYPE_RPC, body) = plaintext.split_first()? else {
        return None;
    };
    let request: Value = serde_json::from_slice(body).ok()?;
    let (Some(_), Some(id)) = (request["method"].as_str(), request.get("id")) else {
        return None;
    };
    let failure = json!({"code": METHOD_NOT_FOUND, "message": "method not found"});
    let body = json!({"jsonrpc": "2.0", "id": id, "error": failure});
    let mut out = vec![TYPE_RPC];
    out.extend_from_slice(body.to_string().as_bytes());
    Some(out)
}

// ---------------------------------------------------------------- the API and the command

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
    let code = match body.as_object() {
        Some(map) if map.len() == 1 => map.get("code").and_then(Value::as_str),
        _ => None,
    };
    let Some(code) = code.map(str::to_owned) else {
        let why = "the body must be {\"code\": \"folo://join?...\"}";
        return error(StatusCode::BAD_REQUEST, "bad_body", why);
    };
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
mod tests {
    use folo_protocol::generated::Hello;

    use super::*;

    #[test]
    fn delays_double_up_to_a_minute_with_jitter() {
        for (attempt, full) in [(0, 1.0), (1, 2.0), (5, 32.0), (6, 60.0), (40, 60.0)] {
            let delay = delay(attempt).as_secs_f64();
            assert!((full * 0.75..=full).contains(&delay), "{attempt}: {delay}");
        }
    }

    #[test]
    fn requests_get_method_not_found_and_the_rest_nothing() {
        let request =
            b"\x01{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"config.apply\",\"params\":{}}";
        let answer = answer(request).unwrap();
        let body: Value = serde_json::from_slice(&answer[1..]).unwrap();
        assert_eq!(
            (&body["id"], &body["error"]["code"]),
            (&json!(7), &json!(-32601))
        );
        for other in [
            &b""[..],
            b"\x01",
            b"\x01{}",
            b"\x01{\"method\":\"x\"}",
            b"\x02FOLS",
        ] {
            assert_eq!(super::answer(other), None);
        }
    }

    #[tokio::test]
    async fn an_unreadable_secrets_file_is_not_an_unpaired_source() {
        let dir = std::env::temp_dir().join(format!("folo-join-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = SecretsFile::in_dir(&dir, "abcd1234");
        let identity = Arc::new(Identity::generate().unwrap());
        let joiner = Joiner::new(secrets, Arc::clone(&identity), "test");
        assert!(matches!(joiner.target().await, Ok(None)), "never paired");
        std::fs::write(dir.join("secrets.json"), "{").unwrap();
        assert!(joiner.target().await.is_err());
        assert!(joiner.join_from_environment("folo://join?x").is_err());
        // It keeps trying instead of settling as unpaired
        tokio::select! {
            () = joiner.keep_link(0) => {}
            () = tokio::time::sleep(Duration::from_millis(300)) => {}
        }
        assert_eq!(joiner.state.borrow().1, LinkState::Idle, "as it began");
        let key = URL_SAFE_NO_PAD.encode(identity.public_key_bytes());
        let owner =
            json!({"id": identity.node_id(), "public_key": key, "addresses": ["127.0.0.1:1"]});
        let whole = json!({"pairing": {"owner": owner}}).to_string();
        std::fs::write(dir.join("secrets.json"), whole).unwrap();
        tokio::select! {
            () = joiner.keep_link(0) => {}
            _ = async { joiner.state.subscribe().wait_for(|s| s.1 == LinkState::Connecting).await.map(|_| ()) } => {}
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hellos_follow_the_contract() {
        let secrets = SecretsFile::in_dir(&std::env::temp_dir(), "abcd1234");
        let identity = Arc::new(Identity::generate().unwrap());
        let joiner = Joiner::new(secrets, identity, &"n".repeat(100));
        for proof in [None, Some("q".repeat(43))] {
            serde_json::from_value::<Hello>(joiner.hello(proof)).unwrap();
        }
    }
}
