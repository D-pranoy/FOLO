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

/// One search at a time, with the last one.
#[derive(Default)]
pub struct Search(Mutex<Option<Searched>>);

/// A search that ended: for whom, when, and what it found.
struct Searched {
    wanted: Option<String>,
    ended: Instant,
    found: Value,
}

/// The most addresses of one entry: as many as a search keeps answers, so that
/// each of them has at least one place (ADR-0058 D2).
const MAX_ADDRESSES: usize = MAX_CONTROLLERS;

/// One answer to a search.
#[derive(Clone)]
pub(crate) struct Answer {
    pub key: [u8; 32],
    pub name: String,
    pub addresses: Vec<String>,
}

/// The addresses of one key's answers, and whether some were left out. They are
/// shared out one of each answer at a time, its IP addresses first, as its name
/// may lead nowhere: whoever sends many answers pushes out none that the search
/// kept. What is left has the names first, as in an invite.
fn shared_out(answers: &[&Answer]) -> (Vec<String>, bool) {
    let is_name = |address: &String| address.contains(".local:");
    let ordered: Vec<Vec<String>> = answers
        .iter()
        .map(|answer| {
            let mut own = answer.addresses.clone();
            own.sort_by_key(is_name);
            own
        })
        .collect();
    let mut addresses = discovery::in_turn(&ordered, &[], MAX_ADDRESSES);
    let mut all = ordered.iter().flatten();
    let cut = all.any(|address| !addresses.contains(address));
    addresses.sort_by_key(|address| !is_name(address));
    (addresses, cut)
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
        let name = if agreed { own[0].name.as_str() } else { "" };
        let (addresses, cut) = shared_out(&own);
        let entry = json!({
            "id": id,
            "fingerprint": fingerprint(&id),
            "public_key": URL_SAFE_NO_PAD.encode(key),
            "name": name,
            "addresses": addresses,
            "more": cut,
            "last_seen": seen,
        });
        controllers.push((name.to_lowercase(), id, entry));
    }
    controllers.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let controllers: Vec<Value> = controllers.into_iter().map(|(_, _, entry)| entry).collect();
    json!({"controllers": controllers, "more": answers.len() >= MAX_CONTROLLERS})
}

/// The node id a search is for, or `None` for every controller.
///
/// # Errors
///
/// For a body that isn't `{id?}`.
fn wanted_of(body: &Value) -> Result<Option<String>, ()> {
    let fields = body.as_object().ok_or(())?;
    if fields.is_empty() {
        return Ok(None);
    }
    let id = fields.get("id").and_then(Value::as_str).ok_or(())?;
    let right = id.len() == 16 && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7'));
    if right && fields.len() == 1 {
        Ok(Some(id.to_owned()))
    } else {
        Err(())
    }
}

