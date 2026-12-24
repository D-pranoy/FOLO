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
    ProviderInstance, ProviderInstanceKind, ProviderSecrets, ProviderSettings,
};
use folo_provider::{PairFailure, PairRequest};
use folo_provider_hue::endpoint::Endpoint;
use folo_store::Doc;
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

/// Whether the instance is stored as it was when its pairing started.
fn unchanged(node: &Node, instance: &ProviderInstance) -> bool {
    hue_instance(node, &instance.id).is_some_and(|now| {
        serde_json::to_value(&now.settings).ok() == serde_json::to_value(&instance.settings).ok()
    })
}

/// Keeps the credentials and the certificate they came with in place of the old ones, and makes
/// the instance's provider again with them.
fn keep(node: &Node, instance: &ProviderInstance, held: &ProviderSecrets) -> Result<(), String> {
    let id = instance.id.as_str();
    let ProviderSettings::HueSettings(settings) = &instance.settings else {
        return Err("the instance has no Hue settings".into());
    };
    node.secrets
        .keep_pairing(id, &settings.bridge_id, held)
        .map_err(|error| format!("the credentials can't be written to secrets.json: {error}"))?;
    // Read back: the bridge gives them once
    let stored = node.secrets.read();
    let kept = serde_json::to_value(held).unwrap_or_default();
    let all = kept.as_object().is_some_and(|kept| {
        kept.iter()
            .all(|(key, value)| stored["providers"][id][key] == *value)
    });
    if !all {
        return Err("the credentials can't be written to secrets.json: see the log".into());
    }
    node.output.renew(node, id);
    Ok(())
}

/// Pairs `instance`, telling `progress` how it goes.
async fn pair(
    node: Arc<Node>,
    instance: ProviderInstance,
    certificate: Option<String>,
    progress: watch::Sender<Progress>,
) {
    let id = instance.id.as_str().to_owned();
    let request = PairRequest {
        device_name: node.name.clone(),
        certificate_sha256: certificate,
        paired_before: node
            .secrets
            .credentials(&id)
            .is_some_and(|held| held.app_key.is_some()),
    };
    let (waiting, mut told) = mpsc::channel(1);
    let changed = || PairFailure::Failed("the instance changed while pairing: pair again".into());
    let result = match node.output.registry().pair(&instance, request, waiting) {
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
        keep(&node, &instance, &held).map_err(PairFailure::Failed)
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

/// The certificate a `HuePairRequest` confirms; the body may be empty.
fn certificate_of(body: Body) -> Result<Option<String>, Box<Response>> {
    if no_body(&body) {
        return Ok(None);
    }
    let request = read_json(body)?;
    let certificate = request.as_object().and_then(|fields| {
        let known = fields.keys().all(|key| key == "certificate_sha256");
        let value = fields.get("certificate_sha256");
        let text = value.map(Value::as_str);
        match (known, text) {
            (true, None) => Some(None),
            // The contract counts characters, not bytes
            (true, Some(Some(text))) if text.chars().count() <= 95 => Some(Some(text.to_owned())),
            _ => None,
        }
    });
    certificate.ok_or_else(|| {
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
    let certificate = match certificate_of(body) {
        Ok(certificate) => certificate,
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
    let mut progress = {
        let mut running = node.pairings.running();
        let current = running
            .get(&id)
            .map(|p| (p.progress.borrow().ended, p.task.is_finished()));
        // A pairing under way is followed; so is a fresh result, unless this request confirms a
        // certificate, which asks for a new try
        let follow = current.is_some_and(|(ended, finished)| match ended {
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
            let task = tokio::spawn(pair(Arc::clone(&node), instance, certificate, tell));
            running.insert(id.clone(), Running { progress, task });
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

/// A probe that hasn't ended by now is given up: a client waits no longer than 30 s.
const PROBE_AT_MOST: Duration = Duration::from_secs(20);

/// The instance a `HueProbeRequest` describes, to be probed and not stored. Its address is held
/// to what an instance's settings and [`Endpoint`] take.
fn candidate_of(body: Body) -> Result<ProviderInstance, Box<Response>> {
    let request = read_json(body)?;
    let address = request
        .as_object()
        .filter(|fields| fields.len() == 1)
        .and_then(|fields| fields.get("address"))
        .and_then(Value::as_str)
        .filter(|address| Endpoint::parse(address).is_ok());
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
    match tokio::time::timeout(PROBE_AT_MOST, asked).await {
        Ok(Ok(bridge)) => Json(json!(bridge)).into_response(),
        Ok(Err(why)) => {
            // Some of it may be the device's own words
            let why: String = why.to_string().chars().take(500).collect();
            error(StatusCode::BAD_GATEWAY, "provider_error", &why)
        }
        Err(_) => error(
            StatusCode::BAD_GATEWAY,
            "provider_error",
            "the bridge took too long to answer",
        ),
    }
}
