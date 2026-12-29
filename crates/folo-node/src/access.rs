//! Who may do what (RB-15, ADR-0044): client keys and the master admin key,
//! the scope each request needs, the backoff after wrong keys and the audit
//! log. No key is ever logged, and only hashes of keys are kept in memory.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_store::{Doc, files};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use crate::api::{self, CLIENTS, INGEST_TOKENS, Items, Refused};
use crate::cli::{EXIT_FAILED, EXIT_OK, LocationArgs, SHARED_ADDRESSES, TokenCommand, locate};
use crate::ingest::Place;
use crate::node::Node;
use crate::server::error;

/// What every client key starts with.
const PREFIX: &str = "folo_c_";
/// What every ingest token starts with (ADR-0050 D1).
const INGEST_PREFIX: &str = "folo_i_";
/// The master admin key's file in the data folder (ADR-0044 D2).
const MASTER_FILE: &str = "master-key";
/// How often a client's `last_used` is written, in seconds (ADR-0044 D1).
const LAST_USED_EVERY: u64 = 600;
/// Wrong keys an address may send before it has to wait (ADR-0044 D5).
const FREE_GUESSES: u32 = 5;
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// Wrong keys are forgotten after this long without another.
const FORGET_AFTER: Duration = Duration::from_mins(15);
/// Addresses whose wrong keys are remembered, and keys of each.
const MAX_ADDRESSES: usize = 1024;
const MAX_WRONG_KEYS: usize = 64;
/// Keys remembered as right for an address: more than there can be clients.
const MAX_PROVEN_KEYS: usize = 512;
/// Live connections that haven't sent their key yet, at once.
const UNPROVEN: usize = 16;

/// The session cookie (specs/openapi.yaml: `folo_session`).
pub const SESSION_COOKIE: &str = "folo_session";
/// A session ends after this long without use (ADR-0044 D4).
pub const SESSION_UNUSED: Duration = Duration::from_hours(30 * 24);
/// How often a session in use gets its cookie anew. The cookie lives this
/// much longer than an unused session, so the node alone decides when one ends.
const RENEW_COOKIE_EVERY: Duration = Duration::from_hours(24);
/// Sessions kept for one key: past them its own oldest goes, so no key can
/// end another's.
const MAX_SESSIONS: usize = 32;

/// SHA-256 of a whole key, or of a session's id.
type Hash = [u8; 32];

fn hash_of(key: &str) -> Hash {
    Sha256::digest(key.as_bytes()).into()
}

/// 256 random bits, base64url.
fn random_text() -> Result<Zeroizing<String>, getrandom::Error> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut_slice())?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes.as_slice())))
}

/// A new key in the format of a client key.
///
/// # Errors
///
/// When the operating system gives no random bytes.
fn new_key() -> Result<Zeroizing<String>, getrandom::Error> {
    prefixed(PREFIX)
}

fn prefixed(prefix: &str) -> Result<Zeroizing<String>, getrandom::Error> {
    Ok(Zeroizing::new(format!(
        "{prefix}{}",
        random_text()?.as_str()
    )))
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

// ---------------------------------------------------------------- the caller

/// Whom a request comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    /// A client on this machine, which needs no key.
    Local,
    /// The master admin key.
    Master,
    /// The client with this id.
    Client(String),
}

/// Who asks and what they may do, in a request's extensions once its checks passed.
#[derive(Debug, Clone)]
pub struct Caller {
    pub who: Who,
    pub admin: bool,
    /// The hash of the key they used; `None` on this machine.
    key: Option<Hash>,
    /// The session they came with, if one did.
    session: Option<Hash>,
}

impl Caller {
    #[must_use]
    pub fn local() -> Self {
        Self {
            who: Who::Local,
            admin: true,
            key: None,
            session: None,
        }
    }

    /// What the audit log calls them.
    #[must_use]
    pub fn name(&self) -> &str {
        match &self.who {
            Who::Local => "local",
            Who::Master => "master",
            Who::Client(id) => id,
        }
    }
}

/// Why a key doesn't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// No client has this key.
    Wrong,
    /// Too many wrong keys from this address: how long to wait.
    Wait(Duration),
}

impl Denied {
    #[must_use]
    pub fn response(self) -> Response {
        match self {
            Self::Wrong => unauthorized(),
            Self::Wait(wait) => {
                let mut response = error(
                    StatusCode::TOO_MANY_REQUESTS,
                    "too_many_attempts",
                    "too many wrong keys from this address",
                );
                let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(seconds.max(1)));
                response
            }
        }
    }
}

/// `401`, for a request without a key that counts.
#[must_use]
pub fn unauthorized() -> Response {
    error(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "a client key is needed",
    )
}

