//! `/updates` (docs/specs/client-api.md#updates, ADR-0052 D5 to D7, D12, D19).
//! The server has checked the caller's scope: changes need `admin`.

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use serde_json::{Map, Value, json};

use super::kept::Kept;
use super::policy::{Mode, Policy};
use super::table::{Refusal, Row};
use crate::access::Caller;
use crate::api::{self, no_body, read_json};
use crate::node::Node;
use crate::server::error;
use crate::source_links::not_a_controller;

type Shared = State<Arc<Node>>;

impl Refusal {
    fn response(&self) -> Response {
        let (status, message) = match self {
            Self::NotFound => (StatusCode::NOT_FOUND, "no such node"),
            Self::UpToDate => (StatusCode::CONFLICT, "this node has no update"),
            Self::OtherVersion(version) => {
                let body = json!({"error": {
                    "code": self.code(),
                    "message": "this node's update is another version",
                    "details": {"version": version},
                }});
                return (StatusCode::CONFLICT, Json(body)).into_response();
            }
            Self::NotInstallable => (
                StatusCode::CONFLICT,
                "this node doesn't install updates itself",
            ),
            Self::CutsOffSources => (
                StatusCode::CONFLICT,
                "the sources of this controller couldn't link to that version",
            ),
            Self::NotifyOnly => (StatusCode::CONFLICT, "the update policy only shows updates"),
            Self::Installing => (StatusCode::CONFLICT, "the update is being installed"),
        };
        error(status, self.code(), message)
    }
}

fn bad_body(why: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "bad_body", why)
}

/// The members of a body that may be left out, and none but the `known` ones.
fn members(body: api::Body, known: &[&str]) -> Result<Map<String, Value>, api::Refusal> {
    if no_body(&body) {
        return Ok(Map::new());
    }
    match read_json(body)? {
        Value::Object(members) if members.keys().all(|key| known.contains(&key.as_str())) => {
            Ok(members)
        }
        _ => Err(Box::new(bad_body("the body has members it may not have"))),
    }
}

/// Approvals are for a controller, and not while updates are only shown.
fn approving_allowed(node: &Node) -> Result<(), api::Refusal> {
    controller_only(node)?;
    if node.updates.kept.now().policy.mode == Mode::Notify {
        return Err(Box::new(Refusal::NotifyOnly.response()));
    }
    Ok(())
}

/// The version the client showed.
fn shown(members: &Map<String, Value>) -> Result<Option<&str>, api::Refusal> {
    members.get("version").map_or(Ok(None), |version| {
        let text = version.as_str().filter(|text| text.chars().count() <= 32);
        let refused = || Box::new(bad_body("version must be a version"));
        text.map(Some).ok_or_else(refused)
    })
}

/// Changes what is kept, off the async threads; the answer when that fails.
async fn change(
    node: &Arc<Node>,
    change: impl FnOnce(&mut Kept) + Send + 'static,
) -> Result<(), api::Refusal> {
    let work = Arc::clone(node);
    let changed = tokio::task::spawn_blocking(move || work.updates.kept.change(change)).await;
    let why = match changed {
        Ok(Ok(())) => {
            node.updates.wake.notify_one();
            return Ok(());
        }
        Ok(Err(why)) => format!("updates.json can't be written: {why}"),
        Err(_) => "updates.json can't be written".to_owned(),
    };
    log::error!("{why}");
    let status = StatusCode::INTERNAL_SERVER_ERROR;
    Err(Box::new(error(status, "internal", &why)))
}

/// Approves the updates of `rows`, which may be approved.
async fn approve_all(node: &Arc<Node>, who: &str, rows: &[Row]) -> Result<(), api::Refusal> {
    let of = |row: &Row| (row.node.clone(), row.version());
    let approved: Vec<_> = rows.iter().map(of).collect();
    let lines = approved.clone();
    change(node, move |kept| {
        for (id, version) in approved {
            kept.skipped.remove(&id);
            // Approved again before it was tried again: still after that failure
            if let Some(failure) = kept.failed.remove(&id) {
                kept.retried.insert(id.clone(), failure.at);
            }
            kept.approved.insert(id, version);
        }
    })
    .await?;
    for (id, version) in lines {
        node.access
            .audit(&format!("{who} approved FOLO {version} for {id}"));
    }
    Ok(())
}

pub async fn list(State(node): Shared, Extension(caller): Extension<Caller>) -> Json<Value> {
    Json(node.updates.table(&node, caller.admin))
}

pub async fn check(State(node): Shared, body: api::Body) -> Response {
    if let Err(refused) = members(body, &[]) {
        return *refused;
    }
    node.updates.check_all();
    StatusCode::ACCEPTED.into_response()
}

/// An answer, or the one refusing the request.
fn answered(outcome: Result<Response, api::Refusal>) -> Response {
    outcome.unwrap_or_else(|refused| *refused)
}

/// Only a controller decides on updates.
fn controller_only(node: &Node) -> Result<(), api::Refusal> {
    if node.role == "controller" {
        return Ok(());
    }
    Err(Box::new(not_a_controller(StatusCode::CONFLICT)))
}

pub async fn approve(
    State(node): Shared,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    body: api::Body,
) -> Response {
    answered(approve_one(&node, &caller, &id, body).await)
}

async fn approve_one(
    node: &Arc<Node>,
    caller: &Caller,
    id: &str,
    body: api::Body,
) -> Result<Response, api::Refusal> {
    approving_allowed(node)?;
    let members = members(body, &["version"])?;
    let version = shown(&members)?;
    if id == node.id && node.updates.doubts(version) {
        return accept(node, caller, version.unwrap_or_default()).await;
    }
    let row = node.updates.row(node, id).ok_or(Refusal::NotFound);
    let row = row.and_then(|row| row.may_approve(version).map(|()| row));
    let row = row.map_err(|refusal| Box::new(refusal.response()))?;
    approve_all(node, caller.name(), &[row]).await?;
    Ok(StatusCode::ACCEPTED.into_response())
}

