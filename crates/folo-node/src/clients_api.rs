//! `/clients` (RB-15 steps 2 and 3, docs/specs/client-api.md#keys-and-sessions):
//! listing, issuing and revoking client keys. A key is in the answer that
//! issues it and nowhere else.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use folo_pairing::connect;
use folo_protocol::generated::{ClientRequest, ClientRequestScope};
use folo_store::Doc;
use serde_json::{Value, json};

use crate::access;
use crate::api::{self, CLIENTS, Refused};
use crate::node::Node;
use crate::server::error;
use crate::source_links;

/// A client as the API shows it: without its key's hash.
fn info(client: &Value) -> Value {
    let mut info = json!({});
    for field in ["id", "name", "scope", "created", "last_used"] {
        info[field] = client[field].clone();
    }
    info
}

pub async fn clients(State(node): State<Arc<Node>>) -> Json<Value> {
    let document = node.store.get(Doc::Clients);
    Json(api::list(&document, CLIENTS).iter().map(info).collect())
}

pub async fn client(State(node): State<Arc<Node>>, Path(id): Path<String>) -> Response {
    let document = node.store.get(Doc::Clients);
    match api::find(&document, CLIENTS, &id) {
        Some(client) => Json(info(client)).into_response(),
        None => Refused::NotFound.response(),
    }
}

pub async fn issue(State(node): State<Arc<Node>>, body: api::Body) -> Response {
    if node.role != "controller" {
        return source_links::not_a_controller(StatusCode::CONFLICT);
    }
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    let Ok(request) = serde_json::from_value::<ClientRequest>(body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't a ClientRequest",
        );
    };
    let addresses = source_links::addresses(&node);
    if addresses.is_empty() {
        return source_links::no_address();
    }
    let scope = match request.scope {
        ClientRequestScope::Control => "control",
        ClientRequestScope::Admin => "admin",
    };
    let (client, key) = match access::issue(&node, &request.name, scope) {
        Ok(issued) => issued,
        Err(refused) => return refused.response(),
    };
    let code = connect::code(&node.name, &addresses, &key, &node.id);
    let body = json!({
        "client": info(&client),
        "key": key.as_str(),
        "connect_code": code.as_str(),
    });
    (StatusCode::CREATED, Json(body)).into_response()
}

pub async fn revoke(State(node): State<Arc<Node>>, Path(id): Path<String>) -> Response {
    api::revoke(node, CLIENTS, id, |_, _| {}).await
}