/// `403`, for a key whose scope doesn't reach.
#[must_use]
pub fn insufficient_scope() -> Response {
    error(
        StatusCode::FORBIDDEN,
        "insufficient_scope",
        "this needs a key with the admin scope",
    )
}

/// `500`: a key or a session can't be made.
#[must_use]
pub fn no_random() -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "the operating system gave no random bytes",
    )
}

// ---------------------------------------------------------------- wrong keys

/// An address's wrong keys.
struct Guesses {
    count: u32,
    /// The newest wrong keys: the same one again isn't another guess.
    seen: Vec<Hash>,
    last: Instant,
    until: Option<Instant>,
}

/// The wrong keys of every address (ADR-0044 D5).
struct Backoff {
    wrong: HashMap<IpAddr, Guesses>,
    /// Where addresses are shared, the keys that have proved right from each.
    /// They are never made to wait: they are no guesses, whoever guesses
    /// beside them (ADR-0055 D11).
    proven: Option<HashMap<IpAddr, HashSet<Hash>>>,
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new(SHARED_ADDRESSES)
    }
}

impl Backoff {
    fn new(shared: bool) -> Self {
        Self {
            wrong: HashMap::new(),
            proven: shared.then(HashMap::new),
        }
    }

    /// How long a request from `ip` with this key still has to wait.
    fn wait(&self, ip: IpAddr, key: &Hash, now: Instant) -> Option<Duration> {
        let ip = ip.to_canonical();
        let proven = self.proven.as_ref().and_then(|proven| proven.get(&ip));
        if proven.is_some_and(|keys| keys.contains(key)) {
            return None;
        }
        let until = self.wrong.get(&ip)?.until?;
        until.checked_duration_since(now).filter(|w| !w.is_zero())
    }

    fn wrong(&mut self, ip: IpAddr, key: Hash, now: Instant) {
        self.wrong
            .retain(|_, g| now.saturating_duration_since(g.last) < FORGET_AFTER);
        let ip = ip.to_canonical();
        // Revoked or rotated, if it was right before: it waits like any other
        if let Some(keys) = self.proven.as_mut().and_then(|proven| proven.get_mut(&ip)) {
            keys.remove(&key);
        }
        if self.wrong.len() >= MAX_ADDRESSES && !self.wrong.contains_key(&ip) {
            let oldest = self.wrong.iter().min_by_key(|(_, g)| g.last);
            if let Some(oldest) = oldest.map(|(ip, _)| *ip) {
                self.wrong.remove(&oldest);
            }
        }
        let guesses = self.wrong.entry(ip).or_insert(Guesses {
            count: 0,
            seen: Vec::new(),
            last: now,
            until: None,
        });
        if guesses.seen.contains(&key) {
            return;
        }
        if guesses.seen.len() >= MAX_WRONG_KEYS {
            guesses.seen.remove(0);
        }
        guesses.seen.push(key);
        guesses.last = now;
        guesses.count = guesses.count.saturating_add(1);
        if let Some(doublings) = guesses.count.checked_sub(FREE_GUESSES) {
            let wait = Duration::from_secs(1 << doublings.min(6)).min(LONGEST_WAIT);
            guesses.until = Some(now + wait);
        }
    }

    /// Notes, where addresses are shared, that a key is right, so it never waits
    /// there. False when that was known.
    fn proved(&mut self, ip: IpAddr, key: Hash) -> bool {
        let Some(proven) = &mut self.proven else {
            return true;
        };
        if proven.len() >= MAX_ADDRESSES && !proven.contains_key(&ip) {
            proven.clear(); // their next use proves them again
        }
        let keys = proven.entry(ip).or_default();
        if keys.len() >= MAX_PROVEN_KEYS && !keys.contains(&key) {
            keys.clear();
        }
        keys.insert(key)
    }

    /// A right key clears its address's count. Where addresses are shared only
    /// its first use does: otherwise every request of a client that has its
    /// key would give the one who guesses beside it a new start.
    fn right(&mut self, ip: IpAddr, key: Hash) {
        let ip = ip.to_canonical();
        if self.proved(ip, key) {
            self.wrong.remove(&ip);
        }
    }
}

// ---------------------------------------------------------------- checking keys

/// A browser session.
struct Session {
    /// The hash of the key it was opened with, and ends with.
    key: Hash,
    used: Instant,
    /// When its cookie is due to be sent again.
    renew: Instant,
}