/// Approves the version this node runs although it counts as failed, after one
/// slow start say. Its sources may be updated again from then on.
async fn accept(
    node: &Arc<Node>,
    caller: &Caller,
    version: &str,
) -> Result<Response, api::Refusal> {
    let (accepted, own) = (version.to_owned(), node.id.clone());
    change(node, move |kept| {
        kept.failed.remove(&own);
        kept.accepted = accepted;
    })
    .await?;
    node.updates.trust_again();
    let id = &node.id;
    let line = format!(
        "{} approved FOLO {version} for {id} as it runs",
        caller.name()
    );
    node.access.audit(&line);
    Ok(StatusCode::ACCEPTED.into_response())
}

/// The nodes of a request for several, each with the version that was shown.
fn listed(members: &Map<String, Value>) -> Result<Option<Vec<(String, String)>>, api::Refusal> {
    let Some(updates) = members.get("updates") else {
        return Ok(None);
    };
    let text = |value: &Value, longest: usize| {
        let text = value
            .as_str()
            .filter(|text| text.chars().count() <= longest)?;
        Some(text.to_owned())
    };
    let one = |update: &Value| {
        let update = update.as_object().filter(|update| update.len() == 2)?;
        Some((
            text(update.get("node")?, 64)?,
            text(update.get("version")?, 32)?,
        ))
    };
    let updates = updates.as_array().filter(|updates| updates.len() <= 256);
    updates
        .and_then(|updates| updates.iter().map(one).collect::<Option<Vec<_>>>())
        .map(Some)
        .ok_or_else(|| {
            let why = "updates must be a list of at most 256 nodes, each with its version";
            Box::new(bad_body(why))
        })
}

pub async fn approve_several(
    State(node): Shared,
    Extension(caller): Extension<Caller>,
    body: api::Body,
) -> Response {
    answered(approve_listed(&node, &caller, body).await)
}

async fn approve_listed(
    node: &Arc<Node>,
    caller: &Caller,
    body: api::Body,
) -> Result<Response, api::Refusal> {
    approving_allowed(node)?;
    let members = members(body, &["updates"])?;
    let rows = node.updates.rows(node);
    let (mut approved, mut refused) = (Vec::<Row>::new(), Vec::new());
    if let Some(mut updates) = listed(&members)? {
        let mut seen = HashSet::new();
        updates.retain(|(id, _)| seen.insert(id.clone()));
        for (id, version) in updates {
            let row = rows.iter().find(|row| row.node == id);
            let row = row.ok_or(Refusal::NotFound);
            match row.and_then(|row| row.may_approve(Some(&version)).map(|()| row)) {
                Ok(row) => approved.push(row.clone()),
                Err(why) => refused.push(json!({"node": id, "code": why.code()})),
            }
        }
    } else {
        let kept = node.updates.kept.now();
        let may = |row: &Row| row.may_approve(None).is_ok() && !row.set_aside(&kept);
        approved.extend(rows.into_iter().filter(may));
    }
    approve_all(node, caller.name(), &approved).await?;
    let approved: Vec<_> = approved.into_iter().map(|row| row.node).collect();
    let done = json!({"approved": approved, "refused": refused});
    Ok((StatusCode::ACCEPTED, Json(done)).into_response())
}

pub async fn skip(
    State(node): Shared,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    body: api::Body,
) -> Response {
    answered(skip_one(&node, &caller, &id, body).await)
}

async fn skip_one(
    node: &Arc<Node>,
    caller: &Caller,
    id: &str,
    body: api::Body,
) -> Result<Response, api::Refusal> {
    controller_only(node)?;
    members(body, &[])?;
    let row = node.updates.row(node, id).ok_or(Refusal::NotFound);
    let row = row.and_then(|row| row.may_skip().map(|()| row));
    let row = row.map_err(|refusal| Box::new(refusal.response()))?;
    let version = row.version();
    let line = format!("{} skipped FOLO {version} for {id}", caller.name());
    change(node, move |kept| {
        kept.approved.remove(&row.node);
        kept.skipped.insert(row.node, version);
    })
    .await?;
    node.access.audit(&line);
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn policy_of(kept: &Kept) -> Response {
    match serde_json::to_value(&kept.policy) {
        Ok(policy) => Json(policy).into_response(),
        Err(why) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &why.to_string(),
        ),
    }
}

pub async fn policy(State(node): Shared) -> Response {
    answered(controller_only(&node).map(|()| policy_of(&node.updates.kept.now())))
}

pub async fn put_policy(
    State(node): Shared,
    Extension(caller): Extension<Caller>,
    body: api::Body,
) -> Response {
    answered(replace_policy(&node, &caller, body).await)
}

async fn replace_policy(
    node: &Arc<Node>,
    caller: &Caller,
    body: api::Body,
) -> Result<Response, api::Refusal> {
    controller_only(node)?;
    let policy = Policy::read(read_json(body)?).map_err(|why| Box::new(bad_body(&why)))?;
    // Known names, times and a known time zone: nothing a client could make up
    let line = serde_json::to_string(&policy).unwrap_or_default();
    change(node, move |kept| kept.policy = policy).await?;
    node.access.audit(&format!(
        "{} set the update policy to {line}",
        caller.name()
    ));
    Ok(policy_of(&node.updates.kept.now()))
}
