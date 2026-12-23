//! The controller's side: advertising itself.

use crate::network::Daemon;
use crate::{Advert, DiscoveryError, Network};

/// Advertises a controller until it is stopped or dropped. The addresses
/// follow the computer's while it runs.
pub struct Advertiser {
    daemon: Daemon,
    advert: Advert,
}

impl Advertiser {
    /// Starts advertising. An interface that fails later is only logged, as
    /// interfaces come and go.
    ///
    /// # Errors
    ///
    /// [`DiscoveryError`], for an advert that can't be sent or when mDNS
    /// doesn't start.
    pub fn start(network: Network, advert: Advert) -> Result<Self, DiscoveryError> {
        let service = advert.service()?;
        let daemon = network.daemon()?;
        daemon.0.register(service)?;
        log::info!("advertising this controller over mDNS");
        Ok(Self { daemon, advert })
    }

    /// Advertises the controller's new name.
    ///
    /// # Errors
    ///
    /// [`DiscoveryError::Mdns`]; the old name is advertised still.
    pub fn rename(&mut self, name: &str) -> Result<(), DiscoveryError> {
        let advert = Advert {
            name: name.to_owned(),
            ..self.advert.clone()
        };
        if advert != self.advert {
            self.daemon.0.register(advert.service()?)?;
            self.advert = advert;
        }
        Ok(())
    }

    /// Stops, once the LAN has been told. Dropping an advertiser tells it too,
    /// but doesn't wait, so a process that ends right after may not get to it.
    pub async fn stop(self) {
        let _ = tokio::task::spawn_blocking(move || self.daemon.stop()).await;
    }
}