/// The node's side of client access.
pub struct Access {
    master: PathBuf,
    backoff: Mutex<Backoff>,
    /// By the hash of their id.
    sessions: Mutex<HashMap<Hash, Session>>,
    unproven: Arc<Semaphore>,
    /// The audit log's lines, for the tests.
    #[cfg(test)]
    pub(crate) lines: Mutex<Vec<String>>,
    /// Held by a test to play a disk that takes its time.
    #[cfg(test)]
    pub(crate) disk: Arc<Mutex<()>>,
}

impl Access {
    /// With the master admin key in the data folder `data`.
    #[must_use]
    pub fn in_dir(data: &Path) -> Self {
        Self {
            master: data.join(MASTER_FILE),
            backoff: Mutex::default(),
            sessions: Mutex::default(),
            unproven: Arc::new(Semaphore::new(UNPROVEN)),
            #[cfg(test)]
            lines: Mutex::default(),
            #[cfg(test)]
            disk: Arc::default(),
        }
    }

    fn backoff(&self) -> MutexGuard<'_, Backoff> {
        self.backoff.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<Hash, Session>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes a line of the audit log that a request's own line can't hold.
    pub(crate) fn audit(&self, what: &str) {
        let line = format!("audit: {what}");
        log::info!("{line}");
        self.audited(line);
    }

    /// Keeps an audit line for the tests; the log has it already.
    #[cfg_attr(not(test), allow(clippy::unused_self, clippy::needless_pass_by_value))]
    fn audited(&self, line: String) {
        #[cfg(test)]
        self.lines.lock().unwrap().push(line);
        #[cfg(not(test))]
        let _ = line;
    }

