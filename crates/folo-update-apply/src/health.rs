//! The trial of a new version, as the node sees it (ADR-0053 D5, D6 and D9).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use folo_update::{InstallType, ReleaseVersion};

use crate::appimage::PREVIOUS;
use crate::private;
use crate::state::{LAUNCHER_FILE, State, record};
use crate::{ApplyError, Installed, launcher_folder};

/// How long a new version has to report healthy (ADR-0020 D6).
pub const HEALTH_LIMIT: Duration = Duration::from_secs(120);

/// How this start relates to the last update.
#[derive(Debug)]
pub enum Startup {
    /// Nothing is open.
    Normal,
    /// The first start of a new version: report how it goes.
    Trial(Trial),
    /// The last update failed. Said at every start until
    /// [`forget_failure`] or the next update.
    Failed(FailedUpdate),
}

/// An update that didn't work out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedUpdate {
    pub version: ReleaseVersion,
    /// Whether the version before it is the one that runs, or the one that
    /// starts next. Otherwise the failed version is still installed.
    pub rolled_back: bool,
    /// The old `AppImage`, to put back by hand.
    pub previous_file: Option<PathBuf>,
}

/// What to do after an unhealthy trial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterTrial {
    /// Stop, and exit with [`EXIT_RESTART`](crate::EXIT_RESTART): the launcher
    /// goes back to the version before.
    Exit,
    /// Nothing rolls back by itself: keep running, and tell the admin.
    KeepRunning(FailedUpdate),
}

/// This version hasn't reported healthy yet.
#[derive(Debug)]
pub struct Trial {
    installed: Installed,
    path: PathBuf,
    deadline: Instant,
}

/// Where this install's record is. `None` for a node with an archive's marker
/// outside a launcher's folders.
fn path(installed: &Installed) -> Option<PathBuf> {
    if installed.has_launcher() {
        launcher_folder(&installed.executable).map(|root| root.join(LAUNCHER_FILE))
    } else {
        Some(record(&installed.updates()))
    }
}

fn load(installed: &Installed) -> Result<Option<(PathBuf, State)>, ApplyError> {
    let Some(path) = path(installed) else {
        return Ok(None);
    };
    Ok(State::load(&path)?.map(|state| (path, state)))
}

/// Finds out whether this is the trial of a new version. Call it once, early
/// in `folo run`, and in no other command: it begins the trial.
///
/// # Errors
///
/// When the record can't be read or written.
pub fn startup(installed: &Installed) -> Result<Startup, ApplyError> {
    let Some((path, mut state)) = load(installed)? else {
        return Ok(Startup::Normal);
    };
    let running = &installed.running;
    // One node is on trial, the one its launcher watches. Another of the same
    // install, with a home of its own, must not end that trial either way.
    if installed.has_launcher() && !installed.launched && state.trial.is_some() {
        return Ok(Startup::Normal);
    }
    let Some(trial) = state.trial.clone() else {
        // Left when the power went right after a healthy report
        if installed.launched
            && let Some(documents) = installed.documents()
            && let Err(why) = documents.forget()
        {
            log::warn!("updates: an old copy of the documents stays: {why}");
        }
        return Ok(match &state.failed {
            // An older one is history: something newer was installed since
            Some(version) if version >= running => {
                Startup::Failed(failed(installed, version.clone()))
            }
            _ => Startup::Normal,
        });
    };
    if *running == state.current {
        // The launcher notes the start of a trial itself. Without one, a
        // trial that already began ended without a healthy report.
        if trial.started && !installed.has_launcher() {
            state.fail();
            state.save(&path)?;
            return Ok(Startup::Failed(failed(installed, running.clone())));
        }
        if !trial.started {
            if let Some(trial) = &mut state.trial {
                trial.started = true;
            }
            state.save(&path)?;
        }
        return Ok(Startup::Trial(Trial {
            installed: installed.clone(),
            path,
            deadline: Instant::now() + HEALTH_LIMIT,
        }));
    }
    if installed.has_launcher() {
        // An old version started past the launcher, whose business this is
        return Ok(Startup::Normal);
    }
    let version = state.current.clone();
    if *running == trial.previous {
        // The new version never came
        state.roll_back();
        state.save(&path)?;
        return Ok(Startup::Failed(failed(installed, version)));
    }
    // Another version, installed by hand
    std::fs::remove_file(&path)?;
    Ok(Startup::Normal)
}

