//! Updates over the source link (ADR-0052 D13 to D17,
//! docs/specs/source-link.md#updates): what the controller hears from its
//! sources and tells them, and what a source answers and reports.

use std::sync::Arc;
use std::time::Duration;

use folo_supervisor::{RequestError, RpcError};
use folo_update::{Channel, InstallType, ReleaseVersion};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::order::{Order, link_version};
use super::policy::Mode;
use super::table::{Activity, Row};
use super::{Kept, Updates, limited};
use crate::access::unix_now;
use crate::node::Node;

const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const NOT_AVAILABLE: i64 = -32000;
/// How long a source may take to install an update and link again: longer than
/// any installer and trial (install.rs).
const INSTALL: Duration = Duration::from_mins(20);
/// The longest version of `NodeUpdate`.
const MAX_VERSION: usize = 32;

/// What the controller knows of a source.
#[derive(Default, Clone)]
#[allow(clippy::struct_excessive_bools)] // independent facts of a source
pub(super) struct Remote {
    pub current: String,
    pub available: Option<ReleaseVersion>,
    pub install_type: Option<InstallType>,
    pub installs: bool,
    pub activity: Activity,
    pub message: String,
    pub checked: u64,
    /// The newest source link it speaks, as it said when it linked last.
    pub speaks: Option<(u32, u32)>,
    /// The newest of the link's messages taken.
    seen: u64,
    /// The version it was told to install.
    told: Option<ReleaseVersion>,
    /// The channel it was told, since this controller started.
    channel: Option<Channel>,
    /// It didn't answer that: it is told again on its next link, not before.
    unanswered: bool,
    /// It hasn't answered that it stopped: it has to be told again, unless it
    /// is told to install something first.
    cancel_due: bool,
    /// A result has come on this link.
    heard: bool,
    /// Since when it installs.
    installing: Option<Instant>,
    /// It should check now.
    pub check: bool,
}

/// An update that failed on a source.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failed {
    pub version: ReleaseVersion,
    pub why: String,
    /// When, by the source's clock: the same for one that is told again.
    pub at: Option<u64>,
    /// It was told to install that version on this link.
    asked: bool,
}

/// What a source has reported on its link.
#[derive(Default)]
pub struct Reported {
    available: Option<Value>,
    progress: Option<Value>,
    /// The failure it keeps has been told on this link.
    failure: bool,
}

/// Text of a source, shown to people: with spaces for control characters.
fn plain(text: &Value, length: usize) -> String {
    let text = text.as_str().unwrap_or_default();
    let shown = |c: char| if c.is_control() { ' ' } else { c };
    text.chars().map(shown).take(length).collect()
}

fn refusal(code: i64, message: &str) -> RpcError {
    RpcError {
        code,
        message: message.to_owned(),
    }
}

// ---------------------------------------------------------------- the controller

impl Updates {
    /// The source `id` has linked, runs `version` and speaks the source links
    /// in `speaks`. What it was doing is
    /// over: it tells again.
    pub fn linked(&self, id: &str, version: &Value, speaks: &Value) {
        let speaks = speaks.as_array().into_iter().flatten();
        let speaks = speaks.filter_map(|v| link_version(v.as_str()?));
        // Only of this node's own major version, and no newer than its own:
        // what else a source claims says nothing about how far it can follow
        let own = super::order::speaks();
        let speaks = speaks
            .filter(|v| own.is_some_and(|own| v.0 == own.0 && *v <= own))
            .max();
        let mut state = self.state();
        let before = state.remotes.remove(id).unwrap_or_default();
        let remote = Remote {
            current: plain(version, MAX_VERSION),
            speaks: speaks.or(before.speaks),
            seen: before.seen,
            channel: before.channel.filter(|_| !before.unanswered),
            check: before.check,
            ..Remote::default()
        };
        state.remotes.insert(id.to_owned(), remote);
        drop(state);
        self.wake.notify_one();
    }