    /// A place among the live connections that haven't sent a key yet.
    #[must_use]
    pub fn unproven_turn(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.unproven).try_acquire_owned().ok()
    }

    /// Who has this key's hash now.
    async fn holder(&self, node: &Node, key: Hash) -> Option<Caller> {
        if let Some(client) = client_with(node, key) {
            return Some(client);
        }
        // Read each time, so `folo token rotate` counts at once (ADR-0044 D2),
        // and on a thread that may wait for the disk
        let path = self.master.clone();
        #[cfg(test)]
        let disk = Arc::clone(&self.disk);
        let read = tokio::task::spawn_blocking(move || {
            #[cfg(test)]
            let _turn = disk.lock();
            read_master(&path)
        });
        let master = read.await.ok()?.ok().flatten()?;
        (hash_of(&master) == key).then_some(Caller {
            who: Who::Master,
            admin: true,
            key: Some(key),
            session: None,
        })
    }

    /// Whose key this is, sent from `ip`.
    ///
    /// # Errors
    ///
    /// [`Denied`] for a wrong key, or any key while the address has to wait.
    pub async fn check(&self, node: &Node, ip: IpAddr, key: &str) -> Result<Caller, Denied> {
        let now = Instant::now();
        let hash = hash_of(key);
        if let Some(wait) = self.backoff().wait(ip, &hash, now) {
            return Err(Denied::Wait(wait));
        }
        let caller = self.holder(node, hash).await;
        // Again: guesses sent together were all let in before the first counted
        let now = Instant::now();
        if let Some(wait) = self.backoff().wait(ip, &hash, now) {
            return Err(Denied::Wait(wait));
        }
        let Some(caller) = caller else {
            self.backoff().wrong(ip, hash, now);
            return Err(Denied::Wrong);
        };
        self.backoff().right(ip, hash);
        if let Who::Client(id) = &caller.who {
            touch(node, id);
        }
        Ok(caller)
    }

    /// Whose ingest token of this kind it is, sent from `ip` (ADR-0050 D2, D6).
    /// A right one doesn't clear the address's wrong keys: whoever has a token
    /// could go on guessing client keys otherwise.
    ///
    /// # Errors
    ///
    /// [`Denied`], as [`check`](Self::check).
    pub(crate) fn check_ingest(
        &self,
        node: &Node,
        ip: IpAddr,
        token: &str,
        kind: IngestKind,
    ) -> Result<IngestToken, Denied> {
        let now = Instant::now();
        let mut backoff = self.backoff();
        let hash = hash_of(token);
        if let Some(wait) = backoff.wait(ip, &hash, now) {
            return Err(Denied::Wait(wait));
        }
        let Some(token) = ingest_token_with(node, hash).filter(|token| token.kind == kind) else {
            backoff.wrong(ip, hash, now);
            return Err(Denied::Wrong);
        };
        // Nor do others' guesses shut it out where addresses are shared (ADR-0055 D11)
        backoff.proved(ip.to_canonical(), hash);
        Ok(token)
    }

    /// Opens a session for the holder of a key: its id, for the cookie.
    ///
    /// # Errors
    ///
    /// When the operating system gives no random bytes.
    pub fn open_session(&self, caller: &Caller) -> Result<Zeroizing<String>, getrandom::Error> {
        let id = random_text()?;
        let Some(key) = caller.key else {
            return Ok(id);
        };
        let now = Instant::now();
        let mut sessions = self.sessions();
        sessions.retain(|_, s| now.saturating_duration_since(s.used) < SESSION_UNUSED);
        let own = || sessions.iter().filter(|(_, s)| s.key == key);
        if own().count() >= MAX_SESSIONS {
            let oldest = own().min_by_key(|(_, s)| s.used).map(|(id, _)| *id);
            if let Some(oldest) = oldest {
                sessions.remove(&oldest);
            }
        }
        sessions.insert(
            hash_of(&id),
            Session {
                key,
                used: now,
                renew: now + RENEW_COOKIE_EVERY,
            },
        );
        Ok(id)
    }

    /// Whose session the request's cookie names, while its key counts.
    pub async fn session(&self, node: &Node, headers: &HeaderMap) -> Option<Caller> {
        let id = hash_of(session_cookie(headers)?);
        let now = Instant::now();
        let key = {
            let mut sessions = self.sessions();
            let session = sessions.get_mut(&id)?;
            if now.saturating_duration_since(session.used) >= SESSION_UNUSED {
                sessions.remove(&id);
                return None;
            }
            session.used = now;
            session.key
        };
        let Some(caller) = self.holder(node, key).await else {
            self.sessions().remove(&id);
            return None;
        };
        // It may have been closed meanwhile
        if !self.sessions().contains_key(&id) {
            return None;
        }
        if let Who::Client(client) = &caller.who {
            touch(node, client);
        }
        Some(Caller {
            session: Some(id),
            ..caller
        })
    }

    /// The cookie of the request's session again, when it's due: a browser
    /// drops a cookie at the age it was given, however much it is used.
    #[must_use]
    pub fn renewed_cookie(&self, headers: &HeaderMap) -> Option<HeaderValue> {
        let id = session_cookie(headers)?;
        let now = Instant::now();
        let mut sessions = self.sessions();
        let session = sessions.get_mut(&hash_of(id)).filter(|s| s.renew <= now)?;
        session.renew = now + RENEW_COOKIE_EVERY;
        Some(cookie(id))
    }

    /// Makes every session's cookie due, as a day does.
    #[cfg(test)]
    pub(crate) fn a_day_passes(&self) {
        for session in self.sessions().values_mut() {
            session.renew = Instant::now();
        }
    }

    /// Ends the session the request's cookie names, if there is one.
    pub fn close_session(&self, headers: &HeaderMap) {
        if let Some(id) = session_cookie(headers) {
            self.sessions().remove(&hash_of(id));
        }
    }

    /// Whether the caller's key and session still count: the key may have
    /// been revoked or rotated, and the session closed.
    pub async fn still_valid(&self, node: &Node, caller: &Caller) -> bool {
        if let Some(key) = caller.key {
            let holder = self.holder(node, key).await;
            if holder.is_none_or(|holder| holder.who != caller.who) {
                return false;
            }
        }
        caller
            .session
            .is_none_or(|id| self.sessions().contains_key(&id))
    }
}

/// The client with this key's hash.
fn client_with(node: &Node, key: Hash) -> Option<Caller> {
    let hex = files::hex(&key);
    let document = node.store.get(Doc::Clients);
    let client = api::list(&document, CLIENTS)
        .iter()
        .find(|client| client["key_hash"] == hex.as_str())?;
    Some(Caller {
        who: Who::Client(client["id"].as_str().unwrap_or_default().to_owned()),
        admin: client["scope"] == "admin",
        key: Some(key),
        session: None,
    })
}

/// What an ingest token is for (ADR-0050 D2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IngestKind {
    /// External ingest on a controller.
    Surfaces,
    /// Local ingest on a source.
    Local,
}

impl IngestKind {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Surfaces => "surfaces",
            Self::Local => "local",
        }
    }
}

/// An ingest token as `clients.json` has it. Not `Debug`: it holds the hash.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct IngestToken {
    pub(crate) id: String,
    pub(crate) kind: IngestKind,
    /// The surfaces it may draw on, by frame index.
    pub(crate) surfaces: Vec<Place>,
    key: Hash,
}

impl IngestToken {
    /// Whether the token is still there, with the scope it had.
    pub(crate) fn still_valid(&self, node: &Node) -> bool {
        ingest_token_with(node, self.key).is_some_and(|now| now == *self)
    }
}

