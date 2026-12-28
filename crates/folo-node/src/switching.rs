//! Switching a node's role (RB-16 step 7, ADR-0056): a controller becomes a
//! source once another controller has paired it, hands its own sources over to
//! that one, and is a controller again when it leaves or is released. No code
//! is ever logged or put into an error.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_identity::{fingerprint, node_id};
use folo_pairing::invite::Invite;
use folo_store::Doc;
use folo_supervisor::config::LOCAL_SOURCE;
use folo_supervisor::{RequestError, RpcError, SourceLink};
use futures_util::future::join_all;
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use crate::api::{self, SOURCES};
use crate::cli::HAS_LOCAL_SOURCE;
use crate::join::{PairedOnce, Target};
use crate::node::Node;
use crate::server::error;
use crate::source_links;
use crate::source_session::{INVALID_PARAMS, METHOD_NOT_FOUND, NOT_AVAILABLE, refusal};
use crate::system_api::overridden;

/// How long pairing with the new controller may take (ADR-0056 D1, D10): less
/// than the 15 s after which `client::request` gives up on an answer.
const PAIR_WITHIN: Duration = Duration::from_secs(12);
/// How long a source has to answer that it moved.
const MOVE_WITHIN: Duration = Duration::from_secs(20);
/// How long an unpaired source has to answer that it knows (ADR-0056 D7).
const RELEASE_WITHIN: Duration = Duration::from_secs(2);
/// `HandedOverSources` in specs/schema/api.json.
const MAX_MESSAGE: usize = 500;

/// What changes who a node belongs to runs one at a time.
pub struct Switching {
    turn: Arc<Semaphore>,
    /// The role is changing: somebody at this computer is leaving the
    /// controller, or another one has just paired this one. Nothing is
    /// captured, and nothing a controller asks for is begun or gone on with.
    closing: watch::Sender<bool>,
    /// The node is to start over from its files.
    over: watch::Sender<bool>,
}

impl Default for Switching {
    fn default() -> Self {
        Self {
            turn: Arc::new(Semaphore::new(1)),
            closing: watch::Sender::new(false),
            over: watch::Sender::new(false),
        }
    }
}

impl Switching {
    /// The turn, until it is dropped. `None` while something else has it, or
    /// the node is leaving or about to start over.
    pub(crate) fn begin(&self) -> Option<OwnedSemaphorePermit> {
        let turn = Arc::clone(&self.turn).try_acquire_owned().ok()?;
        (!self.closed()).then_some(turn)
    }

    /// The role is changing, or that failed.
    pub(crate) fn close(&self, closing: bool) {
        self.closing.send_replace(closing);
    }

    /// Whether the node is leaving its controller, or about to start over.
    pub(crate) fn closed(&self) -> bool {
        *self.closing.borrow() || *self.over.borrow()
    }

    /// Whether something has the turn, or nothing may begin.
    pub(crate) fn taken(&self) -> bool {
        self.closed() || self.turn.available_permits() == 0
    }