    /// Takes what the linked sources have sent since the last time. Returns
    /// the updates that failed: the source, the version and why.
    pub(super) fn hear(&self, node: &Node) -> Vec<(String, Failed)> {
        let kept = self.kept.now();
        let mut failed = Vec::new();
        for (id, link) in node.sources.links() {
            let (mut news, newest) = link.received(|received| {
                let updates = received.notifications.iter();
                let updates = updates.filter(|(method, _)| method.starts_with("update."));
                let updates = updates.map(|(m, sent)| (sent.update, m.clone(), sent.value.clone()));
                (updates.collect::<Vec<_>>(), received.updates)
            });
            news.sort_by_key(|(at, ..)| *at);
            let mut state = self.state();
            let Some(remote) = state.remotes.get_mut(&id) else {
                continue;
            };
            if let Some(version) = remote.overdue() {
                let why = "The source didn't come back with it in time.";
                let late = Failed {
                    version,
                    why: why.into(),
                    at: None,
                    asked: true,
                };
                failed.push((id.clone(), late));
            }
            // Another link's count, after the source was paired again
            if newest < remote.seen {
                remote.seen = 0;
            }
            for (at, method, params) in news {
                if at > remote.seen {
                    remote.seen = at;
                    if let Some(result) = remote.take(&method, &params) {
                        // It speaks for what it was told only: anything else
                        // is news of an update nobody here approved
                        let first = !std::mem::replace(&mut remote.heard, true);
                        if result.asked || expects(&kept, &id, &result, first) {
                            failed.push((id.clone(), result));
                        }
                    }
                }
            }
        }
        failed
    }

    /// Tells the linked sources what follows from the approvals, the order and
    /// the policy: to check, to install, or to stop.
    pub(super) fn tell(node: &Arc<Node>, rows: &[Row], kept: &Kept, order: &Order) {
        for row in rows.iter().filter(|row| row.remote && row.linked) {
            let may = row.approved(kept) && order.waits_for(row, kept).is_empty();
            let wanted = row.available.clone().filter(|_| may);
            let mut state = node.updates.state();
            let Some(remote) = state.remotes.get_mut(&row.node) else {
                continue;
            };
            let channel = kept.policy.channel;
            if remote.check || remote.channel != Some(channel) {
                if remote.channel.is_some_and(|before| before != channel) {
                    // Found on the channel it leaves
                    remote.available = None;
                }
                remote.check = false;
                remote.channel = Some(channel);
                ask(
                    node,
                    &row.node,
                    "update.check",
                    json!({"channel": channel}),
                    None,
                );
            }
            if remote.activity == Activity::Installing {
                continue;
            }
            if remote.told == wanted {
                if wanted.is_none() && std::mem::take(&mut remote.cancel_due) {
                    ask(node, &row.node, "update.cancel", Value::Null, None);
                }
                continue;
            }
            if let Some(before) = remote.told.take() {
                remote.activity = Activity::None;
                log::info!("source {} is told to stop FOLO {before}", row.node);
                ask(node, &row.node, "update.cancel", Value::Null, None);
            } else if let Some(version) = wanted {
                if kept.approved.get(&row.node) != Some(&version.to_string()) {
                    let line = format!("policy approved FOLO {version} for {}", row.node);
                    node.access.audit(&line);
                }
                let params = json!({"version": version.to_string()});
                remote.told = Some(version.clone());
                remote.cancel_due = false;
                remote.activity = Activity::Downloading(0.0);
                ask(node, &row.node, "update.approve", params, Some(version));
            }
        }
    }
}

/// Whether the controller has approved this version for the source `id`, after
/// any failure of it that it knows. The automatic mode keeps no list, so the
/// `first` result of a link counts then.
fn expects(kept: &Kept, id: &str, failed: &Failed, first: bool) -> bool {
    let version = failed.version.to_string();
    if kept.approved.get(id) == Some(&version) {
        // The one before the approval, told again
        return failed.at.is_none() || kept.retried.get(id) != failed.at.as_ref();
    }
    let known = kept.failed.get(id).is_some_and(|f| f.version == version);
    kept.policy.mode == Mode::Automatic && first && !known
}

impl Remote {
    /// Nobody knows whether it stopped, which is history once it was told to
    /// install something else.
    pub(super) fn stop_unanswered(&mut self) {
        self.cancel_due = self.told.is_none();
    }

