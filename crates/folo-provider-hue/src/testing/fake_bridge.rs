//! A Hue bridge on loopback: the old `/api` (config, pairing), `/auth/v1`, CLIP v2 resources and
//! entertainment configuration CRUD, the event stream, and a DTLS endpoint for the stream.

use std::convert::Infallible;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::endpoint::Endpoint;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::service::TowerToHyperService;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;

use super::certs::{self, Authority};
use super::dtls_server::DtlsServer;

pub const BRIDGE_ID: &str = "001788fffe23bfc2";
pub const USERNAME: &str = "test-application-key";
pub const CLIENT_KEY: &str = "00112233445566778899aabbccddeeff";
pub const APPLICATION_ID: &str = "b8e6c5d0-0f6a-4f8e-9a52-7c1d3a4e5f60";
pub const AREA: &str = "11111111-2222-3333-4444-555555555555";
pub const OTHER_APP: &str = "99999999-8888-7777-6666-555555555555";

/// How long after a stop the bridge puts the lights back.
pub const RESTORES_AFTER: Duration = Duration::from_millis(50);

/// Whose certificate the bridge presents.
#[derive(Clone, Copy, Debug)]
pub enum Certificate {
    /// Signed by the test authority, named for the bridge.
    Signed,
    /// Signed by the test authority, named for another bridge.
    WrongName,
    /// Signed by nobody, named for the bridge (an older firmware).
    SelfSigned,
}

pub struct State_ {
    pub api_version: String,
    pub model: String,
    /// After this many more reads of the areas, the first one has this name.
    pub rename_after_reads: Option<(u32, String)>,
    /// When set, what `/api/config` answers instead of the bridge's own.
    pub claims: Option<Value>,
    /// Pairing answers "link button not pressed" until this many attempts were made.
    pub presses_after: u32,
    pub pair_attempts: u32,
    pub configurations: Vec<Value>,
    pub services: Vec<Value>,
    pub lights: Vec<Value>,
    pub devices: Vec<Value>,
    pub rooms: Vec<Value>,
    pub zones: Vec<Value>,
    /// What the bridge was asked: `METHOD path`, and the body.
    pub requests: Vec<(String, String, Value)>,
    /// How many of them are kept, the newest: all until [`FakeBridge::keep_last`].
    keep: usize,
    pub identified: Vec<String>,
    /// The next `start` actions answer 500 this many times.
    pub start_failures: u32,
    /// The next areas created are made, and the answer is lost (503) this many times.
    pub lost_creations: u32,
    /// The next areas created are made, and the answer names none, this many times.
    pub unnamed_creations: u32,
    /// The `Retry-After` of those answers, in seconds.
    pub retry_after: u64,
    /// When set, `POST /api` answers a redirect there.
    pub redirect_to: Option<String>,
    /// The next requests answer 429 this many times.
    pub rate_limited: u32,
    /// What the streamed lights go back to: their state when the stream started.
    before_stream: Vec<Value>,
    /// The restore a stop left to do, and when.
    restoring: Option<(Instant, Vec<Value>)>,
    next_area: u32,
    events: broadcast::Sender<String>,
    pub update_state: String,
}

pub type Shared = Arc<Mutex<State_>>;

impl State_ {
    /// Does the restore that is due.
    fn settle(&mut self) {
        if let Some((_, lights)) = self.restoring.take_if(|(due, _)| *due <= Instant::now()) {
            for old in lights {
                if let Some(light) = self.lights.iter_mut().find(|l| l["id"] == old["id"]) {
                    *light = old;
                }
            }
        }
    }

