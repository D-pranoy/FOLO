//! The source's side of join requests (RB-16 step 4, ADR-0045): asking a
//! controller to let this node in without an invite. It shows the code once
//! both sides are bound to it, and pins the controller's key only after the
//! person here has confirmed the code and the controller has said `ok`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use folo_identity::{fingerprint, node_id};
use folo_pairing::invite::{MAX_NAME, is_address};
use folo_pairing::noise::Channel;
use folo_pairing::request::{Nonce, REQUEST_TTL, code, decode};
use folo_supervisor::link::{REMOTE_HEARTBEAT, REMOTE_TIMEOUT, REMOTE_VERSIONS};
use futures_util::StreamExt as _;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;

use crate::api;
use crate::join::{FOUND_TIME, Proven, Socket, Target, exchange, first_proven, send};
use crate::join_requests::{compared, other_code};
use crate::node::Node;
use crate::server::error;
use crate::source_links::unix_now;
use crate::switching;

const TOO_LATE: &str = "nobody approved it in time";

/// How long `POST /system/join-request` waits for the code.
const CODE_WAIT: Duration = Duration::from_secs(10);

/// The most addresses a request gives of a found controller besides the first.
const MAX_OTHERS: usize = 63;

/// How a request is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Connecting,
    /// The code is on both screens.
    Pending {
        code: String,
        expires: u64,
    },
    /// The person here has confirmed it; the controller's admin hasn't yet.
    Confirmed {
        code: String,
        expires: u64,
    },
    /// Both have, and the controller is being pinned: too late to cancel.
    Pinning {
        code: String,
        expires: u64,
    },
    Connected,
    Rejected,
    Failed(String),
}

impl Asked {
    fn open(&self) -> bool {
        matches!(
            self,
            Self::Connecting | Self::Pending { .. } | Self::Confirmed { .. } | Self::Pinning { .. }
        )
    }
}

/// What the person here does.
enum Act {
    Confirm,
    Cancel,
}

struct Request {
    controller: Value,
    /// Its lock decides between a cancel and the pinning: whichever changes the
    /// state first wins, and the other one learns of it.
    state: watch::Sender<Asked>,
    act: mpsc::UnboundedSender<Act>,
}

/// The request this source has made, if any: one at a time, and the last one
/// stays to be looked at until the next.
#[derive(Default)]
pub struct Asking {
    request: Mutex<Option<Arc<Request>>>,
    /// The requests' tasks, which may write the pairing until they end.
    tasks: Mutex<JoinSet<()>>,
}

impl Asking {
    fn lock(&self) -> MutexGuard<'_, Option<Arc<Request>>> {
        self.request.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tasks(&self) -> MutexGuard<'_, JoinSet<()>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cancels the request, and waits until nothing of it can write any more.
    pub(crate) async fn stop(&self) {
        let request = self.lock().take();
        if let Some(request) = request {
            // Too late while the controller is being pinned: then it is waited for
            request.cancel();
        }
        let mut tasks = std::mem::take(&mut *self.tasks());
        while tasks.join_next().await.is_some() {}
    }
}

// ---------------------------------------------------------------- the link

const CANCELLED: &str = "it was cancelled";

impl Request {
    /// Shows the code, unless the request was cancelled before.
    fn show(&self, code: String, expires: u64) -> bool {
        self.state.send_if_modified(|state| {
            let connecting = *state == Asked::Connecting;
            if connecting {
                *state = Asked::Pending { code, expires };
            }
            connecting
        })
    }

    /// Whether the controller may be pinned: from here on nobody can cancel.
    fn pinning(&self) -> bool {
        self.state.send_if_modified(|state| {
            let Asked::Confirmed { code, expires } = &*state else {
                return false;
            };
            let (code, expires) = (code.clone(), *expires);
            *state = Asked::Pinning { code, expires };
            true
        })
    }

    /// Ends the request if it is still open. `false` once the controller is
    /// being pinned.
    fn cancel(&self) -> bool {
        let mut in_time = true;
        self.state.send_if_modified(|state| {
            in_time = !matches!(state, Asked::Pinning { .. });
            let ends = in_time && state.open();
            if ends {
                *state = Asked::Failed(CANCELLED.into());
                let _ = self.act.send(Act::Cancel);
            }
            ends
        });
        in_time
    }
}