    #[cfg(test)]
    pub(super) fn is_told(&self, version: &ReleaseVersion) -> bool {
        self.told.as_ref() == Some(version)
    }

    #[cfg(test)]
    pub(super) fn owes_a_stop(&self) -> bool {
        self.cancel_due
    }

    /// The version whose install has taken too long, gone or not.
    fn overdue(&mut self) -> Option<ReleaseVersion> {
        let late = self
            .installing
            .is_some_and(|since| since.elapsed() > INSTALL);
        if !late {
            return None;
        }
        self.installing = None;
        self.activity = Activity::None;
        self.told.take()
    }

    /// Takes a notification; the update that failed, if one did.
    fn take(&mut self, method: &str, params: &Value) -> Option<Failed> {
        let version = ReleaseVersion::parse(params["version"].as_str().unwrap_or_default()).ok();
        match method {
            "update.available" => {
                self.available = version;
                let install_type = params["install_type"].as_str().unwrap_or_default();
                self.install_type = InstallType::parse(install_type).ok();
                self.installs = params["installs"] == true;
                self.message = limited(&plain(&params["message"], usize::MAX));
                self.checked = unix_now();
            }
            "update.progress" if version.is_some() && version == self.told => {
                let part = params["progress"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
                self.activity = if part < 1.0 {
                    Activity::Downloading(part)
                } else {
                    self.installing.get_or_insert_with(Instant::now);
                    Activity::Installing
                };
            }
            "update.result" => {
                let version = version?;
                let asked = self.told.as_ref() == Some(&version);
                if asked {
                    self.told = None;
                    self.installing = None;
                    self.activity = Activity::None;
                }
                let result = params["result"].as_str();
                if result == Some("installed") {
                    return None;
                }
                let mut why = limited(&plain(&params["message"], usize::MAX));
                if why.is_empty() {
                    why = match result {
                        Some("rolled_back") => "It went back to the version before.".into(),
                        _ => "It failed.".into(),
                    };
                }
                return Some(Failed {
                    version,
                    why,
                    at: params["failed_at"].as_u64(),
                    asked,
                });
            }
            _ => {}
        }
        None
    }
}

/// Sends a source a request. When it can't be delivered, it is due again;
/// `version` is what an approval is about.
fn ask(
    node: &Arc<Node>,
    id: &str,
    method: &'static str,
    params: Value,
    version: Option<ReleaseVersion>,
) {
    let (node, id) = (Arc::clone(node), id.to_owned());
    tokio::spawn(async move {
        let Some(link) = node.sources.link(&id) else {
            return;
        };
        let answer = link.request(method, params).await;
        let updates = &node.updates;
        match answer {
            Ok(_) => {}
            Err(RequestError::Rpc(error)) => {
                log::warn!("source {id} refused {method}: {}", error.message);
                if let Some(version) = version.filter(|_| method == "update.approve") {
                    // Noted first: otherwise it would be told again at once
                    let why = plain(&json!(error.message), usize::MAX);
                    Updates::failed(&node, &id, &version, &why, None).await;
                    if let Some(remote) = updates.state().remotes.get_mut(&id) {
                        remote.told = None;
                        remote.activity = Activity::None;
                    }
                } else if method == "update.check"
                    && let Some(remote) = updates.state().remotes.get_mut(&id)
                {
                    remote.message = "This source can't be updated from here.".into();
                }
            }
            Err(why @ (RequestError::Offline | RequestError::Timeout)) => {
                if let Some(remote) = updates.state().remotes.get_mut(&id) {
                    if method == "update.check" {
                        if matches!(why, RequestError::Timeout) {
                            remote.unanswered = true;
                        } else {
                            remote.channel = None;
                        }
                    } else if method == "update.cancel" {
                        remote.stop_unanswered();
                    } else if remote.told == version {
                        remote.told = None;
                        remote.activity = Activity::None;
                    }
                }
            }
        }
        updates.wake.notify_one();
    });
}

// ---------------------------------------------------------------- the source

/// A source's link to its owner. What the owner approved holds only as long as
/// the link does: it may have been taken back, or its window closed, while the
/// source couldn't hear of it. The owner approves again on the next link.
pub struct Owned<'a>(pub &'a Updates);

