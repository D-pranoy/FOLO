//! The node's port (RB-07, ADR-0034 D6, ADR-0035): the client API, the
//! live channel, the local link's endpoint and the UI's files, behind the
//! request checks of docs/specs/client-api.md#request-checks.

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::extract::ws::{self, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{MethodRouter, delete, get, post};
use folo_pairing::noise::MAX_MESSAGE;
use folo_supervisor::capture::{self, MAX_MESSAGE_BYTES};
use folo_supervisor::link::{HANDSHAKE_TIMEOUT, SUBPROTOCOL};
use folo_supervisor::{LinkReader, LinkSocket, LinkWriter, Message, SplitSocket};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::json;
use tokio::net::TcpListener;

use crate::access::{self, AuditLine, Caller, needs_admin};
use crate::cli::LOOPBACK_NEEDS_KEY;
use crate::node::Node;
use crate::{
    api, apply_api, asking, auth_api, backup_api, clients_api, cors, found, ingest, ingest_api,
    join, join_requests, library_api, live, pairing, source_links, switching, system_api, ui,
};

/// The client API's body limit (docs/specs/client-api.md#conventions).
const BODY_LIMIT: usize = 1024 * 1024;
/// A pack install's body limit: 10 MB (docs/specs/client-api.md#conventions).
const INSTALL_BODY_LIMIT: usize = 10 * 1024 * 1024;
/// A restore's body limit: 256 MB (docs/specs/client-api.md#conventions).
const RESTORE_BODY_LIMIT: usize = 256 * 1024 * 1024;
/// Mutating requests that send a zip archive instead of JSON (ADR-0038 D28).
/// `application/zip` isn't a type a page can send without a preflight, so
/// the JSON rule's protection holds.
const ZIP_ROUTES: [(Method, &str); 2] = [
    (Method::POST, "/api/v1/library/packs"),
    (Method::POST, "/api/v1/system/restore"),
];
/// Host names always allowed by the Host check.
const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "::1"];
/// Endpoints other machines may call without a key: they use their own
/// proofs, or reveal nothing (ADR-0035 D1).
const WITHOUT_KEY: [(Method, &str); 7] = [
    (Method::GET, "/api/v1/health"),
    (Method::GET, "/api/v1/source-link"),
    (Method::GET, "/api/v1/capture-link"),
    // They check an ingest token themselves, which no other route takes (ADR-0050 D2)
    (Method::GET, ingest::SURFACES),
    (Method::GET, ingest::LOCAL),
    (Method::POST, "/api/v1/auth/login"),
    (Method::POST, "/api/v1/auth/requests"),
];
/// What answers loopback clients only (api.rs `loopback_only`) and changes
/// nothing. Where those need a key, it must be an admin's: it was for the
/// owner of the machine (ADR-0055 D8).
const LOOPBACK_ONLY: [&str; 2] = ["/api/v1/system/status", "/api/v1/system/join-request"];
/// The live channel also takes a key in its first message (live.rs).
const LIVE: &str = "/api/v1/live";
/// The UI's Content Security Policy (docs/architecture/security.md#rules).
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; \
    font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; \
    frame-ancestors 'none'";

/// Serves `listener` until `stop` completes.
///
/// # Errors
///
/// When the server fails.
pub async fn serve(
    listener: TcpListener,
    node: Arc<Node>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(
        listener,
        router(node).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stop)
    .await
}

/// An endpoint whose subsystem arrives with `runbook` (ADR-0035 D2).
fn later(runbook: &'static str) -> impl Fn() -> std::future::Ready<Response> + Clone {
    move || std::future::ready(api::not_implemented(runbook))
}

fn later_get(runbook: &'static str) -> MethodRouter<Arc<Node>> {
    get(later(runbook))
}

fn later_post(runbook: &'static str) -> MethodRouter<Arc<Node>> {
    post(later(runbook))
}

/// The content library's paths (RB-09), apart for `router`'s length.
fn library_routes() -> Router<Arc<Node>> {
    let v1 = |path: &str| format!("/api/v1{path}");
    Router::new()
        .route(
            &v1("/library/packs"),
            get(library_api::packs)
                .post(post(library_api::install).layer(DefaultBodyLimit::max(INSTALL_BODY_LIMIT))),
        )
        .route(
            &v1("/library/packs/{pack}"),
            get(library_api::pack).delete(library_api::remove_pack),
        )
        .route(
            &v1("/library/packs/{pack}/export"),
            get(library_api::export),
        )
        .route(
            &v1("/library/packs/{pack}/items/{type}/{item}"),
            get(library_api::item)
                .put(library_api::put_item)
                .delete(library_api::delete_item),
        )
        .route(
            &v1("/library/packs/{pack}/previews/{file}"),
            get(library_api::preview),
        )
        .route(&v1("/library/items"), get(library_api::items))
}

