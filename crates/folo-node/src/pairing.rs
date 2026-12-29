//! Pairing from a client (RB-13 step 3): `POST /providers/{id}/hue/pair`
//! (`docs/specs/client-api.md#hue-pairing`).
//!
//! The first request starts a pairing and answers where it is; the next ones follow it. The
//! credentials go to `secrets.json` and nowhere else: no answer and no log line holds them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use folo_protocol::generated::{
    HuePairRequest, HueProbeRequest, HueSettings, ProviderInstance, ProviderInstanceKind,
    ProviderSecrets, ProviderSettings,
};
use folo_provider::{PairFailure, PairRequest};
use folo_provider_hue::endpoint::Endpoint;
use folo_store::{Doc, StoreError};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::api::{Body, PROVIDERS, find, no_body, read_json};
use crate::node::Node;
use crate::server::error;

/// How long a result is kept, for every client that follows the pairing; after it a request
/// starts a new one.
const KEEP_RESULT: Duration = Duration::from_secs(10);
/// A pairing that hasn't ended by now is given up: longer than the wait for the button and the
/// requests around it.
const PAIR_AT_MOST: Duration = Duration::from_secs(90);
/// How often a pairing under way looks whether its instance is still the same.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// A certificate to confirm.
#[derive(Clone)]
struct Certificate {
    sha256: String,
    /// The bridge was trusted before, with another one.
    changed: bool,
}

/// Where a pairing is: a `HuePairing` answer.
#[derive(Clone)]
struct Progress {
    state: &'static str,
    message: String,
    /// While the button is waited for.
    seconds_left: Option<u64>,
    /// The certificate a person has to confirm first.
    certificate: Option<Certificate>,
    /// When it ended.
    ended: Option<Instant>,
}

struct Running {
    /// Where the bridge is asked.
    address: String,
    progress: watch::Receiver<Progress>,
    task: JoinHandle<()>,
}

/// The pairings of the node, at most one for each instance.
#[derive(Default)]
pub struct Pairings {
    running: Mutex<HashMap<String, Running>>,
    /// Held while keys are saved and while an instance is deleted, so that a pairing can't
    /// save the keys of an instance just deleted.
    saving: Mutex<()>,
    /// One probe at a time: it isn't made for looking around a network.
    probing: tokio::sync::Mutex<()>,
}