    /// What a real bridge was seen to do (RB-13 step 11): it puts the lights back a while after
    /// the stop, and a start before that cancels it for all of them, whether or not they are in
    /// the area that starts. What the lights show then is what the next stop goes back to.
    fn stream_lights(&mut self, area: usize) {
        self.restoring = None;
        let owners: Vec<Value> = self.configurations[area]["locations"]["service_locations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| {
                let services = &self.services;
                services.iter().find(|s| s["id"] == l["service"]["rid"])
            })
            .map(|s| s["owner"]["rid"].clone())
            .collect();
        self.before_stream.clear();
        for light in &mut self.lights {
            if owners.contains(&light["owner"]["rid"]) {
                self.before_stream.push(light.clone());
                light["mode"] = json!("streaming");
                light["dimming"]["brightness"] = json!(11.46);
                light["color_temperature"]["mirek"] = Value::Null;
                light["color"]["xy"] = json!({"x": 0.3127, "y": 0.3325});
            }
        }
    }

    fn release_lights(&mut self) {
        for light in &mut self.lights {
            light["mode"] = json!("normal");
        }
        let before = std::mem::take(&mut self.before_stream);
        self.restoring = Some((Instant::now() + RESTORES_AFTER, before));
    }
}

fn rid(id: &str, rtype: &str) -> Value {
    json!({"rid": id, "rtype": rtype})
}

fn seed() -> (Vec<Value>, Vec<Value>, Vec<Value>, Vec<Value>) {
    let member = |service: &str, index: u32| json!([{"service": rid(service, "entertainment"), "index": index}]);
    let configuration = json!({
        "id": AREA, "type": "entertainment_configuration",
        "metadata": {"name": "TV"}, "configuration_type": "screen", "status": "inactive",
        "channels": [
            {"channel_id": 0, "members": member("svc-lamp", 0)},
            {"channel_id": 1, "members": member("svc-strip", 0)},
            {"channel_id": 2, "members": member("svc-strip", 1)},
            {"channel_id": 3, "members": member("svc-strip", 2)},
        ],
        "locations": {"service_locations": [
            {"service": rid("svc-lamp", "entertainment"),
             "positions": [{"x": -0.5, "y": 1.0, "z": 0.0}]},
            {"service": rid("svc-strip", "entertainment"),
             "positions": [{"x": -1.0, "y": 1.0, "z": -0.5}, {"x": 1.0, "y": 1.0, "z": -0.5}],
             "equalization_factor": 0.8},
        ]},
    });
    let services = vec![
        json!({"id": "svc-lamp", "type": "entertainment", "owner": rid("dev-lamp", "device"), "renderer": true,
            "segments": {"configurable": false, "segments": [{"start": 0, "length": 1}]}}),
        json!({"id": "svc-strip", "type": "entertainment", "owner": rid("dev-strip", "device"), "renderer": true,
        "segments": {"configurable": false, "segments": [
            {"start": 0, "length": 1}, {"start": 1, "length": 1}, {"start": 2, "length": 1},
        ]}}),
    ];
    let lights = vec![
        json!({"id": "light-lamp", "type": "light", "owner": rid("dev-lamp", "device"), "metadata": {"name": "Desk lamp"},
            "on": {"on": true}, "dimming": {"brightness": 60.08}, "mode": "normal",
            "color_temperature": {"mirek": 363}, "color": {"xy": {"x": 0.4553, "y": 0.4094}}}),
        json!({"id": "light-strip", "type": "light", "owner": rid("dev-strip", "device"), "metadata": {"name": "Gradient strip"}, "gradient": {"points_capable": 5},
            "on": {"on": true}, "dimming": {"brightness": 100.0}, "mode": "normal",
            "color_temperature": {"mirek": null}, "color": {"xy": {"x": 0.2, "y": 0.1}}}),
    ];
    let devices = vec![
        json!({"id": "dev-lamp", "type": "device", "metadata": {"name": "Desk lamp"}}),
        json!({"id": "dev-strip", "type": "device", "metadata": {"name": "Gradient strip"}}),
    ];
    (vec![configuration], services, lights, devices)
}

