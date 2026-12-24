//! Finding controllers to ask (RB-16 step 4, ADR-0058): a search over mDNS when
//! a person at a source asks for it. Whatever it finds is only what somebody on
//! the LAN claims; the code of ADR-0045 proves the controller.

use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use folo_discovery::MAX_CONTROLLERS;
use folo_identity::{fingerprint, node_id};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::node::Node;
use crate::server::error;
use crate::source_links::unix_now;
use crate::{api, discovery};

/// One search at a time, with when the last one ended and what it found.
#[derive(Default)]
pub struct Search(Mutex<Option<(Instant, Value)>>);

/// One answer to a search.
pub(crate) struct Answer {
    pub key: [u8; 32],
    pub name: String,
    pub addresses: Vec<String>,
}

/// The answers as the client API gives them: one entry per key, by name.
fn listed(answers: &[Answer], seen: u64) -> Value {
    let mut keys: Vec<[u8; 32]> = Vec::new();
    for answer in answers {
        if !keys.contains(&answer.key) {
            keys.push(answer.key);
        }
    }
    let mut controllers: Vec<(String, String, Value)> = Vec::new();
    for key in keys {
        let own: Vec<&Answer> = answers.iter().filter(|a| a.key == key).collect();
        let id = node_id(&key);
        // Which of two names is right can't be told
        let agreed = own.iter().all(|answer| answer.name == own[0].name);
        let name = if agreed {
            own[0].name.clone()
        } else {
            fingerprint(&id)
        };
        let addresses: Vec<Vec<String>> = own.iter().map(|a| a.addresses.clone()).collect();
        let entry = json!({
            "id": id,
            "fingerprint": fingerprint(&id),
            "public_key": URL_SAFE_NO_PAD.encode(key),
            "name": name,
            "addresses": discovery::in_turn(&addresses, &[]),
            "last_seen": seen,
        });
        controllers.push((name.to_lowercase(), id, entry));
    }
    controllers.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let controllers: Vec<Value> = controllers.into_iter().map(|(_, _, entry)| entry).collect();
    json!({"controllers": controllers, "more": answers.len() >= MAX_CONTROLLERS})
}