/// The paths of client access (RB-15), apart for `router`'s length.
fn access_routes() -> Router<Arc<Node>> {
    let v1 = |path: &str| format!("/api/v1{path}");
    Router::new()
        .route(
            &v1("/clients"),
            get(clients_api::clients).post(clients_api::issue),
        )
        .route(
            &v1("/clients/{id}"),
            get(clients_api::client).delete(clients_api::revoke),
        )
        .route(&v1("/auth/login"), post(auth_api::login))
        .route(&v1("/auth/logout"), post(auth_api::logout))
        .route(
            &v1("/auth/requests"),
            get(auth_api::requests).post(auth_api::request),
        )
        .route(&v1("/auth/requests/{id}/approve"), post(auth_api::approve))
        .route(&v1("/auth/requests/{id}/reject"), post(auth_api::reject))
}

/// The paths of ingest (RB-16 step 8), apart for `router`'s length.
fn ingest_routes() -> Router<Arc<Node>> {
    Router::new()
        .route(ingest::SURFACES, get(ingest::surfaces))
        .route(ingest::LOCAL, get(ingest::local))
        .route(
            "/api/v1/ingest/tokens",
            get(ingest_api::tokens).post(ingest_api::issue),
        )
        .route("/api/v1/ingest/tokens/{id}", delete(ingest_api::revoke))
}

/// The sources' paths, apart for `router`'s length.
fn source_routes() -> Router<Arc<Node>> {
    let v1 = |path: &str| format!("/api/v1{path}");
    Router::new()
        .route(&v1("/sources"), get(api::sources))
        .route(
            &v1("/sources/{id}"),
            get(api::source)
                .put(api::put_source)
                .delete(source_links::unpair),
        )
        .route(&v1("/sources/{id}/inputs"), get(api::source_inputs))
        .route(&v1("/sources/{id}/media"), get(api::source_media))
        .route(&v1("/sources/{id}/media/art"), get(api::source_media_art))
        .route(
            &v1("/sources/{id}/media/control"),
            post(api::source_media_control),
        )
        .route(
            &v1("/sources/invites"),
            get(source_links::invites).post(source_links::create_invite),
        )
        .route(
            &v1("/sources/invites/{id}"),
            delete(source_links::cancel_invite),
        )
        .route(&v1("/sources/handover"), post(switching::hand_over))
        .route(&v1("/sources/join-requests"), get(join_requests::list))
        .route(
            &v1("/sources/join-requests/{id}/approve"),
            post(join_requests::approve),
        )
        .route(
            &v1("/sources/join-requests/{id}/reject"),
            post(join_requests::reject),
        )
}

/// The paths of joining a controller, apart for `router`'s length.
fn joining_routes() -> Router<Arc<Node>> {
    let v1 = |path: &str| format!("/api/v1{path}");
    Router::new()
        .route(&v1("/system/join"), post(join::join))
        .route(&v1("/system/leave"), post(switching::leave))
        .route(
            &v1("/system/join-request"),
            get(asking::state)
                .post(asking::start)
                .delete(asking::cancel),
        )
        .route(&v1("/system/join-request/confirm"), post(asking::confirm))
        .route(&v1("/system/controllers/discover"), post(found::discover))
        .route(&v1("/system/identity"), get(source_links::identity))
}