/// Asks once, and never again by itself (D4).
async fn ask(
    node: &Arc<Node>,
    wanted: &Wanted,
    request: &Request,
    acts: mpsc::UnboundedReceiver<Act>,
) {
    let who = fingerprint(&wanted.target.id());
    let ended = match exchange_codes(node, wanted, request, acts).await {
        Ok(ended) => ended,
        Err(why) => Asked::Failed(why),
    };
    match &ended {
        Asked::Connected => log::info!("controller {who} let this source in"),
        Asked::Failed(why) => log::warn!("asking controller {who} ended: {why}"),
        _ => log::warn!("controller {who} rejected the request to join"),
    }
    request.state.send_replace(ended);
}

/// The next message, decrypted.
async fn next(socket: &mut Socket, channel: &mut Channel) -> Result<Vec<u8>, String> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Binary(bytes))) => {
                return channel.open(&bytes).map_err(|e| e.to_string());
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return Err("the connection ended".into()),
        }
    }
}

async fn say(socket: &mut Socket, channel: &mut Channel, what: &[u8]) -> Result<(), String> {
    let sealed = channel.seal(what).map_err(|e| e.to_string())?;
    send(socket, sealed).await
}

/// Whether a payload is `{version, result}` of this version, and no more.
fn says(payload: &Value, result: &str) -> bool {
    let fields = payload.as_object().map_or(0, serde_json::Map::len);
    fields == 2 && payload["result"] == result && payload["version"] == REMOTE_VERSIONS[0]
}

/// The controller's nonce from its first answer: `pending` with a nonce of the
/// right length and nothing else, such as a code of its own (D8).
fn nonce_of(payload: &Value) -> Option<Nonce> {
    let fields = payload.as_object().filter(|fields| fields.len() == 3)?;
    let right = payload["result"] == "pending" && payload["version"] == REMOTE_VERSIONS[0];
    Nonce::parse(fields.get("nonce")?.as_str()?).filter(|_| right)
}

/// The controller to ask.
struct Wanted {
    /// With the address that a person typed, or none for a found controller.
    target: Target,
    /// Where a search says it is. Strangers said so: only what the LAN rule
    /// leaves of these is dialled ([`crate::discovery::places`]).
    found: Vec<String>,
}

/// A connection on which the controller has proved its key, and the address it
/// was made to. Nothing has been asked yet.
async fn reach(node: &Arc<Node>, wanted: &Wanted) -> Result<(String, Proven), String> {
    if let Some(typed) = wanted.target.addresses.first() {
        let proven = node.joiner.connect(&wanted.target, typed).await?;
        return Ok((typed.clone(), proven));
    }
    let until = Instant::now() + FOUND_TIME;
    let first = first_proven(node, &wanted.target, &wanted.found, until).await;
    first
        .map(|found| (found.address, found.proven))
        .ok_or_else(|| "the controller with this key answers at none of its addresses".into())
}

