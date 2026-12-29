//! The client API's resources (RB-07 step 3, docs/specs/client-api.md): the
//! node, the documents, the effect catalog, requests to sources, the
//! system, and `501` for endpoints whose subsystems arrive later.

use std::net::SocketAddr;
use std::sync::{Arc, LazyLock};

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folo_controller::Pattern;
use folo_protocol::clamp::{SCHEMA_VERSION, clamp};
use folo_protocol::generated::{DiscoverRequest, ProviderInstanceKind};
use folo_provider::{AdminError, AdminMethod, runbook};
use folo_store::{Doc, StoreError};
use folo_supervisor::config::LOCAL_SOURCE;
use folo_supervisor::{RequestError, RpcError, SourceLink};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::access::Caller;
use crate::cli::HAS_LOCAL_SOURCE;
use crate::defaults;
use crate::flash_warning;
use crate::hue_sync::{self, SyncError};
use crate::node::Node;
use crate::output::{ProviderAbsent, TestRefused};
use crate::providers;
use crate::server::error;
use crate::status;
use crate::zones;

/// The client API's version: `info.version` in specs/openapi.yaml.
pub const CLIENT_API_VERSION: &str = "1.15.0";
/// JSON-RPC: what the request asked for isn't there (docs/specs/source-link.md).
const NOT_AVAILABLE: i64 = -32000;
/// JSON-RPC: params the source can't take.
const INVALID_PARAMS: i64 = -32602;
/// `GET /system/logs`: the default and the most lines (openapi.yaml).
const LOG_LINES: (u64, u64) = (500, 10_000);
/// The album art types `/media/art` serves (specs/openapi.yaml: `image/*`).
const ART_TYPES: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "image/bmp",
];

type Shared = State<Arc<Node>>;
pub(crate) type Body = Result<Bytes, BytesRejection>;
/// An answer refusing a request, boxed so results stay small.
pub(crate) type Refusal = Box<Response>;

static EFFECTS: LazyLock<Value> = LazyLock::new(|| Value::Array(folo_protocol::catalog::effects()));

pub async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

fn info_of(node: &Node) -> Value {
    json!({
        "id": node.id,
        "name": node.name,
        "version": env!("CARGO_PKG_VERSION"),
        "role": node.role,
        "contracts": {
            "client_api": CLIENT_API_VERSION,
            "source_link": folo_supervisor::link::REMOTE_VERSIONS[0],
            "config": SCHEMA_VERSION,
        },
        "capabilities": [],
    })
}

pub async fn info(State(node): Shared) -> Json<Value> {
    Json(info_of(&node))
}

pub async fn effects() -> Json<Value> {
    Json(EFFECTS.clone())
}

/// The revision of the remote access setting (docs/specs/client-api.md#changing-the-system-settings).
/// `node.toml` counts no changes, so it is worked out from the setting itself:
/// it holds over a restart, and a setting that was changed and changed back is
/// the one that was seen. 53 bits, so that JavaScript reads it exactly.
fn remote_revision(enabled: bool, hosts: &Value) -> u64 {
    let digest = Sha256::digest(json!([enabled, hosts]).to_string());
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(first) >> 11
}

/// The setting's revision now, as [`system_of`] shows it.
pub(crate) fn system_revision(node: &Node) -> u64 {
    system_of(node)["revision"].as_u64().unwrap_or(0)
}

/// `GET /system`: remote access as it is set, and what waits for a restart
/// (docs/specs/client-api.md#changing-the-system-settings). The desktop app
/// and the service don't exist yet (#before-their-run-books).
pub(crate) fn system_of(node: &Node) -> Value {
    let waiting = node.restart_required();
    let settings = node.settings();
    let remote = &settings.settings.remote_access;
    // The node runs with the other value until its restart
    let enabled = remote.enabled != waiting.contains(&"remote_access.enabled");
    let service = node.place.service;
    json!({
        "revision": remote_revision(enabled, &json!(remote.allowed_hosts)),
        "remote_access": {"enabled": enabled, "allowed_hosts": remote.allowed_hosts},
        "start_at_sign_in": false,
        "service": {"installed": service, "running": service},
        "restart_required": waiting,
    })
}

pub async fn system(State(node): Shared) -> Json<Value> {
    Json(system_of(&node))
}

pub async fn state(State(node): Shared) -> Json<Value> {
    let doc = |doc: Doc| (*node.store.get(doc)).clone();
    Json(json!({
        "info": info_of(&node),
        "zones": doc(Doc::Zones),
        "show": doc(Doc::Show),
        "providers": doc(Doc::Providers),
        "sources": doc(Doc::Sources),
        "effects": EFFECTS.clone(),
        "system": system_of(&node),
        "flash_warning": node.flash_warning.view(),
    }))
}

// ---------------------------------------------------------------- later subsystems

/// An endpoint whose subsystem arrives with `runbook` (ADR-0035 D2).
#[must_use]
pub fn not_implemented(runbook: &'static str) -> Response {
    let body = json!({"error": {
        "code": "not_implemented",
        "message": format!("this arrives with {runbook}"),
        "details": {"runbook": runbook},
    }});
    (StatusCode::NOT_IMPLEMENTED, Json(body)).into_response()
}

// ---------------------------------------------------------------- the system

pub(crate) fn loopback_only(peer: SocketAddr) -> Option<Response> {
    (!peer.ip().to_canonical().is_loopback()).then(|| {
        error(
            StatusCode::FORBIDDEN,
            "loopback_only",
            "only loopback clients are served",
        )
    })
}

pub async fn system_status(
    State(node): Shared,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(refused) = loopback_only(peer) {
        return refused;
    }
    // It reads `secrets.json`: off the async threads, which a slow disk would hold up
    match tokio::task::spawn_blocking(move || status::of_running(&node)).await {
        Ok(status) => Json(status).into_response(),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the status can't be read",
        ),
    }
}