/// The ingest token with this hash.
fn ingest_token_with(node: &Node, key: Hash) -> Option<IngestToken> {
    let hex = files::hex(&key);
    let document = node.store.get(Doc::Clients);
    let token = api::list(&document, INGEST_TOKENS)
        .iter()
        .find(|token| token["key_hash"] == hex.as_str())?;
    let kind = match token["kind"].as_str()? {
        "surfaces" => IngestKind::Surfaces,
        "local" => IngestKind::Local,
        _ => return None,
    };
    let surfaces = token["surfaces"].as_array().into_iter().flatten();
    Some(IngestToken {
        id: token["id"].as_str()?.to_owned(),
        kind,
        surfaces: surfaces.map(Place::of).collect(),
        key,
    })
}

/// Notes that a token was used, at most every [`LAST_USED_EVERY`].
pub(crate) fn touch_ingest(node: &Node, id: &str) {
    touch_in(node, INGEST_TOKENS, id);
}

/// Notes that a client was here, at most every [`LAST_USED_EVERY`].
fn touch(node: &Node, id: &str) {
    touch_in(node, CLIENTS, id);
}

fn touch_in(node: &Node, items: Items, id: &str) {
    let now = unix_now();
    let recent = |client: &Value| {
        let last = client["last_used"].as_u64().unwrap_or(0);
        now.saturating_sub(last) < LAST_USED_EVERY
    };
    let document = node.store.get(Doc::Clients);
    if api::find(&document, items, id).is_none_or(recent) {
        return;
    }
    let stored = node.store.update(Doc::Clients, |document| {
        let mut all = api::list(document, items).to_vec();
        let client = all.iter_mut().find(|client| client["id"] == id);
        client.ok_or(Refused::NotFound)?["last_used"] = json!(now);
        Ok::<_, Refused>(api::with_list(document, items, all))
    });
    if stored.is_err() {
        log::debug!("client {id} went away while its last use was noted");
    }
}

/// The `Set-Cookie` that gives a browser its session.
#[must_use]
pub fn cookie(id: &str) -> HeaderValue {
    set_cookie(id, (SESSION_UNUSED + RENEW_COOKIE_EVERY).as_secs())
}

/// The `Set-Cookie` that takes it away.
#[must_use]
pub fn no_cookie() -> HeaderValue {
    set_cookie("", 0)
}

fn set_cookie(id: &str, seconds: u64) -> HeaderValue {
    let text =
        format!("{SESSION_COOKIE}={id}; Path=/; HttpOnly; SameSite=Strict; Max-Age={seconds}");
    let mut value = HeaderValue::from_str(&text).expect("a session id is base64url");
    value.set_sensitive(true);
    value
}

/// The session id in the request's cookies.
fn session_cookie(headers: &HeaderMap) -> Option<&str> {
    let cookies = headers.get_all(header::COOKIE).iter();
    cookies
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, id)| id)
}

/// The key of an `Authorization: Bearer` header.
#[must_use]
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, key) = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(key.trim_start())
}

// ---------------------------------------------------------------- scopes

/// Whether a request needs the `admin` scope: everything that
/// docs/specs/client-api.md#scopes doesn't give to `control`.
#[must_use]
pub fn needs_admin(method: &Method, path: &str) -> bool {
    let Some(path) = path.strip_prefix("/api/v1/") else {
        return true;
    };
    let parts: Vec<&str> = path.split('/').collect();
    match (method.as_str(), parts.as_slice()) {
        ("GET" | "HEAD", parts) => matches!(
            parts,
            ["clients", ..]
                | ["ingest", "tokens", ..]
                | ["auth", "requests", ..]
                | ["sources", "join-requests", ..]
                | ["system", "identity" | "logs" | "backup"]
                | ["providers", _, "admin", ..]
        ),
        // What a zone's document may change is checked with its body (api.rs)
        ("PUT", ["show"] | ["zones", _])
        | (
            "POST",
            ["show", "reset"]
            | ["scenes", _, "apply"]
            | ["auth", "logout"]
            | ["zones", _, "activate" | "deactivate" | "identify" | "test"]
            | ["sources", _, "media", "control"],
        )
        // Only local packs' items can be written (library_api.rs)
        | ("PUT" | "DELETE", ["library", "packs", _, "items", _, _]) => false,
        _ => true,
    }
}

/// The audit log's line for a request that needs `admin` and changes
/// something (ADR-0044 D7). It is written when this is dropped, whatever ends
/// the request.
pub struct AuditLine {
    node: Arc<Node>,
    request: String,
    status: Option<StatusCode>,
}