/// The exchange of ADR-0045 D1 to D8; an error is why it ended without an
/// answer of the controller's admin.
async fn exchange_codes(
    node: &Arc<Node>,
    wanted: &Wanted,
    request: &Request,
    mut acts: mpsc::UnboundedReceiver<Act>,
) -> Result<Asked, String> {
    let (address, (mut socket, mut channel)) = tokio::select! {
        reached = reach(node, wanted) => reached?,
        // Only a cancel can come before there is a code
        _ = acts.recv() => return Err(CANCELLED.into()),
    };
    let hash = *channel.handshake_hash();
    let nonce = Nonce::generate().map_err(|e| format!("no random bytes: {e}"))?;
    let purpose = json!({"kind": "join_request", "commitment": nonce.commitment(&hash)});
    let hello = node.joiner.hello(&purpose);
    let answer = tokio::select! {
        answer = exchange(&mut socket, &mut channel, &hello) => answer?,
        // Dropping the link frees this source's place at the controller
        _ = acts.recv() => return Err(CANCELLED.into()),
    };
    if says(&answer, "rejected") {
        return Ok(Asked::Rejected);
    }
    let theirs = nonce_of(&answer).ok_or("its answer isn't in order")?;
    // The controller is bound now: this side may show what it was bound to
    let reveal = json!({"nonce": nonce.text()}).to_string();
    say(&mut socket, &mut channel, reveal.as_bytes()).await?;
    let code = code(&hash, &nonce, &theirs);
    let expires = unix_now() + REQUEST_TTL.as_secs();
    if !request.show(code, expires) {
        return Err(CANCELLED.into());
    }

    let deadline = Instant::now() + REQUEST_TTL;
    let mut confirmed = false;
    let mut last_seen = Instant::now();
    let mut heartbeat = tokio::time::interval(REMOTE_HEARTBEAT);
    loop {
        // The clock of `deadline` may stand still while the computer sleeps
        if unix_now() >= expires {
            return Err(TOO_LATE.into());
        }
        tokio::select! {
            message = next(&mut socket, &mut channel) => {
                let message = message?;
                last_seen = Instant::now();
                if message.is_empty() {
                    continue;
                }
                let answer: Value = serde_json::from_slice(&message).unwrap_or_default();
                if says(&answer, "rejected") {
                    return Ok(Asked::Rejected);
                }
                // An `ok` before the person here has confirmed is no answer of
                // an honest controller (D6, D8)
                if !confirmed || !says(&answer, "ok") {
                    return Err("a message out of order".into());
                }
                if unix_now() >= expires {
                    return Err(TOO_LATE.into());
                }
                // A cancel that came first wins
                if !request.pinning() {
                    return Err(CANCELLED.into());
                }
                own(node, &wanted.target, address).await?;
                return Ok(Asked::Connected);
            }
            act = acts.recv() => match act {
                Some(Act::Confirm) if !confirmed => {
                    confirmed = true;
                    say(&mut socket, &mut channel, b"{\"confirmed\":true}").await?;
                }
                Some(Act::Confirm) => {}
                Some(Act::Cancel) | None => return Err(CANCELLED.into()),
            },
            _ = heartbeat.tick() => say(&mut socket, &mut channel, &[]).await?,
            () = sleep_until(deadline) => return Err(TOO_LATE.into()),
            () = sleep_until(last_seen + REMOTE_TIMEOUT) => {
                return Err("the controller sent nothing for too long".into());
            }
        }
    }
}

/// Whether this source has a controller, or an invite it is still trying.
fn taken(secrets: &Value) -> bool {
    let pairing = &secrets["pairing"];
    let owner = pairing["owner"]["id"].as_str().unwrap_or_default();
    !owner.is_empty() || pairing["invite"].is_string()
}

/// Pins the controller as this source's owner, on disk, and links to it. Only
/// the address where it proved its key is kept.
async fn own(node: &Arc<Node>, target: &Target, address: String) -> Result<(), String> {
    let mut owner = target.as_owner();
    owner["addresses"] = json!([address]);
    let secrets = Arc::clone(&node.secrets);
    let stored = tokio::task::spawn_blocking(move || {
        let mut late = false;
        let stored = secrets.update(|secrets| {
            late = taken(secrets);
            if !late {
                switching::set_owner(secrets, owner);
            }
        });
        stored.map(|()| late)
    });
    match stored.await {
        Ok(Ok(false)) => {}
        Ok(Ok(true)) => return Err("this source got another controller meanwhile".into()),
        Ok(Err(why)) => return Err(format!("the pairing can't be saved: {why}")),
        Err(_) => return Err("the pairing can't be saved".into()),
    }
    // Given for whoever there was before (ADR-0056 D14)
    node.forget_consent();
    node.joiner.start_over();
    Ok(())
}

// ---------------------------------------------------------------- the API

fn shown(request: &Request) -> Value {
    let state = request.state.borrow();
    let name = match &*state {
        Asked::Connecting => "connecting",
        Asked::Pending { .. } => "pending",
        Asked::Confirmed { .. } | Asked::Pinning { .. } => "confirmed",
        Asked::Connected => "connected",
        Asked::Rejected => "rejected",
        Asked::Failed(_) => "failed",
    };
    let mut out = json!({"controller": request.controller, "state": name});
    match &*state {
        Asked::Pending { code, expires }
        | Asked::Confirmed { code, expires }
        | Asked::Pinning { code, expires } => {
            out["verification_code"] = json!(code);
            out["expires"] = json!(expires);
        }
        Asked::Failed(why) => out["message"] = json!(why.chars().take(500).collect::<String>()),
        _ => {}
    }
    out
}

