//! Asking a typed address which bridge it is: what comes back is a claim, held to the checks of
//! `docs/integrations/hue.md` and worth nothing to a pairing.

mod support;

use std::sync::Arc;

use folo_protocol::generated::{HueBridge, ProviderInstance};
use folo_provider::{PairFailure, PairRequest, ProviderError, ProviderKind};
use folo_provider_hue::HueKind;
use folo_provider_hue::trust::{Fingerprint, MemoryPins, PinStore};
use serde_json::{Value, json};
use support::fake_bridge::{BRIDGE_ID, Certificate, FakeBridge};

/// Pins that fail the test when a probe touches them.
struct Untouchable;

impl PinStore for Untouchable {
    fn pinned(&self, _: &str) -> Option<Fingerprint> {
        panic!("a probe read a pin")
    }
}

fn at(bridge: &FakeBridge, bridge_id: &str) -> ProviderInstance {
    serde_json::from_value(json!({
        "id": "typed", "kind": "hue", "name": "Bridge",
        "settings": {
            "kind": "hue", "bridge_id": bridge_id,
            "address": format!("127.0.0.1:{}", bridge.endpoint.https_port),
        },
    }))
    .unwrap()
}

async fn probe(bridge: &FakeBridge) -> Result<HueBridge, ProviderError> {
    let mut options = support::options(bridge);
    options.pins = Arc::new(Untouchable);
    let kind = HueKind::new(options);
    let answer = kind.probe(&at(bridge, "")).unwrap().await;
    // Whatever came of it, one request was made
    assert_eq!(bridge.requests(), ["GET /api/config"]);
    answer
}

fn claims(change: &Value) -> Value {
    let mut claims = json!({
        "name": "Hue Bridge", "bridgeid": BRIDGE_ID, "modelid": "BSB002",
        "swversion": "1", "apiversion": "1.65.0",
    });
    for (key, value) in change.as_object().unwrap() {
        claims[key] = value.clone();
    }
    claims
}

#[tokio::test]
async fn a_bridge_says_who_it_is_and_whether_signify_signed_it() {
    for (certificate, signed) in [
        (Certificate::Signed, true),
        (Certificate::SelfSigned, false),
    ] {
        let bridge = FakeBridge::with_certificate(certificate).await;
        let found = probe(&bridge).await.unwrap();
        assert_eq!(*found.bridge_id, BRIDGE_ID.to_lowercase());
        assert_eq!((found.model.as_str(), found.signed), ("BSB002", signed));
        assert_eq!(
            *found.address,
            format!("127.0.0.1:{}", bridge.endpoint.https_port)
        );
    }
}

#[tokio::test]
async fn a_certificate_for_another_name_is_refused() {
    let bridge = FakeBridge::with_certificate(Certificate::WrongName).await;
    let error = probe(&bridge).await.unwrap_err();
    assert!(error.to_string().starts_with(NO_BRIDGE), "{error}");

    // A genuine certificate doesn't back a claim to another bridge's id
    let bridge = FakeBridge::start().await;
    bridge.state().claims = Some(claims(&json!({"bridgeid": "001788fffe999999"})));
    let error = probe(&bridge).await.unwrap_err();
    assert!(error.to_string().starts_with(NO_BRIDGE), "{error}");
}

#[tokio::test]
async fn only_a_bridge_folo_can_use_is_answered() {
    for change in [
        json!({"modelid": "BSB001"}),
        json!({"apiversion": "1.21.0"}),
        json!({"bridgeid": ""}),
        json!({"bridgeid": "not-an-id"}),
        json!({"bridgeid": 7}),
        // More than an answer about itself needs
        json!({"padding": "x".repeat(70_000)}),
    ] {
        let bridge = FakeBridge::with_certificate(Certificate::SelfSigned).await;
        bridge.state().claims = Some(claims(&change));
        assert!(probe(&bridge).await.is_err());
    }
}

const NO_BRIDGE: &str = "no Hue bridge that FOLO can use answered at this address";

