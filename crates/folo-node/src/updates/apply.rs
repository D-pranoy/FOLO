//! What the update service needs from the code that downloads and installs an
//! update (RB-17 steps 4 and 5, ADR-0053), behind a trait so that tests can
//! play it. The rules of who may install what, and when, are the service's.

use std::path::PathBuf;
use std::pin::Pin;

use folo_update::{ReleaseVersion, Update};

pub type Doing<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How the node goes on once an update has been applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// It stops and exits with this status; its launcher starts the new version.
    Exit(u8),
    /// It stops and starts this file.
    Relaunch(PathBuf),
    /// An installer runs, and stops the node itself.
    Installer,
}

/// What this start has to do with an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    Normally,
    /// This version runs for the first time, and has to prove itself.
    Trial(ReleaseVersion),
    /// The version that was installed last didn't work.
    Failed {
        version: ReleaseVersion,
        rolled_back: bool,
    },
}

/// Downloads and installs updates for this node's install type.
pub trait Applier: Send + Sync {
    /// Downloads an update's artifact from `url` and checks it, telling how
    /// much is done, from 0 to 1. Dropping the future stops it.
    fn download<'a>(
        &'a self,
        update: &'a Update,
        url: String,
        progress: &'a (dyn Fn(f64) + Send + Sync),
    ) -> Doing<'a, Result<(), String>>;

    /// Installs what [`download`](Self::download) has checked. The service has
    /// made sure that a version that failed before was approved again. It blocks.
    ///
    /// # Errors
    ///
    /// Why it can't, for a person; the node goes on as it is.
    fn install(&self, version: &ReleaseVersion) -> Result<Next, String>;

    /// Asked once, when the node has started. It blocks.
    fn started(&self) -> Started;

    /// The trial went well. It blocks.
    ///
    /// # Errors
    ///
    /// When that can't be noted.
    fn healthy(&self) -> Result<(), String>;

    /// The trial didn't go well in time: how the node goes back, or `None`
    /// when it can't and keeps running. It blocks.
    fn unhealthy(&self) -> Option<Next>;
}