/// Whether an address has an mDNS name, which anyone on the LAN can answer for.
fn is_by_mdns(address: &str) -> bool {
    let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
    let last = host.trim_end_matches('.').rsplit_once('.');
    last.is_some_and(|(_, label)| label.eq_ignore_ascii_case("local"))
}

/// The controller a request names: `{address, public_key, name?}` as a person
/// typed it, or with `addresses` as a search found it, also when that is empty.
/// A `.local` name counts as found either way: a client that leaves the field out
/// doesn't take the LAN rule off a stranger's name. A search's other addresses
/// are IP addresses that it has checked.
fn wanted_of(body: &Value) -> Option<Wanted> {
    let fields = body.as_object()?;
    let known = ["address", "addresses", "public_key", "name"];
    let text = |key: &str| fields.get(key).map(|value| value.as_str());
    let name = text("name").unwrap_or(Some(""))?;
    let address = text("address")??.to_owned();
    let (typed, mut found) = if fields.contains_key("addresses") || is_by_mdns(&address) {
        (Vec::new(), vec![address])
    } else {
        (vec![address], Vec::new())
    };
    if let Some(others) = fields.get("addresses") {
        let others = others.as_array().filter(|o| o.len() <= MAX_OTHERS)?;
        for other in others {
            let other = other.as_str()?;
            if !found.iter().any(|known| known == other) {
                found.push(other.to_owned());
            }
        }
    }
    let mut all = typed.iter().chain(&found);
    let fits = all.all(|a| is_address(a)) && name.chars().count() <= MAX_NAME;
    if !fits || !fields.keys().all(|key| known.contains(&key.as_str())) {
        return None;
    }
    let target = Target {
        key: decode(text("public_key")??)?,
        name: folo_discovery::claimed_name(name),
        addresses: typed,
        invite: None,
        moved: false,
    };
    Some(Wanted { target, found })
}

async fn is_taken(node: &Node) -> Result<bool, api::Refusal> {
    let secrets = Arc::clone(&node.secrets);
    let read = tokio::task::spawn_blocking(move || secrets.try_read()).await;
    if let Ok(Ok(secrets)) = read {
        return Ok(taken(&secrets));
    }
    let why = "the pairing can't be read";
    let failed = error(StatusCode::INTERNAL_SERVER_ERROR, "internal", why);
    Err(Box::new(failed))
}

type Peer = ConnectInfo<std::net::SocketAddr>;

fn conflict(code: &str, why: &str) -> Response {
    error(StatusCode::CONFLICT, code, why)
}

/// `POST /system/join-request`: asks a controller, and answers with the code.
pub async fn start(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): Peer,
    body: api::Body,
) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let Some(wanted) = wanted_of(&body) else {
        let why = "the body must be {address, addresses?, public_key, name?}, as the controller advertises them";
        return error(StatusCode::BAD_REQUEST, "bad_body", why);
    };
    if node.role != "source" {
        return conflict("not_a_source", "this node is a controller");
    }
    match is_taken(&node).await {
        Ok(false) => {}
        Ok(true) => {
            let why = "this source has a controller, or an invite it is trying";
            return conflict("already_paired", why);
        }
        Err(refused) => return *refused,
    }
    let (act, acts) = mpsc::unbounded_channel();
    let request = Arc::new(Request {
        controller: json!({"id": node_id(&wanted.target.key), "name": wanted.target.name}),
        state: watch::Sender::new(Asked::Connecting),
        act,
    });
    {
        let mut current = node.joiner.asking.lock();
        if node.switching.closed() {
            return conflict("switching", "this node is changing its role");
        }
        // One on screen is never replaced (D7)
        if current.as_ref().is_some_and(|r| r.state.borrow().open()) {
            return conflict("request_open", "a request is open: cancel it first");
        }
        *current = Some(Arc::clone(&request));
        let (asking, own) = (Arc::clone(&node), Arc::clone(&request));
        let mut tasks = node.joiner.asking.tasks();
        while tasks.try_join_next().is_some() {}
        tasks.spawn(async move { ask(&asking, &wanted, &own, acts).await });
    }
    let mut state = request.state.subscribe();
    let settled = state.wait_for(|state| *state != Asked::Connecting);
    let _ = timeout(CODE_WAIT, settled).await;
    Json(shown(&request)).into_response()
}

fn current(node: &Node) -> Result<Arc<Request>, api::Refusal> {
    let request = node.joiner.asking.lock().clone();
    request.ok_or_else(|| Box::new(api::Refused::NotFound.response()))
}

