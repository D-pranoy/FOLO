//! Downloading and applying updates (RB-17 steps 4 and 5, ADR-0053,
//! docs/architecture/updates.md). `folo-update` decides which update a node
//! may take; this crate brings it onto the machine.
//!
//! 1. [`Downloader`] fetches the artifact over HTTPS and hands out a
//!    [`Verified`] only when its size, SHA-256 and signature are right.
//! 2. [`Installed::strategy`] applies it the way this install type needs.
//! 3. After the restart, [`startup`] says whether the version is on trial;
//!    the node reports [`Trial::healthy`] or [`Trial::unhealthy`].
//! 4. [`Launcher`] starts an archive install and rolls it back.
//!
//! [`Strategy`]'s methods and [`startup`] block: call them off the async
//! runtime.

mod appimage;
mod archive;
mod documents;
mod download;
mod error;
mod fetch;
mod folders;
mod health;
mod installer;
mod launcher;
mod notify;
mod private;
mod state;
mod strategy;
#[cfg(test)]
mod testing;

pub use download::{Downloader, Patience, Verified};
pub use error::{ApplyError, FetchError};
pub use fetch::{Answer, Fetch, Https, HttpsUrl, fetch_small};
pub use folders::launcher_folder;
pub use health::{
    AfterTrial, FailedUpdate, HEALTH_LIMIT, Startup, Trial, did_not_happen, forget_failure, startup,
};
pub use launcher::{EXIT_RESTART, LAUNCHER_ENV, Launcher};
pub use notify::Instructions;
pub use state::LAUNCHER_FILE;
pub use strategy::{Installed, Next, Plan, Strategy};