/// `POST /system/controllers/discover`: the controllers that answer a search
/// now. Who asks while one runs gets its answer.
pub async fn discover(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    if node.role != "source" {
        let why = "this node is a controller";
        return error(StatusCode::CONFLICT, "not_a_source", why);
    }
    let asked = Instant::now();
    let mut last = node.joiner.search.0.lock().await;
    if let Some((ended, found)) = &*last
        && *ended >= asked
    {
        return Json(found.clone()).into_response();
    }
    // Here, as it may have been turned off while another search ran
    if !node.settings().settings.discovery.enabled {
        let why = "finding controllers over mDNS is turned off (discovery.enabled)";
        return error(StatusCode::CONFLICT, "discovery_off", why);
    }
    match discovery::controllers().await {
        Ok(answers) => {
            let found = listed(&answers, unix_now());
            *last = Some((Instant::now(), found.clone()));
            Json(found).into_response()
        }
        Err(why) => {
            log::warn!("controllers can't be looked for: {why}");
            let why = "mDNS doesn't start on this computer: use an invite, or the address and key that the controller shows";
            error(StatusCode::SERVICE_UNAVAILABLE, "discovery_failed", why)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use folo_discovery::{Advert, Advertiser, Network};
    use folo_identity::Identity;
    use folo_protocol::generated::FoundControllers;

    use super::*;

    const PEER: &str = "127.0.0.1:50000";

    fn answer(key: u8, name: &str, addresses: &[&str]) -> Answer {
        Answer {
            key: [key; 32],
            name: name.into(),
            addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    fn checked(found: &Value) -> &Vec<Value> {
        serde_json::from_value::<FoundControllers>(found.clone()).expect("FoundControllers");
        found["controllers"].as_array().unwrap()
    }

    #[test]
    fn a_forged_answer_for_a_key_neither_hides_nor_doubles_the_controller() {
        let real = answer(1, "Living room", &["tv.local:8777", "10.0.0.5:8777"]);
        let elsewhere = answer(1, "Living room", &["10.0.0.66:8777"]);
        let found = listed(&[elsewhere, real], 7);
        let entries = checked(&found);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["id"], node_id(&[1; 32]));
        assert_eq!(entries[0]["fingerprint"], fingerprint(&node_id(&[1; 32])));
        assert_eq!(entries[0]["name"], "Living room");
        assert_eq!(entries[0]["last_seen"], 7);
        assert_eq!(
            entries[0]["addresses"],
            json!(["10.0.0.66:8777", "tv.local:8777", "10.0.0.5:8777"])
        );
        assert_eq!(found["more"], false);
    }

    #[test]
    fn a_name_that_its_answers_disagree_about_isnt_shown() {
        let found = listed(
            &[
                answer(1, "Living room", &["10.0.0.5:8777"]),
                answer(1, "Kitchen", &["10.0.0.66:8777"]),
            ],
            7,
        );
        let entry = &checked(&found)[0];
        assert_eq!(entry["name"], entry["fingerprint"]);
    }

    /// Two controllers with one name are two entries, each with its fingerprint,
    /// and nothing tells one from the other as better.
    #[test]
    fn a_copied_name_is_an_entry_like_any_other() {
        let found = listed(
            &[
                answer(1, "Living room", &["10.0.0.5:8777"]),
                answer(2, "Living room", &["10.0.0.66:8777"]),
                answer(3, "attic", &["10.0.0.7:8777"]),
            ],
            7,
        );
        let entries = checked(&found);
        let names: Vec<&str> = entries.iter().filter_map(|e| e["name"].as_str()).collect();
        assert_eq!(names, ["attic", "Living room", "Living room"]);
        assert_ne!(entries[1]["fingerprint"], entries[2]["fingerprint"]);
        let fields = |entry: &Value| {
            entry
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(fields(&entries[1]), fields(&entries[2]));
    }

    #[test]
    fn a_flood_is_cut_and_told() {
        let many: Vec<String> = (0..17).map(|n| format!("10.9.9.{n}:8777")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let mut flood = vec![answer(1, "Living room", &["10.0.0.5:8777"])];
        for host in 1..u8::try_from(MAX_CONTROLLERS).unwrap() {
            let mut forged = answer(1, "Living room", &many);
            for address in &mut forged.addresses {
                *address = address.replace("10.9.", &format!("10.{host}."));
            }
            flood.push(forged);
        }
        let found = listed(&flood, 7);
        assert_eq!(found["more"], true);
        let addresses = checked(&found)[0]["addresses"].as_array().unwrap();
        assert_eq!(addresses.len(), 32);
        assert!(addresses.contains(&json!("10.0.0.5:8777")));
    }

    fn source(node_toml: &str) -> (Arc<Node>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("folo-search-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        (crate::node::for_tests(&dir, node_toml), dir)
    }

    async fn stop(node: Arc<Node>, dir: PathBuf) {
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    async fn ask(node: &Arc<Node>, peer: &str) -> (StatusCode, Value) {
        let peer = ConnectInfo(peer.parse().unwrap());
        let answer = discover(State(Arc::clone(node)), peer).await;
        let status = answer.status();
        let body = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
        (status, serde_json::from_slice(&body.unwrap()).unwrap())
    }

    #[tokio::test]
    async fn only_a_source_searches_for_its_own_machine_and_while_that_is_on() {
        for (node_toml, peer, status, code) in [
            (
                "role = \"source\"\n",
                "192.168.1.9:50000",
                403,
                "loopback_only",
            ),
            ("", PEER, 409, "not_a_source"),
            (
                "role = \"source\"\n[discovery]\nenabled = false\n",
                PEER,
                409,
                "discovery_off",
            ),
        ] {
            let (node, dir) = source(node_toml);
            let started = Instant::now();
            let (answered, body) = ask(&node, peer).await;
            assert_eq!(answered.as_u16(), status);
            assert_eq!(body["error"]["code"], code);
            assert!(started.elapsed() < Duration::from_secs(2), "it searched");
            stop(node, dir).await;
        }
    }

    /// For real, on loopback alone: a controller and one that copies its name.
    #[tokio::test]
    async fn a_source_lists_the_controllers_that_answer() {
        let keys = [(); 2].map(|()| *Identity::generate().unwrap().public_key_bytes());
        let adverts = keys.map(|public_key| {
            let advert = Advert {
                public_key,
                api: "1.10.0".into(),
                name: "Living\u{202e} room\u{1b}[2J".into(),
                host: format!("folo-{}", node_id(&public_key)),
                port: 8777,
            };
            Advertiser::start(Network::LOOPBACK, advert).unwrap()
        });
        let (node, dir) = source("role = \"source\"\n");
        let deadline = Instant::now() + Duration::from_secs(60);
        let own = loop {
            // Two at once share a search
            let ((status, found), (_, same)) = tokio::join!(ask(&node, PEER), ask(&node, PEER));
            assert_eq!(status, StatusCode::OK);
            assert_eq!(found, same);
            let mut own = checked(&found).clone();
            own.retain(|c| keys.iter().any(|key| c["id"] == node_id(key)));
            if own.len() == 2 {
                break own;
            }
            assert!(Instant::now() < deadline, "no answer: {found}");
        };
        for controller in own {
            assert_eq!(controller["name"], "Living room[2J");
            let key = keys.iter().find(|key| controller["id"] == node_id(*key));
            assert_eq!(
                controller["public_key"],
                URL_SAFE_NO_PAD.encode(key.unwrap())
            );
        }
        for advertiser in adverts {
            advertiser.stop().await;
        }
        stop(node, dir).await;
    }
}