/// `POST /system/controllers/discover`: the controllers that answer a search
/// now, or only what answers for one `id`. Who asks the same while a search runs
/// gets its answer.
pub async fn discover(
    State(node): State<Arc<Node>>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    body: api::Body,
) -> Response {
    if let Some(refused) = api::loopback_only(peer) {
        return refused;
    }
    let body = if api::no_body(&body) {
        json!({})
    } else {
        match api::read_json(body) {
            Ok(body) => body,
            Err(refused) => return *refused,
        }
    };
    let Ok(wanted) = wanted_of(&body) else {
        let why = "the body must be {id?}, with a controller's node id";
        return error(StatusCode::BAD_REQUEST, "bad_body", why);
    };
    if node.role != "source" {
        let why = "this node is a controller";
        return error(StatusCode::CONFLICT, "not_a_source", why);
    }
    let asked = Instant::now();
    let mut last = node.joiner.search.0.lock().await;
    if let Some(last) = &*last
        && last.ended >= asked
        && last.wanted == wanted
    {
        return Json(last.found.clone()).into_response();
    }
    // Here, as it may have been turned off while another search ran
    if !node.settings().settings.discovery.enabled {
        let why = "finding controllers over mDNS is turned off (discovery.enabled)";
        return error(StatusCode::CONFLICT, "discovery_off", why);
    }
    match discovery::controllers(wanted.clone()).await {
        Ok(answers) => {
            let found = listed(&answers, unix_now());
            *last = Some(Searched {
                wanted,
                ended: Instant::now(),
                found: found.clone(),
            });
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
            json!(["tv.local:8777", "10.0.0.66:8777", "10.0.0.5:8777"])
        );
        assert_eq!(entries[0]["more"], false);
        assert_eq!(found["more"], false);
    }

    #[test]
    fn a_name_that_its_answers_disagree_about_isnt_given() {
        let found = listed(
            &[
                answer(1, "Living room", &["10.0.0.5:8777"]),
                answer(1, "Kitchen", &["10.0.0.66:8777"]),
            ],
            7,
        );
        assert_eq!(checked(&found)[0]["name"], "");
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

    /// M3 of the review: whichever comes first, and however the forged answers
    /// sort, the address that the real one came with stays.
    #[test]
    fn a_flood_pushes_no_answer_out_of_its_entry() {
        let real = answer(1, "Living room", &["tv.local:8777", "10.0.0.5:8777"]);
        let flood: Vec<Answer> = (1..MAX_CONTROLLERS)
            .map(|host| {
                let name = format!("evil{host}.local:1");
                let ips = (0..16).map(|n| format!("10.{host}.9.{n}:1"));
                Answer {
                    addresses: std::iter::once(name).chain(ips).collect(),
                    ..real.clone()
                }
            })
            .collect();
        for at in [0, 32, flood.len()] {
            let mut answers = flood.clone();
            answers.insert(at, real.clone());
            let found = listed(&answers, 7);
            assert_eq!(found["more"], true);
            let entry = &checked(&found)[0];
            assert_eq!(entry["more"], true);
            let addresses = entry["addresses"].as_array().unwrap();
            assert_eq!(addresses.len(), MAX_ADDRESSES);
            assert!(addresses.contains(&json!("10.0.0.5:8777")), "{at}");
        }
        // Half as many leave the name in too, and it is tried early
        let mut answers = flood[..31].to_vec();
        answers.push(real);
        let found = listed(&answers, 7);
        assert_eq!(found["more"], false);
        let addresses = checked(&found)[0]["addresses"].as_array().unwrap().clone();
        let name = addresses.iter().position(|a| a == "tv.local:8777");
        assert!(name.unwrap() < 32 && addresses.contains(&json!("10.0.0.5:8777")));
    }

    #[test]
    fn a_search_is_for_every_controller_or_for_one() {
        let id = "k3xq2mfaq7tc4pzr";
        assert_eq!(wanted_of(&json!({})), Ok(None));
        assert_eq!(wanted_of(&json!({"id": id})), Ok(Some(id.into())));
        for bad in [
            json!(null),
            json!([]),
            json!({"id": "k3xq-2mfa-q7tc-4pzr"}),
            json!({"id": "k3xq"}),
            json!({"id": 5}),
            json!({"id": id, "more": 1}),
            json!({"name": "TV"}),
        ] {
            assert!(wanted_of(&bad).is_err(), "{bad}");
        }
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
        ask_for(node, peer, String::new()).await
    }

    async fn ask_for(node: &Arc<Node>, peer: &str, body: String) -> (StatusCode, Value) {
        let peer = ConnectInfo(peer.parse().unwrap());
        let answer = discover(State(Arc::clone(node)), peer, Ok(body.into())).await;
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
            let key = keys.iter().find(|key| controller["id"] == node_id(key));
            assert_eq!(
                controller["public_key"],
                URL_SAFE_NO_PAD.encode(key.unwrap())
            );
        }
        // For one of them, the other takes no place
        let wanted = node_id(&keys[0]);
        loop {
            let body = json!({"id": wanted}).to_string();
            let (status, found) = ask_for(&node, PEER, body).await;
            assert_eq!(status, StatusCode::OK);
            let entries = checked(&found);
            assert!(entries.iter().all(|c| c["id"] == wanted), "{found}");
            if !entries.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "no answer: {found}");
        }
        for advertiser in adverts {
            advertiser.stop().await;
        }
        stop(node, dir).await;
    }
}
