//! `PUT /system` (RB-15 step 1, ADR-0044 D8): remote access, written to
//! `node.toml` and applied as `folo reload` does.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use folo_pairing::invite::address;
use folo_protocol::generated::SystemSettings;
use folo_settings::Override;
use serde_json::{Value, json};

use crate::api::{self, IfMatch, Refusal, Refused};
use crate::node::{Node, NotSet};
use crate::server::error;

/// `409 overridden`: a variable or a flag fixes the setting.
pub(crate) fn overridden(by: &Override) -> Response {
    let body = json!({"error": {
        "code": "overridden",
        "message": format!("{} fixes {}", by.name, by.setting),
        "details": {"setting": by.setting, "by": by.name},
    }});
    (StatusCode::CONFLICT, Json(body)).into_response()
}

/// What a change asks `node.toml` to hold.
struct Change {
    /// `None` when a variable or a flag fixes it: the file keeps its own.
    enabled: Option<bool>,
    hosts: Vec<String>,
    /// Those of `hosts` that a variable or a flag adds.
    added: Vec<String>,
}

/// The change a request asks for, checked against the settings as they are.
fn change_of(node: &Node, loopback: bool, wanted: &Value) -> Result<Change, Refusal> {
    let current = api::system_of(node);
    for (field, runbook) in [("start_at_sign_in", "RB-19"), ("service", "RB-20")] {
        if wanted[field] != current[field] {
            return Err(if loopback {
                Box::new(api::not_implemented(runbook))
            } else {
                Box::new(error(
                    StatusCode::FORBIDDEN,
                    "loopback_only",
                    "start at sign-in and the service are changed on the node's machine only",
                ))
            });
        }
    }
    let enabled = wanted["remote_access"]["enabled"] == true;
    let texts = |list: &Value| -> Vec<String> {
        let items = list.as_array().into_iter().flatten();
        items
            .filter_map(|h| h.as_str().map(str::to_owned))
            .collect()
    };
    let hosts = texts(&wanted["remote_access"]["allowed_hosts"]);
    if let Some(bad) = hosts.iter().find(|host| address(host, 1).is_none()) {
        let why = format!("{bad:?} isn't a host name or an address without a port");
        return Err(Box::new(error(StatusCode::BAD_REQUEST, "bad_body", &why)));
    }
    let settings = node.settings();
    let overrides = |path: &'static str| {
        let all = settings.overrides.iter();
        all.filter(move |by| by.setting == path)
    };
    // A flag comes after a variable, and wins
    let fixed = overrides("remote_access.enabled").next_back();
    if let Some(by) = fixed.filter(|by| by.value != enabled) {
        return Err(Box::new(overridden(by)));
    }
    // An override adds its hosts to the file's, so they stay
    let mut added = Vec::new();
    for by in overrides("remote_access.allowed_hosts") {
        let theirs = texts(&by.value);
        if !theirs.iter().all(|host| hosts.contains(host)) {
            return Err(Box::new(overridden(by)));
        }
        added.extend(theirs);
    }
    Ok(Change {
        enabled: fixed.is_none().then_some(enabled),
        hosts,
        added,
    })
}

/// Whether the change may be made on `current`, the settings as they are at
/// the moment of the write. Without `If-Match` the last writer wins, except
/// that nobody calls off a switch-off they may not have seen.
fn check(headers: &HeaderMap, enabled: bool, current: &Value) -> Result<(), Refused> {
    let waits = |setting: &str| {
        let waiting = current["restart_required"].as_array();
        waiting.is_some_and(|all| all.iter().any(|s| s == setting))
    };
    let switched_off =
        current["remote_access"]["enabled"] == false && waits("remote_access.enabled");
    if api::if_match(headers) == IfMatch::Absent && enabled && switched_off {
        return Err(Refused::Stale(current["revision"].as_u64().unwrap_or(0)));
    }
    api::check_revision(headers, current)
}

pub async fn put(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: api::Body,
) -> Response {
    let loopback = peer.ip().to_canonical().is_loopback();
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    // Checked against the contract's type, which also fills in the defaults
    let Some(wanted) = serde_json::from_value::<SystemSettings>(body)
        .ok()
        .and_then(|settings| serde_json::to_value(settings).ok())
    else {
        return error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body isn't a SystemSettings",
        );
    };
    let change = match change_of(&node, loopback, &wanted) {
        Ok(change) => change,
        Err(refused) => return *refused,
    };
    let enabled = wanted["remote_access"]["enabled"] == true;
    let writer = Arc::clone(&node);
    let written = tokio::task::spawn_blocking(move || {
        let seen = |current: &Value| check(&headers, enabled, current);
        writer.set_remote_access(change.enabled, change.hosts, &change.added, seen)
    });
    match written.await {
        Ok(Ok(())) => Json(api::system_of(&node)).into_response(),
        Ok(Err(NotSet::Refused(refused))) => refused.response(),
        Ok(Err(NotSet::Failed(why))) => {
            error(StatusCode::UNPROCESSABLE_ENTITY, "reload_failed", &why)
        }
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the settings can't be written",
        ),
    }
}