/// Every path of specs/openapi.yaml, with the methods it lists.
pub fn router(node: Arc<Node>) -> Router {
    let v1 = |path: &str| format!("/api/v1{path}");
    Router::new()
        .route(&v1("/health"), get(api::health))
        .route(&v1("/info"), get(api::info))
        .route(&v1("/state"), get(api::state))
        .route(&v1("/zones"), get(api::zones).post(api::create_zone))
        .route(
            &v1("/zones/{id}"),
            get(api::zone).put(api::put_zone).delete(api::delete_zone),
        )
        .route(&v1("/zones/{id}/activate"), post(api::activate_zone))
        .route(&v1("/zones/{id}/deactivate"), post(api::deactivate_zone))
        .route(&v1("/zones/{id}/identify"), post(api::identify_zone))
        .route(&v1("/zones/{id}/test"), post(api::test_zone))
        .route(&v1("/show"), get(api::show).put(api::put_show))
        .route(&v1("/show/reset"), post(apply_api::reset))
        .route(&v1("/scenes/{ref}/apply"), post(apply_api::apply))
        .route(&v1("/effects"), get(api::effects))
        .route(
            &v1("/providers"),
            get(api::providers).post(api::create_provider),
        )
        .route(
            &v1("/providers/{id}"),
            get(api::provider)
                .put(api::put_provider)
                .delete(api::delete_provider),
        )
        .route(&v1("/providers/discover"), post(api::discover_providers))
        .route(
            &v1("/providers/{id}/admin/{action}"),
            get(api::get_provider_admin).post(api::post_provider_admin),
        )
        .route(&v1("/providers/{id}/hue/pair"), post(pairing::hue_pair))
        .merge(source_routes())
        .merge(library_routes())
        .merge(access_routes())
        .route(&v1("/updates"), later_get("RB-17"))
        .route(&v1("/updates/{node}/approve"), later_post("RB-17"))
        .route(&v1("/updates/{node}/skip"), later_post("RB-17"))
        .route(
            &v1("/updates/policy"),
            later_get("RB-17").put(later("RB-17")),
        )
        .route(&v1("/system"), get(api::system).put(system_api::put))
        .route(&v1("/system/status"), get(api::system_status))
        .route(&v1("/system/reload"), post(api::system_reload))
        .merge(joining_routes())
        .route(&v1("/system/logs"), get(api::system_logs))
        .route(&v1("/system/backup"), get(backup_api::backup))
        .route(
            &v1("/system/restore"),
            post(backup_api::restore).layer(DefaultBodyLimit::max(RESTORE_BODY_LIMIT)),
        )
        .route(&v1("/live"), get(live::live))
        .merge(ingest_routes())
        .route(&v1("/source-link"), get(source_link))
        .route(&v1("/capture-link"), get(capture_link))
        // Only requests a route takes; the rest get their 404 or 405
        .route_layer(middleware::from_fn(json_only))
        .fallback(fallback)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn(no_empty_segments))
        .layer(middleware::from_fn_with_state(Arc::clone(&node), guard))
        .layer(middleware::from_fn(headers))
        .with_state(node)
}

/// An error in the client API's format.
#[must_use]
pub fn error(status: StatusCode, code: &str, message: &str) -> Response {
    let body = json!({"error": {"code": code, "message": message, "details": {}}});
    (status, Json(body)).into_response()
}

/// `Cache-Control: no-store` on the API, the Content Security Policy on
/// everything else (the UI's files), and `nosniff` on every response.
async fn headers(request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if api {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    } else {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CONTENT_SECURITY_POLICY),
        );
    }
    response
}

/// [`checked`], sending a session in use its cookie again once a day, so a
/// browser keeps it as long as the node keeps the session (ADR-0044 D4).
async fn guard(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers().clone();
    let app = cors::app_origin(&request);
    let mut by_session = false;
    let mut response = checked(&node, peer, request, next, app, &mut by_session).await;
    if let Some(origin) = app {
        cors::let_read(origin, response.headers_mut());
    }
    // Logging out sets the cookie itself
    if by_session
        && !response.headers().contains_key(header::SET_COOKIE)
        && let Some(cookie) = node.access.renewed_cookie(&headers)
    {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

/// The Host and Origin checks, the client's address and authentication, in that order
/// (docs/specs/client-api.md#request-checks). `app` is the app's origin the
/// request came from, if it did; `by_session` tells whether the request relied
/// on its session.
async fn checked(
    node: &Arc<Node>,
    peer: SocketAddr,
    mut request: Request,
    next: Next,
    app: Option<&'static str>,
    by_session: &mut bool,
) -> Response {
    let remote_access = node.settings().settings.remote_access.enabled;
    if !host_allowed(node, request.headers()) {
        return error(
            StatusCode::FORBIDDEN,
            "host_not_allowed",
            "the Host header isn't allowed",
        );
    }
    if app.is_none() && !origin_allowed(node, request.headers()) {
        return other_site();
    }
    // A dual-stack listener sees 127.0.0.1 as ::ffff:127.0.0.1
    let ip = peer.ip().to_canonical();
    let loopback = ip.is_loopback();
    let served = loopback || (remote_access && private(ip));
    if !served {
        return error(
            StatusCode::FORBIDDEN,
            "client_not_allowed",
            "this client's address isn't served",
        );
    }
    if app.is_some() && cors::is_preflight(&request) {
        return cors::preflight();
    }
    let path = request.uri().path();
    let open = !path.starts_with("/api/")
        || WITHOUT_KEY
            .iter()
            .any(|(method, open)| method == request.method() && *open == path);
    // An app always needs its key: `tauri://localhost` only looks like a loopback
    // name, and its cookies aren't this site's
    let local = loopback && !LOOPBACK_NEEDS_KEY && app.is_none();
    let caller = if local && by_loopback_names(request.headers()) {
        Caller::local()
    } else if open {
        return next.run(request).await;
    } else if let Some(key) = access::bearer(request.headers()) {
        match node.access.check(node, ip, key).await {
            Ok(caller) => caller,
            Err(denied) => return denied.response(),
        }
    } else if app.is_none()
        && let Some(caller) = node.access.session(node, request.headers()).await
    {
        if !own_origin(request.headers()) {
            return other_site();
        }
        *by_session = true;
        caller
    } else if path == LIVE {
        return next.run(request).await;
    } else {
        return access::unauthorized();
    };
    let admin_only = needs_admin(request.method(), path)
        || (LOOPBACK_NEEDS_KEY && LOOPBACK_ONLY.contains(&path));
    if open || !admin_only {
        request.extensions_mut().insert(caller);
        return next.run(request).await;
    }
    if request.method().is_safe() {
        if !caller.admin {
            return access::insufficient_scope();
        }
        request.extensions_mut().insert(caller);
        return next.run(request).await;
    }
    let mut line = AuditLine::new(node, caller.name(), request.method(), path);
    if !caller.admin {
        let refused = access::insufficient_scope();
        line.answered(refused.status());
        return refused;
    }
    request.extensions_mut().insert(caller);
    // On a task of its own: a client that hangs up drops this future, and a
    // change that has begun must end, with its line in the log (ADR-0044 D7)
    let answer = tokio::spawn(async move {
        let response = next.run(request).await;
        line.answered(response.status());
        response
    });
    answer.await.unwrap_or_else(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the request failed",
        )
    })
}

