//! `/ingest/tokens` (RB-16 step 8, ADR-0050 D3 and D4,
//! docs/specs/client-api.md#external-surface-ingest): listing, making and
//! revoking ingest tokens. A token is in the answer that makes it and nowhere
//! else.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use folo_protocol::generated::IngestTokenRequest;
use folo_store::Doc;
use serde_json::{Value, json};

use crate::access::{self, IngestKind};
use crate::api::{self, INGEST_TOKENS, Refused};
use crate::ingest::REVOKED;
use crate::node::Node;
use crate::server::error;

/// Surfaces of a token (`IngestToken` in specs/schema/clients.json).
const MOST_SURFACES: usize = 16;
/// Sources of a surface (`Surface.sources` in specs/schema/zones.json).
const MOST_SOURCES: usize = 32;

/// A token as the API shows it: without its hash.
fn info(node: &Node, token: &Value) -> Value {
    let mut info = json!({});
    for field in ["id", "name", "kind", "surfaces", "created", "last_used"] {
        info[field] = token[field].clone();
    }
    let id = token["id"].as_str().unwrap_or_default();
    info["connected"] = json!(node.ingest.connected(id));
    info
}

pub async fn tokens(State(node): State<Arc<Node>>) -> Json<Value> {
    let document = node.store.get(Doc::Clients);
    let tokens = api::list(&document, INGEST_TOKENS).iter();
    Json(tokens.map(|token| info(&node, token)).collect())
}

pub async fn issue(State(node): State<Arc<Node>>, body: api::Body) -> Response {
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let Ok(request) = serde_json::from_value::<IngestTokenRequest>(body) else {
        return bad_body("the body isn't an IngestTokenRequest");
    };
    let surfaces: Vec<String> = request.surfaces.iter().map(|id| id.to_string()).collect();
    let repeats = |(at, id): (usize, &String)| surfaces[..at].contains(id);
    if surfaces.iter().enumerate().any(repeats) {
        return bad_body("a surface is named twice");
    }
    let kind = if node.role == "controller" {
        if surfaces.is_empty() || surfaces.len() > MOST_SURFACES {
            return bad_body("name 1 to 16 surfaces");
        }
        IngestKind::Surfaces
    } else {
        if !surfaces.is_empty() {
            return bad_body("a source's token has no surfaces: its controller assigns them");
        }
        IngestKind::Local
    };
    let id = format!("ingest-{}", folo_store::new_id());
    // The surfaces first: they have to be there, and an id in their lists that
    // no token has changes nothing
    if kind == IngestKind::Surfaces
        && let Err(refused) = add_source(&node, &id, &surfaces)
    {
        return refused.response();
    }
    match access::issue_ingest(&node, &id, &request.name, kind, &surfaces) {
        Ok((token, key)) => {
            let body = json!({"info": info(&node, &token), "token": key.as_str()});
            (StatusCode::CREATED, Json(body)).into_response()
        }
        Err(refused) => {
            remove_source(&node, &id);
            refused.response()
        }
    }
}

/// `DELETE /ingest/tokens/{id}`: the token first, so nothing can connect with
/// it any more, then its connection, then its place in the priority lists.
pub async fn revoke(State(node): State<Arc<Node>>, Path(id): Path<String>) -> Response {
    let answer = api::delete_item(&node, INGEST_TOKENS, &id);
    if answer.status() == StatusCode::NO_CONTENT {
        node.ingest.end(&id, REVOKED);
        remove_source(&node, &id);
    }
    answer
}

fn bad_body(why: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "bad_body", why)
}

/// The surfaces of the zones document.
fn surfaces_of(zones: &mut Value) -> impl Iterator<Item = &mut Value> {
    let zones = zones["zones"].as_array_mut().into_iter().flatten();
    zones.flat_map(|zone| zone["surfaces"].as_array_mut().into_iter().flatten())
}

/// Puts the source `id` last in the priority of each of these surfaces.
fn add_source(node: &Node, id: &str, surfaces: &[String]) -> Result<(), Refused> {
    node.store.update(Doc::Zones, |document| {
        let mut zones = document.clone();
        let mut found = vec![false; surfaces.len()];
        for surface in surfaces_of(&mut zones) {
            let Some(at) = surfaces
                .iter()
                .position(|own| surface["id"] == own.as_str())
            else {
                continue;
            };
            found[at] = true;
            let Some(sources) = surface["sources"].as_array_mut() else {
                continue;
            };
            if sources.len() >= MOST_SOURCES {
                return Err(Refused::Full);
            }
            sources.push(json!(id));
        }
        if found.contains(&false) {
            return Err(Refused::Absent("surface"));
        }
        Ok(zones)
    })?;
    api::written(node, Doc::Zones);
    Ok(())
}

/// Takes the source `id` out of every surface's priority.
fn remove_source(node: &Node, id: &str) {
    let lists = |zones: &mut Value| {
        surfaces_of(zones).any(|surface| {
            let sources = surface["sources"].as_array();
            sources.is_some_and(|sources| sources.iter().any(|source| source == id))
        })
    };
    if !lists(&mut (*node.store.get(Doc::Zones)).clone()) {
        return;
    }
    let removed = node.store.update(Doc::Zones, |document| {
        let mut zones = document.clone();
        for surface in surfaces_of(&mut zones) {
            if let Some(sources) = surface["sources"].as_array_mut() {
                sources.retain(|source| source != id);
            }
        }
        Ok::<_, folo_store::StoreError>(zones)
    });
    match removed {
        Ok(_) => api::written(node, Doc::Zones),
        // It draws nothing without its token
        Err(error) => log::warn!("{id} stays in the surfaces' sources: {error}"),
    }
}
