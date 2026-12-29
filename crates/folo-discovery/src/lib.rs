//! Finding controllers on the LAN over mDNS (RB-15 step 6, RB-16 steps 2 and 4,
//! docs/architecture/control-plane.md#discovery): a controller advertises
//! `_folo._tcp` with an [`Advertiser`]; a source lists the controllers with
//! [`browse`], or looks for the one it is paired with by [`find`].
//!
//! mDNS proves nothing: anyone on the LAN can answer. What is found is a place
//! to dial, and the source link's handshake then proves the controller's key.
//! Nothing here decides *whether* to advertise or browse: a node advertises only
//! as a controller with remote access on, and browsing can be turned off.

mod advertise;
mod browse;
mod network;
mod record;

pub use advertise::Advertiser;
pub use browse::{BROWSE_WINDOW, MAX_CONTROLLERS, browse, find, find_id};
pub use network::Network;
pub use record::{Advert, Controller, claimed_name, plain};

/// The service type controllers advertise (ADR-0026).
pub const SERVICE_TYPE: &str = "_folo._tcp.local.";

/// Why advertising or browsing failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryError {
    /// The computer's name isn't one host name label, with or without `.local`.
    Host,
    /// The port is 0.
    Port,
    /// The API version is empty, too long, or has characters no version has.
    Api,
    /// The mDNS service failed.
    Mdns(String),
}

impl std::fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Host => f.write_str("the computer's name can't be used as an mDNS name"),
            Self::Port => f.write_str("a controller can't be advertised on port 0"),
            Self::Api => f.write_str("the API version is malformed"),
            Self::Mdns(why) => write!(f, "mDNS failed: {why}"),
        }
    }
}

impl std::error::Error for DiscoveryError {}

impl From<mdns_sd::Error> for DiscoveryError {
    fn from(error: mdns_sd::Error) -> Self {
        Self::Mdns(error.to_string())
    }
}