/// The private ranges remote access serves (docs/architecture/security.md#rules):
/// RFC 1918, link-local and unique-local IPv6.
pub(crate) fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// JSON for mutating requests (docs/specs/client-api.md#conventions), a zip
/// archive for the routes that take one.
async fn json_only(request: Request, next: Next) -> Response {
    let mutating = matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    let zip = ZIP_ROUTES
        .iter()
        .any(|(method, path)| method == request.method() && *path == request.uri().path());
    if zip && !is_zip(request.headers()) {
        return error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "zip_required",
            "this request must send Content-Type: application/zip",
        );
    }
    if mutating && !zip && !is_json(request.headers()) {
        return error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "json_required",
            "mutating requests must send Content-Type: application/json",
        );
    }
    next.run(request).await
}

/// The loopback names, and while remote access is on also the node's names
/// and private addresses (docs/architecture/security.md): DNS rebinding needs
/// a name of the attacker's, so an address is safe here (ADR-0044 D9).
fn host_allowed(node: &Node, headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let name = host_name(host);
    let address = || name.parse::<IpAddr>().is_ok_and(private);
    name_allowed(node, name) || (node.settings().settings.remote_access.enabled && address())
}

fn other_site() -> Response {
    error(
        StatusCode::FORBIDDEN,
        "origin_not_allowed",
        "requests from other sites aren't served",
    )
}

/// Whether a request names the node by a loopback name only, in its `Host` and
/// in its `Origin` when it has one. A page can't have such a name from
/// elsewhere, while a LAN name could be taken over on the LAN: a client on
/// this machine that uses one needs a key like any other (ADR-0044 D9).
pub(crate) fn by_loopback_names(headers: &HeaderMap) -> bool {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    let loopback = |authority: &str| LOOPBACK_HOSTS.contains(&host_name(authority));
    let origin = text(header::ORIGIN).and_then(|o| o.split_once("://"));
    text(header::HOST).is_some_and(loopback)
        && (!headers.contains_key(header::ORIGIN) || origin.is_some_and(|(_, o)| loopback(o)))
}

/// Whether an `Origin`, when there is one, is the node's own, port included:
/// cookies don't tell ports apart, so a session needs it (ADR-0044 D4).
fn own_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let authority = origin.to_str().ok().and_then(|o| o.split_once("://"));
    authority
        .zip(host)
        .is_some_and(|((_, authority), host)| authority.eq_ignore_ascii_case(host))
}

