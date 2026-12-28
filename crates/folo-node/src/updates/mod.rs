//! The update service (RB-17 steps 1 and 3, ADR-0020, ADR-0047, ADR-0052,
//! docs/architecture/updates.md). `folo-update` decides which release a node
//! may go to and whether a file is that release; this asks for them, and has an
//! approved one installed ([`apply`]).
//!
//! A build without an update public key trusts no release, so it asks for
//! none (ADR-0052 D2). Tests ask a fake server on loopback only.

pub mod adapter;
pub mod api;
pub mod apply;
mod feed;
mod install;
mod kept;
pub mod link;
mod order;
mod policy;
mod table;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use folo_store::Doc;
use folo_supervisor::link::REMOTE_VERSIONS;
use folo_update::{
    Channel, InstallType, ReleaseVersion, TrustedKeys, Update, UpdateError, first_check, next_check,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;
use tokio::time::{Instant, MissedTickBehavior, interval};

use crate::access::unix_now;
use crate::api::{SOURCES, list};
use crate::node::Node;
use apply::{Applier, Next};
use feed::{Failed, Feed, Look, Seen};
use install::{Job, Trial};
use kept::{Kept, KeptFile};
use link::Remote;
use order::{Order, link_version, reach_from, speaks, within};
use table::{Activity, Row, tidy};

/// How often the service looks at what has changed without being woken.
const TICK: Duration = Duration::from_secs(1);
/// How often [`Updates::undisturbed`] looks.
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// A node checks at most this often (ADR-0052 D3).
const CHECK_AT_MOST_EVERY: Duration = Duration::from_secs(60);
/// `NodeUpdate`'s longest message (specs/schema/api.json).
const MAX_MESSAGE: usize = 1000;

/// What this node is, as far as updates go.
struct Own {
    /// `None` for a build that is no release.
    version: Option<ReleaseVersion>,
    install_type: Result<Option<InstallType>, UpdateError>,
    keys: Result<TrustedKeys, UpdateError>,
}

/// What a check goes by, besides the node itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Basis {
    channel: Channel,
    /// The newest source link the update may speak.
    reach: Option<(u32, u32)>,
}

impl From<Channel> for Basis {
    /// As a controller without sources.
    fn from(channel: Channel) -> Self {
        Self {
            channel,
            reach: None,
        }
    }
}

/// What the service knows, in memory.
#[derive(Default)]
struct State {
    /// The verified update this node may go to.
    found: Option<Update>,
    /// The newest release, when it is beyond this node's reach.
    beyond: Option<ReleaseVersion>,
    /// Why the last check failed.
    message: String,
    /// What is wrong with the version that runs, since its trial.
    unwell: Option<String>,
    /// That version, when an admin may say that it works all the same.
    doubted: Option<ReleaseVersion>,
    /// How a person installs what was found, when this node can't.
    by_hand: Option<String>,
    /// When the last check ended, in Unix seconds.
    checked: u64,
    /// Somebody wants a check.
    wanted: bool,
    /// A check is under way.
    checking: bool,
    check: Option<AbortHandle>,
    /// When the last check began, and what it went by.
    last: Option<(Instant, Basis)>,
    /// What this node is doing with its update.
    activity: Activity,
    job: Option<Job>,
    trial: Option<Trial>,
    /// On a source: the version its owner approved.
    ordered: Option<ReleaseVersion>,
    /// On a source: how its last update ended, until its owner has been told.
    result: Option<Value>,
    /// On a controller: its sources, by their id.
    remotes: HashMap<String, Remote>,
    /// The table's rows as clients were last told, each with the number of its last change.
    told: HashMap<String, (u64, Value)>,
    /// The number of the last change.
    changes: u64,
}

pub struct Updates {
    own: Own,
    feed: Feed,
    kept: KeptFile,
    state: Mutex<State>,
    /// Wakes [`run`].
    wake: Notify,
    /// Why this run takes no updates, the demo's for one.
    held: Mutex<Option<&'static str>>,
    /// Installs updates; `None` while this build can't.
    applier: Option<Arc<dyn Applier>>,
    /// How the node goes on after it has stopped for an update.
    leave: watch::Sender<Option<Next>>,
    /// This start is no trial of a new version, or not any more.
    settled: AtomicBool,
}

