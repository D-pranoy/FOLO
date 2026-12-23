//! The Philips Hue provider (RB-13, ADR-0013, `docs/integrations/hue.md`).
//!
//! - [`HueKind`] is the [`folo_provider::ProviderKind`] a node registers: discovery (mDNS, then
//!   Signify's discovery service) and making [`HueProvider`] instances.
//! - [`HueProvider`] keeps a bridge's control connection (HTTPS, application key), describes its
//!   lights as point and line targets, streams over DTLS to the area it manages (or a linked one),
//!   syncs zones with areas ([`sync`]) and offers the basic administration of ADR-0014.
//! - [`bridge::probe`] asks an address who it is and whether to believe its certificate, and
//!   [`pairing::pair`] runs the link-button pairing. Their results are for the node to keep:
//!   the credentials in the secrets store, a confirmed certificate through [`trust::PinStore`].
//!
//! Nothing here talks to anything but the bridge it is given.

mod admin;
pub mod areas;
pub mod bridge;
pub mod discovery;
pub mod dtls;
pub mod encoder;
pub mod endpoint;
pub mod model;
pub mod pairing;
mod provider;
pub mod rest;
mod restore;
mod stream;
pub mod sync;
#[cfg(feature = "testing")]
pub mod testing;
pub mod trust;

pub use provider::{HueKind, HueOptions, HueProvider};
pub use stream::IN_USE_BY_ANOTHER_APP;
