//! What the update service needs from the code that downloads and installs an
//! update (RB-17 steps 4 and 5, ADR-0053), behind a trait so that tests can
//! play it. The rules of who may install what, and when, are the service's.

use std::path::PathBuf;
use std::pin::Pin;
use std::time::Instant;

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
    /// This version runs for the first time, and has to prove itself by then.
    Trial {
        version: ReleaseVersion,
        until: Instant,
    },
    /// The version that was installed last didn't work.
    Failed {
        version: ReleaseVersion,
        rolled_back: bool,
        /// What a person should know of it.
        message: String,
    },
    /// It can't be told, since the record of the last update can't be read: this
    /// version may be on trial, and its launcher about to go back.
    Unclear {
        message: String,
    },
}

/// Downloads and installs updates for this node's install type.
pub trait Applier: Send + Sync {
    /// How a person updates this install, when the node can't: its package or
    /// container manager does, its files are read-only, or its launcher didn't
    /// start it. `None` when the node can. It changes nothing, and blocks.
    ///
    /// # Errors
    ///
    /// Why the node can't take this version, for a person.
    fn by_hand(&self, version: &ReleaseVersion) -> Result<Option<String>, String>;

    /// Downloads an update's artifact from `url` and checks it, telling how
    /// much is done, from 0 to 1. Dropping the future stops it. `approved`
    /// tells that a person approved it, also if it failed before; without
    /// that, a version that failed before is refused.
    fn download<'a>(
        &'a self,
        update: &'a Update,
        url: String,
        approved: bool,
        progress: &'a (dyn Fn(f64) + Send + Sync),
    ) -> Doing<'a, Result<(), String>>;

    /// Installs what [`download`](Self::download) has checked. It blocks.
    ///
    /// # Errors
    ///
    /// Why it can't, for a person; the node goes on as it is.
    fn install(&self, version: &ReleaseVersion) -> Result<Next, String>;

    /// What this start has to do with an update, which the applier found out
    /// when it was made: before the node read any document (ADR-0053).
    fn started(&self) -> Started;

    /// The trial went well. Called at most once, and it blocks.
    ///
    /// # Errors
    ///
    /// When that can't be noted: the launcher then goes back by itself.
    fn healthy(&self) -> Result<(), String>;

    /// The trial didn't go well in time: how the node goes back. Called at
    /// most once, and it blocks.
    ///
    /// # Errors
    ///
    /// When it can't go back and keeps running: what a person should know.
    fn unhealthy(&self) -> Result<Next, String>;

    /// The installer didn't replace this node in time: what a person should
    /// know. It blocks.
    fn did_not_happen(&self) -> String;
}
