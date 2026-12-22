//! The managed `FOLO` area: it holds the started lights, is rebuilt when that set changes, and
//! says when they would not fit (`docs/integrations/hue.md`, managed entertainment
//! configurations).

mod support;

use std::sync::Arc;

use folo_provider::{
    ElementColors, ElementFrame, Provider, ProviderError, ProviderKind, TargetOutput,
};
use folo_provider_hue::HueKind;
use folo_provider_hue::areas::{AreaStore, MemoryAreas};
use serde_json::{Value, json};
use support::fake_bridge::{AREA, BRIDGE_ID, FakeBridge};

async fn connected(bridge: &FakeBridge) -> Arc<dyn Provider> {
    keeping(bridge, &Arc::new(MemoryAreas::default()), "managed").await
}

/// A connected provider that remembers its areas in `areas`.
async fn keeping(bridge: &FakeBridge, areas: &Arc<MemoryAreas>, mode: &str) -> Arc<dyn Provider> {
    let mut instance = serde_json::to_value(support::instance(bridge, "hue1")).unwrap();
    instance["settings"]["streaming_mode"] = json!(mode);
    let mut options = support::options(bridge);
    options.areas = areas.clone();
    let provider = HueKind::new(options)
        .create(
            &serde_json::from_value(instance).unwrap(),
            Some(&support::secrets()),
        )
        .unwrap();
    provider.connect().await.unwrap();
    provider.describe().await.unwrap();
    provider
}

/// Starts the lamp, sends a frame and releases it, as a zone that comes on and goes off.
async fn play_lamp(provider: &Arc<dyn Provider>) {
    let out = provider.element_output().unwrap();
    out.start("svc-lamp").await.unwrap();
    out.send(&frame(&[("svc-lamp", vec![[1.0, 1.0, 1.0]])]))
        .await
        .unwrap();
    out.release("svc-lamp").await.unwrap();
}

/// The areas named `FOLO`, as the bridge has them.
fn named_folo(bridge: &FakeBridge) -> Vec<Value> {
    bridge
        .state()
        .configurations
        .iter()
        .filter(|c| c["metadata"]["name"] == "FOLO")
        .cloned()
        .collect()
}

fn frame(targets: &[(&str, Vec<[f32; 3]>)]) -> ElementFrame {
    ElementFrame::new(
        0,
        targets
            .iter()
            .map(|(id, colors)| TargetOutput {
                target: (*id).into(),
                colors: ElementColors::Rgb(colors.clone()),
            })
            .collect(),
    )
}

/// The `FOLO` area as the bridge has it.
fn managed(bridge: &FakeBridge) -> Value {
    let state = bridge.state();
    let mine: Vec<&Value> = state
        .configurations
        .iter()
        .filter(|c| c["metadata"]["name"] == "FOLO")
        .collect();
    assert_eq!(mine.len(), 1);
    mine[0].clone()
}

fn lights(area: &Value) -> Vec<String> {
    area["locations"]["service_locations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["service"]["rid"].as_str().unwrap().to_owned())
        .collect()
}

fn writes(bridge: &FakeBridge) -> usize {
    bridge
        .requests()
        .iter()
        .filter(|r| !r.starts_with("GET"))
        .count()
}

#[tokio::test]
async fn the_managed_area_holds_the_started_lights_and_follows_the_set() {
    let bridge = FakeBridge::start().await;
    let provider = connected(&bridge).await;
    let out = provider.element_output().unwrap();

    out.start("svc-lamp").await.unwrap();
    out.start("svc-strip").await.unwrap();
    assert_eq!(writes(&bridge), 0, "the area is built at the first send");
    out.send(&frame(&[
        ("svc-lamp", vec![[255.0, 0.0, 0.0]]),
        ("svc-strip", vec![[0.0, 0.0, 255.0]; 3]),
    ]))
    .await
    .unwrap();
    let area = managed(&bridge);
    assert_eq!(lights(&area), ["svc-lamp", "svc-strip"]);
    assert_eq!(area["configuration_type"], "other");
    assert_eq!(area["status"], "active");
    bridge
        .dtls
        .eventually("a datagram", |o| o.datagrams.len() == 1)
        .await;
    let packet = bridge.dtls.datagrams().remove(0);
    assert_eq!(
        hex::encode(&packet[52..]),
        "00ffff00000000".to_owned() + "0100000000ffff" + "0200000000ffff" + "0300000000ffff"
    );

    // One light leaves: the stream stops, the area shrinks and starts again
    out.release("svc-strip").await.unwrap();
    out.send(&frame(&[("svc-lamp", vec![[0.0, 255.0, 0.0]])]))
        .await
        .unwrap();
    let area = managed(&bridge);
    assert_eq!(lights(&area), ["svc-lamp"]);
    assert_eq!(area["status"], "active");
    bridge
        .dtls
        .eventually("the second stream", |o| {
            o.handshakes == 2 && o.closes == 1 && o.datagrams.len() == 2
        })
        .await;
    assert_eq!(
        hex::encode(&bridge.dtls.datagrams()[1][52..]),
        "000000ffff0000"
    );

    // The last one leaves: stopped, and the area is kept for next time
    out.release("svc-lamp").await.unwrap();
    assert_eq!(managed(&bridge)["status"], "inactive");
    assert_eq!(bridge.area(AREA)["status"], "inactive");
    assert_eq!(bridge.area(AREA)["metadata"]["name"], "TV");
    out.start("svc-lamp").await.unwrap();
    out.send(&frame(&[("svc-lamp", vec![[1.0, 1.0, 1.0]])]))
        .await
        .unwrap();
    managed(&bridge);
}

#[tokio::test]
async fn lights_beyond_the_channel_limit_are_refused_and_the_others_run() {
    let bridge = FakeBridge::start().await;
    {
        let mut state = bridge.state();
        let segments: Vec<Value> = (0..18).map(|i| json!({"start": i, "length": 1})).collect();
        state.services.push(json!({
            "id": "svc-wall", "owner": {"rid": "dev-wall"}, "renderer": true,
            "segments": {"segments": segments},
        }));
    }
    let provider = connected(&bridge).await;
    let out = provider.element_output().unwrap();
    out.start("svc-lamp").await.unwrap();
    out.start("svc-strip").await.unwrap();
    let error = out.start("svc-wall").await.unwrap_err();
    assert!(
        matches!(&error, ProviderError::Refused(m) if m.contains("22 channels")),
        "{error}"
    );
    out.send(&frame(&[("svc-lamp", vec![[1.0, 1.0, 1.0]])]))
        .await
        .unwrap();
    assert_eq!(lights(&managed(&bridge)), ["svc-lamp", "svc-strip"]);
}

#[tokio::test]
async fn another_apps_stream_stops_a_managed_start_before_anything_is_written() {
    let bridge = FakeBridge::start().await;
    bridge.stream_from_another_app();
    let provider = connected(&bridge).await;
    let error = provider
        .element_output()
        .unwrap()
        .start("svc-lamp")
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::Refused(m) if m.contains("another app")));
    assert_eq!(writes(&bridge), 0);
}

