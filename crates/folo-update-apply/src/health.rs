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
    /// The settings and documents from before the update, if there is a copy.
    pub documents: Option<PathBuf>,
    /// Where they belong: the home for `node.toml`, the data folder for the
    /// rest.
    pub belong: (PathBuf, PathBuf),
}

impl FailedUpdate {
    /// What to tell a person, in whole sentences. A node that then refuses
    /// its documents (ADR-0034 D11) must say this too: it is the way out.
    #[must_use]
    pub fn text(&self) -> String {
        use std::fmt::Write as _;
        let version = &self.version;
        let mut text = if self.rolled_back {
            format!("FOLO {version} didn't work, so the version before it runs again.")
        } else {
            format!("FOLO {version} is installed, but it doesn't run properly.")
        };
        if let Some(file) = &self.previous_file {
            let _ = write!(
                text,
                " The version before it is kept as {}.",
                file.display()
            );
        }
        text += if self.rolled_back {
            " Settings that the new version saved may not work in this one."
        } else {
            " If you go back to an older version, settings that the new version saved may not work in it."
        };
        let (home, data) = &self.belong;
        match &self.documents {
            Some(copy) => {
                let _ = write!(
                    text,
                    " The settings from before the update are kept in {}. To use them, stop FOLO, copy node.toml from there to {} and the other files to {}, and start FOLO again. What was changed since the update is lost.",
                    copy.display(),
                    home.display(),
                    data.display()
                );
            }
            None => text += " FOLO made no copy of the older settings: use a backup.",
        }
        text
    }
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
        // Left when the power went right after a healthy report. After a failed
        // update a person may need it.
        if installed.launched
            && state.failed.is_none()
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
        documents: installed.documents().and_then(|d| d.copy()),
        belong: (installed.home.clone(), installed.data.clone()),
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
    let _held = private::folder(updates, cfg!(windows))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::v;

    fn failure(rolled_back: bool) -> FailedUpdate {
        FailedUpdate {
            version: v("1.2.0"),
            rolled_back,
            previous_file: None,
            documents: None,
            belong: (PathBuf::from("the-home"), PathBuf::from("the-data")),
        }
    }

    /// Whichever way back there is, a person hears what it does to the settings.
    #[test]
    fn the_text_warns_about_the_settings() {
        let archive = FailedUpdate {
            documents: Some(PathBuf::from("the-copy")),
            ..failure(true)
        };
        let text = archive.text();
        for part in [
            "runs again",
            "may not work in this one",
            "the-copy",
            "the-home",
            "the-data",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let appimage = FailedUpdate {
            previous_file: Some(PathBuf::from("previous.AppImage")),
            ..failure(false)
        };
        for failure in [appimage, failure(false)] {
            let text = failure.text();
            assert!(text.contains("If you go back"), "{text}");
            assert!(text.contains("may not work in it"), "{text}");
            assert!(text.contains("use a backup"), "{text}");
        }
    }
}