    /// Completes once somebody here leaves the controller.
    async fn left(&self) {
        let mut closing = self.closing.subscribe();
        if closing.wait_for(|closing| *closing).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    fn start_over(&self) {
        self.over.send_replace(true);
    }

    /// Completes once the node is to start over (ADR-0056 D3).
    pub async fn wanted(&self) {
        let mut over = self.over.subscribe();
        if over.wait_for(|over| *over).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

pub(crate) fn busy() -> Response {
    error(
        StatusCode::CONFLICT,
        "switching",
        "this node is changing its role, handing its sources over or restoring a backup",
    )
}

fn internal(why: &str) -> Response {
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", why)
}

/// `409 overridden` when a variable or a flag fixes the role: the next start
/// would undo a switch.
fn fixed_role(node: &Node) -> Option<Response> {
    let settings = node.settings();
    let mut fixed = settings.overrides.iter().filter(|by| by.setting == "role");
    fixed.next_back().map(overridden)
}

/// An invite of another controller than this node, or the refusal.
fn invite_of(node: &Node, code: &str) -> Result<Invite, Box<Response>> {
    let bad = |why: &str| Box::new(error(StatusCode::BAD_REQUEST, "bad_invite", why));
    let invite = Invite::parse(code.trim()).map_err(|e| bad(&e.to_string()))?;
    if invite.public_key == *node.identity.public_key_bytes() {
        return Err(bad("this is an invite of this controller itself"));
    }
    Ok(invite)
}

// ---------------------------------------------------------------- the node itself

/// `POST /system/join` with `become_source` on a controller (ADR-0056 D1, D2).
pub(crate) async fn become_source(node: Arc<Node>, code: String) -> Response {
    // On a task of its own: a client that hangs up doesn't leave it half done
    let done = tokio::spawn(async move { become_source_now(&node, &code).await }).await;
    done.unwrap_or_else(|_| internal("the switch failed"))
}

async fn become_source_now(node: &Arc<Node>, code: &str) -> Response {
    if !HAS_LOCAL_SOURCE {
        // It wouldn't start again as one (ADR-0055 D1)
        return error(
            StatusCode::CONFLICT,
            "controller_only",
            "this controller-only build can't be a source: it has no effect engine",
        );
    }
    let invite = match invite_of(node, code) {
        Ok(invite) => invite,
        Err(refused) => return *refused,
    };
    if let Some(refused) = fixed_role(node) {
        return refused;
    }
    let Some(_turn) = node.switching.begin() else {
        return busy();
    };
    if node.updates.unsettled() {
        // Leaving waits for that (node.rs), and this can as well be done later
        return error(
            StatusCode::CONFLICT,
            "updating",
            "this node is installing a new version or trying it out: try again in a few minutes",
        );
    }
    let target = Target::invited(code.trim(), invite);
    let controller = json!({"id": target.id(), "name": target.name});
    match node.joiner.pair_once(&target, PAIR_WITHIN).await {
        PairedOnce::Paired => {}
        PairedOnce::Rejected => {
            return Json(json!({"controller": controller, "state": "rejected"})).into_response();
        }
        PairedOnce::Unreachable(why) => {
            return error(
                StatusCode::GATEWAY_TIMEOUT,
                "controller_unreachable",
                &format!("the other controller can't be reached, so nothing changed: {why}"),
            );
        }
    }
    let (writer, owner) = (Arc::clone(node), target.as_owner());
    let written = tokio::task::spawn_blocking(move || belong_to(&writer, &owner)).await;
    if let Err(why) = written.unwrap_or_else(|_| Err("the write failed".into())) {
        log::error!("the node stays a controller: {why}");
        node.switching.close(false);
        // Its screen capture goes on, once somebody here allows it again
        node.refresh_engine();
        return internal(
            "this node can't save the switch and stays a controller; unpair it on the other one",
        );
    }
    log::info!(
        "becoming a source of controller {}: starting over",
        fingerprint(&target.id())
    );
    node.switching.start_over();
    Json(json!({"controller": controller, "state": "connected"})).into_response()
}

/// Writes that this controller is a source of `owner` from its next start on;
/// what can't be written whole is taken back.
fn belong_to(node: &Node, owner: &Value) -> Result<(), String> {
    // First: nothing starts a capture any more, whose consent the new owner would get
    node.switching.close(true);
    // Of an owner it had once, if any
    node.kept.forget();
    node.forget_consent();
    let stored = node.secrets.update(|secrets| {
        secrets["pairing"] = json!({"owner": owner, "was_controller": true});
        forget_consent(secrets);
    });
    stored.map_err(|why| why.to_string())?;
    node.set_role("source").inspect_err(|_| {
        if let Err(why) = node.secrets.update(forget_pairing) {
            log::error!("the pairing can't be taken back: {why}");
        }
    })
}

fn forget_pairing(secrets: &mut Value) {
    if let Some(all) = secrets.as_object_mut() {
        all.remove("pairing");
    }
}

/// Removes the consent to capture the screen, which somebody here gave for the
/// controller there was (ADR-0056 D14).
pub(crate) fn forget_consent(secrets: &mut Value) {
    if let Some(all) = secrets.as_object_mut() {
        all.remove("capture");
    }
}

/// Writes `owner` as the owner. True when it is another one than before, whose
/// consent is removed then: the caller forgets it in memory too.
pub(crate) fn set_owner(secrets: &mut Value, owner: Value) -> bool {
    let other = secrets["pairing"]["owner"]["public_key"] != owner["public_key"];
    if !secrets["pairing"].is_object() {
        secrets["pairing"] = json!({});
    }
    secrets["pairing"]["owner"] = owner;
    if other {
        forget_consent(secrets);
    }
    other
}

/// `POST /system/leave` (ADR-0056 D6).
pub async fn leave(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: api::Body,
) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    match api::read_json(body) {
        Ok(body) if body.as_object().is_some_and(serde_json::Map::is_empty) => {}
        Ok(_) => return error(StatusCode::BAD_REQUEST, "bad_body", "the body must be {}"),
        Err(refused) => return *refused,
    }
    if node.role != "source" {
        return error(
            StatusCode::CONFLICT,
            "not_a_source",
            "this node is a controller already",
        );
    }
    if let Some(refused) = fixed_role(&node) {
        return refused;
    }
    // On a task of its own: a client that hangs up doesn't leave it half done
    let done = tokio::spawn(async move { leave_now(&node).await }).await;
    done.unwrap_or_else(|_| internal("leaving the controller failed"))
}

/// Leaves the controller, whatever that one is doing: from here on it isn't
/// obeyed, and a handover it asked for gives up its turn.
async fn leave_now(node: &Arc<Node>) -> Response {
    node.switching.close(true);
    node.joiner.trust_nobody();
    node.rest();
    let _turn = Arc::clone(&node.switching.turn).acquire_owned().await;
    if *node.switching.over.borrow() {
        // Released, or left by an earlier click
        return StatusCode::NO_CONTENT.into_response();
    }
    // A join request that was just approved must not pair the node again
    node.joiner.asking.stop().await;
    let writer = Arc::clone(node);
    let left = tokio::task::spawn_blocking(move || {
        writer.forget_consent();
        let forgotten = writer.secrets.update(|secrets| {
            forget_pairing(secrets);
            forget_consent(secrets);
        });
        // Again: a link made meanwhile was for the pairing as it was
        writer.joiner.trust_nobody();
        writer.forget_config();
        forgotten.map_err(|why| why.to_string())?;
        writer.set_role("controller")
    });
    if let Err(why) = left
        .await
        .unwrap_or_else(|_| Err("the write failed".into()))
    {
        log::error!("the node stays a source: {why}");
        node.switching.close(false);
        // Links again if the pairing is still there
        node.joiner.start_over();
        return internal("this can't be saved, so the node stays a source: try again");
    }
    log::info!("left the controller: starting over as one");
    node.switching.start_over();
    StatusCode::NO_CONTENT.into_response()
}

// ---------------------------------------------------------------- a source and its owner

/// What a source does once its answer to the old owner is out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    /// Links by the pairing it has now, if any.
    LinkAgain,
    /// Starts over as the controller it was.
    BeController,
}

pub(crate) fn move_on(node: &Node, left: Left) {
    match left {
        Left::LinkAgain => node.joiner.start_over(),
        Left::BeController => node.switching.start_over(),
    }
}

/// Changes the pairing, off the async threads, if the controller with the key
/// `from` is still the owner. That one isn't obeyed any more from before the
/// write on, and its configuration is forgotten after it.
async fn let_go<R: Send + 'static>(
    node: &Arc<Node>,
    from: &[u8; 32],
    change: impl FnOnce(&mut Value) -> R + Send + 'static,
) -> Result<R, RpcError> {
    let gone = || refusal(NOT_AVAILABLE, "another controller owns this source");
    let (node, from) = (Arc::clone(node), *from);
    let done = tokio::task::spawn_blocking(move || {
        if !node.joiner.if_trusted(&from, || ()) {
            return Err(gone());
        }
        node.joiner.trust_nobody();
        node.forget_consent();
        let key = URL_SAFE_NO_PAD.encode(from);
        let mut changed = None;
        let stored = node.secrets.update(|secrets| {
            if secrets["pairing"]["owner"]["public_key"] == key.as_str() {
                changed = Some(change(secrets));
                forget_consent(secrets);
            }
        });
        // Again: a link made meanwhile was for the pairing as it was
        node.joiner.trust_nobody();
        match (stored, changed) {
            (Ok(()), Some(changed)) => {
                node.forget_config();
                Ok(changed)
            }
            (Ok(()), None) => {
                // The file names another owner than the link: go by the file
                node.joiner.start_over();
                Err(gone())
            }
            (Err(why), _) => {
                log::error!("the source stays with its controller: {why}");
                // It missed what that one sent meanwhile: a new link brings it
                node.joiner.start_over();
                Err(refusal(NOT_AVAILABLE, "the source can't save this"))
            }
        }
    });
    let failed = |_| Err(refusal(NOT_AVAILABLE, "the source can't save this"));
    done.await.unwrap_or_else(failed)
}