/// `POST /system/reload`; its body is `{}` (openapi.yaml).
pub async fn system_reload(
    State(node): Shared,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: Body,
) -> Response {
    if let Some(refused) = loopback_only(peer) {
        return refused;
    }
    match read_json(body) {
        Ok(Value::Object(map)) if map.is_empty() => {}
        Ok(_) => {
            return error(
                StatusCode::BAD_REQUEST,
                "bad_body",
                "the body must be an empty JSON object",
            );
        }
        Err(refused) => return *refused,
    }
    let reloading = Arc::clone(&node);
    match tokio::task::spawn_blocking(move || reloading.reload()).await {
        Ok(Ok(result)) => Json(result).into_response(),
        Ok(Err(why)) => error(StatusCode::UNPROCESSABLE_ENTITY, "reload_failed", &why),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the reload failed",
        ),
    }
}

pub async fn system_logs(
    State(node): Shared,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    let lines = query.iter().rev().find(|(name, _)| name == "lines");
    let lines = match lines.map(|(_, value)| value) {
        None => LOG_LINES.0,
        Some(text) => match text.parse::<u64>() {
            Ok(n) if (1..=LOG_LINES.1).contains(&n) => n,
            _ => {
                return error(
                    StatusCode::BAD_REQUEST,
                    "bad_query",
                    "lines must be a whole number from 1 to 10000",
                );
            }
        },
    };
    let path = node.place.folders.log_file();
    let count = usize::try_from(lines).unwrap_or(usize::MAX);
    match tokio::task::spawn_blocking(move || crate::logs::tail(&path, count)).await {
        Ok(lines) => Json(json!({"lines": lines})).into_response(),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the log can't be read",
        ),
    }
}

// ---------------------------------------------------------------- documents

/// Whether the request has no body, where one may be left out. Only spaces are a body, and one
/// that isn't JSON.
pub(crate) fn no_body(body: &Body) -> bool {
    matches!(body, Ok(bytes) if bytes.is_empty())
}

/// A body as JSON, or the answer refusing it.
pub(crate) fn read_json(body: Body) -> Result<Value, Refusal> {
    let bytes = body.map_err(|rejection| {
        Box::new(if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "body_too_large",
                "the body is larger than the limit",
            )
        } else {
            error(
                StatusCode::BAD_REQUEST,
                "bad_body",
                "the body can't be read",
            )
        })
    })?;
    serde_json::from_slice(&bytes).map_err(|_| {
        Box::new(error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't JSON",
        ))
    })
}

/// Why a document write was refused.
pub(crate) enum Refused {
    Store(StoreError),
    /// `If-Match` named another revision than the document's.
    Stale(u64),
    /// Turning a zone's flash limiter off without naming the current revision, which is this.
    LimiterOff(u64),
    NotFound,
    /// The list holds as many items as its schema allows.
    Full,
    /// Nothing to write: the request is answered with this `200` body.
    Answered(Value),
    /// `404 not_found` for a scene or a zone an apply names (`details.what`).
    Absent(&'static str),
    /// `409 no_base`: nothing to merge against.
    NoBase,
    /// `409 no_surface`: no role of the scene could be bound in the zone.
    NoSurface {
        zone: String,
        skipped: Vec<String>,
    },
    /// `400 bad_body`, with the reason.
    BadBody(String),
    /// An answer already made, such as an unreadable body's.
    Raw(Refusal),
}

impl From<StoreError> for Refused {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl Refused {
    pub(crate) fn response(self) -> Response {
        match self {
            Self::Store(StoreError::Structural { why, .. }) => {
                error(StatusCode::UNPROCESSABLE_ENTITY, "structural_error", &why)
            }
            Self::Store(StoreError::Io { error: why, .. }) => error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                &why.to_string(),
            ),
            Self::Stale(revision) => {
                revision_mismatch(revision, "the document changed since that revision")
            }
            Self::LimiterOff(revision) => revision_mismatch(
                revision,
                "turning a flash limiter off needs If-Match with the zones' current revision",
            ),
            Self::NotFound => error(StatusCode::NOT_FOUND, "not_found", "no such item"),
            Self::Answered(body) => Json(body).into_response(),
            Self::Full => error(
                StatusCode::CONFLICT,
                "list_full",
                "the list holds as many items as it may",
            ),
            Self::Absent(what) => {
                let body = json!({"error": {
                    "code": "not_found",
                    "message": format!("no such {what}"),
                    "details": {"what": what},
                }});
                (StatusCode::NOT_FOUND, Json(body)).into_response()
            }
            Self::NoBase => error(
                StatusCode::CONFLICT,
                "no_base",
                "the zone's scene has no applied copy of this item to merge against",
            ),
            Self::NoSurface { zone, skipped } => {
                let body = json!({"error": {
                    "code": "no_surface",
                    "message": "no role of the scene could be bound to a surface of the zone",
                    "details": {"zone": zone, "skipped": skipped},
                }});
                (StatusCode::CONFLICT, Json(body)).into_response()
            }
            Self::BadBody(reason) => error(StatusCode::BAD_REQUEST, "bad_body", &reason),
            Self::Raw(response) => *response,
        }
    }
}

/// `412`, with the document's revision.
fn revision_mismatch(revision: u64, message: &str) -> Response {
    let body = json!({"error": {
        "code": "revision_mismatch",
        "message": message,
        "details": {"revision": revision},
    }});
    (StatusCode::PRECONDITION_FAILED, Json(body)).into_response()
}

/// The longest `If-Match` the API reads (`IfMatch` in specs/openapi.yaml).
const IF_MATCH_MAX: usize = 32;

/// What `If-Match` asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IfMatch {
    /// No `If-Match`: the last writer wins.
    Absent,
    /// The revision the writer last saw, as `12` or `"12"`.
    Revision(u64),
    /// Anything else, which matches no revision.
    Unreadable,
}

pub(crate) fn if_match(headers: &HeaderMap) -> IfMatch {
    let Some(value) = headers.get(header::IF_MATCH) else {
        return IfMatch::Absent;
    };
    let text = value.to_str().unwrap_or_default().trim();
    // The parameter's schema allows 32 characters (specs/openapi.yaml): more matches no revision
    if text.len() > IF_MATCH_MAX {
        return IfMatch::Unreadable;
    }
    let text = text.strip_prefix("W/").unwrap_or(text).trim_matches('"');
    text.parse().map_or(IfMatch::Unreadable, IfMatch::Revision)
}

