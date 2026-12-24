//! The update service (RB-17 steps 1 and 3, ADR-0020, ADR-0047, ADR-0052,
//! docs/architecture/updates.md). `folo-update` decides which release a node
//! may go to and whether a file is that release; this asks for them.
//!
//! A build without an update public key trusts no release, so it asks for
//! none (ADR-0052 D2). Tests ask a fake server on loopback only.

mod feed;
mod kept;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use folo_update::{
    Channel, InstallType, ReleaseVersion, TrustedKeys, Update, UpdateError, first_check, next_check,
};
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, MissedTickBehavior, interval};

use crate::access::unix_now;
use crate::node::Node;
use feed::{Failed, Feed, Look};
use kept::KeptFile;

/// How often the service looks at what has changed without being woken.
const TICK: Duration = Duration::from_secs(1);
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

/// What the service knows, in memory.
#[derive(Default)]
struct State {
    /// The verified update this node may go to.
    found: Option<Update>,
    /// Why the last check failed.
    message: String,
    /// When the last check ended, in Unix seconds.
    checked: u64,
    /// Somebody wants a check.
    wanted: bool,
    /// A check is under way.
    checking: bool,
    /// When the last check began, and on which channel.
    last: Option<(Instant, Channel)>,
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
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes no updates in this run, and says why.
    pub fn hold(&self, why: &'static str) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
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

    /// Begins a check when one is wanted and due.
    fn begin_check(&self, channel: Channel) -> bool {
        let mut state = self.state();
        if !state.wanted || state.checking {
            return false;
        }
        state.wanted = false;
        let recent = state
            .last
            .is_some_and(|(at, on)| on == channel && at.elapsed() < CHECK_AT_MOST_EVERY);
        if recent || self.why_not().is_some() {
            return false;
        }
        state.last = Some((Instant::now(), channel));
        state.checking = true;
        true
    }

    /// Looks for a newer release, and keeps what comes of it.
    async fn check(&self, channel: Channel) {
        let outcome = match (&self.own.keys, &self.own.version, &self.own.install_type) {
            (Ok(keys), Some(current), Ok(Some(install_type))) => {
                let look = Look {
                    keys,
                    current,
                    channel,
                    install_type: *install_type,
                };
                self.feed.look(&look).await
            }
            // `begin_check` lets none of these through
            _ => Ok(None),
        };
        let mut state = self.state();
        state.checking = false;
        state.checked = unix_now();
        state.message = match outcome {
            Ok(found) => {
                match &found {
                    Some(update) => log::info!("FOLO {} is available", update.version),
                    None => log::info!("FOLO is up to date"),
                }
                state.found = found;
                String::new()
            }
            Err(Failed::Unreachable(why)) => {
                log::warn!("looking for updates failed: {why}");
                limited(&format!("The last check failed: {why}."))
            }
            Err(Failed::Refused(why)) => {
                log::error!("an update was refused: {why}");
                state.found = None;
                limited(&format!("An update was refused: {why}."))
            }
        };
        drop(state);
        self.wake.notify_one();
    }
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
        step(&node);
    }
}

/// Starts what is due.
fn step(node: &Arc<Node>) {
    let channel = node.updates.kept.now().channel;
    if node.updates.begin_check(channel) {
        let node = Arc::clone(node);
        tokio::spawn(async move { node.updates.check(channel).await });
    }
}