/// `pair.with {invite}` from the controller with the key `from` (ADR-0056 D9,
/// D10): the invite's controller becomes the owner, once it has this source.
pub(crate) async fn pair_with(
    node: &Arc<Node>,
    from: &[u8; 32],
    params: &Value,
) -> Result<Left, RpcError> {
    let invalid = |why: &str| refusal(INVALID_PARAMS, why);
    let code = params["invite"].as_str().unwrap_or_default().trim();
    let invite = Invite::parse(code).map_err(|error| invalid(&error.to_string()))?;
    if invite.public_key == *from || invite.public_key == *node.identity.public_key_bytes() {
        return Err(invalid("the invite is of the wrong controller"));
    }
    let Some(_turn) = node.switching.begin() else {
        return Err(refusal(NOT_AVAILABLE, "the source is changing already"));
    };
    if !node.joiner.if_trusted(from, || ()) {
        return Err(refusal(
            NOT_AVAILABLE,
            "another controller owns this source",
        ));
    }
    let target = Target::invited(code, invite);
    let paired = tokio::select! {
        // Whoever is at this computer comes first
        () = node.switching.left() => {
            return Err(refusal(NOT_AVAILABLE, "the source is leaving its controller"));
        }
        paired = node.joiner.pair_once(&target, PAIR_WITHIN) => paired,
    };
    match paired {
        PairedOnce::Paired => {}
        PairedOnce::Rejected => {
            let why =
                "the new controller refused the invite: it was used, has expired or isn't known";
            return Err(refusal(NOT_AVAILABLE, why));
        }
        PairedOnce::Unreachable(why) => {
            let why = format!("the new controller can't be reached: {why}");
            return Err(refusal(NOT_AVAILABLE, &why));
        }
    }
    let owner = target.as_owner();
    let_go(node, from, move |secrets| {
        // Whether it was a controller stays; an invite of the old owner doesn't
        secrets["pairing"]["owner"] = owner;
        if let Some(pairing) = secrets["pairing"].as_object_mut() {
            pairing.remove("invite");
        }
    })
    .await?;
    log::info!(
        "controller {} handed this source over to {}",
        fingerprint(&node_id(from)),
        fingerprint(&target.id())
    );
    Ok(Left::LinkAgain)
}

