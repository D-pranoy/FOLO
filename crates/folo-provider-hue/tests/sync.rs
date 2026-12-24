//! Zone sync against the fake bridge: import, export, two-way with conflicts, and the changes the
//! event stream tells of.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use folo_protocol::generated::{ProviderSettings, ZoneType};
use folo_provider::{AdminError, AdminMethod, Provider, ProviderKind};
use folo_provider_hue::areas::{AreaStore, MemoryAreas};
use folo_provider_hue::model::Position;
use folo_provider_hue::sync::{
    AreaModel, Side, changed_areas, configuration_type, from_hue, merge, to_hue, zone_type,
};
use folo_provider_hue::{HueKind, HueProvider};
use futures_util::StreamExt;
use serde_json::{Value, json};
use support::fake_bridge::{AREA, BRIDGE_ID, FakeBridge};

/// A 4 × 4 × 2.5 m zone, so Hue's x = 1 is 2 m and z = -0.5 is 0.625 m.
const BOUNDS: (f64, f64, f64) = (4.0, 4.0, 2.5);

async fn connected(bridge: &FakeBridge) -> Arc<dyn Provider> {
    let provider = support::provider(bridge);
    provider.connect().await.unwrap();
    provider
}

async fn sync(provider: &Arc<dyn Provider>, body: Value) -> Result<Value, AdminError> {
    provider.admin("zone_sync", AdminMethod::Change, body).await
}

fn writes(bridge: &FakeBridge) -> usize {
    bridge
        .requests()
        .iter()
        .filter(|r| !r.starts_with("GET"))
        .count()
}

async fn imported(provider: &Arc<dyn Provider>) -> Value {
    sync(
        provider,
        json!({"mode": "import", "configuration_id": AREA}),
    )
    .await
    .unwrap()
}

fn target<'a>(zone: &'a Value, id: &str) -> &'a Value {
    zone["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()
}

#[test]
fn types_and_positions_convert_both_ways() {
    for (hue, zone) in [
        ("screen", ZoneType::Screen),
        ("monitor", ZoneType::Screen),
        ("music", ZoneType::Music),
        ("3dspace", ZoneType::Room),
        ("other", ZoneType::Custom),
    ] {
        assert_eq!(zone_type(hue), zone, "{hue}");
    }
    assert_eq!(configuration_type(ZoneType::Desk), "other");
    assert_eq!(configuration_type(ZoneType::Room), "3dspace");

    let position = Position {
        x: 1.0,
        y: -0.5,
        z: -0.5,
    };
    let metres = from_hue(position, BOUNDS);
    assert_eq!((metres.x, metres.y, metres.z), (2.0, -1.0, 0.625));
    assert_eq!(to_hue(&metres, BOUNDS), position);
    // Outside the box is clamped on export
    let mut outside = metres;
    outside.x = 9.0;
    outside.z = -1.0;
    let clamped = to_hue(&outside, BOUNDS);
    assert_eq!((clamped.x, clamped.z), (1.0, -1.0));
}

#[test]
fn a_part_one_side_changed_follows_it_and_one_both_changed_asks() {
    let at = |x: f64| vec![Position { x, y: 0.0, z: 0.0 }];
    let model = |name: &str, lights: &[(&str, f64)]| AreaModel {
        name: name.into(),
        configuration_type: "other".into(),
        lights: lights
            .iter()
            .map(|(id, x)| ((*id).into(), at(*x)))
            .collect(),
    };
    let base = model("TV", &[("a", 0.0), ("b", 0.0), ("c", 0.0)]);
    let folo = model("Lounge", &[("a", 0.5), ("b", 0.0), ("c", 0.2)]);
    let hue = model("TV", &[("a", 0.0), ("b", 0.0), ("c", -0.2), ("d", 1.0)]);
    let (merged, conflicts) = merge(Some(&base), &folo, &hue, &BTreeMap::new());
    assert_eq!(merged.name, "Lounge");
    assert_eq!(merged.lights["a"], at(0.5));
    assert_eq!(merged.lights["d"], at(1.0));
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].key, "light:c");

    let resolutions = [("light:c".to_owned(), Side::Hue)].into();
    let (merged, conflicts) = merge(Some(&base), &folo, &hue, &resolutions);
    assert_eq!(conflicts, []);
    assert_eq!(merged.lights["c"], at(-0.2));

    // A light removed on one side stays removed
    let folo = model("TV", &[("a", 0.0), ("c", 0.0)]);
    let (merged, conflicts) = merge(Some(&base), &folo, &base, &BTreeMap::new());
    assert_eq!(conflicts, []);
    assert!(!merged.lights.contains_key("b"));

    // Never synced: both sides' lights are kept, and differing names ask
    let folo = model("Lounge", &[("a", 0.0)]);
    let hue = model("TV", &[("d", 1.0)]);
    let (merged, conflicts) = merge(None, &folo, &hue, &BTreeMap::new());
    assert_eq!(merged.lights.len(), 2);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].key, "name");
}

