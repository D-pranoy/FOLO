//! This node's own update (ADR-0052 D5, D6, D10): it downloads once approved,
//! installs once it may, and proves itself after the restart. The work itself
//! is the [`Applier`]'s.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use folo_update::ReleaseVersion;
use serde_json::json;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::apply::{Applier, Next, Started};
use super::kept::Failure;
use super::table::Activity;
use super::{Updates, limited};
use crate::node::Node;

/// How long an installer has to stop this node.
const INSTALLER: Duration = Duration::from_secs(600);

/// The update this node is downloading or installing.
pub(super) struct Job {
    pub version: ReleaseVersion,
    download: AbortHandle,
    /// Since when an installer should have replaced this node.
    installer: Option<Instant>,
}

impl Job {
    /// Ends the download, if it goes on.
    pub(super) fn stop(&self) {
        self.download.abort();
    }
}

/// This version runs for the first time.
pub(super) struct Trial {
    version: ReleaseVersion,
    until: Instant,
}

fn unix_millis() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

impl Updates {
    /// Completes when the node has to stop for an update, with how it goes on.
    pub async fn leaving(&self) -> Next {
        let mut leave = self.leave.subscribe();
        let next = leave.wait_for(Option::is_some).await;
        match next.ok().and_then(|next| next.clone()) {
            Some(next) => next,
            None => std::future::pending().await,
        }
    }

    /// Notes that installing `version` on the node `id` failed: its approval
    /// ends. `at` is when, by the node itself; now without it. Returns that.
    pub(super) async fn failed(
        node: &Arc<Node>,
        id: &str,
        version: &ReleaseVersion,
        message: &str,
        at: Option<u64>,
    ) -> u64 {
        log::error!("updating {id} to FOLO {version} failed: {message}");
        let at = at.unwrap_or_else(unix_millis);
        let (work, id) = (Arc::clone(node), id.to_owned());
        let failure = Failure {
            version: version.to_string(),
            message: limited(message),
            at,
        };
        let noted = move || {
            work.updates.kept.change_anyway(|kept| {
                // Not a newer version approved meanwhile
                if kept.approved.get(&id) == Some(&failure.version) {
                    kept.approved.remove(&id);
                }
                kept.retried.remove(&id);
                kept.failed.insert(id.clone(), failure.clone());
            });
        };
        let _ = tokio::task::spawn_blocking(noted).await;
        at
    }

    /// This node's own update failed; it keeps running as it is.
    async fn own_failed(
        node: &Arc<Node>,
        version: &ReleaseVersion,
        message: &str,
        rolled_back: bool,
    ) {
        // Before the activity ends: otherwise it would begin again
        let at = Self::failed(node, &node.id, version, message, None).await;
        let result = if rolled_back { "rolled_back" } else { "failed" };
        node.updates.finished(version, result, message, Some(at));
    }

    /// `version` runs, but not properly: an admin may see that it does.
    fn doubt(&self, version: &ReleaseVersion, why: &str) {
        let mut state = self.state();
        state.unwell = Some(limited(why));
        state.doubted = Some(version.clone());
    }

    /// Takes up what the last update left, once at the start.
    pub(super) async fn after_start(node: &Arc<Node>) {
        // The demo mustn't take a real install's trial
        let applier = node.updates.applier.clone();
        let Some(applier) = applier.filter(|_| !node.updates.is_held()) else {
            return;
        };
        match tokio::task::spawn_blocking(move || applier.started()).await {
            Ok(Started::Trial { version, until }) => {
                let until = Instant::from_std(until);
                node.updates.state().trial = Some(Trial { version, until });
            }
            Ok(Started::Failed {
                version,
                rolled_back,
                message,
            }) => {
                if !rolled_back {
                    // It runs all the same, at every start
                    if node.updates.kept.now().accepted == version.to_string() {
                        return;
                    }
                    node.updates.doubt(&version, &message);
                }
                // Told at every start: once is enough
                let kept = node.updates.kept.now();
                let known = kept.failed.get(&node.id);
                if known.is_none_or(|known| known.version != version.to_string()) {
                    Self::own_failed(node, &version, &message, rolled_back).await;
                }
            }
            // Not a normal start: nothing may rely on this version
            Ok(Started::Unclear { message }) => {
                log::error!("{message}");
                node.updates.state().unwell = Some(limited(&message));
            }
            Ok(Started::Normally) | Err(_) => {}
        }
    }

    /// Ends the trial of a new version: well once the node serves and its
    /// engine is linked, badly when that takes too long. True while it lasts.
    pub(super) async fn on_trial(node: &Arc<Node>) -> bool {
        let trial = node.updates.state().trial.take();
        let (Some(trial), Some(applier)) = (trial, node.updates.applier.clone()) else {
            return false;
        };
        let well = !node.engine_runs() || node.supervisor.linked();
        if well {
            let noted = tokio::task::spawn_blocking(move || applier.healthy()).await;
            match noted {
                Ok(Ok(())) => {
                    log::info!("FOLO {} is installed", trial.version);
                    node.updates.finished(&trial.version, "installed", "", None);
                    return false;
                }
                Ok(Err(why)) => log::error!("the update can't be confirmed: {why}"),
                Err(_) => log::error!("the update can't be confirmed"),
            }
            // The launcher goes back by itself, and the next start tells
            node.updates.state().unwell = Some("The update couldn't be confirmed.".into());
            return false;
        } else if Instant::now() >= trial.until {
            let back = tokio::task::spawn_blocking(move || applier.unhealthy()).await;
            match back {
                Ok(Ok(next)) => {
                    log::error!("FOLO {} doesn't run properly: going back", trial.version);
                    node.updates.leave.send_replace(Some(next));
                }
                Ok(Err(why)) => {
                    // It keeps running, so the table has to say it from now on
                    node.updates.doubt(&trial.version, &why);
                    Self::own_failed(node, &trial.version, &why, false).await;
                }
                Err(_) => {
                    let why = "It doesn't run properly.";
                    node.updates.doubt(&trial.version, why);
                    Self::own_failed(node, &trial.version, why, false).await;
                }
            }
            return false;
        }
        node.updates.state().trial = Some(trial);
        true
    }

