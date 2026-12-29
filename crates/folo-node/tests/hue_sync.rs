//! The node's Hue zone sync (RB-13 step 8), against the Hue provider's fake bridge: it syncs a
//! linked zone by itself, follows both sides and asks about conflicts.

#[path = "../../folo-provider-hue/tests/support/mod.rs"]
#[allow(clippy::pedantic)]
mod support;

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use folo_node::cli::{LocationArgs, RunArgs};
use folo_provider::Registry;
use folo_provider_hue::HueKind;
use serde_json::{Value, json};
use support::fake_bridge::{AREA, BRIDGE_ID, CLIENT_KEY, FakeBridge, USERNAME};
use tokio::sync::oneshot;

/// The node's logger is global to the process, so nodes in this process run one at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Node {
    home: PathBuf,
    port: u16,
    stop: Option<oneshot::Sender<()>>,
    done: Option<tokio::task::JoinHandle<u8>>,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Node {
    /// A node paired with the fake bridge as instance `hue1`.
    async fn start(bridge: &FakeBridge) -> Self {
        let home = std::env::temp_dir().join(format!("folo-hue-test-{}", folo_store::new_id()));
        std::fs::create_dir_all(&home).unwrap();
        let mut node = Self {
            home,
            port: 0,
            stop: None,
            done: None,
        };
        node.run(bridge).await;
        // The credentials first: the instance reads them when it is made
        let mut secrets = folo_store::read_secrets(&node.home).unwrap();
        secrets["providers"]["hue1"] = json!({"app_key": USERNAME, "client_key": CLIENT_KEY});
        folo_store::write_secrets(&node.home, &secrets, "abcd1234").unwrap();
        // The node reads its credentials at the start and on a reload
        let reloaded = node
            .call("POST", "/api/v1/system/reload", Some(&json!({})))
            .await;
        assert_eq!(reloaded.0, 200, "{}", reloaded.1);
        let provider = json!({
            "id": "hue1", "kind": "hue", "name": "Bridge",
            "settings": {
                "kind": "hue", "bridge_id": BRIDGE_ID,
                "address": format!("127.0.0.1:{}", bridge.endpoint.https_port),
            },
        });
        let made = node
            .call("POST", "/api/v1/providers", Some(&provider))
            .await;
        assert_eq!(made.0, 201, "{}", made.1);
        node
    }

    async fn run(&mut self, bridge: &FakeBridge) {
        self.port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut registry = Registry::new();
        registry.register(Arc::new(HueKind::new(support::options(bridge))));
        let args = RunArgs {
            port: Some(self.port.to_string()),
            local_source: Some("off".to_owned()),
            ..RunArgs::default()
        };
        let location = LocationArgs {
            home: Some(self.home.clone()),
            service: false,
        };
        let (stop, stopped) = oneshot::channel::<()>();
        self.stop = Some(stop);
        self.done = Some(tokio::spawn(async move {
            folo_node::node::run_with_providers(&location, &args, None, registry, async {
                let _ = stopped.await;
            })
            .await
        }));
        let port = self.port;
        until("the node", || {
            TcpStream::connect(("127.0.0.1", port)).is_ok()
        })
        .await;
    }

    async fn stop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        let done = tokio::time::timeout(Duration::from_secs(30), self.done.take().unwrap());
        assert_eq!(done.await.expect("the node stops").unwrap(), 0);
    }

    /// Stops a node that can't save its documents.
    async fn stop_unsaved(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        let done = tokio::time::timeout(Duration::from_secs(30), self.done.take().unwrap());
        done.await.expect("the node stops").unwrap();
    }

    async fn call(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let port = self.port;
        let body = body.map(Value::to_string).unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
            let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
            (status, serde_json::from_str(body).unwrap_or(Value::Null))
        })
        .await
        .unwrap()
    }

    async fn zone(&self, id: &str) -> Value {
        self.call("GET", &format!("/api/v1/zones/{id}"), None)
            .await
            .1
    }

    async fn make_zone(&self, zone: Value) -> String {
        let (status, made) = self.call("POST", "/api/v1/zones", Some(&zone)).await;
        assert_eq!(status, 201, "{made}");
        made["id"].as_str().unwrap().to_owned()
    }

    async fn zone_when(&self, id: &str, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let zone = self.zone(id).await;
            if wanted(&zone) {
                return zone;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {zone}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn sync(&self, body: Value) -> (u16, Value) {
        let path = "/api/v1/providers/hue1/admin/zone_sync";
        self.call("POST", path, Some(&body)).await
    }

    /// Waits until the node is connected to the bridge.
    async fn connected(&self) {
        let path = "/api/v1/providers/hue1/admin/entertainment";
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.call("GET", path, None).await.0 != 200 {
            assert!(Instant::now() < deadline, "timed out connecting");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// What the node kept of the zone's last sync.
    fn base(&self, zone: &str) -> Value {
        std::fs::read(self.home.join("hue-sync.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .map_or(Value::Null, |links| links[zone]["base"].clone())
    }
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn writes(bridge: &FakeBridge) -> Vec<String> {
    bridge
        .requests()
        .into_iter()
        .filter(|r| !r.starts_with("GET"))
        .collect()
}

/// Renames the first area on the bridge, as the Hue app does; `tell` sends its event.
fn rename_on_bridge(bridge: &FakeBridge, name: &str, tell: bool) {
    bridge.state().configurations[0]["metadata"]["name"] = json!(name);
    if tell {
        bridge.send_event(&json!([{"type": "update", "data": [{
            "type": "entertainment_configuration", "id": AREA, "metadata": {"name": name},
        }]}]));
    }
}

async fn watched(bridge: &FakeBridge) {
    until("the event stream", || {
        bridge
            .requests()
            .iter()
            .any(|r| r.contains("/eventstream/"))
    })
    .await;
}

fn linked(name: &str, mode: &str) -> Value {
    // Inactive, so the output never streams to the bridge: only sync writes to it
    json!({
        "name": name, "type": "screen", "active": false,
        "hue_sync": {"mode": mode, "configuration_id": AREA},
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_imported_zone_follows_its_area_and_the_bridge_is_never_written() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let id = node.make_zone(linked("Empty", "import")).await;
    let zone = node
        .zone_when(&id, "the import", |z| z["name"] == "TV")
        .await;
    assert_eq!(zone["targets"].as_array().unwrap().len(), 2);
    assert_eq!(zone["targets"][0]["provider"]["instance"], "hue1");

    watched(&bridge).await;
    rename_on_bridge(&bridge, "Cinema", true);
    node.zone_when(&id, "the new name", |z| z["name"] == "Cinema")
        .await;
    assert_eq!(writes(&bridge), Vec::<String>::new());
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_two_way_zone_follows_both_sides_and_asks_about_conflicts() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let id = node.make_zone(linked("TV", "two_way")).await;
    let mut zone = node
        .zone_when(&id, "the first sync", |z| {
            z["targets"].as_array().is_some_and(|t| t.len() == 2)
        })
        .await;
    until("the base", || node.base(&id)["name"] == "TV").await;

    // FOLO's change reaches the bridge
    zone["name"] = json!("Lounge");
    let path = format!("/api/v1/zones/{id}");
    assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    until("the export", || {
        bridge.area(AREA)["metadata"]["name"] == "Lounge"
    })
    .await;
    until("the new base", || node.base(&id)["name"] == "Lounge").await;

    // The bridge's change reaches FOLO
    watched(&bridge).await;
    rename_on_bridge(&bridge, "Cinema", true);
    let mut zone = node
        .zone_when(&id, "the import", |z| z["name"] == "Cinema")
        .await;
    until("the newer base", || node.base(&id)["name"] == "Cinema").await;

    // Both sides change it: nothing is written until a person says which
    rename_on_bridge(&bridge, "Theirs", false);
    zone["name"] = json!("Mine");
    let written = writes(&bridge).len();
    assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    let (status, preview) = node.sync(json!({"zone_id": id, "dry_run": true})).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["conflicts"][0]["key"], "name");
    assert_eq!(preview["applied"], false);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(writes(&bridge).len(), written);
    assert_eq!(node.zone(&id).await["name"], "Mine");
    assert_eq!(node.base(&id)["name"], "Cinema");

    let (status, done) = node
        .sync(json!({"zone_id": id, "resolutions": {"name": "hue"}}))
        .await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(node.zone(&id).await["name"], "Theirs");
    assert_eq!(node.base(&id)["name"], "Theirs");

    // Unlinked: the base is forgotten
    let mut zone = node.zone(&id).await;
    zone["hue_sync"]["mode"] = json!("off");
    assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    until("the base to go", || node.base(&id).is_null()).await;
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_zone_linked_again_at_once_starts_without_its_old_base() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let id = node.make_zone(linked("TV", "two_way")).await;
    until("the base", || node.base(&id)["name"] == "TV").await;
    let mut zone = node.zone(&id).await;

    // Off and on again before the node's next look, with a change on the bridge it wasn't told of
    rename_on_bridge(&bridge, "Theirs", false);
    let path = format!("/api/v1/zones/{id}");
    for mode in ["off", "two_way"] {
        zone["hue_sync"]["mode"] = json!(mode);
        assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    }
    // With the old base only the bridge would have changed the name, and it would win unasked
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(node.zone(&id).await["name"], "TV");
    let (status, preview) = node.sync(json!({"zone_id": id, "dry_run": true})).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["conflicts"][0]["key"], "name");
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_area_that_a_linked_zone_has_is_refused_to_every_other() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let taken = |answer: &(u16, Value)| {
        (answer.0, answer.1["error"]["code"].as_str()) == (409, Some("area_taken"))
    };
    let unlinked = |name: &str| {
        let mut zone = linked(name, "off");
        zone["type"] = json!("music");
        zone
    };
    // It comes first in the document, and that gives it no right to the area
    let early = node.make_zone(unlinked("Early")).await;
    let holder = node.make_zone(linked("TV", "two_way")).await;
    until("the first sync", || !node.base(&holder).is_null()).await;
    let writes_before = writes(&bridge).len();

    let made = node
        .call("POST", "/api/v1/zones", Some(&linked("New", "export")))
        .await;
    assert!(taken(&made), "{made:?}");
    let path = format!("/api/v1/zones/{early}");
    let mut zone = node.zone(&early).await;
    zone["hue_sync"]["mode"] = json!("export");
    let put = node.call("PUT", &path, Some(&zone)).await;
    assert!(taken(&put), "{put:?}");
    assert!(put.1["error"]["message"].as_str().unwrap().contains("TV"));
    assert_eq!(node.zone(&early).await["hue_sync"]["mode"], "off");
    // Nor by a whole request of its own
    let asked = json!({"mode": "export", "zone": zone, "configuration_id": AREA});
    let asked = node.sync(asked).await;
    assert!(taken(&asked), "{asked:?}");
    assert_eq!(writes(&bridge).len(), writes_before);

    // Free again: of two that link at once, one gets it
    let mut off = node.zone(&holder).await;
    off["hue_sync"]["mode"] = json!("off");
    let holder_path = format!("/api/v1/zones/{holder}");
    assert_eq!(node.call("PUT", &holder_path, Some(&off)).await.0, 200);
    let mut other = off.clone();
    other["hue_sync"]["mode"] = json!("two_way");
    let (one, two) = tokio::join!(
        node.call("PUT", &path, Some(&zone)),
        node.call("PUT", &holder_path, Some(&other)),
    );
    let refused = [&one, &two].into_iter().filter(|a| taken(a)).count();
    let stored = [&one, &two].into_iter().filter(|a| a.0 == 200).count();
    assert_eq!((stored, refused), (1, 1), "{one:?} {two:?}");
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn zones_that_share_an_area_from_before_load_and_wait_until_one_is_off() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let first = node.make_zone(linked("TV", "off")).await;
    let second = node.make_zone(linked("Den", "off")).await;
    node.stop().await;
    let file = node.home.join("zones.json");
    let mut document: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for zone in document["zones"].as_array_mut().unwrap() {
        if zone["hue_sync"]["configuration_id"] == AREA {
            zone["hue_sync"]["mode"] = json!("export");
        }
    }
    std::fs::write(&file, document.to_string()).unwrap();
    let area = bridge.area(AREA);
    node.run(&bridge).await;
    node.connected().await;

    // Both are there, neither writes, by itself or when asked, and either can be edited
    tokio::time::sleep(Duration::from_secs(3)).await;
    for id in [&first, &second] {
        assert_eq!(node.zone(id).await["hue_sync"]["mode"], "export");
        let (status, answer) = node.sync(json!({"zone_id": id})).await;
        assert_eq!(
            (status, &answer["error"]["code"]),
            (409, &json!("area_taken"))
        );
    }
    assert_eq!(bridge.area(AREA), area);
    let path = format!("/api/v1/zones/{second}");
    let mut zone = node.zone(&second).await;
    zone["name"] = json!("Study");
    assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    zone["hue_sync"]["mode"] = json!("off");
    assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    // The other one is synced now; it has no light, which the bridge isn't given
    let (_, answer) = node.sync(json!({"zone_id": first})).await;
    assert_ne!(answer["error"]["code"], "area_taken", "{answer}");
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_zone_is_linked_only_with_the_sync_that_was_previewed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    node.connected().await;
    let id = node.make_zone(linked("TV", "off")).await;
    let link = json!({"mode": "import", "configuration_id": AREA});
    let zone = node.zone(&id).await;
    let mut draft = link.clone();
    draft["zone"] = zone;
    draft["dry_run"] = json!(true);
    let shown = node.sync(draft.clone()).await.1;
    assert_eq!(shown["zone"]["name"], "TV", "{shown}");

    // Renamed in the Hue app since: the zone stays off, and the node syncs nothing by itself
    rename_on_bridge(&bridge, "Theirs", true);
    let ask = |seen: &Value| json!({"zone_id": id, "link": link, "if_seen": seen});
    let (status, refused) = node.sync(ask(&shown["seen"])).await;
    assert_eq!(
        (status, &refused["error"]["code"]),
        (409, &json!("changed"))
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    let zone = node.zone(&id).await;
    assert_eq!(
        (&zone["name"], &zone["hue_sync"]["mode"]),
        (&json!("TV"), &json!("off"))
    );

    // Seen as it is now, it is linked and synced in one step
    let shown = node.sync(draft).await.1;
    let (status, done) = node.sync(ask(&shown["seen"])).await;
    assert_eq!((status, &done["applied"]), (200, &json!(true)), "{done}");
    let zone = node.zone(&id).await;
    assert_eq!(zone["name"], "Theirs");
    assert_eq!(zone["hue_sync"], link);
    assert_eq!(
        node.sync(ask(&shown["seen"])).await.0,
        400,
        "linked already"
    );
    for link in [
        json!({"mode": "off"}),
        json!({"mode": "import", "x": 1}),
        json!("import"),
    ] {
        let asked = json!({"zone_id": id, "link": link});
        assert_eq!(node.sync(asked).await.0, 400);
    }
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_with_a_conflict_or_that_the_bridge_changes_under_isnt_kept() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    node.connected().await;
    let id = node.make_zone(linked("Mine", "off")).await;
    let link = json!({"mode": "two_way", "configuration_id": AREA});
    let (status, asked) = node.sync(json!({"zone_id": id, "link": link})).await;
    assert_eq!((status, &asked["applied"]), (200, &json!(false)), "{asked}");
    assert_eq!(asked["conflicts"][0]["key"], "name");
    assert_eq!(node.zone(&id).await["hue_sync"]["mode"], "off");

    // The bridge changes between the node's look and its write
    let body = json!({
        "zone_id": id, "link": link, "resolutions": {"name": "folo"}, "dry_run": true,
    });
    let shown = node.sync(body.clone()).await.1;
    let mut body = body;
    body["dry_run"] = json!(false);
    body["if_seen"] = shown["seen"].clone();
    // The look and the write each read the areas once
    bridge.state().rename_after_reads = Some((1, "Theirs".to_owned()));
    let (status, refused) = node.sync(body).await;
    assert_eq!(
        (status, &refused["error"]["code"]),
        (409, &json!("changed")),
        "{refused}"
    );
    assert_eq!(node.zone(&id).await["hue_sync"]["mode"], "off");
    assert_eq!(writes(&bridge), Vec::<String>::new());
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_exported_zone_gets_one_area_and_its_id_is_kept() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let id = node.make_zone(exported("export")).await;
    let zone = node
        .zone_when(&id, "the export", |z| {
            z["hue_sync"]["configuration_id"]
                .as_str()
                .is_some_and(|a| !a.is_empty())
        })
        .await;
    let area = zone["hue_sync"]["configuration_id"].as_str().unwrap();
    assert_eq!(bridge.area(area)["metadata"]["name"], "Desk");
    // The sync that follows storing the id finds nothing to do
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        writes(&bridge),
        ["POST /clip/v2/resource/entertainment_configuration"]
    );
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sync_by_zone_id_takes_only_what_the_node_cant_fill_in() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let (status, answer) = node.sync(json!({"zone_id": "nope"})).await;
    assert_eq!(
        (status, &answer["error"]["code"]),
        (404, &json!("not_found"))
    );
    let (status, answer) = node
        .sync(json!({"zone_id": "nope", "mode": "export"}))
        .await;
    assert_eq!(
        (status, &answer["error"]["code"]),
        (400, &json!("bad_body"))
    );
    node.stop().await;
}

/// A zone with one of the bridge's lights and no area yet.
fn exported(mode: &str) -> Value {
    json!({
        "name": "Desk", "type": "desk", "active": false, "hue_sync": {"mode": mode},
        "targets": [{
            "id": "svc-lamp", "kind": "point",
            "provider": {"instance": "hue1", "address": {"channels": [0], "count": 1}},
            "geometry": {"kind": "point", "position": {"x": 1.0, "y": 1.0, "z": 1.0}},
        }],
    })
}

const CREATE: &str = "POST /clip/v2/resource/entertainment_configuration";

/// The export of `zone` fails after the bridge made the area: neither a restart, which syncs
/// every zone again, nor the retries make a second one. A change of the zone tries again.
async fn made_once(bridge: &FakeBridge) {
    let mut node = Node::start(bridge).await;
    let id = node.make_zone(exported("export")).await;
    until("the area", || writes(bridge) == [CREATE]).await;
    node.stop().await;
    node.run(bridge).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(writes(bridge), [CREATE]);

    let mut zone = node.zone(&id).await;
    zone["name"] = json!("Desk again");
    let path = format!("/api/v1/zones/{id}");
    assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    node.zone_when(&id, "the export", |z| {
        z["hue_sync"]["configuration_id"]
            .as_str()
            .is_some_and(|a| !a.is_empty())
    })
    .await;
    assert_eq!(writes(bridge), [CREATE, CREATE]);
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_area_whose_answer_is_lost_is_not_made_twice() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    bridge.state().lost_creations = 1;
    made_once(&bridge).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_area_the_bridge_names_no_id_for_is_not_made_twice() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    bridge.state().unnamed_creations = 1;
    made_once(&bridge).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_area_whose_id_cant_be_saved_is_not_made_twice() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let id = node.make_zone(exported("off")).await;
    let file = node.home.join("zones.json");
    let saved = || std::fs::read_to_string(&file).unwrap_or_default();
    until("the zone on disk", || saved().contains(&id)).await;
    // A folder in the file's place: no save succeeds
    let mut on_disk: Value = serde_json::from_str(&saved()).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();

    let mut zone = node.zone(&id).await;
    zone["hue_sync"]["mode"] = json!("export");
    let path = format!("/api/v1/zones/{id}");
    assert_eq!(node.call("PUT", &path, Some(&zone)).await.0, 200);
    until("the area", || writes(&bridge) == [CREATE]).await;
    node.stop_unsaved().await;

    // The next start reads the zone without the id of its area
    std::fs::remove_dir(&file).unwrap();
    on_disk["zones"][0]["hue_sync"]["mode"] = json!("export");
    std::fs::write(&file, on_disk.to_string()).unwrap();
    node.run(&bridge).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(writes(&bridge), [CREATE]);
    node.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dry_run_that_isnt_a_boolean_writes_nothing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let bridge = FakeBridge::start().await;
    let mut node = Node::start(&bridge).await;
    let id = node.make_zone(exported("off")).await;
    let (status, answer) = node.sync(json!({"zone_id": id, "dry_run": "true"})).await;
    assert_eq!(
        (status, &answer["error"]["code"]),
        (400, &json!("bad_body"))
    );
    assert_eq!(writes(&bridge), Vec::<String>::new());
    node.stop().await;
}
