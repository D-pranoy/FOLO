//! Surface frames from programs outside FOLO (RB-16 step 8, ADR-0050,
//! docs/specs/client-api.md#external-surface-ingest): the two endpoints, what
//! a program may send, and the newest frame of each surface for the output
//! (a controller) or the source link (a source). A token is checked before the
//! upgrade. No token, hash, name or pixel is ever logged.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use folo_controller::STALE_US;
use folo_protocol::frames::{FLAG_KEY_FRAME, SURFACE_HEADER_LEN, surface_header};
use folo_store::Doc;
use folo_supervisor::config::published_size;
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};
use tokio::time::MissedTickBehavior;

use crate::access::{self, Denied, IngestKind, IngestToken};
use crate::live::{close, deliver};
use crate::node::Node;
use crate::server::{by_loopback_names, error, not_a_websocket};
use crate::source_links::not_a_controller;
use crate::zones;

/// External ingest, on a controller.
pub const SURFACES: &str = "/api/v1/ingest/surfaces";
/// Local ingest, on a source.
pub const LOCAL: &str = "/api/v1/ingest/local";

/// A surface without a new frame for this long goes to its next source.
pub(crate) const STALE: Duration = Duration::from_micros(STALE_US);
/// More frames a second for a surface than this gain nothing.
const MAX_FPS: u32 = 60;
/// The largest frame: a published canvas of 128 × 72 cells in `rgbf32` (ADR-0050 D14).
const MAX_FRAME: usize = SURFACE_HEADER_LEN + 128 * 72 * 3 * 4;
/// What is read of a message at most. One a little too large is read, so that
/// the program hears why its connection ends; one past this breaks it off.
const MAX_READ: usize = 4 * MAX_FRAME;
/// Messages a second for each surface of a connection, and how many seconds'
/// worth it may save up.
const MESSAGES_PER_SURFACE: f64 = 120.0;
const SAVED_SECONDS: f64 = 10.0;
/// What a connection costs of that, so that connecting over and over has a limit too.
const CONNECTION_COST: f64 = 60.0;
const TOO_MANY: &str = "too many messages";
/// How often a connection looks whether its token and surfaces are as they were.
const LOOK_EVERY: Duration = Duration::from_millis(250);
const PING_EVERY: Duration = Duration::from_secs(10);
/// A connection on which nothing arrives for this long is gone.
const SILENT_FOR: Duration = Duration::from_secs(30);
/// A program that sends frames of the wrong size is told the sizes this often.
const TELL_SIZE_EVERY: Duration = Duration::from_secs(1);
/// The log has a token's connections and ends at most this often.
const LOG_EVERY: Duration = Duration::from_secs(10);

/// Closing: refused, too large, and the node stopping.
const CLOSE_POLICY: u16 = 1008;
const CLOSE_TOO_LARGE: u16 = 1009;
const CLOSE_GOING_AWAY: u16 = 1001;
pub(crate) const REVOKED: &str = "the ingest token was revoked";
const REPLACED: &str = "another connection uses this token";

// ---------------------------------------------------------------- the connections

/// A surface by its zone's id and its own: surface ids are unique within a zone
/// only. On a source, which has no zones, `zone` is empty.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Place {
    pub(crate) zone: String,
    pub(crate) surface: String,
}

impl Place {
    /// From an `IngestBinding`; one that can't be read names nothing.
    pub(crate) fn of(binding: &Value) -> Self {
        let text = |key: &str| binding[key].as_str().unwrap_or_default().to_owned();
        Self {
            zone: text("zone"),
            surface: text("surface"),
        }
    }

    pub(crate) fn json(&self) -> Value {
        json!({"zone": self.zone, "surface": self.surface})
    }

    /// Whether the zones document has this surface.
    pub(crate) fn exists(&self, zones: &Value) -> bool {
        slot_of(zones, self).is_some()
    }
}

/// The newest frame a program sent for a surface.
#[derive(Clone)]
pub(crate) struct Held {
    /// Counts the frames of its connection.
    pub(crate) update: u64,
    pub(crate) at: Instant,
    /// A checked `FOLS` frame.
    pub(crate) bytes: Bytes,
}