impl Pairings {
    fn running(&self) -> MutexGuard<'_, HashMap<String, Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn saving(&self) -> MutexGuard<'_, ()> {
        self.saving.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the pairing of a deleted instance and forgets its result.
    pub(crate) fn end(&self, id: &str) {
        if let Some(pairing) = self.running().remove(id) {
            pairing.task.abort();
        }
    }

    /// Stops every pairing, as the node stops.
    pub fn stop(&self) {
        for (_, pairing) in self.running().drain() {
            pairing.task.abort();
        }
    }
}

/// The instance `id` as stored, when it is a Hue one.
fn hue_instance(node: &Node, id: &str) -> Option<ProviderInstance> {
    let document = node.store.get(Doc::Providers);
    find(&document, PROVIDERS, id)
        .and_then(|raw| folo_provider::instance_of(raw).ok())
        .filter(|i| i.kind == ProviderInstanceKind::Hue)
}

fn hue_settings(instance: &ProviderInstance) -> Option<&HueSettings> {
    match &instance.settings {
        ProviderSettings::HueSettings(settings) => Some(settings),
        _ => None,
    }
}

/// The instance with the bridge at `address`, when the settings take it.
fn moved(instance: &ProviderInstance, address: &str) -> Option<ProviderInstance> {
    Endpoint::parse(address).ok()?;
    let mut moved = instance.clone();
    if let ProviderSettings::HueSettings(settings) = &mut moved.settings {
        settings.address = address.trim().parse().ok()?;
    }
    Some(moved)
}

/// The Hue instances with the bridge `bridge_id`, by id.
fn instances_of(node: &Node, bridge_id: &str) -> Vec<String> {
    let document = node.store.get(Doc::Providers);
    let all = document["providers"].as_array().into_iter().flatten();
    all.filter_map(|raw| folo_provider::instance_of(raw).ok())
        .filter(|i| hue_settings(i).is_some_and(|s| s.bridge_id.eq_ignore_ascii_case(bridge_id)))
        .map(|i| i.id.as_str().to_owned())
        .collect()
}

fn has_keys(node: &Node, id: &str) -> bool {
    let held = node.secrets.credentials(id);
    held.is_some_and(|held| held.app_key.is_some())
}

/// Whether the instance is stored as it was when its pairing started.
fn unchanged(node: &Node, instance: &ProviderInstance) -> bool {
    hue_instance(node, &instance.id).is_some_and(|now| {
        serde_json::to_value(&now.settings).ok() == serde_json::to_value(&instance.settings).ok()
    })
}

/// Keeps the credentials and the certificate they came with in place of the old ones, and makes
/// the instance's provider again with them. `paired` is the instance `stored` at the address it
/// was paired at. The keys come first: they are good for no other certificate, wherever they go.
fn keep(
    node: &Node,
    stored: &ProviderInstance,
    paired: &ProviderInstance,
    held: &ProviderSecrets,
) -> Result<(), String> {
    let id = paired.id.as_str();
    let settings = hue_settings(paired).ok_or("the instance has no Hue settings")?;
    let mut others = instances_of(node, &settings.bridge_id);
    others.retain(|other| other != id && has_keys(node, other));
    node.secrets
        .keep_pairing(id, &settings.bridge_id, held, &others)
        .map_err(|error| format!("the credentials can't be written to secrets.json: {error}"))?;
    // Read back: the bridge gives them once
    let written = node.secrets.read();
    let kept = serde_json::to_value(held).unwrap_or_default();
    let all = kept.as_object().is_some_and(|kept| {
        kept.iter()
            .all(|(key, value)| written["providers"][id][key] == *value)
    });
    if !all {
        return Err("the credentials can't be written to secrets.json: see the log".into());
    }
    let address = &settings.address;
    if hue_settings(stored).is_none_or(|old| old.address != *address) {
        node.store
            .update(Doc::Providers, |document| {
                let mut document = document.clone();
                let all = document["providers"].as_array_mut();
                if let Some(raw) = all.and_then(|all| all.iter_mut().find(|raw| raw["id"] == id)) {
                    raw["settings"]["address"] = json!(address.as_str());
                }
                Ok::<_, StoreError>(document)
            })
            .map_err(|error| format!("paired, but the new address can't be saved: {error}"))?;
        crate::api::written(node, Doc::Providers);
    }
    node.output.renew(node, id);
    // One that lost its keys must stop using them
    for other in others.iter().filter(|other| !has_keys(node, other)) {
        node.output.renew(node, other);
    }
    Ok(())
}

/// Pairs `target`, which is `instance` as stored but for its address, telling `progress` how it
/// goes.
async fn pair(
    node: Arc<Node>,
    instance: ProviderInstance,
    target: ProviderInstance,
    certificate: Option<String>,
    elsewhere: bool,
    progress: watch::Sender<Progress>,
) {
    let id = instance.id.as_str().to_owned();
    let request = PairRequest {
        device_name: node.name.clone(),
        certificate_sha256: certificate,
        elsewhere,
        paired_before: hue_settings(&target).is_some_and(|settings| {
            let all = instances_of(&node, &settings.bridge_id);
            all.iter().any(|id| has_keys(&node, id))
        }),
    };
    let (waiting, mut told) = mpsc::channel(1);
    let changed = || PairFailure::Failed("the instance changed while pairing: pair again".into());
    let result = match node.output.registry().pair(&target, request, waiting) {
        Some(mut pairing) => {
            let mut look = tokio::time::interval(LOOK_EVERY);
            let deadline = tokio::time::sleep(PAIR_AT_MOST);
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    Some(waiting) = told.recv() => {
                        progress.send_replace(Progress {
                            state: "waiting",
                            message: waiting.message,
                            seconds_left: Some(waiting.seconds_left),
                            certificate: None,
                            ended: None,
                        });
                    }
                    result = &mut pairing => break result,
                    // Deleted or pointed elsewhere: the bridge isn't asked any more
                    _ = look.tick() => if !unchanged(&node, &instance) {
                        break Err(changed());
                    },
                    () = &mut deadline => break Err(PairFailure::Failed(
                        "pairing took too long: pair again".into(),
                    )),
                }
            }
        }
        None => Err(PairFailure::Failed(
            "this node can't pair Hue bridges".into(),
        )),
    };
    let result = result.and_then(|held| {
        let _saving = node.pairings.saving();
        if !unchanged(&node, &instance) {
            return Err(changed());
        }
        keep(&node, &instance, &target, &held).map_err(PairFailure::Failed)
    });
    let mut certificate = None;
    let (state, message) = match result {
        Ok(()) => ("paired", "Paired".to_owned()),
        Err(PairFailure::TimedOut) => (
            "timeout",
            "The link button wasn't pressed in time".to_owned(),
        ),
        Err(PairFailure::Unconfirmed {
            message,
            certificate_sha256,
            changed,
        }) => {
            certificate = Some(Certificate {
                sha256: certificate_sha256,
                changed,
            });
            ("failed", message)
        }
        Err(PairFailure::Failed(why)) => ("failed", why),
    };
    log::info!("provider {id}: pairing: {state}");
    progress.send_replace(Progress {
        state,
        // The contract's limit
        message: message.chars().take(500).collect(),
        seconds_left: None,
        certificate,
        ended: Some(Instant::now()),
    });
}