/// `pair.remove {controller_id}` from the controller with the key `from`
/// (ADR-0056 D7): it releases this source.
pub(crate) async fn pair_remove(
    node: &Arc<Node>,
    from: &[u8; 32],
    params: &Value,
) -> Result<Left, RpcError> {
    if params["controller_id"] != node_id(from).as_str() {
        return Err(refusal(INVALID_PARAMS, "a controller only removes itself"));
    }
    let Some(_turn) = node.switching.begin() else {
        return Err(refusal(NOT_AVAILABLE, "the source is changing already"));
    };
    let was_controller = let_go(node, from, |secrets| {
        let was = secrets["pairing"]["was_controller"] == true;
        forget_pairing(secrets);
        was
    })
    .await?;
    log::info!(
        "controller {} released this source",
        fingerprint(&node_id(from))
    );
    if !was_controller {
        return Ok(Left::LinkAgain);
    }
    if fixed_role(node).is_some() {
        log::warn!("this node was a controller, but a variable or a flag makes it a source");
        return Ok(Left::LinkAgain);
    }
    let writer = Arc::clone(node);
    let written = tokio::task::spawn_blocking(move || writer.set_role("controller")).await;
    match written.unwrap_or_else(|_| Err("the write failed".into())) {
        Ok(()) => {
            log::info!("starting over as the controller it was");
            Ok(Left::BeController)
        }
        Err(why) => {
            log::error!("the node stays a source without a controller: {why}");
            Ok(Left::LinkAgain)
        }
    }
}

// ---------------------------------------------------------------- a controller's sources

/// Tells a linked source that it is about to be unpaired (ADR-0056 D7). One
/// that doesn't hear it is refused when it links again.
pub(crate) async fn release(node: &Node, id: &str) {
    let Some(link) = node.sources.link(id).filter(SourceLink::linked) else {
        return;
    };
    let params = json!({"controller_id": node.identity.node_id()});
    let told = link.request_within(RELEASE_WITHIN, "pair.remove", params);
    if told.await.is_err() {
        log::info!("source {} didn't confirm its release", fingerprint(id));
    }
}