/// What a connected program has sent.
pub(crate) struct Sent {
    /// Its token's id, which is its source id.
    pub(crate) token: String,
    /// The connection's number, never the same twice and never 0.
    pub(crate) number: u64,
    /// The newest frame of each surface.
    pub(crate) frames: Vec<(Place, Held)>,
}

struct Connection {
    number: u64,
    updates: u64,
    frames: HashMap<Place, Held>,
    /// Tells the connection's task why it ends.
    end: oneshot::Sender<&'static str>,
}

#[derive(Default)]
struct Connections {
    last: u64,
    /// By token id: each has one.
    open: BTreeMap<String, Connection>,
    /// What each token may still send, across its connections (ADR-0050 D14).
    allowances: HashMap<String, Allowance>,
    /// When the log last had a token's connection, or (true) its end.
    logged: HashMap<(String, bool), Instant>,
}

/// The programs connected now.
pub struct Ingest {
    connections: Mutex<Connections>,
    stopping: watch::Sender<bool>,
}

impl Default for Ingest {
    fn default() -> Self {
        Self {
            connections: Mutex::default(),
            stopping: watch::Sender::new(false),
        }
    }
}

impl Ingest {
    fn lock(&self) -> MutexGuard<'_, Connections> {
        self.connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// What every connected program has sent, by token id.
    pub(crate) fn sent(&self) -> Vec<Sent> {
        let connections = self.lock();
        let open = connections.open.iter();
        open.map(|(token, connection)| Sent {
            token: token.clone(),
            number: connection.number,
            frames: connection
                .frames
                .iter()
                .map(|(place, held)| (place.clone(), held.clone()))
                .collect(),
        })
        .collect()
    }

    /// Whether a program is connected with this token.
    pub(crate) fn connected(&self, token: &str) -> bool {
        self.lock().open.contains_key(token)
    }

    /// Ends a token's connection and drops its frames, at once.
    pub(crate) fn end(&self, token: &str, why: &'static str) {
        if let Some(connection) = self.lock().open.remove(token) {
            let _ = connection.end.send(why);
        }
    }

    /// Ends every connection: the node is stopping.
    pub fn stop(&self) {
        self.stopping.send_replace(true);
    }

    /// Registers a connection. The token's older one ends (ADR-0050 D7).
    fn open(&self, token: &str) -> (u64, oneshot::Receiver<&'static str>) {
        let (end, ended) = oneshot::channel();
        let mut connections = self.lock();
        connections.last += 1;
        let number = connections.last;
        let connection = Connection {
            number,
            updates: 0,
            frames: HashMap::new(),
            end,
        };
        // One that would be full by now says nothing: tokens come and go
        let now = Instant::now();
        connections.allowances.retain(|_, a| !a.is_full(now));
        if let Some(old) = connections.open.insert(token.to_owned(), connection) {
            let _ = old.end.send(REPLACED);
        }
        (number, ended)
    }

    /// Takes `messages`' worth from what a token may send now; false when it
    /// has sent too much. `surfaces` is how many it has.
    fn spend(&self, token: &str, now: Instant, surfaces: usize, messages: f64) -> bool {
        let mut connections = self.lock();
        let allowance = connections
            .allowances
            .entry(token.to_owned())
            .or_insert_with(|| Allowance::new(now, surfaces));
        allowance.take(now, surfaces, messages)
    }

    /// What a token may still send, as of its last message.
    #[cfg(test)]
    pub(crate) fn left(&self, token: &str) -> f64 {
        self.lock().allowances[token].left
    }

    /// Keeps a frame, unless the connection has ended meanwhile.
    fn put(&self, token: &str, number: u64, place: &Place, bytes: Bytes) {
        let mut connections = self.lock();
        let open = connections.open.get_mut(token);
        let Some(connection) = open.filter(|c| c.number == number) else {
            return;
        };
        connection.updates += 1;
        let held = Held {
            update: connection.updates,
            at: Instant::now(),
            bytes,
        };
        connection.frames.insert(place.clone(), held);
    }

    /// Forgets a connection, unless a newer one took its place.
    fn forget(&self, token: &str, number: u64) {
        let mut connections = self.lock();
        if connections
            .open
            .get(token)
            .is_some_and(|c| c.number == number)
        {
            connections.open.remove(token);
        }
    }

