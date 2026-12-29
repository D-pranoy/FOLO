//! The FOLO node (ADR-0003, RB-06, RB-07): one binary, `folo`, with the
//! controller and source roles. It reads its settings and documents, keeps
//! its identity, serves the client API, the live channel and the UI on its
//! port, supervises the effect engine and reports its status.

pub mod access;
#[cfg(test)]
mod access_tests;
pub mod api;
pub mod apply_api;
pub mod ask_cli;
pub mod asking;
pub mod auth_api;
#[cfg(test)]
mod auth_tests;
pub mod backup_api;
pub mod cli;
pub mod client;
pub mod clients_api;
mod cors;
#[cfg(test)]
mod cors_tests;
pub mod defaults;
#[cfg(feature = "demo")]
pub mod demo;
mod discovery;
pub mod flash_warning;
pub mod found;
pub mod hue_sync;
pub mod import;
pub mod ingest;
pub mod ingest_api;
#[cfg(test)]
mod ingest_tests;
pub mod join;
pub mod join_requests;
pub mod kept_config;
pub mod library_api;
pub mod live;
mod local_ingest;
pub mod lock;
pub mod logs;
pub mod node;
pub mod output;
pub mod pairing;
pub mod providers;
pub mod restore;
pub mod server;
pub mod source_links;
pub mod source_session;
pub mod status;
pub mod switching;
pub mod system_api;
pub mod ui;
pub mod updates;
pub mod zones;