/// `GET /system/join-request`.
pub async fn state(State(node): State<Arc<Node>>, ConnectInfo(peer): Peer) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    current(&node).map_or_else(|gone| *gone, |r| Json(shown(&r)).into_response())
}

/// `POST /system/join-request/confirm`: the person here says that both screens
/// show this code.
pub async fn confirm(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): Peer,
    body: api::Body,
) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    let compared = match compared(body) {
        Ok(code) => code,
        Err(refused) => return *refused,
    };
    let request = match current(&node) {
        Ok(request) => request,
        Err(gone) => return *gone,
    };
    let mut answer = conflict(
        "not_pending",
        "the request isn't waiting for a confirmation",
    );
    request.state.send_if_modified(|state| {
        let (Asked::Pending { code, expires }
        | Asked::Confirmed { code, expires }
        | Asked::Pinning { code, expires }) = &*state
        else {
            return false;
        };
        if *code != compared {
            answer = other_code();
            return false;
        }
        answer = StatusCode::NO_CONTENT.into_response();
        let (code, expires) = (code.clone(), *expires);
        let first = matches!(state, Asked::Pending { .. });
        if first {
            *state = Asked::Confirmed { code, expires };
            let _ = request.act.send(Act::Confirm);
        }
        first
    });
    answer
}