    /// Whether the log takes a line about this token now: a program that
    /// connects over and over mustn't fill it (ADR-0050 D22).
    fn may_log(&self, token: &str, end: bool) -> bool {
        let now = Instant::now();
        let mut connections = self.lock();
        connections
            .logged
            .retain(|_, at| now.saturating_duration_since(*at) < LOG_EVERY);
        let key = (token.to_owned(), end);
        if connections.logged.contains_key(&key) {
            return false;
        }
        connections.logged.insert(key, now);
        true
    }
}

// ---------------------------------------------------------------- the endpoints

type Upgrade = Result<WebSocketUpgrade, WebSocketUpgradeRejection>;

/// `GET /ingest/surfaces`: external ingest, on a controller.
pub async fn surfaces(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    upgrade: Upgrade,
) -> Response {
    if node.role != "controller" {
        return not_a_controller(StatusCode::FORBIDDEN);
    }
    admit(node, peer, &headers, upgrade, IngestKind::Surfaces)
}

/// `GET /ingest/local`: local ingest, on a source and from its own machine
/// only, whatever token comes with it (ADR-0050 D18).
pub async fn local(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    upgrade: Upgrade,
) -> Response {
    if !peer.ip().to_canonical().is_loopback() || !by_loopback_names(&headers) {
        return error(
            StatusCode::FORBIDDEN,
            "loopback_only",
            "local ingest is for programs on this machine only",
        );
    }
    if node.role != "source" {
        return error(
            StatusCode::FORBIDDEN,
            "not_a_source",
            "this node is a controller: use /ingest/surfaces",
        );
    }
    admit(node, peer, &headers, upgrade, IngestKind::Local)
}

/// Checks the token, then upgrades. The token comes in the header only, so no
/// URL holds it and no WebSocket is open without it (ADR-0050 D5).
fn admit(
    node: Arc<Node>,
    peer: SocketAddr,
    headers: &HeaderMap,
    upgrade: Upgrade,
    kind: IngestKind,
) -> Response {
    let Some(token) = access::bearer(headers) else {
        return no_token();
    };
    let token = match node.access.check_ingest(&node, peer.ip(), token, kind) {
        Ok(token) => token,
        Err(Denied::Wrong) => return no_token(),
        Err(wait) => return wait.response(),
    };
    let Ok(upgrade) = upgrade else {
        return not_a_websocket();
    };
    upgrade
        .max_message_size(MAX_READ)
        .max_frame_size(MAX_READ)
        .on_upgrade(move |socket| connection(node, socket, token))
}

fn no_token() -> Response {
    error(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "an ingest token is needed",
    )
}

// ---------------------------------------------------------------- the surfaces

/// A surface as a program is told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Slot {
    width: u16,
    height: u16,
    active: bool,
}

/// A connection's surfaces: an index keeps its surface (ADR-0050 D8, D21), and
/// has no slot while there is no such surface.
#[derive(Debug, Default, PartialEq, Eq)]
struct View {
    places: Vec<Place>,
    slots: Vec<Option<Slot>>,
    /// The zones as last looked at: the store replaces them on a change.
    seen: Option<Arc<Value>>,
}

fn cells((width, height): (u64, u64)) -> Option<(u16, u16)> {
    Some((u16::try_from(width).ok()?, u16::try_from(height).ok()?))
}

/// The surface at `place` in the zones as they take effect. A surface with the
/// same id in another zone isn't it (ADR-0050 D4).
fn slot_of(zones: &Value, place: &Place) -> Option<Slot> {
    let mut all = zones["zones"].as_array()?.iter();
    let zone = all.find(|zone| zone["id"] == place.zone.as_str())?;
    let mut surfaces = zone["surfaces"].as_array()?.iter();
    let surface = surfaces.find(|surface| surface["id"] == place.surface.as_str())?;
    let (width, height) = cells(published_size(surface))?;
    Some(Slot {
        width,
        height,
        active: zone["active"] != false,
    })
}