    /// Begins, goes on with or gives up this node's update. `approved` is the
    /// version that was decided on, if one was; `may_install` tells whether it may start installing now.
    pub(super) async fn own_update(
        node: &Arc<Node>,
        approved: Option<ReleaseVersion>,
        may_install: bool,
    ) {
        let updates = &node.updates;
        let Some(applier) = updates.applier.clone() else {
            return;
        };
        if let Some(version) = updates.installer_overdue() {
            let noted = tokio::task::spawn_blocking(move || applier.did_not_happen()).await;
            let why = noted.unwrap_or_else(|_| "The installer didn't finish.".into());
            return Self::own_failed(node, &version, &why, false).await;
        }
        let mut state = updates.state();
        if state.activity == Activity::Installing {
            return;
        }
        // A check may have found another one since it was decided on
        let wanted = state.found.clone();
        let wanted = wanted.filter(|found| approved.as_ref() == Some(&found.version));
        let other = |job: &Job| wanted.as_ref().is_none_or(|w| w.version != job.version);
        if state.job.as_ref().is_some_and(other)
            && let Some(job) = state.job.take()
        {
            job.download.abort();
            state.activity = Activity::None;
            log::info!("stopped the update to FOLO {}", job.version);
        }
        let Some(update) = wanted else {
            return;
        };
        match state.activity {
            Activity::None => {
                let version = update.version.clone();
                log::info!("downloading FOLO {version}");
                let kept = updates.kept.now();
                let by_person = kept.approved.get(&node.id) == Some(&version.to_string());
                if state.ordered.is_none() && !by_person {
                    let line = format!("policy approved FOLO {version} for {}", node.id);
                    node.access.audit(&line);
                }
                state.activity = Activity::Downloading(0.0);
                let node = Arc::clone(node);
                let approved = by_person || state.ordered.is_some();
                let task =
                    tokio::spawn(async move { Self::download(&node, update, approved).await });
                state.job = Some(Job {
                    version,
                    download: task.abort_handle(),
                    installer: None,
                });
            }
            Activity::Ready if may_install => {
                state.activity = Activity::Installing;
                drop(state);
                let node = Arc::clone(node);
                tokio::spawn(async move { Self::install(&node, applier, update.version).await });
            }
            _ => {}
        }
    }

    async fn download(node: &Arc<Node>, update: folo_update::Update, approved: bool) {
        let updates = &node.updates;
        let (Some(applier), Some(artifact)) = (updates.applier.clone(), &update.artifact) else {
            return;
        };
        let url = updates.feed.address(&update.version, &artifact.file);
        let progress = |part: f64| {
            let mut state = updates.state();
            let same = state
                .job
                .as_ref()
                .is_some_and(|j| j.version == update.version);
            if same && matches!(state.activity, Activity::Downloading(_)) {
                state.activity = Activity::Downloading(part);
            }
        };
        let done = applier.download(&update, url, approved, &progress).await;
        if let Err(why) = done {
            return Self::own_failed(node, &update.version, &why, false).await;
        }
        let mut state = updates.state();
        let same = state
            .job
            .as_ref()
            .is_some_and(|j| j.version == update.version);
        // Otherwise it was given up in this very moment
        if same {
            log::info!("FOLO {} is downloaded and checked", update.version);
            state.activity = Activity::Ready;
            drop(state);
            updates.wake.notify_one();
        }
    }

    async fn install(node: &Arc<Node>, applier: Arc<dyn Applier>, version: ReleaseVersion) {
        log::info!("installing FOLO {version}");
        let installing = version.clone();
        let done = tokio::task::spawn_blocking(move || applier.install(&installing)).await;
        match done {
            Ok(Ok(Next::Installer)) => {
                if let Some(job) = &mut node.updates.state().job {
                    job.installer = Some(Instant::now());
                }
            }
            Ok(Ok(next)) => {
                node.updates.leave.send_replace(Some(next));
            }
            Ok(Err(why)) => Self::own_failed(node, &version, &why, false).await,
            Err(_) => {
                let why = "Installing stopped unexpectedly.";
                Self::own_failed(node, &version, why, false).await;
            }
        }
    }

    /// The version whose installer should have stopped this node by now.
    fn installer_overdue(&self) -> Option<ReleaseVersion> {
        let state = self.state();
        let job = state.job.as_ref()?;
        let since = job.installer?;
        (since.elapsed() > INSTALLER).then(|| job.version.clone())
    }

    /// Ends what this node was doing with its update.
    fn finished(
        &self,
        version: &ReleaseVersion,
        result: &str,
        message: &str,
        failed_at: Option<u64>,
    ) {
        let mut report = json!({"version": version.to_string(), "result": result});
        if !message.is_empty() {
            report["message"] = json!(limited(message));
        }
        if let Some(at) = failed_at {
            report["failed_at"] = json!(at);
        }
        let mut state = self.state();
        state.job = None;
        state.activity = Activity::None;
        state.ordered = None;
        state.result = Some(report);
        drop(state);
        self.wake.notify_one();
    }
}