/// Whether a browser's `Origin` header, when it sends one, names the node
/// the way the Host check allows: a page on another site can't use the API
/// or the live channel through a loopback client (`null` origins included).
/// A private address must be the request's own `Host`: otherwise a page on any
/// device of the LAN would pass.
fn origin_allowed(node: &Node, headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let authority = origin
        .to_str()
        .ok()
        .and_then(|o| o.split_once("://"))
        .map(|(_, rest)| rest.split('/').next().unwrap_or_default());
    authority.is_some_and(|a| !a.is_empty() && name_allowed(node, host_name(a)))
        || own_origin(headers)
}

fn name_allowed(node: &Node, name: &str) -> bool {
    if LOOPBACK_HOSTS.contains(&name) {
        return true;
    }
    let settings = node.settings();
    let remote = &settings.settings.remote_access;
    let same = |other: &str| other.eq_ignore_ascii_case(name);
    remote.enabled
        && (remote.allowed_hosts.iter().any(|host| same(host))
            || same(&node.name)
            || same(&local_name(&node.name)))
}

/// The computer's name as mDNS gives it: its first label with `.local`, so
/// `pc.example.com` is `pc.local`.
pub(crate) fn local_name(name: &str) -> String {
    let label = name.split('.').next().unwrap_or_default();
    format!("{label}.local")
}

/// The name in a Host header, without its port or IPv6 brackets.
fn host_name(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or_default();
    }
    host.rsplit_once(':').map_or(host, |(name, _)| name)
}

fn is_json(headers: &HeaderMap) -> bool {
    has_media_type(headers, "application/json")
}

fn is_zip(headers: &HeaderMap) -> bool {
    has_media_type(headers, "application/zip")
}

fn has_media_type(headers: &HeaderMap, wanted: &str) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case(wanted))
}

/// An empty segment in an API path names no resource, so it gets the 404 of
/// any id that isn't there, rather than the `{id}` route its neighbours match
/// (`/zones//identify`) (docs/specs/client-api.md#conventions). Runs after
/// the request checks, as "the resource exists" does.
async fn no_empty_segments(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if path.starts_with("/api/") && path.contains("//") {
        return error(StatusCode::NOT_FOUND, "not_found", "no such resource");
    }
    next.run(request).await
}

/// Paths no route takes: 404 under `/api/`, the UI's files elsewhere.
async fn fallback(request: Request) -> Response {
    if request.uri().path().starts_with("/api/") {
        return error(StatusCode::NOT_FOUND, "not_found", "no such resource");
    }
    ui::serve(request.method(), request.uri().path())
}

/// 405, with the `Allow` header axum adds (docs/specs/client-api.md#conventions).
async fn method_not_allowed() -> Response {
    error(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "the resource doesn't support this method",
    )
}

/// The source link's endpoint. The first message tells the two kinds apart:
/// the local link's is text and comes from loopback clients only
/// (docs/specs/source-link.md#the-local-link, ADR-0035 D1); a source's is
/// binary, its Noise handshake (docs/specs/source-link.md#handshake).
async fn source_link(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    upgrade: Result<WebSocketUpgrade, ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    // Where loopback isn't trusted there is no engine either: strangers all
    let loopback = !LOOPBACK_NEEDS_KEY && peer.ip().to_canonical().is_loopback();
    if !loopback && node.role != "controller" {
        return source_links::not_a_controller(StatusCode::FORBIDDEN);
    }
    let Ok(mut upgrade) = upgrade else {
        return not_a_websocket();
    };
    let mut turn = None;
    if !loopback {
        // Strangers may send little, and few of them at once (ADR-0040 D8)
        turn = node.sources.handshake_turn(peer.ip());
        if turn.is_none() {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "busy",
                "too many sources are connecting at once",
            );
        }
        upgrade = upgrade
            .max_message_size(MAX_MESSAGE)
            .max_frame_size(MAX_MESSAGE);
    }
    upgrade
        .protocols([SUBPROTOCOL])
        .on_upgrade(move |socket| async move {
            let mut socket = Socket::new(socket);
            let evicted = turn.as_mut().map(|(_, evicted)| evicted);
            let first = tokio::select! {
                first = tokio::time::timeout(HANDSHAKE_TIMEOUT, socket.recv()) => first,
                () = source_links::until_evicted(evicted) => Ok(None),
            };
            match first {
                Ok(Some(Message::Binary(first))) => {
                    source_links::serve(node, socket.socket, &first, peer.ip(), turn).await;
                }
                Ok(Some(first)) => {
                    socket.first = Some(first);
                    node.supervisor.endpoint().serve(socket, loopback).await;
                }
                _ => log::warn!("a connection to the source link sent no handshake"),
            }
        })
}