/// The surfaces a controller assigned to this source, with their published sizes.
fn assigned(node: &Node) -> Vec<(Place, Option<Slot>)> {
    node.supervisor.with_config(|config| {
        let Some(config) = config else {
            return Vec::new();
        };
        let surfaces = config["surfaces"].as_array().into_iter().flatten();
        let published = &config["publish"]["surfaces"];
        surfaces
            .zip(published.as_array().into_iter().flatten())
            .map(|(surface, size)| {
                let place = Place {
                    zone: String::new(),
                    surface: surface["surface"]["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                };
                let size = size["width"].as_u64().zip(size["height"].as_u64());
                let slot = size.and_then(cells).map(|(width, height)| Slot {
                    width,
                    height,
                    active: true,
                });
                (place, slot)
            })
            .collect()
    })
}

impl View {
    fn new(token: &IngestToken) -> Self {
        Self {
            places: token.surfaces.clone(),
            slots: vec![None; token.surfaces.len()],
            seen: None,
        }
    }

    /// Looks at the surfaces again; true when something changed.
    fn look(&mut self, node: &Node, kind: IngestKind) -> bool {
        let slots = match kind {
            IngestKind::Surfaces => {
                let document = node.store.get(Doc::Zones);
                if self
                    .seen
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(s, &document))
                {
                    return false;
                }
                let zones = zones::with_effective(&document);
                self.seen = Some(document);
                self.places.iter().map(|p| slot_of(&zones, p)).collect()
            }
            IngestKind::Local => {
                let assigned = assigned(node);
                for (place, _) in &assigned {
                    if !self.places.contains(place) {
                        self.places.push(place.clone());
                    }
                }
                let slot = |place: &Place| {
                    let found = assigned.iter().find(|(own, _)| own == place);
                    found.and_then(|(_, slot)| slot.clone())
                };
                self.places.iter().map(slot).collect()
            }
        };
        let changed = self.slots != slots;
        self.slots = slots;
        changed
    }

    fn message(&self) -> Message {
        let surfaces: Vec<Value> = self
            .places
            .iter()
            .zip(&self.slots)
            .enumerate()
            .filter_map(|(index, (place, slot))| {
                let slot = slot.as_ref()?;
                let mut surface = json!({
                    "index": index,
                    "id": place.surface,
                    "width": slot.width,
                    "height": slot.height,
                    "active": slot.active,
                });
                if !place.zone.is_empty() {
                    surface["zone"] = json!(place.zone);
                }
                Some(surface)
            })
            .collect();
        let stale_ms = STALE.as_secs() * 1000 + u64::from(STALE.subsec_millis());
        let data = json!({"surfaces": surfaces, "stale_ms": stale_ms, "max_fps": MAX_FPS});
        Message::Text(json!({"type": "surfaces", "data": data}).to_string().into())
    }

    /// What becomes of a message (ADR-0050 D11).
    fn judge(&self, bytes: &[u8]) -> Verdict<'_> {
        let Ok(header) = surface_header(bytes) else {
            return Verdict::Refused;
        };
        if header.flags != FLAG_KEY_FRAME || !header.reserved_zero {
            return Verdict::Refused;
        }
        let index = usize::from(header.index);
        let (Some(place), Some(slot)) = (self.places.get(index), self.slots.get(index)) else {
            return Verdict::NotItsSurface;
        };
        match slot {
            // Deleted or taken away while the frame was on its way
            None => Verdict::Dropped,
            Some(slot) if (slot.width, slot.height) != (header.width, header.height) => {
                Verdict::WrongSize
            }
            Some(_) => Verdict::Taken(place),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict<'a> {
    /// A frame for this surface.
    Taken(&'a Place),
    Dropped,
    /// Dropped, and the program is told the sizes again.
    WrongSize,
    /// The connection ends.
    Refused,
    NotItsSurface,
}

/// How many messages a connection may still send (ADR-0050 D14).
struct Allowance {
    left: f64,
    at: Instant,
}

impl Allowance {
    fn new(now: Instant, surfaces: usize) -> Self {
        Self {
            left: Self::rate(surfaces) * SAVED_SECONDS,
            at: now,
        }
    }

    /// Whether so much time has passed that nothing of it is spent any more.
    fn is_full(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at).as_secs_f64() >= SAVED_SECONDS
    }

    /// A connection without surfaces has the allowance of one with one.
    fn rate(surfaces: usize) -> f64 {
        let surfaces = u16::try_from(surfaces.max(1)).unwrap_or(u16::MAX);
        MESSAGES_PER_SURFACE * f64::from(surfaces)
    }

    /// Takes `messages`' worth; false when there isn't as much left.
    fn take(&mut self, now: Instant, surfaces: usize, messages: f64) -> bool {
        let rate = Self::rate(surfaces);
        let earned = now.saturating_duration_since(self.at).as_secs_f64() * rate;
        self.left = (self.left + earned).min(rate * SAVED_SECONDS);
        self.at = now;
        if self.left < messages {
            return false;
        }
        self.left -= messages;
        true
    }
}

// ---------------------------------------------------------------- a connection

/// Why a connection ended: the code to close it with, when there still is
/// someone to tell, and a fixed text.
struct End(Option<u16>, &'static str);

const GONE: End = End(None, "the program closed it");

async fn connection(node: Arc<Node>, mut socket: WebSocket, token: IngestToken) {
    let (number, ended) = node.ingest.open(&token.id);
    if node.ingest.may_log(&token.id, false) {
        log::info!("a program connected with ingest token {}", token.id);
    }
    access::touch_ingest(&node, &token.id);
    let End(code, why) = run(&node, &mut socket, &token, number, ended).await;
    // Its frames go first: closing may take a while
    node.ingest.forget(&token.id, number);
    if node.ingest.may_log(&token.id, true) {
        log::info!("the program with ingest token {} is gone: {why}", token.id);
    }
    if let Some(code) = code {
        close(&mut socket, code, why).await;
    }
}

async fn run(
    node: &Node,
    socket: &mut WebSocket,
    token: &IngestToken,
    number: u64,
    mut ended: oneshot::Receiver<&'static str>,
) -> End {
    // It may have been revoked between the check and `open`, which that
    // revocation then didn't see
    if !token.still_valid(node) {
        return End(Some(CLOSE_POLICY), REVOKED);
    }
    let mut stopping = node.ingest.stopping.subscribe();
    let mut view = View::new(token);
    view.look(node, token.kind);
    let mut heard = Instant::now();
    if !node
        .ingest
        .spend(&token.id, heard, view.places.len(), CONNECTION_COST)
    {
        return End(Some(CLOSE_POLICY), TOO_MANY);
    }
    if !deliver(socket, view.message()).await {
        return GONE;
    }
    let mut told_size: Option<Instant> = None;
    let mut look = tokio::time::interval(LOOK_EVERY);
    look.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            // A revocation counts before what the program has sent since
            biased;
            why = &mut ended => {
                return End(Some(CLOSE_POLICY), why.unwrap_or(REVOKED));
            }
            () = async { let _ = stopping.wait_for(|stop| *stop).await; } => {
                return End(Some(CLOSE_GOING_AWAY), "the node is stopping");
            }
            _ = look.tick() => {
                if !token.still_valid(node) {
                    return End(Some(CLOSE_POLICY), REVOKED);
                }
                if view.look(node, token.kind) && !deliver(socket, view.message()).await {
                    return GONE;
                }
            }
            _ = ping.tick() => {
                if heard.elapsed() >= SILENT_FOR {
                    return End(None, "nothing arrived for too long");
                }
                if !deliver(socket, Message::Ping(Bytes::new())).await {
                    return GONE;
                }
            }
            message = socket.recv() => {
                let now = Instant::now();
                heard = now;
                let bytes = match message {
                    None | Some(Ok(Message::Close(_))) => return GONE,
                    Some(Err(_)) => {
                        return End(Some(CLOSE_TOO_LARGE), "a message was too large, or broken");
                    }
                    Some(Ok(Message::Binary(bytes))) if bytes.len() > MAX_FRAME => {
                        return End(Some(CLOSE_TOO_LARGE), "a message was too large");
                    }
                    Some(Ok(message)) => {
                        if !node.ingest.spend(&token.id, now, view.places.len(), 1.0) {
                            return End(Some(CLOSE_POLICY), TOO_MANY);
                        }
                        match message {
                            Message::Binary(bytes) => bytes,
                            Message::Text(_) => {
                                return End(Some(CLOSE_POLICY), "text messages aren't taken");
                            }
                            _ => continue,
                        }
                    }
                };
                match view.judge(&bytes) {
                    Verdict::Taken(place) => {
                        node.ingest.put(&token.id, number, place, bytes);
                    }
                    Verdict::Dropped => {}
                    Verdict::WrongSize => {
                        if told_size.is_none_or(|at| now - at >= TELL_SIZE_EVERY) {
                            told_size = Some(now);
                            // As it is now: the size may have changed since the last look
                            view.look(node, token.kind);
                            if !deliver(socket, view.message()).await {
                                return GONE;
                            }
                        }
                    }
                    Verdict::Refused => {
                        return End(Some(CLOSE_POLICY), "not a surface frame as ingest takes it");
                    }
                    Verdict::NotItsSurface => {
                        return End(Some(CLOSE_POLICY), "the token has no surface with this index");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use folo_protocol::frames::{Pixels, SurfaceFrame, encode_surface};

    /// A frame of `value` in every channel.
    pub(crate) fn frame(index: u16, sequence: u32, size: (u16, u16), value: u8) -> Vec<u8> {
        let values = usize::from(size.0) * usize::from(size.1) * 3;
        let pixels = Pixels::Rgb8(vec![value; values]);
        encode_surface(&SurfaceFrame::new(
            index, sequence, 0, size.0, size.1, pixels,
        ))
        .unwrap()
    }

    pub(crate) fn place(zone: &str, surface: &str) -> Place {
        Place {
            zone: zone.into(),
            surface: surface.into(),
        }
    }

    fn view() -> View {
        let slot = |width, height| {
            Some(Slot {
                width,
                height,
                active: true,
            })
        };
        View {
            places: vec![place("a", "main"), place("a", "gone"), place("b", "main")],
            slots: vec![slot(4, 1), None, slot(8, 2)],
            seen: None,
        }
    }

    #[test]
    fn frames_are_checked_strictly() {
        let view = view();
        let good = frame(0, 1, (4, 1), 9);
        assert_eq!(view.judge(&good), Verdict::Taken(&place("a", "main")));
        assert_eq!(
            view.judge(&frame(2, 1, (8, 2), 9)),
            Verdict::Taken(&place("b", "main"))
        );
        // A size that changed, and a surface that went away, are no fault
        assert_eq!(view.judge(&frame(0, 1, (5, 1), 9)), Verdict::WrongSize);
        assert_eq!(view.judge(&frame(0, 1, (0, 0), 9)), Verdict::WrongSize);
        assert_eq!(view.judge(&frame(1, 1, (4, 1), 9)), Verdict::Dropped);
        // Another surface than the token's
        assert_eq!(view.judge(&frame(3, 1, (4, 1), 9)), Verdict::NotItsSurface);
        assert_eq!(
            view.judge(&frame(u16::MAX, 1, (4, 1), 9)),
            Verdict::NotItsSurface
        );
        // Magic, version, format, flags (LZ4, none, an unknown one), reserved fields
        for (at, value) in [
            (0, b'X'),
            (4, 2),
            (5, 0),
            (5, 4),
            (6, 0b11),
            (6, 0),
            (6, 0b110),
            (7, 1),
            (14, 1),
            (15, 1),
        ] {
            let mut bad = good.clone();
            bad[at] = value;
            assert_eq!(view.judge(&bad), Verdict::Refused, "byte {at} = {value}");
        }
        let mut long = good.clone();
        long.push(0);
        for bad in [&good[..good.len() - 1], &good[..20], &[], &long] {
            assert_eq!(view.judge(bad), Verdict::Refused, "{} bytes", bad.len());
        }
        // The type byte of the source link isn't part of a frame here
        let mut typed = vec![0x02];
        typed.extend_from_slice(&good);
        assert_eq!(view.judge(&typed), Verdict::Refused);
    }

    #[test]
    fn the_largest_canvas_fits_a_message() {
        let size = (128, 72);
        let pixels = Pixels::RgbF32(vec![0.0; 128 * 72 * 3]);
        let frame = SurfaceFrame::new(0, 0, 0, size.0, size.1, pixels);
        assert_eq!(encode_surface(&frame).unwrap().len(), MAX_FRAME);
        assert_eq!(MAX_FRAME, 110_620);
    }

    #[test]
    fn a_burst_passes_and_a_flood_doesnt() {
        let start = Instant::now();
        let mut allowance = Allowance::new(start, 1);
        // 10 s' worth at once, and no more
        for _ in 0..1200 {
            assert!(allowance.take(start, 1, 1.0));
        }
        assert!(!allowance.take(start, 1, 1.0));
        // 60 a second is fine for good
        let mut now = start;
        for _ in 0..2000 {
            now += Duration::from_micros(16_667);
            assert!(allowance.take(now, 1, 1.0));
        }
        // 200 a second for one surface isn't, and is for two
        for (surfaces, passes) in [(1, false), (2, true)] {
            let mut allowance = Allowance::new(start, surfaces);
            let mut now = start;
            let all = (0..10_000).all(|_| {
                now += Duration::from_millis(5);
                allowance.take(now, surfaces, 1.0)
            });
            assert_eq!(all, passes, "{surfaces}");
        }
    }

    #[test]
    fn connecting_again_doesnt_start_the_count_over() {
        let (ingest, start) = (Ingest::default(), Instant::now());
        let (_, _first) = ingest.open("ingest-1");
        while ingest.spend("ingest-1", start, 1, 1.0) {}
        let (_, _second) = ingest.open("ingest-1");
        assert!(!ingest.spend("ingest-1", start, 1, CONNECTION_COST));
        // Nor is another token's touched
        assert!(ingest.spend("ingest-2", start, 1, CONNECTION_COST));
        // Connecting once a second is fine for good, four times isn't
        for (pause, passes) in [(1000, true), (250, false)] {
            let (ingest, mut now) = (Ingest::default(), start);
            let all = (0..200).all(|_| {
                now += Duration::from_millis(pause);
                ingest.spend("ingest-1", now, 1, CONNECTION_COST)
            });
            assert_eq!(all, passes, "every {pause} ms");
        }
    }

    #[test]
    fn a_new_connection_replaces_the_tokens_old_one() {
        let (ingest, main) = (Ingest::default(), place("desk", "main"));
        let (first, mut ended) = ingest.open("ingest-1");
        ingest.put("ingest-1", first, &main, Bytes::from_static(b"old"));
        let (second, _still) = ingest.open("ingest-1");
        assert_ne!(first, second);
        assert_eq!(ended.try_recv().unwrap(), REPLACED);
        // The old one's frames are gone, and it can't add or take away any more
        ingest.put("ingest-1", first, &main, Bytes::from_static(b"old"));
        ingest.forget("ingest-1", first);
        let sent = ingest.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0].number, sent[0].frames.len()), (second, 0));
        ingest.put("ingest-1", second, &main, Bytes::from_static(b"1"));
        ingest.put("ingest-1", second, &main, Bytes::from_static(b"2"));
        let sent = ingest.sent();
        assert_eq!(&sent[0].frames[0].1.bytes[..], b"2");
        ingest.end("ingest-1", REVOKED);
        assert!(ingest.sent().is_empty() && !ingest.connected("ingest-1"));
    }

    #[test]
    fn a_surface_is_its_own_zones_and_no_others() {
        let zones = json!({"zones": [
            {"id": "desk", "active": false, "surfaces": [
                {"id": "main", "kind": "strip", "resolution": {"width": 10, "height": 1}},
            ]},
            {"id": "bed", "active": true, "surfaces": [
                {"id": "main", "kind": "strip", "resolution": {"width": 20, "height": 1}},
                {"id": "wall", "kind": "canvas", "resolution": {"width": 256, "height": 144}},
            ]},
        ]});
        let slot = |width, height, active| Slot {
            width,
            height,
            active,
        };
        let of = |zone, surface| slot_of(&zones, &place(zone, surface));
        // Not the active zone's with the same id
        assert_eq!(of("desk", "main"), Some(slot(10, 1, false)));
        assert_eq!(of("bed", "main"), Some(slot(20, 1, true)));
        assert_eq!(of("bed", "wall"), Some(slot(128, 72, true)));
        for (zone, surface) in [
            ("desk", "wall"),
            ("gone", "main"),
            ("", "main"),
            ("bed", ""),
        ] {
            assert_eq!(of(zone, surface), None, "{zone}/{surface}");
        }
    }
}
