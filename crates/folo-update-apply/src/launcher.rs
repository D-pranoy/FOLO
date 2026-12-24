//! The launcher of an archive install (ADR-0053 D6,
//! docs/specs/archive-install.md#the-launcher): starts the current version,
//! watches its trial and goes back to the version before.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use folo_update::ReleaseVersion;
use tokio::process::{Child, Command};
use tokio::time::Instant;

use crate::folders::{is_program, lock, version_folder};
use crate::state::{LAUNCHER_FILE, State};
use crate::{ApplyError, HEALTH_LIMIT};

/// The exit status of a node that wants to be started again after an update.
/// (`sysexits.h` calls 75 a temporary failure.)
pub const EXIT_RESTART: u8 = 75;
/// Set for a program that the launcher watches.
pub const LAUNCHER_ENV: &str = "FOLO_LAUNCHER";
const LOCK_FILE: &str = "launcher.lock";
/// For the node to stop by itself after it gave up.
const GRACE: Duration = Duration::from_secs(10);
/// How often the state is read during a trial.
const LOOK: Duration = Duration::from_secs(1);
/// `folo`'s commands that don't run the node. One this list doesn't know is
/// started like the node, which matters only while an update is on trial.
const COMMANDS: &[&str] = &[
    "status",
    "reload",
    "config",
    "token",
    "pair",
    "join",
    "help",
    "-h",
    "--help",
    "-V",
    "--version",
];

/// Whether a trial began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begun {
    Yes,
    /// Nothing is on trial.
    No,
    /// It couldn't be noted, so the version before runs.
    Impossible,
}

/// How a started program ended.
struct Ended {
    /// `None` when a signal ended it or it couldn't be started.
    code: Option<i32>,
    /// Someone asked for the stop.
    on_purpose: bool,
}

pub struct Launcher {
    root: PathBuf,
    health: Duration,
}

impl Launcher {
    /// The launcher whose `launcher.json` is in `root`.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            health: HEALTH_LIMIT + GRACE,
        }
    }

    /// Another limit for the trial, for tests.
    #[must_use]
    pub fn with_limit(mut self, health: Duration) -> Self {
        self.health = health;
        self
    }

    /// Starts the current version with `args` and waits for it, again after
    /// an update or a rollback. Returns its exit status.
    ///
    /// # Errors
    ///
    /// When there is no version it can start.
    pub async fn run(&self, args: &[OsString]) -> Result<i32, ApplyError> {
        // A second launcher must not end the trial that the first one watches
        let lock = match lock(&self.root.join(LOCK_FILE)) {
            Ok(lock) => lock,
            // A folder this user can't write to: another user's install
            Err(why) => {
                log::debug!("launcher: no lock: {why}");
                None
            }
        };
        if lock.is_none() || !runs_the_node(args) {
            let state = self.state()?;
            let child = self.start(&state, &state.current, args, false)?;
            return Ok(watch(child, None).await?.code.unwrap_or(1));
        }
        let mut state = self.state()?;
        loop {
            if state.trial.as_ref().is_some_and(|trial| trial.started) {
                log::warn!("launcher: {} never reported healthy", state.current);
                self.end_trial(&mut state);
            }
            let trial = self.begin_trial(&mut state);
            let on_trial = trial == Begun::Yes;
            let version = state.current.clone();
            let ended = match self.start(&state, &version, args, true) {
                Ok(child) => {
                    let limit = on_trial.then(|| (self, &version, Instant::now() + self.health));
                    watch(child, limit).await?
                }
                Err(why) if on_trial => {
                    log::error!("launcher: {version} can't be started: {why}");
                    Ended {
                        code: None,
                        on_purpose: false,
                    }
                }
                Err(why) => return Err(why),
            };
            let code = ended.code.unwrap_or(1);
            // What the node made of it
            let after = self.state().unwrap_or_else(|why| {
                log::error!("launcher: {why}");
                state.clone()
            });
            if on_trial && after.trial.is_some() && after.current == version {
                log::warn!("launcher: {version} ended without a healthy report");
                state = after;
                self.end_trial(&mut state);
                if ended.on_purpose || code == 0 {
                    return Ok(code);
                }
                continue;
            }
            if on_trial && after.current != version {
                log::warn!("launcher: {} is current now", after.current);
                state = after;
                if ended.on_purpose || code == 0 {
                    return Ok(code);
                }
                continue;
            }
            // Only for a switch to another version that nobody has tried, so
            // this can't go round for ever
            let switched = after.current != version
                && after.trial.as_ref().is_some_and(|trial| !trial.started);
            let again = code == i32::from(EXIT_RESTART) && !ended.on_purpose;
            if again && switched && trial != Begun::Impossible {
                state = after;
                continue;
            }
            return Ok(code);
        }
    }

    fn state(&self) -> Result<State, ApplyError> {
        let path = self.root.join(LAUNCHER_FILE);
        State::load(&path)?
            .ok_or_else(|| ApplyError::BadState(format!("{} is missing", path.display())))
    }

    fn program(&self, state: &State, version: &ReleaseVersion) -> Result<PathBuf, ApplyError> {
        let program = state
            .program
            .as_ref()
            .ok_or_else(|| ApplyError::BadState(format!("{LAUNCHER_FILE} names no program")))?;
        Ok(version_folder(&self.root, version).join(program))
    }

    /// Notes that the trial of `state.current` begins, if it is on trial.
    /// If that can't be noted, a crash could repeat for ever: then the version
    /// before runs instead.
    fn begin_trial(&self, state: &mut State) -> Begun {
        let Some(trial) = &mut state.trial else {
            return Begun::No;
        };
        trial.started = true;
        if let Err(why) = self.save(state) {
            log::error!(
                "launcher: the trial of {} can't begin: {why}",
                state.current
            );
            self.go_back(state);
            return Begun::Impossible;
        }
        Begun::Yes
    }

    /// The trial is over without a healthy report: the version before is
    /// current again.
    ///
    /// It is so in `state` even when it can't be written down, on a full disk
    /// for example. Then the old version runs now, and the next start comes
    /// back here. A computer without any FOLO is worse than an old notice.
    fn end_trial(&self, state: &mut State) {
        self.go_back(state);
        if let Err(why) = self.save(state) {
            log::error!("launcher: the rollback can't be noted: {why}");
        }
    }

    /// Makes the version before current again, if it is still there.
    fn go_back(&self, state: &mut State) {
        let Some(trial) = &state.trial else { return };
        let previous = trial.previous.clone();
        if self
            .program(state, &previous)
            .is_ok_and(|program| is_program(&program))
        {
            log::warn!("launcher: going back from {} to {previous}", state.current);
            state.roll_back();
        } else {
            log::error!("launcher: there is nothing to go back to");
            state.fail();
        }
    }

    fn save(&self, state: &State) -> Result<(), ApplyError> {
        state.save(&self.root.join(LAUNCHER_FILE))
    }

    fn start(
        &self,
        state: &State,
        version: &ReleaseVersion,
        args: &[OsString],
        watched: bool,
    ) -> Result<Child, ApplyError> {
        let mut command = Command::new(self.program(state, version)?);
        command.args(args);
        if watched {
            command.env(LAUNCHER_ENV, "1");
        } else {
            command.env_remove(LAUNCHER_ENV);
        }
        Ok(command.spawn()?)
    }
}