impl Drop for Owned<'_> {
    fn drop(&mut self) {
        self.0.state().ordered = None;
        self.0.wake.notify_one();
    }
}

/// Answers its owner's `update.*` requests. It never waits: the session calls
/// it for one request after the other, so a cancel can't be overtaken by the
/// approval before it, and nothing is approved once the session has ended.
///
/// # Errors
///
/// The JSON-RPC error to answer.
pub fn answer(node: &Arc<Node>, method: &str, params: &Value) -> Result<Value, RpcError> {
    let updates = &node.updates;
    match method {
        "update.check" => {
            let Some(channel) = params.get("channel") else {
                updates.check_now();
                return Ok(json!({}));
            };
            let channel: Channel = serde_json::from_value(channel.clone())
                .map_err(|_| refusal(INVALID_PARAMS, "no such channel"))?;
            let work = Arc::clone(node);
            tokio::task::spawn_blocking(move || {
                let kept = &work.updates.kept;
                kept.change_anyway(|kept| kept.channel = channel);
                work.updates.check_now();
            });
        }
        "update.approve" => {
            let version = params["version"].as_str().unwrap_or_default();
            let version = ReleaseVersion::parse(version)
                .map_err(|_| refusal(INVALID_PARAMS, "version must be a version"))?;
            updates.may_order(&version)?;
            updates.state().ordered = Some(version);
            updates.wake.notify_one();
            // The failure it had is history; one that comes meanwhile isn't
            let id = node.id.clone();
            if let Some(old) = updates.kept.now().failed.get(&id).map(|f| f.at) {
                let work = Arc::clone(node);
                tokio::task::spawn_blocking(move || {
                    work.updates.kept.change_anyway(|kept| {
                        if kept.failed.get(&id).is_some_and(|f| f.at == old) {
                            kept.failed.remove(&id);
                        }
                    });
                    work.updates.wake.notify_one();
                });
            }
        }
        "update.cancel" => {
            let mut state = updates.state();
            if state.activity == Activity::Installing {
                return Err(refusal(NOT_AVAILABLE, "the update is being installed"));
            }
            state.ordered = None;
            drop(state);
            updates.wake.notify_one();
        }
        _ => return Err(refusal(METHOD_NOT_FOUND, "method not found")),
    }
    Ok(json!({}))
}

impl Updates {
    /// Whether this source may install what its owner names (ADR-0052 D17).
    fn may_order(&self, version: &ReleaseVersion) -> Result<(), RpcError> {
        if let Some(why) = self.why_not() {
            return Err(refusal(NOT_AVAILABLE, &why));
        }
        let state = self.state();
        if state
            .found
            .as_ref()
            .is_none_or(|found| found.version != *version)
        {
            let why = "This source hasn't found that version itself.";
            return Err(refusal(NOT_AVAILABLE, why));
        }
        if !self.installs(&state) {
            let why = state.by_hand.as_deref();
            let why = why.unwrap_or("This source can't install updates.");
            return Err(refusal(NOT_AVAILABLE, why));
        }
        Ok(())
    }