/// The capture link's endpoint: the node's own capture agent, from loopback
/// clients only, even with remote access on (docs/specs/source-link.md#the-capture-link,
/// ADR-0037 D1). The Host, Origin and client-address checks have run
/// already (`guard`); a connection from another machine is refused before
/// the upgrade, and the upgrade itself limits a message to what the link allows.
async fn capture_link(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    upgrade: Result<WebSocketUpgrade, ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let loopback = !LOOPBACK_NEEDS_KEY && peer.ip().to_canonical().is_loopback();
    if !loopback {
        return error(
            StatusCode::FORBIDDEN,
            "loopback_only",
            "the capture agent links from this machine only",
        );
    }
    let Ok(upgrade) = upgrade else {
        return not_a_websocket();
    };
    let endpoint = node.capture.endpoint();
    upgrade
        .protocols([capture::SUBPROTOCOL])
        .max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(
            move |socket| async move { endpoint.serve(Socket::new(socket), loopback).await },
        )
}

/// A plain request to a WebSocket endpoint.
#[must_use]
pub fn not_a_websocket() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "websocket_required",
        "this endpoint is a WebSocket",
    )
}

/// axum's WebSocket as the link's socket.
struct Socket {
    socket: WebSocket,
    /// A message read already, which `recv` gives first.
    first: Option<Message>,
}

impl Socket {
    fn new(socket: WebSocket) -> Self {
        Self {
            socket,
            first: None,
        }
    }
}

impl LinkSocket for Socket {
    async fn recv(&mut self) -> Option<Message> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        loop {
            match self.socket.recv().await? {
                Ok(ws::Message::Text(text)) => {
                    return Some(Message::Text(text.as_str().to_owned()));
                }
                Ok(ws::Message::Binary(bytes)) => return Some(Message::Binary(bytes.to_vec())),
                Ok(ws::Message::Ping(_) | ws::Message::Pong(_)) => {}
                Ok(ws::Message::Close(_)) | Err(_) => return None,
            }
        }
    }

    async fn send(&mut self, message: Message) -> bool {
        let message = match message {
            Message::Text(text) => ws::Message::Text(text.into()),
            Message::Binary(bytes) => ws::Message::Binary(bytes.into()),
        };
        self.socket.send(message).await.is_ok()
    }
}

impl SplitSocket for Socket {
    type Reader = SocketReader;
    type Writer = SocketWriter;

    fn split(self) -> (Self::Reader, Self::Writer) {
        let (writer, stream) = self.socket.split();
        let first = self.first;
        (SocketReader { stream, first }, SocketWriter(writer))
    }
}

/// The reading half of a [`Socket`].
pub struct SocketReader {
    stream: SplitStream<WebSocket>,
    first: Option<Message>,
}

impl LinkReader for SocketReader {
    async fn recv(&mut self) -> Option<Message> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        loop {
            match self.stream.next().await?.ok()? {
                ws::Message::Text(text) => return Some(Message::Text(text.as_str().to_owned())),
                ws::Message::Binary(bytes) => return Some(Message::Binary(bytes.to_vec())),
                ws::Message::Ping(_) | ws::Message::Pong(_) => {}
                ws::Message::Close(_) => return None,
            }
        }
    }
}

/// The writing half of a [`Socket`].
pub struct SocketWriter(SplitSink<WebSocket, ws::Message>);