/// Refuses a write when `If-Match` names another revision than `current`'s.
pub(crate) fn check_revision(headers: &HeaderMap, current: &Value) -> Result<(), Refused> {
    let revision = current["revision"].as_u64().unwrap_or(0);
    match if_match(headers) {
        IfMatch::Absent => Ok(()),
        IfMatch::Revision(seen) if seen == revision => Ok(()),
        _ => Err(Refused::Stale(revision)),
    }
}

/// The sources a surface may name (its schema's `maxItems`).
const MAX_SURFACE_SOURCES: usize = 32;

/// Fills in a new item's defaults, given the body as sent, the item and the
/// sources a new surface names.
type Fill = fn(&Value, &mut Value, &[String], defaults::NewId);

/// The items of a list document.
#[derive(Clone, Copy)]
pub(crate) struct Items {
    pub(crate) doc: Doc,
    /// The list's key in the document.
    pub(crate) key: &'static str,
    /// The schema definition of one item.
    pub(crate) definition: &'static str,
    /// Fills in what a new item gets by default, given the body as sent and
    /// the sources a new surface names.
    defaults: Option<Fill>,
}

pub(crate) const ZONES: Items = Items {
    doc: Doc::Zones,
    key: "zones",
    definition: "Zone",
    defaults: Some(defaults::apply),
};
pub(crate) const CLIENTS: Items = Items {
    doc: Doc::Clients,
    key: "clients",
    definition: "Client",
    defaults: None,
};
pub(crate) const INGEST_TOKENS: Items = Items {
    doc: Doc::Clients,
    key: "ingest_tokens",
    definition: "IngestToken",
    defaults: None,
};
pub(crate) const PROVIDERS: Items = Items {
    doc: Doc::Providers,
    key: "providers",
    definition: "ProviderInstance",
    defaults: None,
};
pub(crate) const SOURCES: Items = Items {
    doc: Doc::Sources,
    key: "sources",
    definition: "Source",
    defaults: None,
};

/// How many items the list may hold (its schema's `maxItems`).
pub(crate) fn room(items: Items) -> usize {
    folo_protocol::clamp::definition(items.doc.definition())
        .and_then(|schema| schema["properties"][items.key]["maxItems"].as_u64())
        .and_then(|max| usize::try_from(max).ok())
        .unwrap_or(usize::MAX)
}

pub(crate) fn list(document: &Value, items: Items) -> &[Value] {
    document[items.key].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn find<'a>(document: &'a Value, items: Items, id: &str) -> Option<&'a Value> {
    list(document, items).iter().find(|item| item["id"] == id)
}

/// The document with `list` as its items.
pub(crate) fn with_list(document: &Value, items: Items, list: Vec<Value>) -> Value {
    let mut out = document.clone();
    out[items.key] = Value::Array(list);
    out
}

/// After a write: the engine gets its new configuration when the document
/// is one it's built from.
pub(crate) fn written(node: &Node, doc: Doc) {
    match doc {
        Doc::Zones => node.check_zones(),
        Doc::Sources => node.check_surfaces(),
        _ => {}
    }
    if matches!(doc, Doc::Zones | Doc::Show | Doc::Sources) {
        node.refresh_engine();
    }
}

fn get_document(node: &Node, doc: Doc) -> Json<Value> {
    Json((*node.store.get(doc)).clone())
}

fn get_item(node: &Node, items: Items, id: &str) -> Response {
    let document = node.store.get(items.doc);
    match find(&document, items, id) {
        Some(item) => Json(item.clone()).into_response(),
        None => Refused::NotFound.response(),
    }
}

/// The sources a new zone's surfaces name: this machine's own, or in a build
/// that has none the paired ones, in their order (ADR-0055 D12).
fn new_zone_sources(node: &Node) -> Vec<String> {
    if HAS_LOCAL_SOURCE {
        return vec![LOCAL_SOURCE.to_owned()];
    }
    let paired = |s: &&Value| s["public_key"].as_str().is_some_and(|key| !key.is_empty());
    let document = node.store.get(Doc::Sources);
    let ids = list(&document, SOURCES).iter().filter(paired);
    ids.filter_map(|s| s["id"].as_str().map(str::to_owned))
        .take(MAX_SURFACE_SOURCES)
        .collect()
}

/// `POST`: adds an item; an id that is missing, empty or taken gets a new one.
fn create_item(node: &Node, items: Items, body: Body, defaults: fn(&mut Value)) -> Response {
    let mut body = match read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    defaults(&mut body);
    let mut id = String::new();
    // Before the update, which holds the documents' lock
    let sources = new_zone_sources(node);
    let stored = node.store.update(items.doc, |document| {
        let mut item = clamp(items.definition, &body, &mut folo_store::new_id).map_err(|e| {
            StoreError::Structural {
                file: items.doc.file().into(),
                why: e.to_string(),
            }
        })?;
        if items.doc == Doc::Zones
            && let Some(name) = hue_sync::newly_taken(document, &item)
        {
            return Err(Refused::Raw(Box::new(area_taken(&name))));
        }
        if let Some(fill) = items.defaults {
            fill(&body, &mut item, &sources, &mut folo_store::new_id);
        }
        // Chosen for all zones (ADR-0049 D9); asked under the store's lock, so that a zone made
        // while the warning is answered is limited here or by the answer
        if items.doc == Doc::Zones && node.flash_warning.limits_new_zones() {
            item["flash_limiter"] = json!({"enabled": true});
        }
        let taken = |id: &Value| list(document, items).iter().any(|i| &i["id"] == id);
        while taken(&item["id"]) {
            item["id"] = Value::String(folo_store::new_id());
        }
        item["id"].as_str().unwrap_or_default().clone_into(&mut id);
        let mut all = list(document, items).to_vec();
        if all.len() >= room(items) {
            return Err(Refused::Full);
        }
        all.push(item);
        Ok::<_, Refused>(with_list(document, items, all))
    });
    match stored {
        Ok(document) => {
            written(node, items.doc);
            let item = find(&document, items, &id).cloned().unwrap_or(Value::Null);
            (StatusCode::CREATED, Json(item)).into_response()
        }
        Err(refused) => refused.response(),
    }
}

/// What a zone's `control` writers can't change: the devices it drives, and
/// the limiter that protects people (docs/specs/client-api.md#scopes).
const ADMIN_FIELDS: [&str; 3] = ["targets", "hue_sync", "flash_limiter"];
/// And what the node sends to the Hue bridge by itself while the zone is synced to it: its
/// area's name and type, and the lights' positions, which the bounds scale.
const SYNCED_FIELDS: [&str; 3] = ["name", "type", "bounds"];

