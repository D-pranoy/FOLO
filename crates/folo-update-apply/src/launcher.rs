//! The launcher of an archive install (ADR-0053 D6,
//! docs/specs/archive-install.md#the-launcher): starts the current version,
//! watches its trial and goes back to the version before.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use folo_update::ReleaseVersion;
use tokio::process::{Child, Command};

use crate::documents::Documents;
use crate::folders::{is_program, lock, version_folder};
use crate::notify::may_not_write;
use crate::state::{LAUNCHER_FILE, State};
use crate::{ApplyError, HEALTH_LIMIT};

/// The exit status of a node that wants to be started again after an update.
/// (`sysexits.h` calls 75 a temporary failure.)
pub const EXIT_RESTART: u8 = 75;
/// Set for a program that the launcher watches.
pub const LAUNCHER_ENV: &str = "FOLO_LAUNCHER";
const LOCK_FILE: &str = "launcher.lock";
/// `folo run`'s own status when another node holds the home.
const EXIT_NODE_RUNS: i32 = 3;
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
        let mut stop = Stop::new()?;
        // A command such as `folo status` never counts as the node: it takes
        // no lock, and nothing of a trial
        if !runs_the_node(args) {
            return self.run_unwatched(args, &mut stop).await;
        }
        let _lock = match self.lock().await {
            Ok(Some(lock)) => Some(lock),
            // A second launcher must not end the trial that the first watches
            Ok(None) => {
                log::warn!("launcher: another launcher runs, so this node isn't watched");
                return self.run_unwatched(args, &mut stop).await;
            }
            // It never updates itself either, so there is no trial to watch
            Err(ApplyError::Io(why)) if may_not_write(&why) => {
                log::warn!(
                    "launcher: FOLO may not write to {}, so an admin updates it by hand",
                    self.root.display()
                );
                return self.run_unwatched(args, &mut stop).await;
            }
            // On a full disk, say. A bad version still has to be left behind
            Err(why) => {
                log::error!("launcher: no lock: {why}");
                None
            }
        };
        let mut state = self.state()?;
        loop {
            if has_running_node(&state).await {
                log::error!(
                    "launcher: an update isn't finished, and a node still runs. Stop it first"
                );
                return Ok(EXIT_NODE_RUNS);
            }
            if state.trial.as_ref().is_some_and(|trial| trial.started) {
                log::warn!("launcher: {} never reported healthy", state.current);
                self.end_trial(&mut state);
            }
            let trial = self.begin_trial(&mut state);
            let on_trial = trial == Begun::Yes;
            let version = state.current.clone();
            // Between two versions nobody else hears a request to stop
            if stop.was_asked().await {
                return Ok(1);
            }
            let ended = match self.start(&state, &version, args, true) {
                Ok(child) => {
                    let limit = on_trial.then_some((self, &version, self.health));
                    watch(child, limit, &mut stop).await?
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

    /// Takes the lock, and tries again for a moment: a launcher that is just
    /// ending may still hold it. `None` when another one keeps it.
    async fn lock(&self) -> Result<Option<File>, ApplyError> {
        let path = self.root.join(LOCK_FILE);
        for _ in 0..20 {
            if let Some(lock) = lock(&path)? {
                return Ok(Some(lock));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(None)
    }

    /// Starts the current version once, with no part in any trial.
    async fn run_unwatched(&self, args: &[OsString], stop: &mut Stop) -> Result<i32, ApplyError> {
        let state = self.state()?;
        let child = self.start(&state, &state.current, args, false)?;
        Ok(watch(child, None, stop).await?.code.unwrap_or(1))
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
        match trial.documents.as_ref().map(Documents::back_up) {
            None | Some(Ok(None)) => {}
            Some(Ok(Some(why))) => {
                log::warn!("launcher: the documents aren't copied before the update: {why}");
            }
            Some(Err(why)) => {
                log::error!("launcher: the documents can't be copied: {why}");
                self.end_trial(state);
                return Begun::Impossible;
            }
        }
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
        // Only the program goes back. The documents stay as they are
        // (documents.rs), and the copy is there for a person.
        let copy = state
            .trial
            .as_ref()
            .and_then(|trial| trial.documents.as_ref()?.copy());
        self.go_back(state);
        if let Some(copy) = copy {
            log::warn!(
                "launcher: the settings from before the update are kept in {}",
                copy.display()
            );
        }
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

/// Whether an update is open while a node runs with the same home, one whose
/// launcher was ended for example. Then nothing may be decided.
///
/// It asks for three seconds: a node that is just ending still holds its
/// lock, and on Windows a virus scanner looks like one for a moment.
async fn has_running_node(state: &State) -> bool {
    let documents = state.trial.as_ref().and_then(|t| t.documents.as_ref());
    let Some(documents) = documents else {
        return false;
    };
    for _ in 0..30 {
        if !documents.node_runs() {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    true
}

/// Waits for the program to end. During a trial (`limit`: the version, and
/// how long it has), one that hasn't reported healthy in time is stopped.
async fn watch(
    mut child: Child,
    mut limit: Option<(&Launcher, &ReleaseVersion, Duration)>,
    stop: &mut Stop,
) -> Result<Ended, ApplyError> {
    #[cfg(unix)]
    let id = child.id();
    let mut on_purpose = false;
    loop {
        tokio::select! {
            status = child.wait() => {
                return Ok(Ended { code: status?.code(), on_purpose });
            }
            asked = stop.asked() => {
                on_purpose = true;
                match asked {
                    Asked::Interrupt => {}
                    #[cfg(unix)]
                    Asked::Terminate => pass_on(id),
                }
            }
            () = tokio::time::sleep(LOOK), if limit.is_some() => {
                let Some((launcher, version, left)) = &mut limit else { continue };
                // The looks are counted, not the time: a computer that slept
                // in between would come back past the limit
                *left = left.saturating_sub(LOOK);
                // Unreadable for a moment is not a healthy report, and neither is
                // a trial that is gone because someone else went back
                if launcher
                    .state()
                    .is_ok_and(|state| state.trial.is_none() && state.current == **version)
                {
                    limit = None;
                } else if left.is_zero() {
                    log::warn!("launcher: no healthy report in time");
                    child.kill().await?;
                    limit = None;
                }
            }
        }
    }
}

/// What asked for the stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Ctrl+C, which reaches the program by itself.
    Interrupt,
    /// The termination signal, which is passed on.
    #[cfg(unix)]
    Terminate,
}

#[cfg(unix)]
fn pass_on(id: Option<u32>) {
    let pid = id.and_then(|id| i32::try_from(id).ok());
    if let Some(pid) = pid.and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
    }
}

/// Requests to stop, heard for as long as the launcher runs: it outlives them
/// and waits for the program.
#[cfg(unix)]
struct Stop {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
}

#[cfg(windows)]
struct Stop {
    interrupt: tokio::signal::windows::CtrlC,
}

impl Stop {
    #[cfg(unix)]
    fn new() -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    #[cfg(windows)]
    fn new() -> std::io::Result<Self> {
        Ok(Self {
            interrupt: tokio::signal::windows::ctrl_c()?,
        })
    }

    #[cfg(unix)]
    async fn asked(&mut self) -> Asked {
        tokio::select! {
            _ = self.interrupt.recv() => Asked::Interrupt,
            _ = self.terminate.recv() => Asked::Terminate,
        }
    }

    #[cfg(windows)]
    async fn asked(&mut self) -> Asked {
        self.interrupt.recv().await;
        Asked::Interrupt
    }

    /// Whether someone has asked and no program has heard it.
    async fn was_asked(&mut self) -> bool {
        tokio::time::timeout(Duration::ZERO, self.asked())
            .await
            .is_ok()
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
