//! CORS (RB-15 step 7, docs/architecture/security.md#cors): the pages that the
//! desktop and Android apps carry may call the API. They need a key like any
//! other client, which server.rs sees to; here is only what lets a browser
//! engine send their requests and read the answers.

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// The origins Tauri 2 gives an app's pages: on Windows and Android, and on
/// Linux and macOS.
const APP_ORIGINS: [&str; 2] = ["http://tauri.localhost", "tauri://localhost"];
const METHODS: &str = "GET, POST, PUT, DELETE";
const HEADERS: &str = "authorization, content-type, if-match";
/// What a page may read of an answer besides the headers it always may.
const EXPOSED: &str = "retry-after, content-disposition";
/// How long a browser engine may keep a preflight's answer, in seconds.
const MAX_AGE: &str = "600";

/// The app's origin an API request comes from, if it does.
pub fn app_origin(request: &Request) -> Option<&'static str> {
    if !request.uri().path().starts_with("/api/") {
        return None;
    }
    let mut origins = request.headers().get_all(header::ORIGIN).iter();
    let origin = origins.next()?;
    // Two of them name nobody
    if origins.next().is_some() {
        return None;
    }
    APP_ORIGINS.into_iter().find(|app| origin == app)
}

/// Whether the request only asks what the real one may do.
pub fn is_preflight(request: &Request) -> bool {
    request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD)
}

/// The answer to an app's preflight; [`let_read`] adds its origin.
pub fn preflight() -> Response {
    let headers = [
        (header::ACCESS_CONTROL_ALLOW_METHODS, METHODS),
        (header::ACCESS_CONTROL_ALLOW_HEADERS, HEADERS),
        (header::ACCESS_CONTROL_MAX_AGE, MAX_AGE),
    ];
    (StatusCode::NO_CONTENT, headers).into_response()
}

/// Lets the app's page at `origin` read an answer. Never with credentials: a
/// cookie doesn't count for it.
pub fn let_read(origin: &'static str, headers: &mut HeaderMap) {
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static(origin),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static(EXPOSED),
    );
    headers.append(header::VARY, HeaderValue::from_static("origin"));
}
