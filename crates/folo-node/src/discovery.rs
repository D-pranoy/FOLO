//! Being found on the LAN (RB-15 step 6, docs/architecture/control-plane.md#discovery):
//! a controller advertises itself over mDNS while other machines can reach it,
//! and a source looks for its controller when that has moved.

use std::net::{IpAddr, SocketAddr};

use folo_discovery::{
    Advert, Advertiser, BROWSE_WINDOW, DiscoveryError, Network, browse, find, find_id,
};

use crate::api::CLIENT_API_VERSION;
use crate::found::Answer;
use crate::node::Node;
use crate::server::local_name;

/// The most addresses tried after one search. Anyone on the LAN can answer it.
const MAX_FOUND: usize = 32;

/// The most addresses of one name that are tried, as many as one answer holds.
const MAX_PLACES: usize = 16;

/// Where mDNS runs: this crate's own tests stay off the LAN.
pub(crate) const NETWORK: Network = if cfg!(test) {
    Network::LOOPBACK
} else {
    Network::LAN
};

/// Every controller that answers a search now, or only what answers for the node
/// id `wanted` (ADR-0058). None of it is proved.
///
/// # Errors
///
/// When mDNS doesn't start.
pub async fn controllers(wanted: Option<String>) -> Result<Vec<Answer>, DiscoveryError> {
    let found = match wanted {
        Some(id) => find_id(NETWORK, id, BROWSE_WINDOW).await?,
        None => browse(NETWORK, BROWSE_WINDOW).await?,
    };
    let answers = found.into_iter().map(|controller| Answer {
        key: controller.public_key,
        addresses: controller.addresses(),
        name: controller.name,
    });
    Ok(answers.collect())
}

/// Where the controller with this key may be, besides the `known` addresses.
/// Only a handshake proves which of them is right.
pub async fn addresses_of(public_key: [u8; 32], known: &[String]) -> Vec<String> {
    let found = match find(NETWORK, public_key, BROWSE_WINDOW).await {
        Ok(found) => found,
        Err(why) => {
            log::warn!("the controller can't be looked for: {why}");
            return Vec::new();
        }
    };
    let answers: Vec<Vec<String>> = found
        .iter()
        .map(folo_discovery::Controller::addresses)
        .collect();
    let mut addresses = in_turn(&answers, known, MAX_FOUND);
    // The operating system would look a `.local` name up on the LAN
    addresses.retain(|address| !cfg!(test) || !address.contains(".local:"));
    addresses
}

/// Where to dial an `address` that a search found. Whoever answered decides what
/// its name resolves to, so that is held to the same rule as an IP address in
/// the answer: only what is on the LAN is left. The name is looked up once, and
/// what comes back is to be dialled, never the name: a second lookup could give
/// something else.
///
/// # Errors
///
/// When the name can't be looked up, or nothing it leads to may be dialled.
pub async fn places<F>(
    address: &str,
    network: Network,
    look_up: impl FnOnce(String) -> F,
) -> Result<Vec<SocketAddr>, String>
where
    F: Future<Output = std::io::Result<Vec<IpAddr>>>,
{
    let parts = address.rsplit_once(':');
    let (host, port) = parts
        .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)))
        .ok_or("it isn't an address")?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let ips = if let Ok(ip) = host.parse() {
        vec![ip]
    } else {
        let found = look_up(host.to_owned()).await;
        found.map_err(|why| format!("its name can't be looked up: {why}"))?
    };
    let places: Vec<SocketAddr> = ips
        .into_iter()
        .filter(|ip| network.allows(*ip))
        .take(MAX_PLACES)
        .map(|ip| SocketAddr::new(ip, port))
        .collect();
    if places.is_empty() {
        return Err("it doesn't lead to an address on the LAN".into());
    }
    Ok(places)
}

/// What the operating system says a name resolves to.
pub async fn look_up(host: String) -> std::io::Result<Vec<IpAddr>> {
    let found = tokio::net::lookup_host((host, 0)).await?;
    Ok(found.map(|place| place.ip()).collect())
}

/// One address of each answer in turn, `most` in all, so an answer with many
/// keeps no other out.
pub(crate) fn in_turn(answers: &[Vec<String>], known: &[String], most: usize) -> Vec<String> {
    let mut addresses: Vec<String> = Vec::new();
    for turn in 0..answers.iter().map(Vec::len).max().unwrap_or(0) {
        for address in answers.iter().filter_map(|answer| answer.get(turn)) {
            if addresses.len() < most && !known.contains(address) && !addresses.contains(address) {
                addresses.push(address.clone());
            }
        }
    }
    addresses
}