impl Updates {
    /// The service of the node in the folder `exe_dir`, which keeps its data in `data`.
    #[must_use]
    pub fn new(data: &Path, exe_dir: &Path) -> Self {
        let own = Own {
            version: ReleaseVersion::parse(env!("CARGO_PKG_VERSION")).ok(),
            install_type: InstallType::beside(exe_dir),
            keys: TrustedKeys::built_in(),
        };
        Self::with(data, own, Feed::github())
    }

    fn with(data: &Path, own: Own, feed: Feed) -> Self {
        Self {
            own,
            feed,
            kept: KeptFile::open(data),
            state: Mutex::default(),
            wake: Notify::new(),
            held: Mutex::default(),
            applier: None,
            leave: watch::Sender::new(None),
            settled: AtomicBool::new(true),
        }
    }

    /// Lets this node install updates (RB-17 step 4).
    #[must_use]
    pub fn applying(mut self, applier: Arc<dyn Applier>) -> Self {
        let trial = matches!(applier.started(), apply::Started::Trial { .. });
        self.settled = AtomicBool::new(!trial);
        self.applier = Some(applier);
        self
    }

    /// Whether a new version is on trial, or being installed: the node mustn't
    /// change its role then.
    #[must_use]
    pub fn unsettled(&self) -> bool {
        !self.settled.load(Ordering::Acquire) || self.state().activity == Activity::Installing
    }