impl LinkWriter for SocketWriter {
    async fn send(&mut self, message: Message) -> bool {
        let message = match message {
            Message::Text(text) => ws::Message::Text(text.into()),
            Message::Binary(bytes) => ws::Message::Binary(bytes.into()),
        };
        self.0.send(message).await.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computers_mdns_name_is_its_first_label() {
        for (name, local) in [
            ("tv", "tv.local"),
            ("tv.local", "tv.local"),
            ("TV.example.com", "TV.local"),
        ] {
            assert_eq!(local_name(name), local);
        }
    }

    #[test]
    fn host_names_lose_their_port_and_brackets() {
        assert_eq!(host_name("127.0.0.1:8777"), "127.0.0.1");
        assert_eq!(host_name("localhost"), "localhost");
        assert_eq!(host_name("[::1]:8777"), "::1");
        assert_eq!(host_name("[::1]"), "::1");
        assert_eq!(host_name("tv.local:80"), "tv.local");
    }

    #[test]
    fn json_is_recognised_with_parameters() {
        let mut headers = HeaderMap::new();
        assert!(!is_json(&headers));
        headers.insert(
            header::CONTENT_TYPE,
            "application/json; charset=utf-8".parse().unwrap(),
        );
        assert!(is_json(&headers));
        headers.insert(header::CONTENT_TYPE, "text/plain".parse().unwrap());
        assert!(!is_json(&headers));
    }

    use axum::body::Body;
    use axum::extract::connect_info::MockConnectInfo;
    use tower::ServiceExt as _;

    /// A fresh data folder, removed on drop.
    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("folo-server-{}", folo_store::new_id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Sends `request` from `peer` to a node with `node_toml`'s settings;
    /// the answer's status, headers and body.
    async fn ask(
        node_toml: &str,
        peer: &str,
        request: Request,
    ) -> (StatusCode, HeaderMap, serde_json::Value) {
        let dir = Dir::new();
        let node = crate::node::for_tests(&dir.0, node_toml);
        let peer: SocketAddr = peer.parse().unwrap();
        let response = router(Arc::clone(&node))
            .layer(MockConnectInfo(peer))
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        (status, headers, body)
    }

    fn get(path: &str, host: &str) -> Request {
        Request::builder()
            .uri(path)
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap()
    }

    const REMOTE: &str = "[remote_access]\nenabled = true\nallowed_hosts = [\"tv.local\"]\n";
    const LAN_PEER: &str = "192.168.1.20:50000";

    #[tokio::test]
    async fn other_machines_are_refused_while_remote_access_is_off() {
        let (status, _, body) = ask("", LAN_PEER, get("/api/v1/health", "localhost")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "client_not_allowed");
    }

    #[tokio::test]
    async fn the_capture_link_is_for_loopback_clients_with_the_checks_before_the_upgrade() {
        const LINK: &str = "/api/v1/capture-link";
        // Other machines are refused, with remote access on and their host allowed
        let (status, _, body) = ask(REMOTE, LAN_PEER, get(LINK, "tv.local")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "loopback_only");
        let (status, _, body) = ask("", LAN_PEER, get(LINK, "localhost")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "client_not_allowed");
        // A name outside the allowlist, or a page on another site, never reaches the route
        let (status, _, body) = ask("", "127.0.0.1:50000", get(LINK, "evil.example")).await;
        assert_eq!(
            (status, &body["error"]["code"]),
            (StatusCode::FORBIDDEN, &"host_not_allowed".into())
        );
        let from_page = Request::builder()
            .uri(LINK)
            .header(header::HOST, "localhost:8777")
            .header(header::ORIGIN, "https://evil.example")
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = ask("", "127.0.0.1:50000", from_page).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "origin_not_allowed");
        // A loopback client that is no WebSocket gets told so
        let (status, _, body) = ask("", "127.0.0.1:50000", get(LINK, "localhost:8777")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "websocket_required");
    }

    #[tokio::test]
    async fn with_remote_access_the_lan_needs_a_key_for_the_api() {
        // Health and the UI's files need no key; the rest of the API does
        let (status, _, body) = ask(REMOTE, LAN_PEER, get("/api/v1/health", "tv.local:8777")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, headers, _) = ask(REMOTE, LAN_PEER, get("/", "tv.local:8777")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers[header::CONTENT_SECURITY_POLICY],
            CONTENT_SECURITY_POLICY
        );
        // The source link has its own proof: the Noise handshake after the upgrade
        let link = || get("/api/v1/source-link", "tv.local");
        let (status, _, body) = ask(REMOTE, LAN_PEER, link()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "websocket_required");
        let source = format!("role = \"source\"\n{REMOTE}");
        let (status, _, body) = ask(&source, LAN_PEER, link()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "not_a_controller");
        for path in [
            "/api/v1/state",
            "/api/v1/system/status",
            "/api/v1/auth/requests",
        ] {
            let (status, headers, body) = ask(REMOTE, LAN_PEER, get(path, "tv.local")).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(body["error"]["code"], "unauthorized");
            assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        }
        // Addresses outside the LAN stay refused
        let (status, _, body) =
            ask(REMOTE, "8.8.8.8:50000", get("/api/v1/health", "tv.local")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "client_not_allowed");
        // Names outside the allowlist too, before anything else
        let (status, _, body) = ask(REMOTE, LAN_PEER, get("/api/v1/health", "evil.example")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "host_not_allowed");
    }

    #[tokio::test]
    async fn loopback_needs_no_key_and_every_response_is_marked() {
        let (status, headers, body) = ask(
            "",
            "[::ffff:127.0.0.1]:50000",
            get("/api/v1/info", "127.0.0.1:8777"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["name"], "test");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert!(headers.get(header::CONTENT_SECURITY_POLICY).is_none());
    }

    #[tokio::test]
    async fn pages_on_other_sites_are_refused() {
        let from = |origin: &str| {
            Request::builder()
                .uri("/api/v1/live")
                .header(header::HOST, "localhost:8777")
                .header(header::ORIGIN, origin)
                .body(Body::empty())
                .unwrap()
        };
        for origin in [
            "https://evil.example",
            "null",
            "http://localhost.evil.example",
        ] {
            let (status, _, body) = ask("", "127.0.0.1:50000", from(origin)).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{origin}");
            assert_eq!(body["error"]["code"], "origin_not_allowed");
        }
        // The node's own pages, by any of its names, pass the check
        let request = || {
            Request::builder()
                .uri("/api/v1/info")
                .header(header::HOST, "localhost:8777")
                .header(header::ORIGIN, "http://127.0.0.1:8777")
                .body(Body::empty())
                .unwrap()
        };
        let (status, _, _) = ask("", "127.0.0.1:50000", request()).await;
        assert_eq!(status, StatusCode::OK);
    }

    /// The status reads `secrets.json`. A disk that takes its time must hold up
    /// that request only, not the thread every link and timer runs on: this
    /// test has just one.
    #[tokio::test]
    async fn a_slow_secrets_file_holds_up_nothing_but_the_status() {
        let dir = Dir::new();
        let node = crate::node::for_tests(&dir.0, "");
        let secrets = Arc::clone(&node.secrets);
        let (held, holding) = std::sync::mpsc::channel();
        let slow = std::time::Duration::from_secs(2);
        let writer = std::thread::spawn(move || {
            secrets.update(|_| {
                held.send(()).unwrap();
                std::thread::sleep(slow);
            })
        });
        holding.recv().unwrap();
        let started = std::time::Instant::now();
        let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let status = router(Arc::clone(&node))
            .layer(MockConnectInfo(peer))
            .oneshot(get("/api/v1/system/status", "localhost"));
        let status = tokio::spawn(status);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        // Nor any other request, all of which look at the settings
        let health = router(Arc::clone(&node))
            .layer(MockConnectInfo(peer))
            .oneshot(get("/api/v1/health", "localhost"));
        assert_eq!(health.await.unwrap().status(), StatusCode::OK);
        assert!(started.elapsed() < slow / 2, "the thread was held up");
        assert_eq!(status.await.unwrap().unwrap().status(), StatusCode::OK);
        writer.join().unwrap().unwrap();
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
    }

    #[tokio::test]
    async fn the_lan_reaches_the_node_by_its_names_and_addresses() {
        for (host, status) in [
            ("test:8777", 200),
            ("TEST.local:8777", 200),
            ("192.168.1.5:8777", 200),
            ("[fd00::5]:8777", 200),
            ("8.8.8.8:8777", 403),
            ("test.evil.example", 403),
        ] {
            let (answer, _, _) = ask(REMOTE, LAN_PEER, get("/api/v1/health", host)).await;
            assert_eq!(answer.as_u16(), status, "{host}");
            let (answer, _, _) = ask("", "127.0.0.1:1", get("/api/v1/health", host)).await;
            assert_eq!(answer, StatusCode::FORBIDDEN, "{host}");
        }
        // A page served by another device of the LAN isn't the node's
        for (host, origin, status) in [
            ("192.168.1.5:8777", "http://192.168.1.5:8777", 200),
            ("192.168.1.5:8777", "http://192.168.1.9", 403),
            ("localhost:8777", "http://192.168.1.9", 403),
            ("localhost:8777", "http://test.local:8777", 200),
        ] {
            let mut request = get("/api/v1/health", host);
            let origin_header = origin.parse().unwrap();
            request.headers_mut().insert(header::ORIGIN, origin_header);
            let (answer, _, _) = ask(REMOTE, "127.0.0.1:1", request).await;
            assert_eq!(answer.as_u16(), status, "{host} {origin}");
        }
    }

    #[tokio::test]
    async fn later_subsystems_answer_501_with_their_run_book() {
        let request = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/updates")
            .header(header::HOST, "localhost")
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = ask("", "127.0.0.1:50000", request).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        assert_eq!(body["error"]["code"], "not_implemented");
        assert_eq!(body["error"]["details"]["runbook"], "RB-17");
    }

    #[test]
    fn private_ranges_are_the_lans() {
        for served in [
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.20",
            "169.254.3.4",
            "fd00::1",
            "fe80::1",
        ] {
            assert!(private(served.parse().unwrap()), "{served}");
        }
        for refused in ["8.8.8.8", "172.32.0.1", "100.64.0.1", "2001:db8::1"] {
            assert!(!private(refused.parse().unwrap()), "{refused}");
        }
    }
}