#[tokio::test]
async fn a_persons_area_named_folo_is_left_alone() {
    let bridge = FakeBridge::start().await;
    bridge.state().configurations[0]["metadata"]["name"] = json!("FOLO");
    let theirs = bridge.area(AREA);
    let areas = Arc::new(MemoryAreas::default());
    play_lamp(&keeping(&bridge, &areas, "managed").await).await;

    assert_eq!(bridge.area(AREA), theirs);
    let ours = areas.managed(BRIDGE_ID).unwrap();
    assert_ne!(ours, AREA);
    assert_eq!(lights(&bridge.area(&ours)), ["svc-lamp"]);
}

#[tokio::test]
async fn the_remembered_area_is_reused_and_a_lost_id_overwrites_nothing() {
    let bridge = FakeBridge::start().await;
    let areas = Arc::new(MemoryAreas::default());
    play_lamp(&keeping(&bridge, &areas, "managed").await).await;
    let first = areas.managed(BRIDGE_ID).unwrap();

    // A restart that remembers: the same area
    play_lamp(&keeping(&bridge, &areas, "managed").await).await;
    assert_eq!(named_folo(&bridge).len(), 1);

    // One that doesn't: a new area, and the old one stays as it was
    let old = bridge.area(&first);
    let lost = Arc::new(MemoryAreas::default());
    let provider = keeping(&bridge, &lost, "managed").await;
    let out = provider.element_output().unwrap();
    out.start("svc-strip").await.unwrap();
    out.send(&frame(&[("svc-strip", vec![[1.0, 1.0, 1.0]; 3])]))
        .await
        .unwrap();
    assert_eq!(bridge.area(&first), old);
    assert_eq!(named_folo(&bridge).len(), 2);
    assert_ne!(lost.managed(BRIDGE_ID).unwrap(), first);
}

#[tokio::test]
async fn a_deleted_or_renamed_managed_area_is_made_again() {
    let bridge = FakeBridge::start().await;
    let areas = Arc::new(MemoryAreas::default());
    areas.remember(BRIDGE_ID, "no-longer-there");
    play_lamp(&keeping(&bridge, &areas, "managed").await).await;
    let first = areas.managed(BRIDGE_ID).unwrap();
    assert_eq!(named_folo(&bridge).len(), 1);

    // Renamed by a person: it is theirs now
    for area in &mut bridge.state().configurations {
        if area["id"] == first.as_str() {
            area["metadata"]["name"] = json!("Mine");
        }
    }
    let theirs = bridge.area(&first);
    let provider = keeping(&bridge, &areas, "managed").await;
    let out = provider.element_output().unwrap();
    out.start("svc-strip").await.unwrap();
    out.send(&frame(&[("svc-strip", vec![[1.0, 1.0, 1.0]; 3])]))
        .await
        .unwrap();
    assert_eq!(bridge.area(&first), theirs);
    assert_ne!(areas.managed(BRIDGE_ID).unwrap(), first);
}

#[tokio::test]
async fn linked_mode_may_use_a_persons_area_named_folo() {
    let bridge = FakeBridge::start().await;
    bridge.state().configurations[0]["metadata"]["name"] = json!("FOLO");
    let areas = Arc::new(MemoryAreas::default());
    let provider = keeping(&bridge, &areas, "linked").await;
    provider
        .element_output()
        .unwrap()
        .start("svc-lamp")
        .await
        .unwrap();
    assert_eq!(bridge.area(AREA)["status"], "active");
}