impl AuditLine {
    #[must_use]
    pub fn new(node: &Arc<Node>, who: &str, method: &Method, path: &str) -> Self {
        let path: String = path.chars().take(200).collect();
        Self {
            node: Arc::clone(node),
            request: format!("{who} {method} {path}"),
            status: None,
        }
    }

    pub fn answered(&mut self, status: StatusCode) {
        self.status = Some(status);
    }
}

impl Drop for AuditLine {
    fn drop(&mut self) {
        let line = match self.status {
            Some(status) => format!("audit: {} {}", self.request, status.as_u16()),
            // It panicked, or the node is stopping
            None => format!("audit: {} unfinished", self.request),
        };
        log::info!("{line}");
        self.node.access.audited(line);
    }
}

// ---------------------------------------------------------------- issuing keys

/// Adds a client with a new key: the client's id and the key.
pub(crate) fn issue(
    node: &Node,
    name: &str,
    scope: &str,
) -> Result<(Value, Zeroizing<String>), Refused> {
    let key = new_key().map_err(|_| Refused::Raw(Box::new(no_random())))?;
    let mut id = String::new();
    let document = node.store.update(Doc::Clients, |document| {
        let mut all = api::list(document, CLIENTS).to_vec();
        if all.len() >= api::room(CLIENTS) {
            return Err(Refused::Full);
        }
        id = folo_store::new_id();
        while all.iter().any(|client| client["id"] == id.as_str()) {
            id = folo_store::new_id();
        }
        all.push(json!({
            "id": id,
            "name": name,
            "scope": scope,
            "key_hash": files::hex(&hash_of(&key)),
            "created": unix_now(),
            "last_used": 0,
        }));
        Ok(api::with_list(document, CLIENTS, all))
    })?;
    let client = api::find(&document, CLIENTS, &id).ok_or(Refused::NotFound)?;
    Ok((client.clone(), key))
}

/// Adds an ingest token with the id `id`, which the caller made free: its
/// entry and the token.
pub(crate) fn issue_ingest(
    node: &Node,
    id: &str,
    name: &str,
    kind: IngestKind,
    surfaces: &[Place],
) -> Result<(Value, Zeroizing<String>), Refused> {
    let key = prefixed(INGEST_PREFIX).map_err(|_| Refused::Raw(Box::new(no_random())))?;
    let document = node.store.update(Doc::Clients, |document| {
        let mut all = api::list(document, INGEST_TOKENS).to_vec();
        if all.len() >= api::room(INGEST_TOKENS) {
            return Err(Refused::Full);
        }
        all.push(json!({
            "id": id,
            "name": name,
            "kind": kind.name(),
            "surfaces": surfaces.iter().map(Place::json).collect::<Vec<_>>(),
            "key_hash": files::hex(&hash_of(&key)),
            "created": unix_now(),
            "last_used": 0,
        }));
        Ok(api::with_list(document, INGEST_TOKENS, all))
    })?;
    let token = api::find(&document, INGEST_TOKENS, id).ok_or(Refused::NotFound)?;
    Ok((token.clone(), key))
}

// ---------------------------------------------------------------- the master admin key

/// The key in the master key's file; `None` without the file or a key in it.
fn read_master(path: &Path) -> std::io::Result<Option<Zeroizing<String>>> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let text = Zeroizing::new(text);
            let key = text.trim();
            Ok((key.len() > PREFIX.len() && key.starts_with(PREFIX))
                .then(|| Zeroizing::new(key.to_owned())))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_master(path: &Path) -> std::io::Result<Zeroizing<String>> {
    let key = new_key().map_err(std::io::Error::other)?;
    files::write_atomic(path, format!("{}\n", key.as_str()).as_bytes(), true)?;
    Ok(key)
}

/// The master admin key of the node in `data`, for a command that asks that
/// node something: who may read the file may use the key.
pub(crate) fn master_key(data: &Path) -> Option<Zeroizing<String>> {
    read_master(&data.join(MASTER_FILE)).ok().flatten()
}

/// Makes a controller's master admin key when its data folder has none, and says
/// whether it did. The node runs without one too, so a failure is only logged.
pub fn ensure_master(role: &str, data: &Path) -> bool {
    if role != "controller" {
        return false;
    }
    let path = data.join(MASTER_FILE);
    let made = match read_master(&path) {
        // Whoever could read it since it was made can't any more
        Ok(Some(_)) => match files::restrict(&path) {
            Ok(()) => return false,
            Err(error) => Err(error),
        },
        Ok(None) => write_master(&path).map(drop),
        Err(error) => Err(error),
    };
    match &made {
        Ok(()) => log::info!("made the master admin key; `folo token show` prints it"),
        Err(error) => log::error!("the master admin key's file can't be used: {error}"),
    }
    made.is_ok()
}