/// `DELETE /system/join-request`: the codes differ, or nobody wants it any
/// more. A finished one is only cleared away, but 204 always means that its
/// controller isn't kept: once it is, or is about to be, the answer is 409.
pub async fn cancel(State(node): State<Arc<Node>>, ConnectInfo(peer): Peer) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    let request = match current(&node) {
        Ok(request) => request,
        Err(gone) => return *gone,
    };
    let mut kept = !request.cancel();
    if *request.state.borrow() == Asked::Connected {
        // Unless it has been released since
        kept = match is_taken(&node).await {
            Ok(taken) => taken,
            Err(refused) => return *refused,
        };
    }
    if kept {
        let why = "too late to cancel: the controller is this source's owner now";
        return conflict("already_paired", why);
    }
    let mut current = node.joiner.asking.lock();
    // Another may have been made meanwhile
    if current.as_ref().is_some_and(|r| Arc::ptr_eq(r, &request)) {
        *current = None;
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    use super::*;
    use crate::join::tests::{listen, prove};

    #[test]
    fn answers_are_taken_only_exactly_as_specified() {
        let version = REMOTE_VERSIONS[0];
        let nonce = URL_SAFE_NO_PAD.encode([7; 32]);
        let good = json!({"version": version, "result": "pending", "nonce": nonce});
        assert!(nonce_of(&good).is_some());
        let with = |key: &str, value: Value| {
            let mut other = good.clone();
            other[key] = value;
            other
        };
        for bad in [
            with("verification_code", json!("123456")),
            with("nonce", json!(URL_SAFE_NO_PAD.encode([7; 31]))),
            with("nonce", json!(URL_SAFE_NO_PAD.encode([7; 33]))),
            with("result", json!("ok")),
            with("version", json!("1.5")),
            json!({"version": version, "result": "pending", "verification_code": "123456"}),
            json!({"version": version, "result": "pending"}),
        ] {
            assert!(nonce_of(&bad).is_none(), "{bad}");
        }
        assert!(says(&json!({"version": version, "result": "ok"}), "ok"));
        assert!(!says(
            &json!({"version": version, "result": "ok", "more": 1}),
            "ok"
        ));
        assert!(!says(&json!({"version": "1.5", "result": "ok"}), "ok"));
    }

    #[test]
    fn requests_name_a_controller_and_nothing_else() {
        let key = URL_SAFE_NO_PAD.encode([7; 32]);
        let good = json!({"address": "tv.example:8777", "public_key": key, "name": "TV"});
        let typed = wanted_of(&good).unwrap();
        assert_eq!(typed.target.key, [7; 32]);
        assert_eq!(typed.target.addresses, ["tv.example:8777"]);
        assert_eq!(typed.found, Vec::<String>::new());
        let with = |addresses: Value| {
            let mut body = good.clone();
            body["addresses"] = addresses;
            // A stranger's address never passes for one that a person typed
            wanted_of(&body).map(|wanted| {
                assert_eq!(wanted.target.addresses, Vec::<String>::new());
                wanted.found
            })
        };
        assert_eq!(
            with(json!(["10.0.0.5:8777", "tv.example:8777"])).unwrap(),
            ["tv.example:8777", "10.0.0.5:8777"]
        );
        assert_eq!(with(json!([])).unwrap(), ["tv.example:8777"]);
        let many = |count: usize| json!(vec!["10.0.0.5:8777"; count]);
        assert!(with(many(MAX_OTHERS)).is_some());
        for bad in [
            many(MAX_OTHERS + 1),
            json!(["10.0.0.5"]),
            json!(["http://10.0.0.5:8777"]),
            json!([5]),
            json!("10.0.0.5:8777"),
        ] {
            assert_eq!(with(bad.clone()), None, "{bad}");
        }
        for bad in [
            json!({"address": "tv.local:8777"}),
            json!({"address": "tv.local/x:8777", "public_key": key}),
            json!({"address": "tv.local:8777", "public_key": "AAAA"}),
            json!({"address": "tv.local:8777", "public_key": key, "name": 5}),
            json!({"address": "tv.local:8777", "public_key": key, "more": 1}),
            json!(null),
        ] {
            assert!(wanted_of(&bad).is_none(), "{bad}");
        }
    }

    /// D1 of the delta review: a client that forgets `addresses` sends a
    /// stranger's `.local` name, which is held to the LAN all the same.
    #[test]
    fn an_mdns_name_never_counts_as_typed() {
        let key = URL_SAFE_NO_PAD.encode([7; 32]);
        let read = |address: &str| {
            let wanted = wanted_of(&json!({"address": address, "public_key": key})).unwrap();
            (wanted.target.addresses, wanted.found)
        };
        let nothing = Vec::<String>::new();
        for name in [
            "evil.local:80",
            "EVIL.Local:80",
            "evil.local.:80",
            "a.b.local:80",
        ] {
            assert_eq!(read(name), (nothing.clone(), vec![name.to_owned()]));
        }
        for typed in [
            "192.168.1.5:80",
            "127.0.0.1:80",
            "[fd00::5]:80",
            "tv:80",
            "tv.local.example:80",
        ] {
            assert_eq!(read(typed), (vec![typed.to_owned()], nothing.clone()));
        }
    }

    /// Of all places where a found controller is said to be, only the one that
    /// proves the key is kept, as the address that was dialled. In this crate's
    /// tests loopback stands in for the LAN.
    #[tokio::test]
    async fn a_found_controller_is_asked_where_it_proves_its_key() {
        let dir = std::env::temp_dir().join(format!("folo-reach-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = crate::node::for_tests(&dir, "role = \"source\"\n");
        let [me, other] = [(); 2].map(|()| folo_identity::Identity::generate().unwrap());
        let (key, public_key) = (*me.public_key_bytes(), me.public_key());
        let (gone, nobody) = listen().await;
        drop(gone);
        // It takes connections, and never says anything
        let (_silent, silent) = listen().await;
        let (their_door, elsewhere) = listen().await;
        let (door, real) = listen().await;
        let stranger = tokio::spawn(async move { prove(&their_door, &other).await.is_some() });
        let controller = tokio::spawn(async move {
            while prove(&door, &me).await.is_none() {}
            // Then for the person who typed the address
            prove(&door, &me).await.is_some()
        });
        let body = json!({
            "address": nobody,
            "addresses": [
                silent,
                elsewhere,
                "203.0.113.9:80",
                real.replace("127.0.0.1", "localhost"),
            ],
            "public_key": public_key,
        });
        let wanted = wanted_of(&body).unwrap();
        let started = Instant::now();
        let (address, _proven) = reach(&node, &wanted).await.unwrap();
        assert_eq!(address, real);
        assert!(started.elapsed() < Duration::from_secs(4), "it waited");
        own(&node, &wanted.target, address).await.unwrap();
        let owner = node.secrets.read()["pairing"]["owner"].clone();
        assert_eq!(owner["id"], node_id(&key));
        assert_eq!(owner["addresses"], json!([real]));

        let typed = json!({"address": real, "public_key": public_key});
        let (address, _proven) = reach(&node, &wanted_of(&typed).unwrap()).await.unwrap();
        assert_eq!(address, real);
        assert!(controller.await.unwrap());
        stranger.abort();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }
}