/// Waits for the program to end. During a trial (`limit`), one that hasn't
/// reported healthy in time is stopped.
async fn watch(
    mut child: Child,
    mut limit: Option<(&Launcher, &ReleaseVersion, Instant)>,
) -> Result<Ended, ApplyError> {
    let mut stop = Stop::new()?;
    let id = child.id();
    let mut on_purpose = false;
    loop {
        tokio::select! {
            status = child.wait() => {
                return Ok(Ended { code: status?.code(), on_purpose });
            }
            () = stop.asked(id) => on_purpose = true,
            () = tokio::time::sleep(LOOK.min(until(limit.as_ref()))), if limit.is_some() => {
                let Some((launcher, version, end)) = &limit else { continue };
                // Unreadable for a moment is not a healthy report, and neither is
                // a trial that is gone because someone else went back
                if launcher
                    .state()
                    .is_ok_and(|state| state.trial.is_none() && state.current == *version)
                {
                    limit = None;
                } else if Instant::now() >= *end {
                    log::warn!("launcher: no healthy report in time");
                    child.kill().await?;
                    limit = None;
                }
            }
        }
    }
}

fn until(limit: Option<&(&Launcher, &ReleaseVersion, Instant)>) -> Duration {
    limit.map_or(LOOK, |(_, _, end)| {
        end.saturating_duration_since(Instant::now())
    })
}

/// Requests to stop. The launcher outlives them and waits for the program:
/// a Ctrl+C reaches the program by itself, and a termination signal is
/// passed on.
struct Stop {
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
}

impl Stop {
    // `Result` only for the signal handler of Unix
    #[cfg_attr(windows, allow(clippy::unnecessary_wraps))]
    fn new() -> std::io::Result<Self> {
        Ok(Self {
            #[cfg(unix)]
            terminate: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?,
        })
    }

    #[cfg(unix)]
    async fn asked(&mut self, id: Option<u32>) {
        tokio::select! {
            Ok(()) = tokio::signal::ctrl_c() => {}
            _ = self.terminate.recv() => {
                let pid = id.and_then(|id| i32::try_from(id).ok());
                if let Some(pid) = pid.and_then(rustix::process::Pid::from_raw) {
                    let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
                }
            }
        }
    }

    #[cfg(not(unix))]
    async fn asked(&mut self, _id: Option<u32>) {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Whether these arguments run the node, rather than ask or change something.
fn runs_the_node(args: &[OsString]) -> bool {
    let mut args = args.iter().map(OsString::as_os_str);
    while let Some(arg) = args.next() {
        if arg == OsStr::new("--home") {
            args.next(); // its folder, whatever that is called
        } else if COMMANDS.iter().any(|command| arg == OsStr::new(command)) {
            return false;
        }
    }
    true
}

/// The launcher of `executable`: the one beside `launcher.json`.
impl TryFrom<&Path> for Launcher {
    type Error = ApplyError;

    fn try_from(executable: &Path) -> Result<Self, ApplyError> {
        executable
            .parent()
            .map(|root| Self::new(root.to_owned()))
            .ok_or_else(|| ApplyError::BadInstall("the launcher has no folder".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_the_node_is_a_trial() {
        let runs = |line: &str| {
            let args: Vec<OsString> = line.split_whitespace().map(OsString::from).collect();
            runs_the_node(&args)
        };
        for line in [
            "",
            "run",
            "--service",
            "run --port 8778",
            "--home status run",
        ] {
            assert!(runs(line), "{line}");
        }
        for line in [
            "status",
            "--home x status --json",
            "--version",
            "pair reset",
        ] {
            assert!(!runs(line), "{line}");
        }
    }
}