#[tokio::test]
async fn an_address_without_a_bridge_gets_one_answer_whatever_is_there() {
    let mut told = Vec::new();
    // Another device, a wrong answer, one that is too long
    for claims in [
        json!({"name": "NAS", "secret": "s3cret"}),
        json!([1, 2]),
        claims(&json!({"bridgeid": "s3cret"})),
        claims(&json!({"padding": "x".repeat(70_000)})),
    ] {
        let bridge = FakeBridge::start().await;
        bridge.state().claims = Some(claims);
        told.push(probe(&bridge).await.unwrap_err().to_string());
    }
    // Nobody there, and something that takes the connection and says nothing
    let bridge = FakeBridge::start().await;
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut options = support::options(&bridge);
    options.rest.timeout = std::time::Duration::from_millis(300);
    let kind = HueKind::new(options);
    for port in [1, silent.local_addr().unwrap().port()] {
        let mut candidate = serde_json::to_value(at(&bridge, "")).unwrap();
        candidate["settings"]["address"] = json!(format!("127.0.0.1:{port}"));
        let candidate = serde_json::from_value(candidate).unwrap();
        let error = kind.probe(&candidate).unwrap().await.unwrap_err();
        told.push(error.to_string());
    }
    // A bridge of another name or too old a one is no exception
    for change in [
        json!({"bridgeid": "001788fffe999999"}),
        json!({"modelid": "BSB001"}),
        json!({"apiversion": "1.21.0"}),
    ] {
        let bridge = FakeBridge::start().await;
        bridge.state().claims = Some(claims(&change));
        told.push(probe(&bridge).await.unwrap_err().to_string());
    }
    assert_eq!(told.len(), 9);
    assert!(told[0].starts_with(NO_BRIDGE), "{}", told[0]);
    assert!(told.iter().all(|t| *t == told[0]), "{told:?}");
}

#[tokio::test]
async fn a_probe_waits_no_longer_than_one_request() {
    let bridge = FakeBridge::start().await;
    {
        let mut state = bridge.state();
        state.rate_limited = 2;
        state.retry_after = 10;
    }
    let mut options = support::options(&bridge);
    options.rest.timeout = std::time::Duration::from_millis(500);
    let started = std::time::Instant::now();
    let kind = HueKind::new(options);
    let error = kind.probe(&at(&bridge, "")).unwrap().await.unwrap_err();
    assert!(error.to_string().starts_with(NO_BRIDGE), "{error}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[tokio::test]
async fn the_name_is_made_fit_to_show() {
    for (told, shown) in [
        ("Stue\u{0}\n\u{1b}[31m", "Stue[31m".to_owned()),
        (" \t ", "Hue bridge".to_owned()),
        ("å".repeat(100).as_str(), "å".repeat(64)),
    ] {
        let bridge = FakeBridge::start().await;
        bridge.state().claims = Some(claims(&json!({"name": told})));
        assert_eq!(*probe(&bridge).await.unwrap().name, shown);
    }
}

#[tokio::test]
async fn a_probed_bridge_still_has_to_be_confirmed_to_pair() {
    let bridge = FakeBridge::with_certificate(Certificate::SelfSigned).await;
    let mut options = support::options(&bridge);
    let pins = Arc::new(MemoryPins::default());
    options.pins = Arc::clone(&pins) as Arc<dyn PinStore>;
    let kind = HueKind::new(options);
    let found = kind.probe(&at(&bridge, "")).unwrap().await.unwrap();

    let typed = at(&bridge, &found.bridge_id);
    let (waiting, _told) = tokio::sync::mpsc::channel(1);
    let refused = kind
        .pair(&typed, PairRequest::default(), waiting)
        .unwrap()
        .await;
    let Err(PairFailure::Unconfirmed {
        certificate_sha256,
        changed: false,
        ..
    }) = refused
    else {
        panic!("the certificate wasn't asked about");
    };
    assert_eq!(certificate_sha256.len(), 64);
    assert_eq!(pins.pinned(BRIDGE_ID), None);

    // Trusted before, by a pin or by Signify when it was paired: this one is a change
    let paired = PairRequest {
        paired_before: true,
        ..PairRequest::default()
    };
    for (pin, request) in [(None, paired), (Some([7; 32]), PairRequest::default())] {
        if let Some(pin) = pin {
            pins.pin(BRIDGE_ID, pin);
        }
        let (waiting, _told) = tokio::sync::mpsc::channel(1);
        let refused = kind.pair(&typed, request, waiting).unwrap().await;
        assert!(
            matches!(refused, Err(PairFailure::Unconfirmed { changed: true, .. })),
            "{pin:?}"
        );
        assert_eq!(pins.pinned(BRIDGE_ID), pin);
    }
    assert!(!bridge.requests().iter().any(|r| r.starts_with("POST")));
}