/// The field that takes an `admin` to put `body` in the place of the zone `stored`, if one does
/// (ADR-0059).
fn admins_only(stored: &Value, body: &Value) -> Option<&'static str> {
    let synced = SYNCED_FIELDS
        .iter()
        .filter(|_| hue_sync::writes_to_bridge(stored));
    let mut fields = ADMIN_FIELDS.iter().chain(synced);
    fields.find(|f| stored[**f] != body[**f]).copied()
}

/// Keeps `zone`, a clamped `sent` that replaces `stored`, from turning the flash limiter off by an
/// oversight (ADR-0049 D21, D22): a body that doesn't say keeps the zone's own, and one that turns
/// it off needs `If-Match`. [`check_revision`] has refused an outdated one before.
fn keep_limiter(
    headers: &HeaderMap,
    document: &Value,
    stored: &Value,
    sent: &Value,
    zone: &mut Value,
) -> Result<(), Refused> {
    if !sent["flash_limiter"]["enabled"].is_boolean() {
        zone["flash_limiter"] = stored["flash_limiter"].clone();
    }
    let on = |zone: &Value| zone["flash_limiter"]["enabled"] == true;
    if on(stored) && !on(zone) && if_match(headers) == IfMatch::Absent {
        return Err(Refused::LimiterOff(
            document["revision"].as_u64().unwrap_or(0),
        ));
    }
    Ok(())
}

/// `PUT`: replaces the item with that id, which keeps the id in the path.
/// `add` adds it when there is none. Without `admin`, a change that [`admins_only`] names is
/// refused.
fn put_item(
    node: &Node,
    items: Items,
    id: &str,
    headers: &HeaderMap,
    body: Body,
    add: bool,
    admin: bool,
) -> Response {
    let sent = match read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let stored = node.store.update(items.doc, |document| {
        check_revision(headers, document)?;
        // Clamped as an item first, so a body that isn't one is refused
        // rather than dropped from the list with the item it replaces
        let mut body = clamp(items.definition, &sent, &mut folo_store::new_id).map_err(|e| {
            StoreError::Structural {
                file: items.doc.file().into(),
                why: e.to_string(),
            }
        })?;
        body["id"] = Value::String(id.to_owned());
        if items.doc == Doc::Sources {
            // The key pinned by pairing isn't the client's to change (ADR-0040 D2)
            let pinned = find(document, items, id).map(|source| source["public_key"].clone());
            body["public_key"] = pinned.unwrap_or_else(|| Value::String(String::new()));
        }
        if items.doc == Doc::Zones
            && let Some(name) = hue_sync::newly_taken(document, &body)
        {
            return Err(Refused::Raw(Box::new(area_taken(&name))));
        }
        let mut all = list(document, items).to_vec();
        let place = all.iter().position(|item| item["id"] == id);
        let mut limiter = Ok(());
        if let Some(at) = place.filter(|_| items.doc == Doc::Zones) {
            limiter = keep_limiter(headers, document, &all[at], &sent, &mut body);
        }
        let refused = place.filter(|_| !admin);
        if let Some(field) = refused.and_then(|at| admins_only(&all[at], &body)) {
            return Err(Refused::Raw(Box::new(error(
                StatusCode::FORBIDDEN,
                "insufficient_scope",
                &format!("changing the zone's {field} needs a key with the admin scope"),
            ))));
        }
        match place {
            Some(at) => {
                // After the scope: a control key can't do it with any revision
                limiter?;
                all[at] = body;
            }
            None if add && all.len() >= room(items) => return Err(Refused::Full),
            None if add => all.push(body),
            None => return Err(Refused::NotFound),
        }
        Ok(with_list(document, items, all))
    });
    match stored {
        Ok(document) => {
            written(node, items.doc);
            let item = find(&document, items, id).cloned().unwrap_or(Value::Null);
            Json(item).into_response()
        }
        Err(refused) => refused.response(),
    }
}

pub(crate) fn delete_item(node: &Node, items: Items, id: &str) -> Response {
    let stored = node.store.update(items.doc, |document| {
        let all = list(document, items);
        if !all.iter().any(|item| item["id"] == id) {
            return Err(Refused::NotFound);
        }
        let kept = all
            .iter()
            .filter(|item| item["id"] != id)
            .cloned()
            .collect();
        Ok(with_list(document, items, kept))
    });
    match stored {
        Ok(_) => {
            written(node, items.doc);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refused) => refused.response(),
    }
}

/// Takes a key or token out of `clients.json`, on disk too before the answer: a
/// crash right after must not bring it back (ADR-0050 D17). `ended` runs once
/// it is gone from the running node.
pub(crate) async fn revoke(
    node: Arc<Node>,
    items: Items,
    id: String,
    ended: impl FnOnce(&Node, &str) + Send + 'static,
) -> Response {
    let done = tokio::task::spawn_blocking(move || {
        let answer = delete_item(&node, items, &id);
        if answer.status() == StatusCode::NO_CONTENT {
            ended(&node, &id);
        }
        // Also when it is gone already: the disk may still have it, after a
        // revocation that couldn't be saved
        if let Err(why) = node.store.save(items.doc) {
            log::error!("{} can't be written yet: {why}", items.doc.file());
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "it is revoked, but this isn't saved yet: try again",
            );
        }
        answer
    });
    done.await.unwrap_or_else(|_| {
        let why = "it can't be revoked";
        error(StatusCode::INTERNAL_SERVER_ERROR, "internal", why)
    })
}

pub async fn zones(State(node): Shared) -> Json<Value> {
    get_document(&node, Doc::Zones)
}

pub async fn create_zone(State(node): Shared, body: Body) -> Response {
    let _turn = hue_sync::relinking(&node, None, &body).await;
    create_item(&node, ZONES, body, |_| {})
}

pub async fn zone(State(node): Shared, Path(id): Path<String>) -> Response {
    get_item(&node, ZONES, &id)
}

pub async fn put_zone(
    State(node): Shared,
    Path(id): Path<String>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let _turn = hue_sync::relinking(&node, Some(&id), &body).await;
    put_item(&node, ZONES, &id, &headers, body, false, caller.admin)
}

