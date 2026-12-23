//! The source's side: looking for controllers.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use mdns_sd::ServiceEvent;

use crate::record::MAX_IPS;
use crate::{Controller, DiscoveryError, Network, SERVICE_TYPE};

/// How long to listen for answers, unless there is a reason for another time.
pub const BROWSE_WINDOW: Duration = Duration::from_secs(3);
/// The most controllers one search returns.
pub const MAX_CONTROLLERS: usize = 64;

/// The controllers that answer within `window`, by name. A controller that runs
/// on this computer is among them. One key is there more than once when its
/// answers disagree on the host or port, as a forged one may.
///
/// # Errors
///
/// [`DiscoveryError::Mdns`] when mDNS doesn't start.
pub async fn browse(network: Network, window: Duration) -> Result<Vec<Controller>, DiscoveryError> {
    let mut found = search(network, window, None).await?;
    found.sort_by_cached_key(|c| (c.name.to_lowercase(), c.id()));
    Ok(found)
}

/// Every answer for this public key within `window`, in the order they came, for
/// its present addresses. Anyone can advertise a key they have seen, so there
/// can be several, and the first may be forged: try the addresses of each until
/// a handshake proves the key. It listens for the whole window, or a quick
/// forgery would keep the real answer out. None at all doesn't mean that the
/// controller is gone: ask again before giving up on it.
///
/// # Errors
///
/// [`DiscoveryError::Mdns`] when mDNS doesn't start.
pub async fn find(
    network: Network,
    public_key: [u8; 32],
    window: Duration,
) -> Result<Vec<Controller>, DiscoveryError> {
    search(network, window, Some(public_key)).await
}

async fn search(
    network: Network,
    window: Duration,
    only: Option<[u8; 32]>,
) -> Result<Vec<Controller>, DiscoveryError> {
    tokio::task::spawn_blocking(move || listen(network, window, only))
        .await
        .map_err(|e| DiscoveryError::Mdns(e.to_string()))?
}

fn listen(
    network: Network,
    window: Duration,
    only: Option<[u8; 32]>,
) -> Result<Vec<Controller>, DiscoveryError> {
    let daemon = network.daemon()?;
    let events = daemon.0.browse(SERVICE_TYPE)?;
    let deadline = Instant::now() + window;
    let mut found = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(event) = events.recv_timeout(left) else {
            break;
        };
        let ServiceEvent::ServiceResolved(answer) = event else {
            continue;
        };
        let Some(controller) = Controller::read(&answer, network.loopback) else {
            log::debug!("ignored an mDNS answer that isn't a controller's");
            continue;
        };
        if only.is_some_and(|key| key != controller.public_key) {
            continue;
        }
        add(&mut found, controller);
    }
    Ok(found)
}

/// Adds an answer. A controller answers once per interface, so answers that
/// agree on the key, host and port are joined while their addresses fit. Any
/// other answer is a candidate of its own, so what is already found neither
/// hides it nor is replaced by it. This doesn't stop a flood of forgeries, or
/// one that `mdns-sd` puts in place of the real records in its cache.
fn add(found: &mut Vec<Controller>, controller: Controller) {
    for known in found.iter_mut() {
        if known.public_key != controller.public_key
            || known.host != controller.host
            || known.port != controller.port
        {
            continue;
        }
        let new: Vec<IpAddr> = controller
            .ips
            .iter()
            .filter(|ip| !known.ips.contains(ip))
            .copied()
            .collect();
        if known.ips.len() + new.len() <= MAX_IPS {
            known.ips.extend(new);
            return;
        }
    }
    if found.len() < MAX_CONTROLLERS {
        found.push(controller);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(host: &str, port: u16, ips: &[[u8; 4]]) -> Controller {
        Controller {
            public_key: [7; 32],
            api: "1.5.0".into(),
            name: "Living room".into(),
            host: Some(host.into()),
            port,
            ips: ips.iter().map(|ip| IpAddr::from(*ip)).collect(),
        }
    }

    fn joined(answers: &[Controller]) -> Vec<Controller> {
        let mut found = Vec::new();
        for answer in answers {
            add(&mut found, answer.clone());
        }
        found
    }

    #[test]
    fn answers_from_several_interfaces_are_one_candidate() {
        let found = joined(&[
            answer("pc.local", 8777, &[[10, 0, 0, 5]]),
            answer("pc.local", 8777, &[[10, 0, 0, 5], [192, 168, 1, 5]]),
        ]);
        assert_eq!(
            found,
            [answer("pc.local", 8777, &[[10, 0, 0, 5], [192, 168, 1, 5]])]
        );
    }

    #[test]
    fn a_forged_answer_that_comes_first_hides_nothing() {
        let real = answer("pc.local", 8777, &[[10, 0, 0, 5]]);
        let full: Vec<[u8; 4]> = (1..=16).map(|n| [10, 9, 9, n]).collect();
        assert_eq!(full.len(), MAX_IPS);
        for forged in [
            answer("pc.local", 6666, &[[10, 9, 9, 9]]),
            answer("evil.local", 8777, &[[10, 9, 9, 9]]),
            answer("pc.local", 8777, &full),
        ] {
            assert_eq!(
                joined(&[forged.clone(), real.clone()]),
                [forged, real.clone()]
            );
        }
    }
}