    /// Completes once nothing of that is under way. A trial ends within two
    /// minutes, and an installer stops the node or counts as failed.
    pub async fn undisturbed(&self) {
        while self.unsettled() {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// The owner has no say any more: what it approved doesn't go on.
    pub fn owner_gone(&self) {
        self.state().ordered = None;
        self.wake.notify_one();
    }

    /// Ends the check and the download that go on, when the node stops: they
    /// hold it, and could keep it from starting over.
    pub fn stop(&self) {
        let mut state = self.state();
        if let Some(check) = state.check.take() {
            check.abort();
        }
        if let Some(job) = &state.job {
            job.stop();
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes no updates in this run, and says why.
    pub fn hold(&self, why: &'static str) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
    }

    /// What a person should know of the last update, when this start follows a
    /// failed one.
    #[must_use]
    pub fn last_failure(&self) -> Option<String> {
        let applier = self.applier.as_ref().filter(|_| !self.is_held())?;
        match applier.started() {
            apply::Started::Failed { message, .. } | apply::Started::Unclear { message } => {
                Some(message)
            }
            _ => None,
        }
    }

    fn is_held(&self) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Why this node takes no updates at all, for a person (ADR-0052 D2).
    #[must_use]
    pub fn why_not(&self) -> Option<String> {
        if let Some(why) = *self.held.lock().unwrap_or_else(PoisonError::into_inner) {
            return Some(why.to_owned());
        }
        match &self.own.keys {
            Ok(_) => {}
            Err(UpdateError::NoKeys) => {
                return Some(
                    "This build of FOLO has no update public key, so it refuses every update."
                        .into(),
                );
            }
            Err(why) => return Some(format!("This node refuses every update: {why}.")),
        }
        if self.own.version.is_none() {
            return Some("This build of FOLO is no release, so it isn't updated.".into());
        }
        match &self.own.install_type {
            Ok(Some(_)) => None,
            Ok(None) => Some("No package installed this node, so it isn't updated.".to_owned()),
            Err(why) => Some(format!(
                "This node isn't updated, since its install-type marker can't be used: {why}."
            )),
        }
    }

    /// Checks soon: now, unless the last check was less than a minute ago.
    pub fn check_now(&self) {
        self.state().wanted = true;
        self.wake.notify_one();
    }

    /// Checks this node soon, and every linked source.
    pub fn check_all(&self) {
        for remote in self.state().remotes.values_mut() {
            remote.check = true;
        }
        self.check_now();
    }

    /// This node, as far as updates go.
    fn own_row(&self, node: &Node) -> Row {
        let state = self.state();
        let install_type = self.own.install_type.as_ref().ok().copied().flatten();
        Row {
            node: node.id.clone(),
            role: if node.role == "source" {
                "source"
            } else {
                "controller"
            },
            remote: false,
            linked: true,
            current: self
                .own
                .version
                .as_ref()
                .map_or_else(|| env!("CARGO_PKG_VERSION").to_owned(), ToString::to_string),
            available: state.found.as_ref().map(|found| found.version.clone()),
            cuts_off: self.cuts_off(node, &state),
            ordered: state.ordered.is_some()
                && state.ordered == state.found.as_ref().map(|found| found.version.clone()),
            install_type,
            installs: self.installs(&state),
            activity: state.activity,
            message: self.message(node, &state),
            checked: state.checked,
        }
    }

    /// Every node: this one, then the paired sources in the order of `sources.json`.
    fn rows(&self, node: &Node) -> Vec<Row> {
        let mut rows = vec![self.own_row(node)];
        if node.role != "controller" {
            return rows;
        }
        let sources = node.store.get(Doc::Sources);
        for source in list(&sources, SOURCES) {
            let id = source["id"].as_str().unwrap_or_default();
            // The node's own engine has no key: it is part of this node
            if source["public_key"].as_str().is_none_or(str::is_empty) {
                continue;
            }
            let linked = node.sources.linked(id);
            let remote = self.state().remotes.get(id).cloned().unwrap_or_default();
            let gone = !linked && remote.activity != Activity::Installing;
            rows.push(Row {
                node: id.to_owned(),
                role: "source",
                remote: true,
                linked,
                current: remote.current,
                available: remote.available,
                cuts_off: false,
                ordered: false,
                install_type: remote.install_type,
                installs: remote.installs,
                activity: if gone {
                    Activity::None
                } else {
                    remote.activity
                },
                message: remote.message,
                checked: remote.checked,
            });
        }
        rows
    }

    fn row(&self, node: &Node, id: &str) -> Option<Row> {
        self.rows(node).into_iter().find(|row| row.node == id)
    }

    /// `GET /updates`: the API's `UpdateStatus`.
    #[must_use]
    pub fn table(&self, node: &Node, admin: bool) -> Value {
        let kept = self.kept.now();
        let order = self.order(node, &kept);
        let rows = self.rows(node);
        let rows = rows
            .iter()
            .map(|row| row.json(&kept, order.waits_for(row, &kept)));
        let mut rows: Vec<Value> = rows.collect();
        if !admin {
            // Messages may name folders, and with them the computer's user
            for row in rows.iter_mut().filter(|row| row["message"] != "") {
                row["message"] = json!("A client with admin access is told more.");
            }
        }
        json!({"nodes": rows})
    }

    /// The source links the sources said they speak, as `updates.json` has them.
    fn link_versions(&self) -> BTreeMap<String, String> {
        let state = self.state();
        let said = state.remotes.iter().filter_map(|(id, remote)| {
            let (major, minor) = remote.speaks?;
            Some((id.clone(), format!("{major}.{minor}")))
        });
        said.collect()
    }

    /// Forgets the sources that aren't paired any more.
    fn forget_gone(&self, rows: &[Row]) {
        let paired = |id: &str| rows.iter().any(|row| row.node == *id);
        self.state().remotes.retain(|id, _| paired(id));
    }

    /// Numbers what has changed in the table since the last time, for the live channel.
    fn tell_changes(&self, node: &Node, rows: &[Row], kept: &Kept) {
        let order = self.order(node, kept);
        let mut state = self.state();
        let State { told, changes, .. } = &mut *state;
        told.retain(|node, _| rows.iter().any(|row| row.node == *node));
        for row in rows {
            let shown = row.json(kept, order.waits_for(row, kept));
            if told
                .get(&row.node)
                .is_none_or(|(_, before)| *before != shown)
            {
                *changes += 1;
                told.insert(row.node.clone(), (*changes, shown));
            }
        }
    }

    /// A source has no policy or approvals of its own: its owner decides. What
    /// it kept from a time as a controller goes (ADR-0052 D11).
    async fn forget_policy(node: &Arc<Node>) {
        if node.role != "source" {
            return;
        }
        let work = Arc::clone(node);
        let forget = move || {
            work.updates.kept.change_anyway(|kept| {
                kept.policy = policy::Policy::default();
                kept.approved.clear();
                kept.skipped.clear();
            });
        };
        let _ = tokio::task::spawn_blocking(forget).await;
    }

    /// Whether this node runs `version` although it counts as failed.
    fn doubts(&self, version: Option<&str>) -> bool {
        let state = self.state();
        let doubted = state.doubted.as_ref().map(ToString::to_string);
        doubted.is_some() && doubted.as_deref() == version
    }

    /// An admin says that the version that runs works all the same.
    fn trust_again(&self) {
        let mut state = self.state();
        state.doubted = None;
        state.unwell = None;
        drop(state);
        self.wake.notify_one();
    }

    /// What approved updates wait for now.
    fn order(&self, node: &Node, kept: &Kept) -> Order {
        let (found, settled) = {
            let state = self.state();
            let well = state.trial.is_none() && state.unwell.is_none();
            (state.found.clone(), well && self.leave.borrow().is_none())
        };
        let window = &kept.policy.window;
        Order {
            settled,
            // A source's owner has looked at the window already
            window_open: node.role == "source"
                || window.open(Timestamp::now(), &TimeZone::system()),
            running: self.own.version.clone(),
            found: found.map(|found| (found.version, found.source_link)),
            speaks: speaks(),
        }
    }

    /// The number of the last change, for a client that has just read the table.
    #[must_use]
    pub fn last_change(&self) -> u64 {
        self.state().changes
    }

    /// The live channel's events (docs/specs/client-api.md#updates) of the
    /// rows changed after the change `seen`, and the number of the last one.
    #[must_use]
    pub fn events_since(&self, seen: u64) -> (u64, Vec<Value>) {
        let state = self.state();
        if state.changes == seen {
            return (seen, Vec::new());
        }
        let mut changed: Vec<_> = state.told.values().filter(|(at, _)| *at > seen).collect();
        changed.sort_by_key(|(at, _)| *at);
        let events = changed.into_iter().map(|(_, row)| event(row)).collect();
        (state.changes, events)
    }

    /// The newest source link this node's update may speak without cutting a
    /// node off (ADR-0052 D21): a source goes one step at a time, so that its
    /// controller can lead; a controller goes as far as all its sources can
    /// follow, and anywhere without sources.
    fn reach(&self, node: &Node, state: &State) -> Option<(u32, u32)> {
        let own = speaks()?;
        if node.role != "controller" {
            return Some(reach_from(own));
        }
        let speaks = self.sources_speak(node, state, own);
        speaks
            .into_iter()
            .map(|(_, speaks)| speaks)
            .min()
            // What this node speaks already cuts off nobody new
            .map(|speaks| reach_from(speaks).max(own))
    }

    /// The name of each paired source, and the newest source link it speaks.
    fn sources_speak(
        &self,
        node: &Node,
        state: &State,
        own: (u32, u32),
    ) -> Vec<(String, (u32, u32))> {
        let sources = node.store.get(Doc::Sources);
        let paired = list(&sources, SOURCES).iter().filter(|source| {
            let key = source["public_key"].as_str();
            key.is_some_and(|key| !key.is_empty())
        });
        let kept = self.kept.now();
        // Of one that has never said so, the worst is taken: the oldest version
        // it could have linked with
        let oldest = REMOTE_VERSIONS.last().and_then(|v| link_version(v));
        let speaks = paired.map(|source| {
            let id = source["id"].as_str().unwrap_or_default();
            let known = state.remotes.get(id).and_then(|remote| remote.speaks);
            let before = || link_version(kept.speaks.get(id)?);
            let name = source["name"].as_str().filter(|name| !name.is_empty());
            let speaks = known.or_else(before).or(oldest).unwrap_or(own);
            (name.unwrap_or(id).to_owned(), speaks)
        });
        speaks.collect()
    }

    /// The sources that keep this controller from going as far as it could.
    fn held_back_by(&self, node: &Node, state: &State) -> Vec<String> {
        let Some(own) = speaks().filter(|_| node.role == "controller") else {
            return Vec::new();
        };
        let speaks = self.sources_speak(node, state, own);
        let behind = speaks.into_iter().filter(|(_, speaks)| *speaks < own);
        behind.map(|(name, _)| name).collect()
    }

    /// What this node's checks go by now. When that has changed since the last
    /// one, it looks again; what the channel doesn't offer any more goes.
    fn basis(&self, node: &Node, kept: &Kept) -> Basis {
        let channel = if node.role == "controller" {
            kept.policy.channel
        } else {
            kept.channel
        };
        let mut state = self.state();
        let basis = Basis {
            channel,
            reach: self.reach(node, &state),
        };
        if state.last.is_some_and(|(_, on)| on != basis) && state.activity != Activity::Installing {
            state.wanted = true;
            if let (Some(found), Some(current)) = (&state.found, &self.own.version)
                && !channel.offers(&found.version, current)
            {
                state.found = None;
            }
        }
        basis
    }

    /// Begins a check when one is wanted and due: at most one a minute,
    /// whatever has changed. A check on a new basis then waits its turn.
    fn begin_check(&self, basis: impl Into<Basis>) -> bool {
        let basis = basis.into();
        let mut state = self.state();
        // What it installs stays what was found
        let busy = state.checking || state.activity == Activity::Installing;
        if !state.wanted || busy {
            return false;
        }
        if self.why_not().is_some() {
            state.wanted = false;
            return false;
        }
        if let Some((at, on)) = state.last
            && at.elapsed() < CHECK_AT_MOST_EVERY
        {
            state.wanted = on != basis;
            return false;
        }
        state.wanted = false;
        state.last = Some((Instant::now(), basis));
        state.checking = true;
        true
    }

    /// How a person installs `version`, when this node can't (ADR-0052 D20).
    async fn by_hand(&self, version: &ReleaseVersion) -> Option<String> {
        let (applier, version) = (self.applier.clone()?, version.clone());
        match tokio::task::spawn_blocking(move || applier.by_hand(&version)).await {
            Ok(Ok(how)) => how.map(|how| limited(&how)),
            Ok(Err(why)) => {
                log::warn!("this node can't install the update: {why}");
                Some(limited(&format!(
                    "This node can't install the update: {why}."
                )))
            }
            Err(_) => Some("This node can't install the update.".into()),
        }
    }

    /// Whether this node can install what it found.
    fn installs(&self, state: &State) -> bool {
        let install_type = self.own.install_type.as_ref().ok().copied().flatten();
        self.applier.is_some()
            && state.by_hand.is_none()
            && install_type.is_some_and(InstallType::updates_itself)
    }

    /// Whether what was found would cut off sources, some of which came later.
    fn cuts_off(&self, node: &Node, state: &State) -> bool {
        let found = state.found.as_ref();
        found.is_some_and(|found| !within(found.source_link, self.reach(node, state)))
    }

    /// What a person should know of this node's updates.
    fn message(&self, node: &Node, state: &State) -> String {
        let cuts_off = node.role == "controller" && self.cuts_off(node, state);
        if let Some(why) = self.why_not() {
            return why;
        }
        if let Some(why) = &state.unwell {
            return match &state.doubted {
                Some(version) => limited(&format!(
                    "{why}\nUntil this is settled no source is updated. If FOLO {version} works all the same, approve it again through the client API."
                )),
                None => why.clone(),
            };
        }
        if !state.message.is_empty() {
            return state.message.clone();
        }
        let mut parts = Vec::new();
        if let (Some(how), true) = (&state.by_hand, state.found.is_some()) {
            parts.push(how.clone());
        }
        if cuts_off {
            parts.push(
                "This version couldn't talk to the paired sources any more, so it can't be installed yet."
                    .into(),
            );
        }
        match (&state.beyond, &state.found) {
            (Some(beyond), Some(found)) => parts.push(format!(
                "FOLO {beyond} is out too, but nodes that work together can't skip that far. First comes {}, on the controller and then on its sources.",
                found.version
            )),
            (Some(beyond), None) => parts.push(format!(
                "FOLO {beyond} is out, but it couldn't talk to the other paired nodes, and there is no version in between. Update the paired sources first. Or unpair them, update every node by hand, and pair them again."
            )),
            (None, _) => {}
        }
        let behind = self.held_back_by(node, state);
        if !behind.is_empty() && (cuts_off || state.beyond.is_some()) {
            parts.push(format!(
                "These sources are behind and have to be updated first: {}.",
                behind.join(", ")
            ));
        }
        limited(&parts.join("\n"))
    }

    /// Looks for a newer release, and keeps what comes of it.
    async fn check(&self, basis: impl Into<Basis>) {
        let Basis { channel, reach } = basis.into();
        let outcome = match (&self.own.keys, &self.own.version, &self.own.install_type) {
            (Ok(keys), Some(current), Ok(Some(install_type))) => {
                let look = Look {
                    keys,
                    current,
                    channel,
                    install_type: *install_type,
                    reach,
                };
                self.feed.look(&look).await
            }
            // `begin_check` lets none of these through
            _ => Ok(Seen::default()),
        };
        let by_hand = match &outcome {
            Ok(Seen {
                update: Some(update),
                ..
            }) => self.by_hand(&update.version).await,
            _ => None,
        };
        let mut state = self.state();
        state.checking = false;
        state.checked = unix_now();
        state.message = match outcome {
            Ok(Seen { update, beyond }) => {
                match (&update, &beyond) {
                    (Some(update), _) => log::info!("FOLO {} is available", update.version),
                    (None, Some(beyond)) => log::warn!("FOLO {beyond} is out of reach"),
                    (None, None) => log::info!("FOLO is up to date"),
                }
                state.found = update;
                state.beyond = beyond;
                state.by_hand = by_hand;
                String::new()
            }
            Err(Failed::Unreachable(why)) => {
                log::warn!("looking for updates failed: {why}");
                limited(&format!("The last check failed: {why}."))
            }
            Err(Failed::Refused(why)) => {
                log::error!("an update was refused: {why}");
                state.found = None;
                state.beyond = None;
                limited(&format!("An update was refused: {why}."))
            }
        };
        drop(state);
        self.wake.notify_one();
    }
}

/// A changed row, as the live channel's `Event`. Every client gets it, so it
/// leaves the message out: `GET /updates` has it for admins.
fn event(row: &Value) -> Value {
    let mut event = json!({"kind": "update", "id": row["node"], "state": row["state"]});
    if row["state"] == "downloading" {
        event["progress"] = row["progress"].clone();
    }
    event
}

/// A message within the contract's length.
fn limited(message: &str) -> String {
    message.chars().take(MAX_MESSAGE).collect()
}

fn random() -> u64 {
    let mut bytes = [0; 8];
    // Without randomness every node waits the shortest time, which is no harm
    let _ = getrandom::fill(&mut bytes);
    u64::from_le_bytes(bytes)
}

/// Checks when it is time or when asked, until `halted` (ADR-0047 D8).
pub async fn run(node: Arc<Node>, mut halted: watch::Receiver<bool>) {
    let updates = &node.updates;
    if let Some(why) = updates.why_not() {
        log::info!("{why}");
    }
    Updates::forget_policy(&node).await;
    Updates::after_start(&node).await;
    let mut due = Instant::now() + first_check(random());
    let mut tick = interval(TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = halted.wait_for(|halt| *halt) => return,
            _ = tick.tick() => {}
            () = updates.wake.notified() => {}
        }
        if Instant::now() >= due {
            due = Instant::now() + next_check(random());
            updates.state().wanted = true;
        }
        step(&node).await;
    }
}

/// Starts what is due, and numbers what has changed.
async fn step(node: &Arc<Node>) {
    let updates = &node.updates;
    for (id, failed) in updates.hear(node) {
        Updates::failed(node, &id, &failed.version, &failed.why, failed.at).await;
    }
    let rows = updates.rows(node);
    updates.forget_gone(&rows);
    let said = updates.link_versions();
    let mut kept = updates.kept.now();
    let before = kept.clone();
    kept.speaks.extend(said.clone());
    tidy(&mut kept, &rows);
    if kept != before {
        let (work, rows) = (Arc::clone(node), rows.clone());
        let tidied = move || {
            work.updates.kept.change(|kept| {
                kept.speaks.extend(said);
                tidy(kept, &rows);
            })
        };
        if let Ok(Err(why)) = tokio::task::spawn_blocking(tidied).await {
            log::warn!("updates.json can't be written: {why}");
        }
    }
    let basis = updates.basis(node, &kept);
    if updates.begin_check(basis) {
        let work = Arc::clone(node);
        let task = tokio::spawn(async move { work.updates.check(basis).await });
        updates.state().check = Some(task.abort_handle());
    }
    if !Updates::on_trial(node).await {
        // One that goes back leaves for good
        if updates.leave.borrow().is_none() {
            updates.settled.store(true, Ordering::Release);
        }
        let (own, kept) = (updates.own_row(node), updates.kept.now());
        let approved = own.available.clone().filter(|_| own.approved(&kept));
        let may_install = updates.order(node, &kept).waits_for(&own, &kept).is_empty();
        Updates::own_update(node, approved, may_install).await;
    }
    let (rows, kept) = (updates.rows(node), updates.kept.now());
    Updates::tell(node, &rows, &kept, &updates.order(node, &kept));
    updates.tell_changes(node, &updates.rows(node), &updates.kept.now());
}