/// `POST /sources/handover` (ADR-0056 D8).
pub async fn hand_over(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: api::Body,
) -> Response {
    // Nobody can take it back from afar, so an admin's key isn't enough
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    if node.role != "controller" {
        return source_links::not_a_controller(StatusCode::CONFLICT);
    }
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let code = match body.as_object() {
        Some(fields) if fields.len() == 1 => fields.get("code").and_then(Value::as_str),
        _ => None,
    };
    let Some(code) = code.map(|code| code.trim().to_owned()) else {
        let why = "the body must be {\"code\": \"folo://join?...\"}";
        return error(StatusCode::BAD_REQUEST, "bad_body", why);
    };
    if let Err(refused) = invite_of(&node, &code) {
        return *refused;
    }
    // A source that has moved is written down also when the client hangs up
    let done = tokio::spawn(async move {
        let Some(_turn) = node.switching.begin() else {
            return busy();
        };
        let document = node.store.get(Doc::Sources);
        let paired = api::list(&document, SOURCES).iter().filter(|source| {
            source["id"] != LOCAL_SOURCE
                && source["public_key"].as_str().is_some_and(|k| !k.is_empty())
        });
        let moves = paired.map(|source| hand_one_over(&node, source, &code));
        let sources = join_all(moves).await;
        Json(json!({"sources": sources})).into_response()
    });
    done.await
        .unwrap_or_else(|_| internal("handing the sources over failed"))
}

/// Hands one source over; returns its item of `HandedOverSources`.
async fn hand_one_over(node: &Arc<Node>, source: &Value, code: &str) -> Value {
    let id = source["id"].as_str().unwrap_or_default();
    let said = |state: &str, message: Option<&str>| {
        let mut item = json!({"id": id, "name": source["name"], "state": state});
        if let Some(message) = message {
            item["message"] = json!(message.chars().take(MAX_MESSAGE).collect::<String>());
        }
        item
    };
    let Some(link) = node.sources.link(id).filter(SourceLink::linked) else {
        return said("offline", None);
    };
    let asked = link.request_within(MOVE_WITHIN, "pair.with", json!({"invite": code}));
    match asked.await {
        Ok(_) => {}
        Err(RequestError::Rpc(refused)) if refused.code == METHOD_NOT_FOUND => {
            return said("refused", Some("its FOLO is too old to be handed over"));
        }
        Err(RequestError::Rpc(refused)) => return said("refused", Some(&refused.message)),
        Err(RequestError::Offline | RequestError::Timeout) => {
            return said("failed", Some("it didn't answer, and may have moved"));
        }
    }
    log::info!("handed source {} over", fingerprint(id));
    let (writer, own) = (Arc::clone(node), id.to_owned());
    let written = tokio::task::spawn_blocking(move || source_links::forget_key(&writer, &own));
    match written.await {
        Ok(Ok(())) => {}
        // It won't come back by itself, so this is only untidy
        Ok(Err(why)) => log::error!("sources.json can't be written yet: {why}"),
        Err(_) => log::error!("the key of a source that moved can't be removed"),
    }
    said("handed_over", None)
}

#[cfg(test)]
mod tests {
    use folo_identity::Identity;
    use folo_pairing::invite::Invites;

