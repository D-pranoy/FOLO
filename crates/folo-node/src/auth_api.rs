//! `/auth` (RB-15 steps 4 and 5, docs/specs/client-api.md#client-access):
//! browser sessions, and client keys approved by an admin. The key of an
//! approved request is made only while its client still waits for it.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use folo_protocol::generated::{ApproveRequest, ApproveRequestScope, AuthRequest, LoginRequest};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use zeroize::Zeroizing;

use crate::access::{self, AuditLine, SESSION_COOKIE, SESSION_UNUSED, unix_now};
use crate::api::{self, Refusal, Refused};
use crate::node::Node;
use crate::server::error;
use crate::source_links;

/// How long a request waits for an admin.
const TTL: Duration = Duration::from_secs(180);
/// Requests waiting at once, and those from one address (ADR-0044 D6).
const MAX_WAITING: usize = 16;
const MAX_PER_ADDRESS: usize = 2;
/// And those from one IPv6 /64, where a machine can take any address.
const MAX_PER_NETWORK: usize = 8;

fn bad_body(what: &str) -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "bad_body",
        &format!("the body isn't {what}"),
    )
}

// ---------------------------------------------------------------- sessions

/// The session cookie's header, holding `id` for `seconds`.
fn cookie(id: &str, seconds: u64) -> HeaderValue {
    let text =
        format!("{SESSION_COOKIE}={id}; Path=/; HttpOnly; SameSite=Strict; Max-Age={seconds}");
    let mut value = HeaderValue::from_str(&text).expect("a session id is base64url");
    value.set_sensitive(true);
    value
}

pub async fn login(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: api::Body,
) -> Response {
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let Ok(request) = serde_json::from_value::<LoginRequest>(body) else {
        return bad_body("a LoginRequest");
    };
    let key = Zeroizing::new(request.key.to_string());
    let (name, response) = match node.access.check(&node, peer.ip(), &key) {
        Ok(caller) => {
            let name = caller.name().to_owned();
            let response = match node.access.open_session(&caller) {
                Ok(id) => {
                    let cookie = cookie(&id, SESSION_UNUSED.as_secs());
                    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
                }
                Err(_) => access::no_random(),
            };
            (name, response)
        }
        Err(denied) => ("nobody".to_owned(), denied.response()),
    };
    AuditLine::new(&node, &name, &Method::POST, "/api/v1/auth/login").answered(response.status());
    response
}

pub async fn logout(State(node): State<Arc<Node>>, headers: HeaderMap) -> Response {
    node.access.close_session(&headers);
    (
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie("", 0))],
    )
        .into_response()
}

// ---------------------------------------------------------------- approval requests

/// An admin's decision, and where its result goes.
struct Decision {
    /// The new key's scope, or `None` for a rejection.
    scope: Option<&'static str>,
    result: oneshot::Sender<Result<(), Refused>>,
}

struct Waiting {
    number: u64,
    id: String,
    name: String,
    ip: IpAddr,
    /// Unix seconds.
    expires: u64,
    decide: mpsc::Sender<Decision>,
}

#[derive(Default)]
struct List {
    next: u64,
    waiting: Vec<Waiting>,
}

/// The requests waiting for an admin.
pub struct Requests {
    list: Mutex<List>,
    stopping: watch::Sender<bool>,
}

impl Default for Requests {
    fn default() -> Self {
        Self {
            list: Mutex::default(),
            stopping: watch::Sender::new(false),
        }
    }
}

/// An IPv6 address's /64.
fn network(ip: IpAddr) -> Option<[u16; 4]> {
    match ip {
        IpAddr::V4(_) => None,
        IpAddr::V6(ip) => {
            let [a, b, c, d, ..] = ip.segments();
            Some([a, b, c, d])
        }
    }
}

/// A request's place in the list, given up when its client hangs up.
struct Place<'a>(&'a Requests, u64);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.lock().waiting.retain(|w| w.number != self.1);
    }
}