/// What a `HuePairRequest` says: the certificate it confirms, and where the bridge is.
#[derive(Default)]
struct Wanted {
    certificate: Option<String>,
    address: Option<String>,
}

/// Reads a `HuePairRequest`; the body may be empty.
fn wanted_of(body: Body) -> Result<Wanted, Box<Response>> {
    if no_body(&body) {
        return Ok(Wanted::default());
    }
    let request = read_json(body)?;
    // The contract's own rules; serde would read a struct from an array too, and a null as absent
    let texts = |request: &Value| {
        let fields = request.as_object();
        fields.is_some_and(|fields| fields.values().all(Value::is_string))
    };
    let wanted = Some(request)
        .filter(texts)
        .and_then(|request| serde_json::from_value::<HuePairRequest>(request).ok())
        .map(|request| Wanted {
            certificate: request
                .certificate_sha256
                .map(|text| text.as_str().to_owned()),
            address: request.address.map(|text| text.as_str().to_owned()),
        });
    wanted.ok_or_else(|| {
        Box::new(error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't a HuePairRequest",
        ))
    })
}

/// `POST /providers/{id}/hue/pair`: starts the instance's pairing, or says where it is.
pub async fn hue_pair(
    State(node): State<Arc<Node>>,
    Path(id): Path<String>,
    body: Body,
) -> Response {
    let Wanted {
        certificate,
        address,
    } = match wanted_of(body) {
        Ok(wanted) => wanted,
        Err(refused) => return *refused,
    };
    let Some(instance) = hue_instance(&node, &id) else {
        return error(StatusCode::NOT_FOUND, "not_found", "no such Hue provider");
    };
    if node.role != "controller" {
        return error(
            StatusCode::CONFLICT,
            "provider_disabled",
            "the controller is dormant in the source role",
        );
    }
    let target = match &address {
        None => Some(instance.clone()),
        Some(address) => moved(&instance, address),
    };
    let Some(target) = target else {
        return error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't a HuePairRequest",
        );
    };
    let at = hue_settings(&target).map_or_else(String::new, |s| s.address.as_str().to_owned());
    let mut progress = {
        let mut running = node.pairings.running();
        // Without an address the request is about the pairing there is
        let elsewhere = address.is_some() && running.get(&id).is_some_and(|p| p.address != at);
        let current = running
            .get(&id)
            .map(|p| (p.progress.borrow().ended, p.task.is_finished()));
        // A pairing under way is followed; so is a fresh result, unless this request confirms a
        // certificate, which asks for a new try
        let follow = !elsewhere
            && current.is_some_and(|(ended, finished)| match ended {
                Some(at) => certificate.is_none() && at.elapsed() < KEEP_RESULT,
                // A task that ended without a result is over
                None => !finished,
            });
        if !follow {
            let (tell, progress) = watch::channel(Progress {
                state: "waiting",
                message: "Asking the bridge".into(),
                seconds_left: None,
                certificate: None,
                ended: None,
            });
            let given = address.is_some();
            let paired = pair(
                Arc::clone(&node),
                instance,
                target,
                certificate,
                given,
                tell,
            );
            let new = Running {
                address: at,
                progress,
                task: tokio::spawn(paired),
            };
            if let Some(old) = running.insert(id.clone(), new) {
                old.task.abort();
            }
        }
        running[&id].progress.clone()
    };
    // The first answer says more than "asking": the button to press, or what is wrong
    if progress.borrow().message == "Asking the bridge" {
        let _ = tokio::time::timeout(Duration::from_secs(10), progress.changed()).await;
    }
    let now = progress.borrow().clone();
    let mut answer = json!({"state": now.state, "message": now.message});
    if let Some(seconds) = now.seconds_left {
        answer["seconds_left"] = json!(seconds);
    }
    if let Some(certificate) = now.certificate {
        answer["certificate_sha256"] = json!(certificate.sha256);
        answer["certificate_changed"] = json!(certificate.changed);
    }
    Json(answer).into_response()
}

