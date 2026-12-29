//! The Hue doubles (feature `testing`): a bridge on loopback and its DTLS endpoint, for this
//! crate's tests and the node's demo mode. They panic where a test should fail.
#![allow(
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    clippy::struct_field_names
)]

pub mod certs;
pub mod dtls_server;
pub mod fake_bridge;