    use super::*;

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("folo-switch-{}", folo_store::new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn code_of(controller: &Identity) -> String {
        let now = std::time::Instant::now();
        let new = Invites::default().issue(1, PAIR_WITHIN, now, 1).unwrap();
        let invite = Invite {
            public_key: *controller.public_key_bytes(),
            addresses: vec!["127.0.0.1:1".into()],
            secret: new.secret,
            expires: new.expires,
            name: "Other".into(),
        };
        invite.code().as_str().to_owned()
    }

    /// Whoever isn't the owner now can't move or release a source, whatever it
    /// says, and nothing is written.
    #[tokio::test]
    async fn only_the_owner_is_obeyed() {
        let dir = Dir::new();
        let node = crate::node::for_tests(&dir.0, "role = \"source\"\n");
        let new = || Identity::generate().unwrap();
        let (owner, stranger, other) = (new(), new(), new());
        let pairing = json!({"owner": {
            "id": owner.node_id(), "name": "TV",
            "public_key": URL_SAFE_NO_PAD.encode(owner.public_key_bytes()),
            "addresses": ["127.0.0.1:1"],
        }, "was_controller": true});
        let stored = pairing.clone();
        node.secrets
            .update(|all| {
                all["pairing"] = stored;
                all["capture"] = json!({"restore_token": "consent"});
            })
            .unwrap();
        let before = node.joiner.departures();
        assert!(node.joiner.trust(owner.public_key_bytes(), before));
        let release = |of: &Identity| json!({"controller_id": of.node_id()});

        let from = stranger.public_key_bytes();
        for claimed in [&stranger, &owner] {
            let refused = pair_remove(&node, from, &release(claimed)).await;
            assert!(refused.is_err());
        }
        let invite = json!({"invite": code_of(&other)});
        assert_eq!(
            pair_with(&node, from, &invite).await.unwrap_err().code,
            NOT_AVAILABLE
        );
        // Nor can the owner release it for another, or hand it over to itself
        let from = owner.public_key_bytes();
        for (params, removes) in [
            (release(&other), true),
            (json!({}), true),
            (json!({"invite": code_of(&owner)}), false),
            (json!({"invite": code_of(&node.identity)}), false),
            (json!({"invite": "folo://join?v=1"}), false),
            (json!({}), false),
        ] {
            let refused = if removes {
                pair_remove(&node, from, &params).await
            } else {
                pair_with(&node, from, &params).await
            };
            assert_eq!(refused.unwrap_err().code, INVALID_PARAMS);
        }
        assert_eq!(node.secrets.read()["pairing"], pairing);
        assert_eq!(node.secrets.read()["capture"]["restore_token"], "consent");

        assert_eq!(
            pair_remove(&node, from, &release(&owner)).await.unwrap(),
            Left::BeController
        );
        assert!(node.secrets.read().get("pairing").is_none());
        assert!(
            node.secrets.read().get("capture").is_none(),
            "nor the consent"
        );
        let settings = std::fs::read_to_string(dir.0.join("node.toml")).unwrap();
        assert_eq!(settings, "role = \"controller\"\n");
        // It isn't the owner any more
        assert!(!node.joiner.if_trusted(from, || panic!("it was obeyed")));
        assert!(!node.joiner.trust(from, before), "nor by an older link");
        assert!(pair_remove(&node, from, &release(&owner)).await.is_err());
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
    }

    /// The owner keeps the source busy with a handover that goes nowhere:
    /// whoever is at the source leaves all the same, and at once.
    #[tokio::test]
    async fn leaving_wins_over_a_handover() {
        let dir = Dir::new();
        let node = crate::node::for_tests(&dir.0, "role = \"source\"\n");
        let owner = Identity::generate().unwrap();
        let key = *owner.public_key_bytes();
        let pairing = json!({"owner": {
            "id": owner.node_id(), "public_key": URL_SAFE_NO_PAD.encode(key),
            "addresses": ["127.0.0.1:1"],
        }});
        node.secrets.update(|all| all["pairing"] = pairing).unwrap();
        assert!(node.joiner.trust(&key, node.joiner.departures()));
        let (busy, params) = (
            Arc::clone(&node),
            json!({"invite": code_of(&Identity::generate().unwrap())}),
        );
        let handover = tokio::spawn(async move { pair_with(&busy, &key, &params).await });
        while node.switching.turn.available_permits() > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let peer = ConnectInfo("127.0.0.1:5000".parse().unwrap());
        let left = leave(State(Arc::clone(&node)), peer, Ok("{}".into()));
        let left = tokio::time::timeout(Duration::from_secs(3), left).await;
        assert_eq!(left.expect("at once").status(), StatusCode::NO_CONTENT);
        assert!(handover.await.unwrap().is_err());
        assert!(node.secrets.read().get("pairing").is_none());
        assert!(node.switching.begin().is_none(), "nothing begins after it");
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
    }

    /// Consent is for one controller: another owner doesn't get it, and an
    /// invite of the same one doesn't cost it.
    #[test]
    fn another_owner_gets_no_consent() {
        let of = |key: &str| json!({"id": key, "public_key": key});
        let mut secrets = json!({"capture": {"restore_token": "t"}});
        assert!(set_owner(&mut secrets, of("a")), "the first one");
        assert!(secrets.get("capture").is_none());
        secrets["capture"] = json!({"restore_token": "t"});
        assert!(!set_owner(&mut secrets, of("a")));
        assert_eq!(secrets["capture"]["restore_token"], "t");
        assert!(set_owner(&mut secrets, of("b")));
        assert!(secrets.get("capture").is_none());
        assert_eq!(secrets["pairing"], json!({"owner": of("b")}));
    }
}