/// `folo token show|rotate`: works on the file, whether or not the node runs.
#[must_use]
pub fn command(location: &LocationArgs, command: &TokenCommand) -> u8 {
    let place = match locate(location, &[], folo_settings::Launch::Foreground) {
        Ok(place) => place,
        Err(failure) => {
            eprintln!("{}", failure.message);
            return failure.status;
        }
    };
    let data = &place.folders.data;
    let path = data.join(MASTER_FILE);
    let key = match command {
        TokenCommand::Show => read_master(&path),
        // Never a key for a folder that isn't a node's
        TokenCommand::Rotate if !data.is_dir() => Ok(None),
        TokenCommand::Rotate => write_master(&path).map(Some),
    };
    match key {
        Ok(Some(key)) => {
            println!("{}", key.as_str());
            EXIT_OK
        }
        Ok(None) => {
            eprintln!("there is no master admin key yet: a controller makes it on its first start");
            EXIT_FAILED
        }
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            EXIT_FAILED
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key nobody has sent before.
    const NEW: Hash = [255; 32];

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn control_reaches_what_the_specification_lists_and_nothing_else() {
        let allowed = [
            ("GET", "state"),
            ("GET", "zones"),
            ("GET", "live"),
            ("GET", "system"),
            ("GET", "system/flash-warning"),
            ("GET", "updates"),
            ("GET", "library/packs/folo%2Fcore/export"),
            ("PUT", "show"),
            ("POST", "show/reset"),
            ("POST", "scenes/folo%2Fcore:default/apply"),
            ("POST", "zones/z1/activate"),
            ("POST", "zones/z1/deactivate"),
            ("POST", "zones/z1/identify"),
            ("POST", "zones/z1/test"),
            ("PUT", "zones/z1"),
            ("POST", "sources/local/media/control"),
            ("PUT", "library/packs/local%2Fx/items/scene/a"),
            ("DELETE", "library/packs/local%2Fx/items/scene/a"),
            ("POST", "auth/logout"),
        ];
        let refused = [
            ("GET", "clients"),
            ("GET", "clients/a"),
            ("GET", "ingest/tokens"),
            ("POST", "ingest/tokens"),
            ("DELETE", "ingest/tokens/ingest-0123abcd"),
            ("HEAD", "clients"),
            ("GET", "auth/requests"),
            ("GET", "sources/join-requests"),
            ("GET", "system/identity"),
            ("POST", "system/controllers/discover"),
            ("GET", "system/logs"),
            ("GET", "system/backup"),
            ("GET", "providers/hue/admin/areas"),
            ("POST", "clients"),
            ("DELETE", "clients/a"),
            ("POST", "auth/requests/a/approve"),
            ("POST", "zones"),
            ("DELETE", "zones/z1"),
            ("PUT", "providers/hue"),
            ("POST", "providers/discover"),
            ("POST", "providers/hue/hue/pair"),
            ("POST", "providers/hue/probe"),
            ("PUT", "sources/local"),
            ("POST", "sources/invites"),
            ("POST", "library/packs"),
            ("DELETE", "library/packs/a%2Fb"),
            ("PUT", "system"),
            ("POST", "system/flash-warning"),
            ("POST", "system/restore"),
            ("POST", "updates/n/approve"),
            ("POST", "updates/approve"),
            ("POST", "updates/check"),
            ("PUT", "updates/policy"),
            ("POST", "something/new"),
            ("PATCH", "show"),
        ];
        for (method, path) in allowed {
            let method: Method = method.parse().unwrap();
            assert!(
                !needs_admin(&method, &format!("/api/v1/{path}")),
                "{method} {path}"
            );
        }
        for (method, path) in refused {
            let method: Method = method.parse().unwrap();
            assert!(
                needs_admin(&method, &format!("/api/v1/{path}")),
                "{method} {path}"
            );
        }
    }

    #[test]
    fn wrong_keys_make_an_address_wait_longer_each_time() {
        let (mut backoff, lan, now) = (Backoff::new(false), ip("192.168.1.20"), Instant::now());
        for guess in 0..4 {
            backoff.wrong(lan, [guess; 32], now);
        }
        assert_eq!(backoff.wait(lan, &NEW, now), None);
        // The same wrong key again isn't another guess
        for _ in 0..10 {
            backoff.wrong(lan, [0; 32], now);
        }
        assert_eq!(backoff.wait(lan, &NEW, now), None);
        for (guess, seconds) in (4..).zip([1, 2, 4, 8, 16, 32, 60, 60]) {
            backoff.wrong(lan, [guess; 32], now);
            assert_eq!(
                backoff.wait(lan, &NEW, now),
                Some(Duration::from_secs(seconds))
            );
        }
        assert_eq!(backoff.wait(lan, &NEW, now + LONGEST_WAIT), None);
        assert_eq!(backoff.wait(ip("192.168.1.21"), &NEW, now), None);
        backoff.right(lan, NEW);
        assert_eq!(backoff.wait(lan, &NEW, now), None);
    }

    #[test]
    fn wrong_keys_are_forgotten_and_dont_lock_out_a_neighbour() {
        let (mut backoff, now) = (Backoff::new(false), Instant::now());
        for guess in 0..5 {
            backoff.wrong(ip("fe80::bad"), [guess; 32], now);
        }
        assert!(backoff.wait(ip("fe80::bad"), &NEW, now).is_some());
        // Every link-local address is in the same /64
        assert_eq!(backoff.wait(ip("fe80::1"), &NEW, now), None);
        let later = now + FORGET_AFTER;
        backoff.wrong(ip("fe80::bad"), [9; 32], later);
        assert_eq!(backoff.wrong[&ip("fe80::bad")].count, 1);
    }

    /// Behind a container network's gateway everybody has one address.
    #[test]
    fn a_stranger_at_a_shared_address_shuts_out_only_those_who_guess() {
        const KNOWN: Hash = [200; 32];
        let (mut backoff, gateway, now) = (Backoff::new(true), ip("172.18.0.1"), Instant::now());
        backoff.right(gateway, KNOWN);
        for guess in 0..12 {
            backoff.wrong(gateway, [guess; 32], now);
        }
        // The key that was right before goes on; any other waits, right or wrong
        assert_eq!(backoff.wait(gateway, &KNOWN, now), None);
        assert_eq!(backoff.wait(gateway, &NEW, now), Some(LONGEST_WAIT));
        assert_eq!(backoff.wait(gateway, &[0; 32], now), Some(LONGEST_WAIT));
        // An ingest token is known too, and clears nobody's guesses (ADR-0050 D6)
        backoff.proved(gateway, [77; 32]);
        assert_eq!(backoff.wait(gateway, &[77; 32], now), None);
        assert_eq!(backoff.wait(gateway, &NEW, now), Some(LONGEST_WAIT));
        // Its use doesn't give the stranger a new start
        backoff.right(gateway, KNOWN);
        assert_eq!(backoff.wait(gateway, &NEW, now), Some(LONGEST_WAIT));
        let later = now + LONGEST_WAIT;
        assert_eq!(backoff.wait(gateway, &NEW, later), None);
        backoff.wrong(gateway, [50; 32], later);
        assert_eq!(backoff.wait(gateway, &NEW, later), Some(LONGEST_WAIT));
        // It was proven at this address only
        for guess in 0..12 {
            backoff.wrong(ip("10.0.0.9"), [guess; 32], now);
        }
        assert!(backoff.wait(ip("10.0.0.9"), &KNOWN, now).is_some());
        // Once revoked it is a wrong key like the others
        backoff.wrong(gateway, KNOWN, later);
        assert!(backoff.wait(gateway, &KNOWN, later).is_some());
        // Where addresses aren't shared everything waits, as before
        let mut own = Backoff::new(false);
        own.right(gateway, KNOWN);
        for guess in 0..5 {
            own.wrong(gateway, [guess; 32], now);
        }
        assert!(own.wait(gateway, &KNOWN, now).is_some());
    }

    #[test]
    fn the_addresses_remembered_are_bounded() {
        let (mut backoff, now) = (Backoff::new(false), Instant::now());
        for i in 0..=u32::try_from(MAX_ADDRESSES).unwrap() {
            let ip = IpAddr::V4((0x0A00_0000 + i).into());
            backoff.wrong(ip, [1; 32], now + Duration::from_millis(i.into()));
        }
        assert_eq!(backoff.wrong.len(), MAX_ADDRESSES);
        assert!(!backoff.wrong.contains_key(&ip("10.0.0.0")));
    }

    #[test]
    fn keys_have_the_contracts_format() {
        let key = new_key().unwrap();
        assert_eq!(key.len(), PREFIX.len() + 43);
        assert_ne!(*key, *new_key().unwrap());
        let mut headers = HeaderMap::new();
        assert_eq!(bearer(&headers), None);
        headers.insert(header::AUTHORIZATION, "bearer folo_c_x".parse().unwrap());
        assert_eq!(bearer(&headers), Some("folo_c_x"));
        headers.insert(header::AUTHORIZATION, "Basic folo_c_x".parse().unwrap());
        assert_eq!(bearer(&headers), None);
    }
}