/// What this node advertises; `None` unless it is a controller that listens
/// for other machines, and discovery is on. Decided once, at the start.
fn advert(node: &Node) -> Option<Advert> {
    let wanted = {
        let settings = &node.settings().settings;
        settings.remote_access.enabled && settings.discovery.enabled
    };
    let reachable = node.role == "controller" && wanted && !node.listen.ip().is_loopback();
    reachable.then(|| Advert {
        public_key: *node.identity.public_key_bytes(),
        api: CLIENT_API_VERSION.to_owned(),
        name: node.name.clone(),
        host: local_name(&node.name),
        port: node.listen.port(),
    })
}

/// Where a controller that listens on `ip` is advertised: where it can be
/// reached.
fn network(ip: IpAddr) -> Network {
    if cfg!(test) || ip.is_unspecified() {
        NETWORK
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
        own.name = format!("folo-x{}", own.identity.node_id());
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
        let hidden = format!("{REMOTE}[discovery]\nenabled = false\n");
        for (node_toml, listen, advertised) in [
            (REMOTE, "0.0.0.0:8777", true),
            (REMOTE, "192.168.1.5:9000", true),
            (REMOTE, "127.0.0.1:8777", false),
            ("", "0.0.0.0:8777", false),
            (source.as_str(), "0.0.0.0:8777", false),
            (hidden.as_str(), "0.0.0.0:8777", false),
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

    #[test]
    fn answers_with_many_addresses_keep_no_other_out() {
        let many = |host: &str| (0..17).map(|n| format!("{host}{n}")).collect::<Vec<_>>();
        let real = vec!["real0".to_owned(), "real1".to_owned()];
        let answers = [many("a"), many("b"), real];
        let found = in_turn(&answers, &["a0".to_owned()], MAX_FOUND);
        assert_eq!(found[..5], ["b0", "real0", "a1", "b1", "real1"]);
        assert_eq!(found.len(), MAX_FOUND);
    }

    /// The addresses left of a name that resolves to `ips`, or of an IP address.
    async fn left(address: &str, network: Network, ips: &[&str]) -> Result<Vec<String>, String> {
        let ips: Vec<IpAddr> = ips.iter().map(|ip| ip.parse().unwrap()).collect();
        let places = places(address, network, |_| async { Ok(ips) }).await?;
        Ok(places.iter().map(SocketAddr::to_string).collect())
    }

    #[tokio::test]
    async fn a_name_in_an_answer_leads_only_to_the_lan() {
        for elsewhere in [
            "127.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "203.0.113.9",
            "2001:db8::1",
            "::ffff:192.168.1.5",
            "fe80::1",
            "224.0.0.251",
        ] {
            let name = left("evil.local:80", Network::LAN, &[elsewhere]).await;
            assert!(name.is_err(), "a name for {elsewhere}: {name:?}");
            let ip = folo_pairing::invite::address(elsewhere, 80).unwrap();
            let ip = left(&ip, Network::LAN, &[]).await;
            assert!(ip.is_err(), "{ip:?}");
        }
        let mixed = ["127.0.0.1", "192.168.1.5", "203.0.113.9", "fd00::5", "::1"];
        assert_eq!(
            left("tv.local:8777", Network::LAN, &mixed).await.unwrap(),
            ["192.168.1.5:8777", "[fd00::5]:8777"]
        );
        let many: Vec<String> = (0..40).map(|n| format!("10.0.0.{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let kept = left("tv.local:8777", Network::LAN, &many).await.unwrap();
        assert_eq!(kept.len(), MAX_PLACES);
        assert!(left("tv.local:8777", Network::LAN, &[]).await.is_err());
        let failed = places("tv.local:8777", Network::LAN, |_| async {
            Err(std::io::ErrorKind::NotFound.into())
        });
        assert!(failed.await.is_err());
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
            let found = find(NETWORK, key, window).await.unwrap();
            if let Some(controller) = found.into_iter().next() {
                break controller;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "no answer");
        };
        assert_eq!(found.id(), node.identity.node_id());
        assert_eq!(found.name, node.name);
        let known = [format!("{}.local:8777", node.name)];
        assert_eq!(found.addresses()[0], known[0]);
        // Looking for its address again: only what isn't known yet
        let mut new = Vec::new();
        while new.is_empty() && started.elapsed() < Duration::from_secs(40) {
            new = addresses_of(key, &known).await;
        }
        assert_eq!(new, ["127.0.0.1:8777"]);
        advertiser.stop().await;
        stop(node, dir).await;
    }
}