pub struct FakeBridge {
    pub endpoint: Endpoint,
    pub state: Shared,
    pub authority_der: Vec<u8>,
    pub certificate_der: Vec<u8>,
    pub dtls: DtlsServer,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeBridge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeBridge {
    pub async fn start() -> Self {
        Self::with_certificate(Certificate::Signed).await
    }

    pub async fn with_certificate(kind: Certificate) -> Self {
        let authority = Authority::new("test-root-bridge");
        let (certificate_der, key_der) = match kind {
            Certificate::Signed => authority.issue(BRIDGE_ID),
            Certificate::WrongName => authority.issue("001788fffe000000"),
            Certificate::SelfSigned => certs::self_signed(BRIDGE_ID),
        };
        let (configurations, services, lights, devices) = seed();
        let (events, _) = broadcast::channel(16);
        let state: Shared = Arc::new(Mutex::new(State_ {
            api_version: "1.65.0".into(),
            model: "BSB002".into(),
            rename_after_reads: None,
            claims: None,
            presses_after: 0,
            pair_attempts: 0,
            configurations,
            services,
            lights,
            devices,
            rooms: vec![json!({
                "id": "room-1", "metadata": {"name": "Living room", "archetype": "living_room"},
                "children": [rid("dev-lamp", "device")],
            })],
            zones: vec![json!({
                "id": "zone-1", "metadata": {"name": "Gradients", "archetype": "other"},
                "children": [rid("light-strip", "light")],
            })],
            requests: Vec::new(),
            keep: usize::MAX,
            identified: Vec::new(),
            start_failures: 0,
            lost_creations: 0,
            unnamed_creations: 0,
            rate_limited: 0,
            retry_after: 0,
            redirect_to: None,
            before_stream: Vec::new(),
            restoring: None,
            next_area: 0,
            events,
            update_state: "noupdates".into(),
        }));
        let dtls = DtlsServer::start(APPLICATION_ID, &hex::decode(CLIENT_KEY).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let acceptor = acceptor(&certificate_der, &key_der);
        let router = router(Arc::clone(&state));
        let task = tokio::spawn(serve(listener, acceptor, router));
        Self {
            endpoint: Endpoint {
                host: "127.0.0.1".into(),
                https_port: port,
                dtls_port: dtls.port,
            },
            state,
            authority_der: authority.der(),
            certificate_der,
            dtls,
            task,
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State_> {
        self.state.lock().unwrap()
    }

    /// The requests made so far, `METHOD path`.
    pub fn requests(&self) -> Vec<String> {
        self.state()
            .requests
            .iter()
            .map(|(m, p, _)| format!("{m} {p}"))
            .collect()
    }

    /// Keeps only the newest `count` requests and datagrams, for a bridge that runs for long.
    pub fn keep_last(&self, count: usize) {
        self.state().keep = count;
        self.dtls.keep.store(count, Ordering::SeqCst);
    }

    /// The area as the bridge has it.
    pub fn area(&self, id: &str) -> Value {
        let state = self.state();
        state
            .configurations
            .iter()
            .find(|c| c["id"] == id)
            .cloned()
            .unwrap()
    }

    /// The light as it is now, with the bridge's restore done when it is due.
    pub fn light(&self, id: &str) -> Value {
        let mut state = self.state();
        state.settle();
        let found = state.lights.iter().find(|l| l["id"] == id);
        found.cloned().unwrap()
    }

    /// Another app starts streaming to the area.
    pub fn stream_from_another_app(&self) {
        let mut state = self.state();
        state.configurations[0]["status"] = json!("active");
        state.configurations[0]["active_streamer"] = rid(OTHER_APP, "auth_v1");
    }

    /// Sends an event to the event stream's readers.
    pub fn send_event(&self, events: &Value) {
        let _ = self.state().events.send(events.to_string());
    }
}

fn acceptor(certificate: &[u8], key: &[u8]) -> TlsAcceptor {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(certificate.to_vec())],
            PrivatePkcs8KeyDer::from(key.to_vec()).into(),
        )
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

async fn serve(listener: TcpListener, acceptor: TlsAcceptor, router: Router) {
    loop {
        let Ok((tcp, _)) = listener.accept().await else {
            return;
        };
        let (acceptor, router) = (acceptor.clone(), router.clone());
        tokio::spawn(async move {
            let Ok(tls) = acceptor.accept(tcp).await else {
                return;
            };
            let service = TowerToHyperService::new(
                router.map_request(|r: axum::http::Request<Incoming>| r.map(Body::new)),
            );
            let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                .http1_only()
                .serve_connection(TokioIo::new(tls), service)
                .await;
        });
    }
}

fn router(state: Shared) -> Router {
    Router::new()
        .route("/api/config", get(public_config))
        .route("/api", axum::routing::post(pair))
        .route("/api/{user}/config", get(user_config))
        .route("/auth/v1", get(auth))
        .route("/discovery", get(discovery))
        .route("/eventstream/clip/v2", get(events))
        .route("/clip/v2/resource/{rtype}", get(list).post(create))
        .route(
            "/clip/v2/resource/{rtype}/{id}",
            axum::routing::put(update).delete(remove),
        )
        .with_state(state)
}

fn record(state: &Shared, method: &str, path: &str, body: &Value) -> Option<Response> {
    let mut s = state.lock().unwrap();
    s.settle();
    s.requests
        .push((method.to_owned(), path.to_owned(), body.clone()));
    let extra = s.requests.len().saturating_sub(s.keep);
    s.requests.drain(..extra);
    if s.rate_limited > 0 {
        s.rate_limited -= 1;
        let mut response = StatusCode::TOO_MANY_REQUESTS.into_response();
        response
            .headers_mut()
            .insert("retry-after", HeaderValue::from(s.retry_after));
        return Some(response);
    }
    None
}

fn authorized(headers: &HeaderMap) -> bool {
    headers
        .get("hue-application-key")
        .and_then(|v| v.to_str().ok())
        == Some(USERNAME)
}

fn data(list: &[Value]) -> Response {
    axum::Json(json!({"errors": [], "data": list})).into_response()
}

fn error(status: StatusCode, description: &str) -> Response {
    (
        status,
        axum::Json(json!({"errors": [{"description": description}], "data": []})),
    )
        .into_response()
}

async fn public_config(State(state): State<Shared>) -> Response {
    if let Some(limited) = record(&state, "GET", "/api/config", &Value::Null) {
        return limited;
    }
    let s = state.lock().unwrap();
    if let Some(claims) = &s.claims {
        return axum::Json(claims.clone()).into_response();
    }
    axum::Json(json!({
        "name": "Hue Bridge", "bridgeid": BRIDGE_ID.to_uppercase(), "modelid": s.model,
        "swversion": "1976154040", "apiversion": s.api_version, "mac": "00:17:88:23:bf:c2",
    }))
    .into_response()
}

async fn pair(State(state): State<Shared>, axum::Json(body): axum::Json<Value>) -> Response {
    if let Some(limited) = record(&state, "POST", "/api", &body) {
        return limited;
    }
    let mut s = state.lock().unwrap();
    s.pair_attempts += 1;
    if let Some(to) = s.redirect_to.clone() {
        return (StatusCode::TEMPORARY_REDIRECT, [("location", to)]).into_response();
    }
    if body.get("devicetype").is_none() {
        return axum::Json(
            json!([{"error": {"type": 2, "description": "body contains invalid json"}}]),
        )
        .into_response();
    }
    if s.pair_attempts <= s.presses_after {
        return axum::Json(json!([{"error": {"type": 101, "address": "", "description": "link button not pressed"}}])).into_response();
    }
    axum::Json(json!([{"success": {"username": USERNAME, "clientkey": CLIENT_KEY.to_uppercase()}}]))
        .into_response()
}

async fn user_config(State(state): State<Shared>, Path(user): Path<String>) -> Response {
    record(&state, "GET", "/api/<key>/config", &Value::Null);
    if user != USERNAME {
        return axum::Json(json!([{"error": {"type": 1, "description": "unauthorized user"}}]))
            .into_response();
    }
    let s = state.lock().unwrap();
    axum::Json(json!({
        "swversion": "1976154040", "apiversion": s.api_version,
        "swupdate2": {"state": s.update_state, "bridge": {"state": "noupdates", "lastinstall": "2025-01-01T00:00:00"}, "autoinstall": {"on": true, "updatetime": "T14:00:00"}},
    }))
    .into_response()
}

async fn auth(State(state): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(limited) = record(&state, "GET", "/auth/v1", &Value::Null) {
        return limited;
    }
    if !authorized(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = StatusCode::OK.into_response();
    response.headers_mut().insert(
        "hue-application-id",
        HeaderValue::from_static(APPLICATION_ID),
    );
    response
}

async fn discovery() -> Response {
    axum::Json(json!([{"id": BRIDGE_ID, "internalipaddress": "127.0.0.1", "port": 443}]))
        .into_response()
}

async fn events(State(state): State<Shared>, headers: HeaderMap) -> Response {
    record(&state, "GET", "/eventstream/clip/v2", &Value::Null);
    if !authorized(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let receiver = state.lock().unwrap().events.subscribe();
    let hello = Ok::<_, Infallible>(axum::body::Bytes::from_static(b": hi\n\n"));
    let messages = futures_util::stream::unfold(receiver, |mut receiver| async move {
        let message = receiver.recv().await.ok()?;
        let frame = axum::body::Bytes::from(format!("id: 1:0\ndata: {message}\n\n"));
        Some((Ok(frame), receiver))
    });
    let stream = futures_util::StreamExt::chain(futures_util::stream::iter([hello]), messages);
    let mut response = Response::new(Body::from_stream(stream));
    response.headers_mut().insert(
        "content-type",
        HeaderValue::from_static("text/event-stream"),
    );
    response
}

fn resources(s: &State_, rtype: &str) -> Option<Vec<Value>> {
    Some(match rtype {
        "entertainment_configuration" => s.configurations.clone(),
        "entertainment" => s.services.clone(),
        "light" => s.lights.clone(),
        "device" => s.devices.clone(),
        "room" => s.rooms.clone(),
        "zone" => s.zones.clone(),
        _ => return None,
    })
}

async fn list(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(rtype): Path<String>,
) -> Response {
    if let Some(limited) = record(
        &state,
        "GET",
        &format!("/clip/v2/resource/{rtype}"),
        &Value::Null,
    ) {
        return limited;
    }
    if !authorized(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut s = state.lock().unwrap();
    let Some(list) = resources(&s, &rtype) else {
        return error(StatusCode::NOT_FOUND, "no such resource");
    };
    if rtype == "entertainment_configuration"
        && let Some((reads, name)) = s.rename_after_reads.take()
    {
        if reads > 1 {
            s.rename_after_reads = Some((reads - 1, name));
        } else {
            s.configurations[0]["metadata"]["name"] = json!(name);
        }
    }
    data(&list)
}

/// The channels the bridge derives for these locations: one per segment of each light.
fn derived_channels(s: &State_, locations: &Value) -> Vec<Value> {
    let mut channels = Vec::new();
    for location in locations["service_locations"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let service = location["service"]["rid"].as_str().unwrap_or_default();
        let segments = s
            .services
            .iter()
            .find(|x| x["id"] == service)
            .map_or(0, |x| {
                x["segments"]["segments"]
                    .as_array()
                    .map_or(1, std::vec::Vec::len)
            });
        for index in 0..segments {
            channels.push(json!({"channel_id": channels.len(), "members": [{"service": rid(service, "entertainment"), "index": index}]}));
        }
    }
    channels
}

async fn create(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(rtype): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    if let Some(limited) = record(&state, "POST", &format!("/clip/v2/resource/{rtype}"), &body) {
        return limited;
    }
    if !authorized(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if rtype != "entertainment_configuration" {
        return error(StatusCode::BAD_REQUEST, "cannot create this resource");
    }
    let mut s = state.lock().unwrap();
    s.next_area += 1;
    let id = format!("aaaaaaaa-0000-0000-0000-{:012}", s.next_area);
    let channels = derived_channels(&s, &body["locations"]);
    s.configurations.push(json!({
        "id": id, "type": "entertainment_configuration", "metadata": body["metadata"],
        "configuration_type": body["configuration_type"], "status": "inactive", "channels": channels,
        "locations": body["locations"],
    }));
    if s.lost_creations > 0 {
        s.lost_creations -= 1;
        return error(StatusCode::SERVICE_UNAVAILABLE, "the answer is lost");
    }
    if s.unnamed_creations > 0 {
        s.unnamed_creations -= 1;
        return data(&[]);
    }
    data(&[rid(&id, "entertainment_configuration")])
}

async fn update(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path((rtype, id)): Path<(String, String)>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    if let Some(limited) = record(
        &state,
        "PUT",
        &format!("/clip/v2/resource/{rtype}/{id}"),
        &body,
    ) {
        return limited;
    }
    if !authorized(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut s = state.lock().unwrap();
    match rtype.as_str() {
        "entertainment_configuration" => update_area(&mut s, &id, &body),
        "light" => {
            if body.pointer("/identify/action") == Some(&json!("identify")) {
                s.identified.push(id.clone());
            }
            let light = s.lights.iter_mut().find(|l| l["id"] == id.as_str());
            if let Some(light) = light.filter(|l| l["mode"] != "streaming") {
                for part in ["on", "dimming", "color", "color_temperature"] {
                    if let Some(value) = body.get(part) {
                        light[part] = value.clone();
                    }
                }
                if body.get("color").is_some() {
                    light["color_temperature"]["mirek"] = Value::Null;
                }
            }
            data(&[rid(&id, "light")])
        }
        "device" => {
            // Renaming a device renames its light
            let name = body["metadata"]["name"].clone();
            for device in s.devices.iter_mut().filter(|d| d["id"] == id.as_str()) {
                device["metadata"]["name"] = name.clone();
            }
            for light in s
                .lights
                .iter_mut()
                .filter(|l| l["owner"]["rid"] == id.as_str())
            {
                light["metadata"]["name"] = name.clone();
            }
            data(&[rid(&id, "device")])
        }
        _ => error(StatusCode::NOT_FOUND, "no such resource"),
    }
}

fn update_area(s: &mut State_, id: &str, body: &Value) -> Response {
    let me = rid(APPLICATION_ID, "auth_v1");
    let Some(index) = s.configurations.iter().position(|c| c["id"] == id) else {
        return error(StatusCode::NOT_FOUND, "no such area");
    };
    match body["action"].as_str() {
        Some("start") => {
            if s.start_failures > 0 {
                s.start_failures -= 1;
                return error(StatusCode::INTERNAL_SERVER_ERROR, "busy");
            }
            // Starting doesn't change the owner of a stream that already runs
            if s.configurations[index]["status"] != "active" {
                s.configurations[index]["status"] = json!("active");
                s.configurations[index]["active_streamer"] = me;
                s.stream_lights(index);
            }
        }
        Some("stop") => {
            if s.configurations[index]["status"] == "active" {
                s.release_lights();
            }
            s.configurations[index]["status"] = json!("inactive");
            s.configurations[index]
                .as_object_mut()
                .unwrap()
                .remove("active_streamer");
        }
        _ => {
            if let Some(name) = body.pointer("/metadata/name") {
                s.configurations[index]["metadata"]["name"] = name.clone();
            }
            if let Some(kind) = body.get("configuration_type") {
                s.configurations[index]["configuration_type"] = kind.clone();
            }
            if let Some(locations) = body.get("locations") {
                // A bridge doesn't move the lights of an area that streams
                if s.configurations[index]["status"] == "active" {
                    return error(StatusCode::FORBIDDEN, "the area is streaming");
                }
                let channels = derived_channels(s, locations);
                s.configurations[index]["channels"] = json!(channels);
                s.configurations[index]["locations"] = locations.clone();
            }
        }
    }
    data(&[rid(id, "entertainment_configuration")])
}

async fn remove(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path((rtype, id)): Path<(String, String)>,
) -> Response {
    if let Some(limited) = record(
        &state,
        "DELETE",
        &format!("/clip/v2/resource/{rtype}/{id}"),
        &Value::Null,
    ) {
        return limited;
    }
    if !authorized(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut s = state.lock().unwrap();
    s.configurations.retain(|c| c["id"] != id.as_str());
    data(&[rid(&id, &rtype)])
}
