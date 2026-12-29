//! Where mDNS runs: the LAN, or loopback alone for tests.

use std::net::IpAddr;
use std::time::Duration;

use mdns_sd::{IfKind, ServiceDaemon};

use crate::DiscoveryError;
use crate::record::is_reachable;

/// How long stopping waits for the goodbye to be sent.
const STOP_WAIT: Duration = Duration::from_secs(1);

/// The network interfaces that mDNS uses, always on its standard port: `mdns-sd`
/// answers a querier on another port by unicast, and of several sockets that
/// share a port only one gets a unicast packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    pub(crate) loopback: bool,
    /// Only the interface with this address.
    only: Option<IpAddr>,
}

impl Network {
    /// Every interface but loopback.
    pub const LAN: Self = Self {
        loopback: false,
        only: None,
    };

    /// IPv4 loopback alone, so that tests neither reach the LAN nor hear it.
    pub const LOOPBACK: Self = Self {
        loopback: true,
        only: None,
    };

    /// The one network on which this computer has the address `ip`, and that
    /// address alone: for a controller that listens nowhere else.
    #[must_use]
    pub const fn only(ip: IpAddr) -> Self {
        Self {
            loopback: ip.is_loopback(),
            only: Some(ip),
        }
    }

    /// Whether an address that an answer led to may be dialled: a private or
    /// IPv4 link-local one, or loopback where that is the network. An answer's
    /// own IP addresses are held to this already; what its name resolves to
    /// isn't.
    #[must_use]
    pub fn allows(self, ip: IpAddr) -> bool {
        is_reachable(&ip, self.loopback)
    }

    pub(crate) fn daemon(self) -> Result<Daemon, DiscoveryError> {
        let daemon = Daemon(ServiceDaemon::new()?);
        if let Some(ip) = self.only {
            daemon.0.disable_interface(IfKind::All)?;
            daemon.0.enable_interface(IfKind::Addr(ip))?;
        } else if self.loopback {
            daemon.0.disable_interface(IfKind::All)?;
            daemon.0.enable_interface(IfKind::LoopbackV4)?;
        } else {
            daemon
                .0
                .disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6])?;
        }
        Ok(daemon)
    }
}

/// An mDNS daemon, whose thread ends with it. `ServiceDaemon` alone would keep
/// its thread and sockets when dropped.
pub(crate) struct Daemon(pub(crate) ServiceDaemon);

impl Daemon {
    /// Withdraws what was advertised and waits until that is sent.
    pub(crate) fn stop(self) {
        if let Ok(stopped) = self.0.shutdown() {
            let _ = stopped.recv_timeout(STOP_WAIT);
        }
        // The drop asks again, which a stopped daemon refuses
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}