fn failed(installed: &Installed, version: ReleaseVersion) -> FailedUpdate {
    let rolled_back = version != installed.running;
    let previous = installed.updates().join(PREVIOUS);
    let keep = installed.install_type == InstallType::AppImage && !rolled_back && previous.exists();
    FailedUpdate {
        version,
        rolled_back,
        previous_file: keep.then_some(previous),
    }
}

impl Trial {
    /// The version on trial: the one that runs.
    #[must_use]
    pub fn version(&self) -> &ReleaseVersion {
        &self.installed.running
    }

    /// When the node must have reported, [`HEALTH_LIMIT`] after [`startup`].
    #[must_use]
    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    /// The node works. The update is finished.
    ///
    /// # Errors
    ///
    /// When it can't be noted: the trial then ends as unhealthy.
    pub fn healthy(self) -> Result<(), ApplyError> {
        let Some(mut state) = State::load(&self.path)? else {
            return Ok(());
        };
        if state.current == self.installed.running {
            state.trial = None;
            state.save(&self.path)?;
        }
        if let Some(documents) = self.installed.documents()
            && let Err(why) = documents.forget()
        {
            log::warn!("updates: the copy of the documents stays: {why}");
        }
        if self.installed.install_type == InstallType::AppImage {
            let _ = std::fs::remove_file(self.installed.updates().join(PREVIOUS));
        }
        Ok(())
    }

    /// The node doesn't work, or the deadline passed.
    ///
    /// # Errors
    ///
    /// When it can't be noted.
    pub fn unhealthy(self) -> Result<AfterTrial, ApplyError> {
        if self.installed.has_launcher() {
            return Ok(AfterTrial::Exit);
        }
        let failure = failed(&self.installed, self.installed.running.clone());
        if let Some(mut state) = State::load(&self.path)? {
            state.fail();
            state.save(&self.path)?;
        }
        Ok(AfterTrial::KeepRunning(failure))
    }
}

/// Forgets a failed update: an admin approved that version again, or has
/// read the notice.
///
/// # Errors
///
/// When the record can't be read or written.
pub fn forget_failure(installed: &Installed) -> Result<(), ApplyError> {
    if let Some((path, mut state)) = load(installed)?
        && state.failed.take().is_some()
    {
        state.save(&path)?;
    }
    Ok(())
}

/// For a node that still runs ten minutes after it started the installer:
/// notes that the update failed. `None` when no update was open.
///
/// # Errors
///
/// When the record can't be read or written.
pub fn did_not_happen(installed: &Installed) -> Result<Option<FailedUpdate>, ApplyError> {
    if installed.has_launcher() {
        return Ok(None);
    }
    let Some((path, mut state)) = load(installed)? else {
        return Ok(None);
    };
    if state.trial.is_none() || state.current == installed.running {
        return Ok(None);
    }
    let version = state.current.clone();
    state.roll_back();
    state.save(&path)?;
    Ok(Some(failed(installed, version)))
}

/// Notes in the updates folder that `to` is about to replace `running`.
/// Returns the record before, for [`undo_trial`].
pub(crate) fn begin_trial(
    updates: &Path,
    running: &ReleaseVersion,
    to: &ReleaseVersion,
) -> Result<Option<State>, ApplyError> {
    private::folder(updates, cfg!(windows))?;
    let path = record(updates);
    let before = State::load(&path)?;
    let mut state = State::new(None, running.clone());
    state.switch(to.clone(), None);
    state.save(&path)?;
    Ok(before)
}

/// The update didn't begin after all.
pub(crate) fn undo_trial(updates: &Path, before: Option<&State>) -> Result<(), ApplyError> {
    let path = record(updates);
    match before {
        Some(state) => state.save(&path),
        None => Ok(std::fs::remove_file(path)?),
    }
}
