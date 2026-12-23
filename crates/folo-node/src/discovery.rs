//! Being found on the LAN (RB-15 step 6, docs/architecture/control-plane.md#discovery):
//! a controller advertises itself over mDNS while other machines can reach it.

use std::net::IpAddr;

use folo_discovery::{Advert, Advertiser, Network};

use crate::api::CLIENT_API_VERSION;
use crate::node::Node;
use crate::server::local_name;

/// What this node advertises; `None` unless it is a controller that listens
/// for other machines. Both wait for a restart to change, so once is enough.
fn advert(node: &Node) -> Option<Advert> {
    let remote_access = node.settings().settings.remote_access.enabled;
    let reachable = node.role == "controller" && remote_access && !node.listen.ip().is_loopback();
    reachable.then(|| Advert {
        public_key: *node.identity.public_key_bytes(),
        api: CLIENT_API_VERSION.to_owned(),
        name: node.name.clone(),
        host: local_name(&node.name),
        port: node.listen.port(),
    })
}

/// Where a controller that listens on `ip` is advertised: where it can be
/// reached. This crate's own tests stay on loopback.
fn network(ip: IpAddr) -> Network {
    if cfg!(test) {
        Network::LOOPBACK
    } else if ip.is_unspecified() {
        Network::LAN
    } else {
        Network::only(ip)
    }
}

/// Advertises this node, if it is to be found. A failure is only logged:
/// invites hold addresses, so nothing depends on it.
pub fn advertise(node: &Node) -> Option<Advertiser> {
    match Advertiser::start(network(node.listen.ip()), advert(node)?) {
        Ok(advertiser) => Some(advertiser),
        Err(why) => {
            log::warn!("sources can't find this controller by themselves: {why}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use folo_discovery::find;

    use super::*;

    const REMOTE: &str = "[remote_access]\nenabled = true\n";

    /// A node that would listen on `listen`: it isn't served.
    fn node(node_toml: &str, listen: &str) -> (Arc<Node>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("folo-found-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut node = crate::node::for_tests(&dir, node_toml);
        let own = Arc::get_mut(&mut node).expect("nothing else holds the node");
        own.listen = listen.parse::<SocketAddr>().unwrap();
        // A computer's name of its own (docs/architecture/control-plane.md#discovery)
        own.name = format!("folo-{}", own.identity.node_id());
        (node, dir)
    }

    async fn stop(node: Arc<Node>, dir: PathBuf) {
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn only_a_controller_that_others_can_reach_is_advertised() {
        let source = format!("role = \"source\"\n{REMOTE}");
        for (node_toml, listen, advertised) in [
            (REMOTE, "0.0.0.0:8777", true),
            (REMOTE, "192.168.1.5:9000", true),
            (REMOTE, "127.0.0.1:8777", false),
            ("", "0.0.0.0:8777", false),
            (source.as_str(), "0.0.0.0:8777", false),
        ] {
            let (node, dir) = node(node_toml, listen);
            let advert = advert(&node);
            assert_eq!(advert.is_some(), advertised, "{node_toml} {listen}");
            if let Some(advert) = advert {
                assert_eq!(advert.port, node.listen.port());
                assert_eq!(&advert.public_key, node.identity.public_key_bytes());
                assert_eq!(advert.api, CLIENT_API_VERSION);
            }
            stop(node, dir).await;
        }
    }

    /// For real, on loopback alone: nothing reaches the LAN.
    #[tokio::test]
    async fn a_source_finds_the_controller_until_it_stops() {
        let (node, dir) = node(REMOTE, "0.0.0.0:8777");
        let advertiser = advertise(&node).expect("it is advertised");
        let key = *node.identity.public_key_bytes();
        let started = Instant::now();
        let found = loop {
            let window = Duration::from_secs(2);
            let found = find(Network::LOOPBACK, key, window).await.unwrap();
            if let Some(controller) = found.into_iter().next() {
                break controller;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "no answer");
        };
        assert_eq!(found.id(), node.identity.node_id());
        assert_eq!(found.name, node.name);
        assert_eq!(found.addresses()[0], format!("{}.local:8777", node.name));
        advertiser.stop().await;
        stop(node, dir).await;
    }
}