pub async fn delete_zone(State(node): Shared, Path(id): Path<String>) -> Response {
    delete_item(&node, ZONES, &id)
}

// ---------------------------------------------------------------- zone activation

/// A `ZoneActivation` answer (specs/schema/api.json).
fn activation_of(zone: &str, active: bool, conflicts: &[String]) -> Value {
    json!({"zone": zone, "active": active, "conflicts": conflicts})
}

/// `take_over` from the body of `POST /zones/{id}/activate`, which may be
/// empty (`ActivateRequest`: only `take_over`, a boolean).
fn take_over_of(body: Body) -> Result<bool, Refusal> {
    let empty = no_body(&body);
    if empty {
        return Ok(false);
    }
    let request = read_json(body)?;
    let take_over = request.as_object().and_then(|fields| {
        let known = fields.keys().all(|key| key == "take_over");
        let flag = fields.get("take_over").map_or(Some(false), Value::as_bool);
        known.then_some(flag).flatten()
    });
    take_over.ok_or_else(|| {
        Box::new(error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't an ActivateRequest",
        ))
    })
}

/// Decides and writes an activation change under the store's lock: `change`
/// returns the new zones, or `Refused::Answered` with the answer when
/// nothing is to be written (no revision moves then). The answer after a
/// write is the zone's effective state, with the conflicts that remain.
/// A change is a write of `active` to `zones.json`, which gives it the next
/// revision and sends `config_changed` (docs/specs/client-api.md#zone-activation).
fn write_activation(
    node: &Node,
    id: &str,
    change: impl FnOnce(&Value) -> Result<Value, Refused>,
) -> Response {
    match node.store.update(Doc::Zones, change) {
        Ok(document) => {
            written(node, Doc::Zones);
            let active = zones::check(&document).is_active(id);
            let conflicts = if active {
                Vec::new()
            } else {
                zones::conflicts(&document, id)
            };
            Json(activation_of(id, active, &conflicts)).into_response()
        }
        Err(refused) => refused.response(),
    }
}

pub async fn activate_zone(State(node): Shared, Path(id): Path<String>, body: Body) -> Response {
    let take_over = match take_over_of(body) {
        Ok(flag) => flag,
        Err(refused) => return *refused,
    };
    write_activation(&node, &id, |document| {
        if find(document, ZONES, &id).is_none() {
            return Err(Refused::NotFound);
        }
        if zones::check(document).is_active(&id) {
            return Err(Refused::Answered(activation_of(&id, true, &[])));
        }
        let conflicts = zones::conflicts(document, &id);
        if !conflicts.is_empty() && !take_over {
            return Err(Refused::Answered(activation_of(&id, false, &conflicts)));
        }
        Ok(if take_over {
            zones::take_over(document, &id)
        } else {
            zones::set_active(document, &id, true)
        })
    })
}

pub async fn deactivate_zone(State(node): Shared, Path(id): Path<String>) -> Response {
    write_activation(&node, &id, |document| {
        let Some(zone) = find(document, ZONES, &id) else {
            return Err(Refused::NotFound);
        };
        if zone["active"] == false {
            return Err(Refused::Answered(activation_of(&id, false, &[])));
        }
        Ok(zones::set_active(document, &id, false))
    })
}

// ---------------------------------------------------------------- test patterns

/// A `TestRequest` (specs/schema/api.json): the pattern, the target (empty for all) and the
/// seconds (1–60). An empty body takes the defaults.
fn test_request_of(body: Body) -> Result<(Pattern, String, f64), Refusal> {
    let refused = || {
        Box::new(error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't a TestRequest",
        ))
    };
    let empty = no_body(&body);
    let request = if empty { json!({}) } else { read_json(body)? };
    let fields = request.as_object().ok_or_else(refused)?;
    let known = ["pattern", "target", "seconds"];
    if !fields.keys().all(|key| known.contains(&key.as_str())) {
        return Err(refused());
    }
    let pattern = match fields.get("pattern") {
        None => Pattern::Identify,
        Some(name) => name
            .as_str()
            .and_then(Pattern::from_name)
            .ok_or_else(refused)?,
    };
    let target = match fields.get("target") {
        None => String::new(),
        Some(target) => target
            .as_str()
            .filter(|t| t.chars().count() <= 64)
            .ok_or_else(refused)?
            .to_owned(),
    };
    let seconds = match fields.get("seconds") {
        None => 5.0,
        Some(seconds) => seconds
            .as_f64()
            .filter(|s| (1.0..=60.0).contains(s))
            .ok_or_else(refused)?,
    };
    Ok((pattern, target, seconds))
}