#[tokio::test]
async fn an_area_is_imported_as_a_zone_and_nothing_is_written() {
    let bridge = FakeBridge::start().await;
    let provider = connected(&bridge).await;
    let done = imported(&provider).await;
    let zone = &done["zone"];
    assert_eq!(zone["name"], "TV");
    assert_eq!(zone["type"], "screen");
    assert_eq!(done["changes_bridge"], false);

    let lamp = target(zone, "svc-lamp");
    assert_eq!(lamp["kind"], "point");
    assert_eq!(lamp["provider"]["instance"], "hue1");
    assert_eq!(lamp["provider"]["address"]["channels"], json!([0]));
    assert_eq!(
        lamp["geometry"]["position"],
        json!({"x": -1.0, "y": 2.0, "z": 1.25})
    );
    // The gradient light's three segments are spread between its two positions
    let strip = target(zone, "svc-strip");
    assert_eq!(strip["kind"], "line");
    assert_eq!(
        strip["geometry"]["positions"],
        json!([
            {"x": -2.0, "y": 2.0, "z": 0.625},
            {"x": 0.0, "y": 2.0, "z": 0.625},
            {"x": 2.0, "y": 2.0, "z": 0.625},
        ])
    );
    assert_eq!(writes(&bridge), 0);

    // Refreshing keeps what is the person's and what isn't Hue's
    let mut zone = zone.clone();
    zone["targets"][0]["calibration"]["gamma"] = json!(2.0);
    zone["targets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "wled-strip", "provider": {"instance": "wled1"}}));
    let again = sync(
        &provider,
        json!({"mode": "import", "configuration_id": AREA, "zone": zone}),
    )
    .await
    .unwrap();
    let first = &zone["targets"][0]["id"];
    assert_eq!(
        target(&again["zone"], first.as_str().unwrap())["calibration"]["gamma"],
        2.0
    );
    target(&again["zone"], "wled-strip");
}

#[tokio::test]
async fn a_zone_is_exported_to_a_new_area_after_a_dry_run() {
    let bridge = FakeBridge::start().await;
    let provider = connected(&bridge).await;
    let mut zone = imported(&provider).await["zone"].clone();
    zone["name"] = json!("A desk with a name longer than the bridge takes");
    zone["type"] = json!("desk");

    let dry = sync(
        &provider,
        json!({"mode": "export", "zone": zone, "dry_run": true}),
    )
    .await
    .unwrap();
    assert_eq!(dry["changes_bridge"], true);
    assert_eq!(dry["applied"], false);
    assert_eq!(writes(&bridge), 0);

    let done = sync(&provider, json!({"mode": "export", "zone": zone}))
        .await
        .unwrap();
    let id = done["configuration_id"].as_str().unwrap();
    let area = bridge.area(id);
    assert_eq!(area["metadata"]["name"], "A desk with a name longer than t");
    assert_eq!(area["configuration_type"], "other");
    let places = &area["locations"]["service_locations"];
    assert_eq!(
        places[0]["positions"][0],
        json!({"x": -0.5, "y": 1.0, "z": 0.0})
    );
    assert_eq!(places[1]["positions"].as_array().unwrap().len(), 2);
    // The zone keeps its own type and name
    assert_eq!(done["zone"]["type"], "desk");

    // Exporting again changes nothing
    let before = writes(&bridge);
    let again = sync(
        &provider,
        json!({"mode": "export", "zone": done["zone"], "configuration_id": id}),
    )
    .await
    .unwrap();
    assert_eq!(again["changes_bridge"], false);
    assert_eq!(writes(&bridge), before);
}

#[tokio::test]
async fn two_way_sync_applies_each_sides_changes_and_asks_about_conflicts() {
    let bridge = FakeBridge::start().await;
    let provider = connected(&bridge).await;
    let first = imported(&provider).await;
    let (mut zone, base) = (first["zone"].clone(), first["base"].clone());
    let request = |zone: &Value, base: &Value| json!({"mode": "two_way", "configuration_id": AREA, "zone": zone, "base": base});

    let same = sync(&provider, request(&zone, &base)).await.unwrap();
    assert_eq!(same["changes_bridge"], false);
    assert_eq!(same["zone"], zone);

    // Hue renames the area; the person moves the lamp in FOLO
    bridge.state().configurations[0]["metadata"]["name"] = json!("Cinema");
    for t in zone["targets"].as_array_mut().unwrap() {
        if t["id"] == "svc-lamp" {
            t["geometry"]["position"]["x"] = json!(1.0);
        }
    }
    let done = sync(&provider, request(&zone, &base)).await.unwrap();
    assert_eq!(done["conflicts"], json!([]));
    assert_eq!(done["zone"]["name"], "Cinema");
    let area = bridge.area(AREA);
    assert_eq!(area["metadata"]["name"], "Cinema");
    assert_eq!(
        area["locations"]["service_locations"][0]["positions"][0]["x"],
        0.5
    );
    assert_eq!(
        area["locations"]["service_locations"][1]["equalization_factor"],
        0.8
    );
    let (mut zone, base) = (done["zone"].clone(), done["base"].clone());

    // Both rename it: nothing changes until a person settles it
    bridge.state().configurations[0]["metadata"]["name"] = json!("Films");
    zone["name"] = json!("Lounge");
    let before = writes(&bridge);
    let asked = sync(&provider, request(&zone, &base)).await.unwrap();
    assert_eq!(
        asked["conflicts"],
        json!([{"key": "name", "folo": "Lounge", "hue": "Films"}])
    );
    assert_eq!(asked["applied"], false);
    assert_eq!(asked["base"], Value::Null);
    assert_eq!(asked["zone"], zone);
    assert_eq!(writes(&bridge), before);

    let mut settled = request(&zone, &base);
    settled["resolutions"] = json!({"name": "folo"});
    let done = sync(&provider, settled).await.unwrap();
    assert_eq!(done["applied"], true);
    assert_eq!(bridge.area(AREA)["metadata"]["name"], "Lounge");
}

#[tokio::test]
async fn a_write_happens_only_as_it_was_previewed() {
    let bridge = FakeBridge::start().await;
    let provider = connected(&bridge).await;
    let mut zone = imported(&provider).await["zone"].clone();
    zone["name"] = json!("Mine");
    let ask = |zone: &Value, change: Value| {
        let mut body = json!({"mode": "export", "zone": zone, "configuration_id": AREA});
        for (key, value) in change.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    };
    let shown = sync(&provider, ask(&zone, json!({"dry_run": true})))
        .await
        .unwrap();
    let seen = &shown["seen"];
    assert_eq!(seen.as_str().unwrap().len(), 64);
    assert_eq!(shown["lights"].as_array().unwrap().len(), 2);

    // Another zone, another mode, or another area on the bridge than the one previewed
    let mut moved = zone.clone();
    moved["bounds"]["x"] = json!(9.0);
    let mut renamed = zone.clone();
    renamed["name"] = json!("Other");
    let mut fewer = zone.clone();
    fewer["targets"].as_array_mut().unwrap().pop();
    let mut asked = vec![ask(&zone, json!({"if_seen": seen, "mode": "import"}))];
    for zone in [&moved, &renamed, &fewer] {
        asked.push(ask(zone, json!({"if_seen": seen})));
    }
    for body in asked {
        let refused = sync(&provider, body).await.unwrap_err();
        assert!(matches!(refused, AdminError::Changed(_)), "{refused}");
    }
    bridge.state().configurations[0]["metadata"]["name"] = json!("Renamed in the app");
    let refused = sync(&provider, ask(&zone, json!({"if_seen": seen})))
        .await
        .unwrap_err();
    assert_eq!((refused.status(), refused.code()), (409, "changed"));
    assert_eq!(writes(&bridge), 0);

    // Nor does the sign of a zero, which a browser drops
    let place = |x: f64| {
        let mut zone = zone.clone();
        zone["targets"][0]["geometry"] =
            json!({"kind": "point", "position": {"x": x, "y": 1.0, "z": 1.0}});
        ask(&zone, json!({"dry_run": true}))
    };
    let minus = sync(&provider, place(-0.0)).await.unwrap();
    let zero = sync(&provider, place(0.0)).await.unwrap();
    assert_eq!(minus["seen"], zero["seen"]);

    // `hue_sync` isn't part of it: the write may be of the zone linked by then
    let shown = sync(&provider, ask(&zone, json!({"dry_run": true})))
        .await
        .unwrap();
    zone["hue_sync"] = json!({"mode": "export", "configuration_id": AREA});
    let done = sync(&provider, ask(&zone, json!({"if_seen": shown["seen"]})))
        .await
        .unwrap();
    assert_eq!(done["applied"], true);
    assert_eq!(bridge.area(AREA)["metadata"]["name"], "Mine");
}

#[tokio::test]
async fn sync_refuses_the_managed_area_an_off_zone_and_lights_that_do_not_fit() {
    let bridge = FakeBridge::start().await;
    let areas = Arc::new(MemoryAreas::default());
    let provider = {
        let mut options = support::options(&bridge);
        options.areas = areas.clone();
        HueKind::new(options)
            .create(
                &support::instance(&bridge, "hue1"),
                Some(&support::secrets()),
            )
            .unwrap()
    };
    provider.connect().await.unwrap();
    let off = sync(&provider, json!({"mode": "off"})).await.unwrap_err();
    assert!(off.to_string().contains("off"));
    let empty = sync(&provider, json!({"mode": "export", "zone": {}}))
        .await
        .unwrap_err();
    assert!(empty.to_string().contains("no Hue light"));

    let zone = imported(&provider).await["zone"].clone();
    {
        let mut state = bridge.state();
        state.services[0]["segments"]["segments"] =
            json!((0..18).map(|i| json!({"start": i})).collect::<Vec<_>>());
    }
    let full = sync(&provider, json!({"mode": "export", "zone": zone}))
        .await
        .unwrap_err();
    assert!(full.to_string().contains("21 channels"), "{full}");

    // The area FOLO made
    bridge.state().configurations[0]["metadata"]["name"] = json!("FOLO");
    areas.remember(BRIDGE_ID, AREA);
    let mine = sync(
        &provider,
        json!({"mode": "import", "configuration_id": AREA}),
    )
    .await
    .unwrap_err();
    assert!(mine.to_string().contains("manages"));
    assert_eq!(writes(&bridge), 0);
}

#[tokio::test]
async fn a_zone_named_folo_is_not_written_to_the_bridge() {
    let bridge = FakeBridge::start().await;
    let provider = connected(&bridge).await;
    let first = imported(&provider).await;
    let (mut zone, base) = (first["zone"].clone(), first["base"].clone());
    let before = bridge.area(AREA);
    for name in ["FOLO", " FOLO "] {
        zone["name"] = json!(name);
        for request in [
            json!({"mode": "export", "zone": zone}),
            json!({"mode": "export", "zone": zone, "configuration_id": AREA}),
            json!({"mode": "two_way", "zone": zone, "configuration_id": AREA, "base": base}),
        ] {
            for dry_run in [true, false] {
                let mut request = request.clone();
                request["dry_run"] = json!(dry_run);
                let error = sync(&provider, request).await.unwrap_err();
                assert!(error.to_string().contains("manages"), "{error}");
            }
        }
    }
    assert_eq!(writes(&bridge), 0);
    assert_eq!(bridge.area(AREA), before);
}

#[tokio::test]
async fn changes_to_areas_are_heard_on_the_event_stream() {
    let bridge = FakeBridge::start().await;
    let instance = support::instance(&bridge, "hue1");
    let ProviderSettings::HueSettings(settings) = &instance.settings else {
        panic!("Hue settings");
    };
    let provider = HueProvider::new(
        &support::options(&bridge),
        settings,
        Some(&support::secrets()),
    )
    .unwrap();
    Provider::connect(&provider).await.unwrap();
    let mut changes = Box::pin(provider.area_changes().await.unwrap());
    tokio::time::sleep(Duration::from_millis(200)).await;
    // Our own stream starting isn't a change to sync; a rename is
    bridge.send_event(&json!([{"type": "update", "data": [{"id": AREA, "type": "entertainment_configuration", "status": "active"}]}]));
    bridge.send_event(&json!([{"type": "update", "data": [{"id": AREA, "type": "entertainment_configuration", "metadata": {"name": "Films"}}]}]));
    let ids = tokio::time::timeout(Duration::from_secs(5), changes.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(ids, [AREA]);
    assert_eq!(
        changed_areas(
            &json!({"type": "delete", "data": [{"id": "x", "type": "entertainment_configuration"}]})
        ),
        ["x"]
    );
}
