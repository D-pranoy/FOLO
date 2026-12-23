//! Advertising and browsing for real, on loopback alone: nothing here reaches
//! the LAN or hears it. The tests share loopback with each other, and with
//! whatever else runs there, so each has random keys and looks only at its own.
//! Each also has a computer name of its own: a controller that stops withdraws
//! the name's address, which can hide others with that name from a search that is
//! under way (docs/architecture/control-plane.md#discovery).

use std::time::{Duration, Instant};

use folo_discovery::{Advert, Advertiser, Controller, Network, browse, find};
use folo_identity::{Identity, node_id};

const NETWORK: Network = Network::LOOPBACK;
/// Long enough for a busy CI machine. Tests that expect an answer use `find`,
/// which returns as soon as it has one.
const WINDOW: Duration = Duration::from_secs(10);
/// For searches that listen to the end.
const SHORT: Duration = Duration::from_secs(2);

fn key() -> [u8; 32] {
    *Identity::generate().unwrap().public_key_bytes()
}

/// A computer's name that only the controller with this key has.
fn host(key: &[u8; 32]) -> String {
    format!("folo-{}", node_id(key))
}

fn advert(public_key: [u8; 32], name: &str) -> Advert {
    Advert {
        public_key,
        api: "1.5.0".into(),
        name: name.into(),
        host: host(&public_key),
        port: 8777,
    }
}

async fn found(key: [u8; 32]) -> Controller {
    find(NETWORK, key, WINDOW)
        .await
        .unwrap()
        .expect("the controller answers")
}

#[tokio::test]
async fn an_advertised_controller_is_found() {
    let key = key();
    let advertiser = Advertiser::start(NETWORK, advert(key, "Wohnzimmer é 🎵")).unwrap();
    let started = Instant::now();
    let controller = found(key).await;
    assert!(started.elapsed() < WINDOW, "find returns early");
    assert_eq!(controller.id(), node_id(&key));
    assert_eq!(controller.api, "1.5.0");
    assert_eq!(controller.name, "Wohnzimmer é 🎵");
    assert_eq!(
        controller.addresses(),
        [
            format!("{}.local:8777", host(&key)),
            "127.0.0.1:8777".into()
        ]
    );
    advertiser.stop().await;
}

#[tokio::test]
async fn two_controllers_on_one_computer_keep_its_name() {
    let keys = [key(), key()];
    let first = Advertiser::start(NETWORK, advert(keys[0], "b")).unwrap();
    let mut second = advert(keys[1], "A");
    second.host = host(&keys[0]);
    let second = Advertiser::start(NETWORK, second).unwrap();
    // Both have answered once before the list is asked for
    for key in keys {
        assert_eq!(found(key).await.public_key, key);
    }
    let mut listed = browse(NETWORK, SHORT).await.unwrap();
    listed.retain(|c| keys.contains(&c.public_key));
    let names: Vec<&str> = listed.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["A", "b"]);
    for controller in &listed {
        assert_eq!(
            controller.addresses()[0],
            format!("{}.local:8777", host(&keys[0]))
        );
    }
    first.stop().await;
    second.stop().await;
}

#[tokio::test]
async fn a_new_name_is_advertised() {
    let key = key();
    let mut advertiser = Advertiser::start(NETWORK, advert(key, "Old")).unwrap();
    assert_eq!(found(key).await.name, "Old");
    advertiser.rename("New").unwrap();
    // The daemon takes the change on its own thread
    let deadline = Instant::now() + WINDOW;
    while found(key).await.name != "New" {
        assert!(Instant::now() < deadline, "the new name never came");
    }
    advertiser.stop().await;
}

#[tokio::test]
async fn a_stopped_or_unknown_controller_is_not_found() {
    let gone = key();
    let advertiser = Advertiser::start(NETWORK, advert(gone, "Gone soon")).unwrap();
    assert_eq!(found(gone).await.name, "Gone soon");
    assert_eq!(find(NETWORK, key(), SHORT).await.unwrap(), None);
    advertiser.stop().await;
    assert_eq!(find(NETWORK, gone, SHORT).await.unwrap(), None);
}

#[tokio::test]
async fn a_bad_advert_is_refused() {
    let mut bad = advert(key(), "Bad");
    bad.port = 0;
    assert!(Advertiser::start(NETWORK, bad).is_err());
}