/// Starts a test pattern and answers `202`, or why not
/// (docs/specs/client-api.md#test-patterns).
fn start_test(node: &Node, zone: &str, pattern: Pattern, target: &str, seconds: f64) -> Response {
    match node.output.test(node, zone, target, pattern, seconds) {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(TestRefused::Held) => flash_warning::output_held(),
        Err(TestRefused::UnknownZone) => error(StatusCode::NOT_FOUND, "not_found", "no such zone"),
        Err(TestRefused::UnknownTarget(target)) => error(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("the zone has no target {target}"),
        ),
        Err(TestRefused::Busy(targets)) => {
            let body = json!({"error": {
                "code": "target_busy",
                "message": "another active zone drives the target",
                "details": {"targets": targets},
            }});
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
    }
}

/// `POST /zones/{id}/identify`: always the `identify` pattern.
pub async fn identify_zone(State(node): Shared, Path(id): Path<String>, body: Body) -> Response {
    match test_request_of(body) {
        Ok((_, target, seconds)) => start_test(&node, &id, Pattern::Identify, &target, seconds),
        Err(refused) => *refused,
    }
}

/// `POST /zones/{id}/test`.
pub async fn test_zone(State(node): Shared, Path(id): Path<String>, body: Body) -> Response {
    match test_request_of(body) {
        Ok((pattern, target, seconds)) => start_test(&node, &id, pattern, &target, seconds),
        Err(refused) => *refused,
    }
}

pub async fn show(State(node): Shared) -> Json<Value> {
    get_document(&node, Doc::Show)
}

pub async fn put_show(State(node): Shared, headers: HeaderMap, body: Body) -> Response {
    let body = match read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    crate::apply_api::blocking(node, move |node| {
        let _writing = crate::apply_api::show_writes();
        let zones = node.store.get(Doc::Zones);
        let document = node.store.update(Doc::Show, |document| {
            check_revision(&headers, document)?;
            let mut body = body;
            crate::apply_api::drop_stale_bindings(&mut body, &zones);
            Ok::<_, Refused>(body)
        })?;
        written(node, Doc::Show);
        crate::apply_api::prune_bases(node);
        Ok(Json((*document).clone()).into_response())
    })
    .await
}

pub async fn providers(State(node): Shared) -> Json<Value> {
    get_document(&node, Doc::Providers)
}

/// A new instance whose body names no `rate_hz` gets its kind's default, when the kind's run
/// book sets one (WLED's 60 Hz); the contract's 40 is for the rest.
fn kind_rate(body: &mut Value) {
    let Some(kind) = body["kind"].as_str() else {
        return;
    };
    if let Some(rate) = providers::default_rate_hz(kind)
        && body.get("rate_hz").is_none()
    {
        body["rate_hz"] = json!(rate);
    }
}

pub async fn create_provider(State(node): Shared, body: Body) -> Response {
    create_item(&node, PROVIDERS, body, kind_rate)
}

pub async fn provider(State(node): Shared, Path(id): Path<String>) -> Response {
    get_item(&node, PROVIDERS, &id)
}

pub async fn put_provider(
    State(node): Shared,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let _saving = node.pairings.saving();
    let held = node.secrets.credentials(&id);
    let other_bridge = held.is_some() && names_another_bridge(&node, &id, &body);
    if other_bridge {
        // Before the write, which makes the provider again: the keys are the old bridge's
        node.secrets.forget_provider(&id);
        if node.secrets.credentials(&id).is_some() {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "the old bridge's keys can't be removed, so nothing was changed",
            );
        }
    }
    let answer = put_item(&node, PROVIDERS, &id, &headers, body, false, true);
    if let Some(held) = held.filter(|_| other_bridge && !answer.status().is_success()) {
        node.secrets.keep_provider(&id, &held);
    }
    answer
}

/// Whether a write of the Hue instance `id` gives it another bridge than it has.
fn names_another_bridge(node: &Node, id: &str, body: &Body) -> bool {
    let Some(new) = body
        .as_ref()
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
    else {
        return false;
    };
    let document = node.store.get(Doc::Providers);
    let bridge = |instance: &Value| {
        let id = instance["settings"]["bridge_id"].as_str();
        id.unwrap_or_default().to_ascii_lowercase()
    };
    find(&document, PROVIDERS, id).is_some_and(|old| {
        old["kind"] == "hue" && !bridge(old).is_empty() && bridge(old) != bridge(&new)
    })
}

pub async fn delete_provider(State(node): Shared, Path(id): Path<String>) -> Response {
    let _saving = node.pairings.saving();
    let answer = delete_item(&node, PROVIDERS, &id);
    if answer.status() == StatusCode::NO_CONTENT {
        // A later instance with the same id must not inherit the credentials
        node.secrets.forget_provider(&id);
        node.pairings.end(&id);
    }
    answer
}

/// `POST /providers/discover`: every registered kind among the request's `kinds` (all of them
/// by default); empty until a provider arrives. It changes no configuration.
pub async fn discover_providers(State(node): Shared, body: Body) -> Response {
    let empty = no_body(&body);
    let request = if empty {
        Ok(DiscoverRequest::default())
    } else {
        match read_json(body) {
            // serde would read a struct from an array too
            Ok(value) if value.is_object() => {
                serde_json::from_value::<DiscoverRequest>(value).map_err(|_| ())
            }
            Ok(_) => Err(()),
            Err(refused) => return *refused,
        }
    };
    let Ok(request) = request else {
        return error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't a DiscoverRequest",
        );
    };
    // The two enums list the same names
    let kinds: Vec<ProviderInstanceKind> = request
        .kinds
        .iter()
        .filter_map(|kind| serde_json::to_value(kind).ok())
        .filter_map(|kind| serde_json::from_value(kind).ok())
        .collect();
    let found = node.output.registry().discover(&kinds).await;
    Json(json!(found)).into_response()
}

/// Whether `link` can be the `hue_sync` of a linked zone, as it is.
fn is_link(link: &Value) -> bool {
    let mode = link["mode"].as_str().unwrap_or_default();
    ["import", "export", "two_way"].contains(&mode)
        && link.as_object().is_some_and(|fields| {
            fields.iter().all(|(key, value)| match key.as_str() {
                "mode" => true,
                "configuration_id" => value.as_str().is_some_and(|id| id.len() <= 64),
                _ => false,
            })
        })
}

/// The zone and what is asked of its sync, from the body of a `zone_sync` by `zone_id`; or why
/// the body isn't one.
fn asked_of(body: &Value) -> Result<(&str, hue_sync::Asked), &'static str> {
    let known = ["zone_id", "resolutions", "dry_run", "if_seen", "link"];
    let alone = body
        .as_object()
        .is_some_and(|b| b.keys().all(|k| known.contains(&k.as_str())));
    let (Some(zone), true) = (body["zone_id"].as_str(), alone) else {
        return Err("with zone_id, the body takes only resolutions, dry_run, if_seen and link");
    };
    let dry_run = match body.get("dry_run") {
        None => false,
        Some(Value::Bool(dry_run)) => *dry_run,
        Some(_) => return Err("dry_run is true or false"),
    };
    let if_seen = match body.get("if_seen") {
        None => None,
        Some(Value::String(seen)) => Some(seen.clone()),
        Some(_) => return Err("if_seen is text"),
    };
    let link = body.get("link");
    if !link.is_none_or(is_link) {
        return Err("link is a mode other than off and, at most, a configuration_id");
    }
    let asked = hue_sync::Asked {
        resolutions: body["resolutions"].clone(),
        dry_run,
        if_seen,
        link: link.cloned(),
    };
    Ok((zone, asked))
}

/// `409 area_taken`: the linked zone `name` has the Hue area.
fn area_taken(name: &str) -> Response {
    error(
        StatusCode::CONFLICT,
        "area_taken",
        &format!("the zone {name} is linked to this Hue area: switch its Hue sync off first"),
    )
}

