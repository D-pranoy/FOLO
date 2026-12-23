//! The source's side: looking for controllers.

use std::time::{Duration, Instant};

use mdns_sd::ServiceEvent;

use crate::record::MAX_IPS;
use crate::{Controller, DiscoveryError, Network, SERVICE_TYPE};

/// How long to listen for answers, unless there is a reason for another time.
pub const BROWSE_WINDOW: Duration = Duration::from_secs(3);
/// The most controllers one search returns.
pub const MAX_CONTROLLERS: usize = 64;
/// How long [`find`] goes on after the first answer, for the addresses on the
/// other interfaces.
const SETTLE: Duration = Duration::from_millis(300);

/// The controllers that answer within `window`, by name. A controller that runs
/// on this computer is among them.
///
/// # Errors
///
/// [`DiscoveryError::Mdns`] when mDNS doesn't start.
pub async fn browse(network: Network, window: Duration) -> Result<Vec<Controller>, DiscoveryError> {
    let mut found = search(network, window, None).await?;
    found.sort_by_cached_key(|c| (c.name.to_lowercase(), c.id()));
    Ok(found)
}

/// The controller with this public key, for its present addresses; `None` when
/// it doesn't answer within `window`. Returns soon after its first answer. One
/// miss doesn't mean that it is gone: ask again before giving up on it.
///
/// # Errors
///
/// [`DiscoveryError::Mdns`] when mDNS doesn't start.
pub async fn find(
    network: Network,
    public_key: [u8; 32],
    window: Duration,
) -> Result<Option<Controller>, DiscoveryError> {
    let found = search(network, window, Some(public_key)).await?;
    Ok(found.into_iter().next())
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
    let mut deadline = Instant::now() + window;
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
        if only.is_some() && found.is_empty() {
            deadline = deadline.min(Instant::now() + SETTLE);
        }
        add(&mut found, controller);
    }
    Ok(found)
}

/// Adds an answer. A controller answers once per interface, so answers for the
/// same key and port are joined. None replaces another: a forged answer can add
/// an address, which the handshake then refuses, but can't remove the real one.
fn add(found: &mut Vec<Controller>, controller: Controller) {
    let known = found
        .iter_mut()
        .find(|c| c.public_key == controller.public_key && c.port == controller.port);
    if let Some(known) = known {
        for ip in controller.ips {
            if known.ips.len() < MAX_IPS && !known.ips.contains(&ip) {
                known.ips.push(ip);
            }
        }
    } else if found.len() < MAX_CONTROLLERS {
        found.push(controller);
    }
}