/// The instance a `HueProbeRequest` describes, to be probed and not stored. Its address is held
/// to the contract's pattern, which is narrower than an instance's settings.
fn candidate_of(body: Body) -> Result<ProviderInstance, Box<Response>> {
    let request = read_json(body)?;
    let asked = Some(request)
        .filter(Value::is_object)
        .and_then(|request| serde_json::from_value::<HueProbeRequest>(request).ok());
    let address = asked.as_ref().map(|asked| asked.address.as_str());
    let candidate = address.and_then(|address| {
        folo_provider::instance_of(&json!({
            "id": "probe", "kind": "hue", "name": "Hue bridge",
            "settings": {"kind": "hue", "address": address},
        }))
        .ok()
    });
    candidate.ok_or_else(|| {
        Box::new(error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't a HueProbeRequest with the address of a bridge",
        ))
    })
}

/// `POST /providers/hue/probe`: which bridge says it is at an address, for a person to confirm.
/// It stores nothing, and pairing believes nothing of it.
pub async fn hue_probe(State(node): State<Arc<Node>>, body: Body) -> Response {
    let candidate = match candidate_of(body) {
        Ok(candidate) => candidate,
        Err(refused) => return *refused,
    };
    if node.role != "controller" {
        return error(
            StatusCode::CONFLICT,
            "provider_disabled",
            "the controller is dormant in the source role",
        );
    }
    let Some(asked) = node.output.registry().probe(&candidate) else {
        return error(
            StatusCode::NOT_IMPLEMENTED,
            "not_implemented",
            "this node can't ask Hue bridges",
        );
    };
    let _turn = node.pairings.probing.lock().await;
    match asked.await {
        Ok(bridge) => Json(json!(bridge)).into_response(),
        Err(why) => error(StatusCode::BAD_GATEWAY, "provider_error", why.message()),
    }
}