/// The answer to a sync that didn't run, unless it is the provider's to give.
fn sync_failure(why: SyncError) -> Result<AdminError, Refusal> {
    match why {
        SyncError::Admin(failure) => Ok(failure),
        SyncError::Taken(name) => Err(Box::new(area_taken(&name))),
        SyncError::Unkept(why) => Err(Box::new(error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &why,
        ))),
        SyncError::NoZone => Err(Box::new(error(
            StatusCode::NOT_FOUND,
            "not_found",
            "no such zone",
        ))),
    }
}

/// `GET` and `POST /providers/{id}/admin/{action}` through the instance's provider
/// (docs/architecture/providers.md#describe-discover-and-administration).
async fn admin(node: &Node, id: &str, action: &str, method: AdminMethod, body: Value) -> Response {
    let kind = find(&node.store.get(Doc::Providers), PROVIDERS, id).map(|p| p["kind"].clone());
    let Some(kind) = kind else {
        return error(StatusCode::NOT_FOUND, "not_found", "no such provider");
    };
    // The light itself blinks (ADR-0049 D3)
    if action == "light_identify" && method == AdminMethod::Change && node.flash_warning.held() {
        return flash_warning::output_held();
    }
    let provider = match node.output.provider(node, id) {
        Ok(provider) => provider,
        Err(ProviderAbsent::NotImplemented) => {
            let kind: Option<ProviderInstanceKind> = serde_json::from_value(kind).ok();
            let book = kind.map_or("RB-10", runbook);
            return admin_error(&AdminError::NotImplemented { runbook: book });
        }
        // In the source role the controller's configuration is dormant: nothing runs
        Err(ProviderAbsent::Off | ProviderAbsent::Unknown) if node.role != "controller" => {
            return error(
                StatusCode::CONFLICT,
                "provider_disabled",
                "the controller is dormant in the source role",
            );
        }
        Err(ProviderAbsent::Off) => {
            return error(
                StatusCode::CONFLICT,
                "provider_disabled",
                "the provider is disabled",
            );
        }
        Err(ProviderAbsent::Failed(message)) => {
            return error(StatusCode::BAD_GATEWAY, "provider_error", &message);
        }
        Err(ProviderAbsent::Unknown) => {
            return error(StatusCode::NOT_FOUND, "not_found", "no such provider");
        }
    };
    // `zone_sync` of a stored zone, by `zone_id`: the node fills in the request and keeps the answer
    let result = match body.get("zone_id") {
        Some(_) if action == "zone_sync" && method == AdminMethod::Change => {
            let (zone, asked) = match asked_of(&body) {
                Ok(asked) => asked,
                Err(why) => return error(StatusCode::BAD_REQUEST, "bad_body", why),
            };
            hue_sync::sync_zone(node, &*provider, id, zone, asked).await
        }
        None if action == "zone_sync" && method == AdminMethod::Change => {
            hue_sync::sync_as_asked(node, &*provider, body).await
        }
        _ => provider
            .admin(action, method, body)
            .await
            .map_err(SyncError::Admin),
    };
    let result = match result.map_err(sync_failure) {
        Ok(answer) => Ok(answer),
        Err(Ok(failure)) => Err(failure),
        Err(Err(answer)) => return *answer,
    };
    match result {
        Ok(answer) => {
            // A login that worked is kept: the next start reads it from secrets.json
            if method == AdminMethod::Change
                && let Some(held) = provider.secrets()
            {
                node.secrets.keep_provider(id, &held);
            }
            Json(answer).into_response()
        }
        Err(failure) => admin_error(&failure),
    }
}

fn admin_error(failure: &AdminError) -> Response {
    let status = StatusCode::from_u16(failure.status()).unwrap_or(StatusCode::BAD_GATEWAY);
    let (message, details) = match failure {
        AdminError::NotImplemented { runbook } => (
            format!("this arrives with {runbook}"),
            json!({"runbook": runbook}),
        ),
        AdminError::UnknownAction(action) => (format!("no action {action}"), json!({})),
        AdminError::BadRequest(why) | AdminError::Changed(why) => (why.clone(), json!({})),
        AdminError::Provider(why) => (why.to_string(), json!({})),
    };
    let body = json!({"error": {"code": failure.code(), "message": message, "details": details}});
    (status, Json(body)).into_response()
}

pub async fn get_provider_admin(
    State(node): Shared,
    Path((id, action)): Path<(String, String)>,
) -> Response {
    admin(&node, &id, &action, AdminMethod::Read, Value::Null).await
}

pub async fn post_provider_admin(
    State(node): Shared,
    Path((id, action)): Path<(String, String)>,
    body: Body,
) -> Response {
    let empty = no_body(&body);
    let request = if empty {
        json!({})
    } else {
        match read_json(body) {
            Ok(value) if value.is_object() => value,
            Ok(_) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    "bad_body",
                    "the body isn't an object",
                );
            }
            Err(refused) => return *refused,
        }
    };
    admin(&node, &id, &action, AdminMethod::Change, request).await
}

// ---------------------------------------------------------------- sources

pub async fn sources(State(node): Shared) -> Json<Value> {
    get_document(&node, Doc::Sources)
}

/// The source `local` is the node's own engine while the node runs it,
/// even when `sources.json` doesn't list it (ADR-0035 D8).
fn local_runs(node: &Node, id: &str) -> bool {
    id == LOCAL_SOURCE && node.engine_runs()
}

pub async fn source(State(node): Shared, Path(id): Path<String>) -> Response {
    let document = node.store.get(Doc::Sources);
    if let Some(source) = find(&document, SOURCES, &id) {
        return Json(source.clone()).into_response();
    }
    if local_runs(&node, &id) {
        let local = json!({"id": LOCAL_SOURCE});
        let defaults = clamp("Source", &local, &mut String::new).unwrap_or(local);
        return Json(defaults).into_response();
    }
    Refused::NotFound.response()
}

pub async fn put_source(
    State(node): Shared,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let add = local_runs(&node, &id);
    put_item(&node, SOURCES, &id, &headers, body, add, true)
}