impl Requests {
    fn lock(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends every request, when the node stops.
    pub fn stop(&self) {
        self.stopping.send_replace(true);
    }

    fn join(
        &self,
        ip: IpAddr,
        name: &str,
        id: &str,
        ttl: Duration,
    ) -> Result<(Place<'_>, mpsc::Receiver<Decision>), Refusal> {
        let mut list = self.lock();
        if list.waiting.iter().any(|w| w.id == id) {
            return Err(Box::new(error(
                StatusCode::CONFLICT,
                "request_pending",
                "a request with this id is waiting already",
            )));
        }
        let count = |same: &dyn Fn(IpAddr) -> bool| {
            let all = list.waiting.iter();
            all.filter(|w| same(w.ip)).count()
        };
        let network = network(ip);
        if list.waiting.len() >= MAX_WAITING
            || count(&|other| other == ip) >= MAX_PER_ADDRESS
            || (network.is_some()
                && count(&|other| self::network(other) == network) >= MAX_PER_NETWORK)
        {
            return Err(Box::new(error(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_requests",
                "too many requests are waiting for an admin",
            )));
        }
        let (decide, decisions) = mpsc::channel(1);
        list.next += 1;
        let number = list.next;
        list.waiting.push(Waiting {
            number,
            id: id.to_owned(),
            name: name.to_owned(),
            ip,
            expires: unix_now() + ttl.as_secs(),
            decide,
        });
        Ok((Place(self, number), decisions))
    }
}

/// Waits up to `ttl` for an admin's decision on a request from `ip`.
pub(crate) async fn wait(node: &Node, ip: IpAddr, name: &str, id: &str, ttl: Duration) -> Response {
    let until = Instant::now() + ttl;
    let mut stopping = node.requests.stopping.subscribe();
    let (_place, mut decisions) = match node.requests.join(ip, name, id, ttl) {
        Ok(joined) => joined,
        Err(refused) => return *refused,
    };
    log::info!("a client at {ip} asks for a key, as request {id}");
    loop {
        let decision = tokio::select! {
            decision = decisions.recv() => decision,
            () = tokio::time::sleep_until(until) => None,
            _ = stopping.wait_for(|stop| *stop) => None,
        };
        let Some(Decision { scope, result }) = decision else {
            return Json(json!({"state": "expired"})).into_response();
        };
        let Some(scope) = scope else {
            let _ = result.send(Ok(()));
            return Json(json!({"state": "rejected"})).into_response();
        };
        match access::issue(node, name, scope) {
            Ok((_, key)) => {
                let _ = result.send(Ok(()));
                return Json(json!({"state": "approved", "key": key.as_str()})).into_response();
            }
            // No room, say: the admin hears why, and may try again
            Err(refused) => {
                let _ = result.send(Err(refused));
            }
        }
    }
}

pub async fn request(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: api::Body,
) -> Response {
    if node.role != "controller" {
        return source_links::not_a_controller(StatusCode::CONFLICT);
    }
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let Ok(request) = serde_json::from_value::<AuthRequest>(body) else {
        return bad_body("an AuthRequest");
    };
    let ip = peer.ip().to_canonical();
    wait(&node, ip, &request.name, &request.request_id, TTL).await
}

pub async fn requests(State(node): State<Arc<Node>>) -> Json<Value> {
    let list = node.requests.lock();
    let shown = list.waiting.iter().map(
        |w| json!({"id": w.id, "name": w.name, "address": w.ip.to_string(), "expires": w.expires}),
    );
    Json(shown.collect())
}

async fn decide(node: &Node, id: &str, scope: Option<&'static str>) -> Response {
    let waiting = {
        let list = node.requests.lock();
        let found = list.waiting.iter().find(|w| w.id == id);
        found.map(|w| w.decide.clone())
    };
    let Some(waiting) = waiting else {
        return Refused::NotFound.response();
    };
    let (result, decided) = oneshot::channel();
    // Whatever drops the decision, the client is gone or already answered
    let _ = waiting.send(Decision { scope, result }).await;
    match decided.await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(refused)) => refused.response(),
        Err(_) => Refused::NotFound.response(),
    }
}

pub async fn approve(
    State(node): State<Arc<Node>>,
    Path(id): Path<String>,
    body: api::Body,
) -> Response {
    let body = match body {
        Ok(bytes) if bytes.is_empty() => json!({}),
        body => match api::read_json(body) {
            Ok(body) => body,
            Err(refused) => return *refused,
        },
    };
    let Ok(request) = serde_json::from_value::<ApproveRequest>(body) else {
        return bad_body("an ApproveRequest");
    };
    let scope = match request.scope {
        ApproveRequestScope::Control => "control",
        ApproveRequestScope::Admin => "admin",
    };
    decide(&node, &id, Some(scope)).await
}

pub async fn reject(State(node): State<Arc<Node>>, Path(id): Path<String>) -> Response {
    decide(&node, &id, None).await
}