    /// The notifications due on a source's link, given what it has `reported`.
    /// A result goes first, before the version it is about is offered again.
    #[must_use]
    pub fn reports(&self, node: &Node, reported: &mut Reported) -> Vec<(&'static str, Value)> {
        let why_not = self.why_not();
        let mut state = self.state();
        let mut out = Vec::new();
        let result = state.result.take();
        if result.is_none() && !reported.failure {
            // Told again on each link: the last one may have ended too early,
            // and the owner must not have a failed version tried again
            if let Some(failure) = self.kept.now().failed.get(&node.id) {
                let mut result = json!({"version": failure.version, "result": "failed",
                    "failed_at": failure.at});
                if !failure.message.is_empty() {
                    result["message"] = json!(failure.message);
                }
                out.push(("update.result", result));
            }
        }
        reported.failure = true;
        out.extend(result.map(|result| ("update.result", result)));
        if state.checked > 0 || why_not.is_some() {
            let found = state.found.as_ref().map(|found| found.version.to_string());
            let installs = self.installs(&state);
            let mut available = json!({"version": found.unwrap_or_default(), "installs": installs});
            if let Ok(Some(install_type)) = &self.own.install_type {
                available["install_type"] = json!(install_type.id());
            }
            let message = self.message(node, &state);
            if !message.is_empty() {
                available["message"] = json!(message);
            }
            // A check with the same outcome is news too
            let news = json!([available, state.checked]);
            if reported.available.as_ref() != Some(&news) {
                reported.available = Some(news);
                out.push(("update.available", available));
            }
        }
        let progress = state.job.as_ref().map(|job| {
            let part = match state.activity {
                Activity::Downloading(part) => part.clamp(0.0, 1.0),
                Activity::None | Activity::Ready | Activity::Installing => 1.0,
            };
            json!({"version": job.version.to_string(), "progress": part})
        });
        if progress != reported.progress {
            reported.progress.clone_from(&progress);
            out.extend(progress.map(|progress| ("update.progress", progress)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> ReleaseVersion {
        ReleaseVersion::parse(text).unwrap()
    }

    #[test]
    fn a_sources_messages_make_its_row() {
        let mut remote = Remote::default();
        let available = json!({"version": "1.2.0", "install_type": "appimage",
            "installs": true});
        assert!(remote.take("update.available", &available).is_none());
        assert_eq!(remote.available, Some(v("1.2.0")));
        assert_eq!(remote.install_type, Some(InstallType::AppImage));
        assert!(remote.installs);
        // Progress of an update it wasn't told to install counts for nothing
        let half = json!({"version": "1.2.0", "progress": 0.5});
        remote.take("update.progress", &half);
        assert_eq!(remote.activity, Activity::None);
        remote.told = Some(v("1.2.0"));
        remote.take("update.progress", &half);
        assert_eq!(remote.activity, Activity::Downloading(0.5));
        remote.take(
            "update.progress",
            &json!({"version": "1.2.0", "progress": 1}),
        );
        assert_eq!(remote.activity, Activity::Installing);
        let result = json!({"version": "1.2.0", "result": "rolled_back"});
        let failed = remote.take("update.result", &result).unwrap();
        assert_eq!((failed.version, failed.asked), (v("1.2.0"), true));
        assert_eq!(failed.why, "It went back to the version before.");
        assert_eq!((remote.activity, &remote.told), (Activity::None, &None));
        // A result nobody asked for is marked as such
        assert!(!remote.take("update.result", &result).unwrap().asked);
        let installed = json!({"version": "1.2.0", "result": "installed"});
        assert!(remote.take("update.result", &installed).is_none());
        // Nothing there, and why; what a source says is shown without control characters
        let refused = json!({"version": "", "message": "no\u{7} key"});
        remote.take("update.available", &refused);
        assert_eq!(
            (&remote.available, remote.message.as_str()),
            (&None, "no  key")
        );
        assert_eq!((remote.install_type, remote.installs), (None, false));
    }

    #[test]
    fn a_failure_told_again_ends_no_approval_that_came_after_it() {
        let failed = |at| Failed {
            version: v("1.2.0"),
            why: "it broke".into(),
            at,
            asked: false,
        };
        let mut kept = Kept::default();
        assert!(!expects(&kept, "s", &failed(Some(5)), true), "not approved");
        // Approved, and it failed where nobody could hear of it
        kept.approved.insert("s".into(), "1.2.0".into());
        assert!(expects(&kept, "s", &failed(Some(5)), true));
        // Approved again, knowing that one
        kept.retried.insert("s".into(), 5);
        assert!(!expects(&kept, "s", &failed(Some(5)), true));
        assert!(expects(&kept, "s", &failed(Some(6)), true), "a new one");
        assert!(expects(&kept, "s", &failed(None), true));
        // Of the automatic mode's updates the first counts, once
        let mut kept = Kept::default();
        kept.policy.mode = Mode::Automatic;
        assert!(expects(&kept, "s", &failed(Some(5)), true));
        assert!(!expects(&kept, "s", &failed(Some(5)), false));
    }
}