/// The link a request to the source `id` goes through.
fn reachable(node: &Node, id: &str) -> Result<SourceLink, Refusal> {
    if let Some(link) = node.source_link(id) {
        return Ok(link);
    }
    if find(&node.store.get(Doc::Sources), SOURCES, id).is_some() {
        return Err(Box::new(offline()));
    }
    Err(Box::new(error(
        StatusCode::NOT_FOUND,
        "not_found",
        "no such source",
    )))
}

fn offline() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "source_offline",
        "the source isn't linked",
    )
}

/// An answer to a failed request to a source (docs/specs/client-api.md#requests-to-sources).
fn request_failed(failure: &RequestError, not_available: StatusCode) -> Response {
    match failure {
        RequestError::Offline => offline(),
        RequestError::Timeout => error(
            StatusCode::GATEWAY_TIMEOUT,
            "source_timeout",
            "the source didn't answer",
        ),
        RequestError::Rpc(RpcError { code, message }) => match *code {
            NOT_AVAILABLE => error(not_available, "not_available", message),
            INVALID_PARAMS => error(StatusCode::BAD_REQUEST, "bad_body", message),
            _ => error(StatusCode::BAD_GATEWAY, "source_error", message),
        },
    }
}

pub async fn source_inputs(State(node): Shared, Path(id): Path<String>) -> Response {
    let link = match reachable(&node, &id) {
        Ok(link) => link,
        Err(refused) => return *refused,
    };
    match link.request("inputs.list", json!({})).await {
        // Another node has put its own screens in
        Ok(inputs) if id != LOCAL_SOURCE => Json(inputs).into_response(),
        Ok(inputs) => Json(with_screens(&node, inputs).await).into_response(),
        Err(failure) => request_failed(&failure, StatusCode::NOT_FOUND),
    }
}

/// The engine leaves `screens` empty: the capture agent's list goes in its
/// place (ADR-0037 D15), from the linked agent or `folo-capture screens
/// --json`. A list that can't be had leaves it empty.
pub async fn with_screens(node: &Node, mut inputs: Value) -> Value {
    match node.capture.screens().await {
        Ok(listed) => inputs["screens"] = listed["screens"].clone(),
        Err(why) => log::debug!("no screen list: {why:?}"),
    }
    inputs
}

/// The source's latest `media` notification, while it's linked.
fn media_of(link: &SourceLink) -> Option<Value> {
    if !link.linked() {
        return None;
    }
    link.received(|r| r.notifications.get("media").map(|m| m.value.clone()))
}

pub async fn source_media(State(node): Shared, Path(id): Path<String>) -> Response {
    let link = match reachable(&node, &id) {
        Ok(link) => link,
        Err(refused) => return *refused,
    };
    media_of(&link).map_or_else(offline, |media| Json(media).into_response())
}

pub async fn source_media_art(State(node): Shared, Path(id): Path<String>) -> Response {
    let link = match reachable(&node, &id) {
        Ok(link) => link,
        Err(refused) => return *refused,
    };
    let Some(media) = media_of(&link) else {
        return offline();
    };
    let art_id = media["art"].as_u64().unwrap_or(0);
    if art_id == 0 {
        return error(StatusCode::NOT_FOUND, "not_available", "no album art");
    }
    let art = match link.request("media.art", json!({"art_id": art_id})).await {
        Ok(art) => art,
        Err(failure) => return request_failed(&failure, StatusCode::NOT_FOUND),
    };
    let Ok(bytes) = STANDARD.decode(art["data"].as_str().unwrap_or_default()) else {
        return error(
            StatusCode::BAD_GATEWAY,
            "source_error",
            "the art isn't base64",
        );
    };
    // Served from the node's origin: only image types, and sandboxed, so art
    // a player labelled as a page can't run script there
    let content_type = art["content_type"].as_str().unwrap_or_default();
    if !ART_TYPES.contains(&content_type.to_ascii_lowercase().as_str()) {
        return error(
            StatusCode::BAD_GATEWAY,
            "source_error",
            "the art isn't an image",
        );
    }
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(content_type) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    response
}

pub async fn source_media_control(
    State(node): Shared,
    Path(id): Path<String>,
    body: Body,
) -> Response {
    let body = match read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let action = body.as_object().filter(|b| b.len() == 1).and_then(|b| {
        b.get("action")
            .and_then(Value::as_str)
            .filter(|a| ["play_pause", "next", "previous"].contains(a))
    });
    let Some(action) = action else {
        return error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body must be {\"action\": \"play_pause\" | \"next\" | \"previous\"}",
        );
    };
    let link = match reachable(&node, &id) {
        Ok(link) => link,
        Err(refused) => return *refused,
    };
    match link
        .request("media.control", json!({"action": action}))
        .await
    {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => request_failed(&failure, StatusCode::CONFLICT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_match_takes_plain_and_quoted_revisions() {
        let mut headers = HeaderMap::new();
        assert_eq!(if_match(&headers), IfMatch::Absent);
        for (text, revision) in [("12", 12), ("\"12\"", 12), ("W/\"7\"", 7)] {
            headers.insert(header::IF_MATCH, text.parse().unwrap());
            assert_eq!(if_match(&headers), IfMatch::Revision(revision), "{text}");
        }
        headers.insert(header::IF_MATCH, "*".parse().unwrap());
        assert_eq!(if_match(&headers), IfMatch::Unreadable);
        // Longer than the schema allows, though it would parse as a revision
        headers.insert(header::IF_MATCH, "0".repeat(33).parse().unwrap());
        assert_eq!(if_match(&headers), IfMatch::Unreadable);
        let current = json!({"revision": 3});
        assert!(matches!(
            check_revision(&headers, &current),
            Err(Refused::Stale(3))
        ));
        headers.insert(header::IF_MATCH, "3".parse().unwrap());
        assert!(check_revision(&headers, &current).is_ok());
    }

    #[test]
    fn lists_have_the_room_their_schemas_give() {
        for items in [ZONES, PROVIDERS, SOURCES] {
            assert_eq!(room(items), 64, "{}", items.key);
        }
    }

    #[test]
    fn the_client_api_version_is_the_contracts() {
        let openapi = include_str!("../../../specs/openapi.yaml");
        assert!(
            openapi.contains(&format!("\n  version: {CLIENT_API_VERSION}\n")),
            "openapi.yaml's info.version"
        );
    }
}
