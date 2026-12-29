//! [`Applier`] by `folo-update-apply` (ADR-0053): what this install needs to
//! download and install an update.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use folo_update::{ReleaseVersion, Update};
use folo_update_apply::{
    AfterTrial, ApplyError, Downloader, EXIT_RESTART, Https, HttpsUrl, Installed, Instructions,
    Plan, Startup, Trial, Verified, did_not_happen, forget_failure, launcher_folder, startup,
};

use super::apply::{Applier, Doing, Next, Started};

struct Here {
    installed: Installed,
    /// Or why nothing can be downloaded.
    downloader: Result<Downloader, String>,
    /// What was downloaded and checked last.
    ready: Mutex<Option<Verified>>,
    trial: Mutex<Option<Trial>>,
    started: Started,
}

/// Updates the install of this process, with the node's `home` and `data`
/// folders as it uses them. `None` for a build that no package installed. It
/// begins the trial of a new version: call it once, in `folo run` only, before
/// any document is read or written.
#[must_use]
pub fn here(home: &Path, data: &Path, service: bool) -> Option<Arc<dyn Applier>> {
    let running = ReleaseVersion::parse(env!("CARGO_PKG_VERSION")).ok()?;
    let installed = match Installed::detect(home.to_owned(), data.to_owned(), running, service) {
        Ok(installed) => installed?,
        Err(error) => {
            log::error!("this install can't be updated: {}", why(&error));
            return None;
        }
    };
    Some(Arc::new(Here::new(installed)))
}

impl Here {
    fn new(installed: Installed) -> Self {
        // First of all, whatever else goes wrong: a trial may have begun
        let (started, trial) = begin(&installed);
        let downloader = Https::new("FOLO")
            .map(|https| Downloader::new(Arc::new(https), installed.clone()))
            .map_err(|error| format!("updates can't be downloaded: {error}"));
        Self {
            installed,
            downloader,
            ready: Mutex::default(),
            trial: Mutex::new(trial),
            started,
        }
    }
}

/// What this start has to do with an update.
fn begin(installed: &Installed) -> (Started, Option<Trial>) {
    match startup(installed) {
        Ok(Startup::Normal) => (Started::Normally, None),
        Ok(Startup::Trial(trial)) => {
            let (version, until) = (trial.version().clone(), trial.deadline());
            (Started::Trial { version, until }, Some(trial))
        }
        Ok(Startup::Failed(failure)) => {
            let failed = Started::Failed {
                message: failure.text(),
                rolled_back: failure.rolled_back,
                version: failure.version,
            };
            (failed, None)
        }
        Err(error) => {
            let what = if launcher_folder(&installed.executable).is_some() {
                "Unpack this version's archive over it again"
            } else {
                "Remove that file, and start FOLO again"
            };
            let message = format!(
                "It isn't known how the last update ended: {}. Until then nothing is updated. {what}.",
                why(&error)
            );
            (Started::Unclear { message }, None)
        }
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Instructions as one text, a command to a line.
fn said(how: &Instructions) -> String {
    let lines = std::iter::once(&how.text).chain(&how.commands);
    lines.map(String::as_str).collect::<Vec<_>>().join("\n")
}

fn why(error: &ApplyError) -> String {
    match error {
        ApplyError::ByHand(how) => said(how),
        other => other.to_string(),
    }
}

impl Applier for Here {
    fn by_hand(&self, version: &ReleaseVersion) -> Result<Option<String>, String> {
        let plan = self.installed.strategy().and_then(|s| s.plan(version));
        match plan {
            Ok(Plan::Tell(how)) => Ok(Some(said(&how))),
            // One that failed before can be approved again
            Ok(_) | Err(ApplyError::FailedBefore(_)) => Ok(None),
            Err(error) => Err(why(&error)),
        }
    }

    fn download<'a>(
        &'a self,
        update: &'a Update,
        url: String,
        approved: bool,
        progress: &'a (dyn Fn(f64) + Send + Sync),
    ) -> Doing<'a, Result<(), String>> {
        Box::pin(async move {
            *locked(&self.ready) = None;
            let downloader = self.downloader.as_ref().map_err(Clone::clone)?;
            if approved {
                let installed = self.installed.clone();
                let forgotten = tokio::task::spawn_blocking(move || forget_failure(&installed));
                let forgotten = forgotten.await.map_err(|error| error.to_string())?;
                forgotten.map_err(|error| why(&error))?;
            }
            let url = HttpsUrl::parse(&url).map_err(|error| error.to_string())?;
            let size = update.artifact.as_ref().map_or(1, |artifact| artifact.size);
            #[allow(clippy::cast_precision_loss)] // it is only shown
            let tell = |bytes: u64| progress(bytes as f64 / size as f64);
            let done = downloader.download(update, &url, tell).await;
            *locked(&self.ready) = Some(done.map_err(|error| why(&error))?);
            Ok(())
        })
    }

    fn install(&self, version: &ReleaseVersion) -> Result<Next, String> {
        let ready = locked(&self.ready).take();
        let package = ready
            .filter(|package| package.version() == version)
            .ok_or("the download is gone")?;
        let next = self.installed.strategy().and_then(|s| s.apply(&package));
        match next.map_err(|error| why(&error))? {
            folo_update_apply::Next::Restart => Ok(Next::Exit(EXIT_RESTART)),
            folo_update_apply::Next::Relaunch(file) => Ok(Next::Relaunch(file)),
            folo_update_apply::Next::InstallerRunning => Ok(Next::Installer),
        }
    }

    fn started(&self) -> Started {
        self.started.clone()
    }

    fn healthy(&self) -> Result<(), String> {
        let trial = locked(&self.trial).take();
        trial.map_or(Ok(()), |trial| trial.healthy().map_err(|error| why(&error)))
    }

    fn unhealthy(&self) -> Result<Next, String> {
        let trial = locked(&self.trial)
            .take()
            .ok_or("It doesn't run properly.")?;
        match trial.unhealthy().map_err(|error| why(&error))? {
            AfterTrial::Exit => Ok(Next::Exit(EXIT_RESTART)),
            AfterTrial::KeepRunning(failure) => Err(failure.text()),
        }
    }

    fn did_not_happen(&self) -> String {
        match did_not_happen(&self.installed) {
            Ok(Some(failure)) => failure.text(),
            Ok(None) => "The installer didn't replace the running version.".into(),
            Err(error) => why(&error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use folo_update::InstallType;
    use serde_json::{Value, json};

    use super::*;

    /// An archive install at 1.1.0 behind its launcher, removed on drop.
    struct Install(PathBuf);

    impl Install {
        fn with(record: &str) -> Self {
            let root = std::env::temp_dir().join(format!("folo-here-{}", folo_store::new_id()));
            std::fs::create_dir_all(root.join("versions/1.1.0")).unwrap();
            std::fs::create_dir_all(root.join("data")).unwrap();
            std::fs::write(root.join("launcher.json"), record).unwrap();
            Self(root)
        }

        fn start(&self) -> Here {
            Here::new(Installed {
                install_type: InstallType::WindowsHeadless,
                executable: self.0.join("versions/1.1.0/folo.exe"),
                appimage: None,
                home: self.0.join("data"),
                data: self.0.join("data"),
                running: ReleaseVersion::parse("1.1.0").unwrap(),
                launched: true,
                service: false,
            })
        }

        fn record(&self) -> Value {
            let text = std::fs::read(self.0.join("launcher.json")).unwrap();
            serde_json::from_slice(&text).unwrap()
        }
    }

    impl Drop for Install {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn record(more: (&str, Value)) -> String {
        let mut record = json!({"format": 1, "program": "folo.exe", "current": "1.1.0"});
        record[more.0] = more.1;
        record.to_string()
    }

    #[test]
    fn a_new_version_is_on_trial_until_it_is_healthy() {
        let trial = json!({"previous": "1.0.0", "started": true});
        let install = Install::with(&record(("trial", trial)));
        let here = install.start();
        let Started::Trial { version, .. } = here.started() else {
            panic!("{:?}", here.started());
        };
        assert_eq!(version.to_string(), "1.1.0");
        here.healthy().unwrap();
        assert!(install.record().get("trial").is_none());
        assert_eq!(install.start().started(), Started::Normally);
    }

    #[test]
    fn an_unhealthy_version_exits_for_its_launcher_to_go_back() {
        let trial = json!({"previous": "1.0.0", "started": true});
        let install = Install::with(&record(("trial", trial)));
        assert_eq!(install.start().unhealthy(), Ok(Next::Exit(EXIT_RESTART)));
    }

    #[test]
    fn a_rollback_is_told() {
        let install = Install::with(&record(("failed", json!("1.2.0"))));
        let here = install.start();
        let Started::Failed {
            version,
            rolled_back,
            message,
        } = here.started()
        else {
            panic!("{:?}", here.started());
        };
        assert_eq!((version.to_string().as_str(), rolled_back), ("1.2.0", true));
        assert!(message.contains("1.2.0 didn't work"), "{message}");
    }

    #[test]
    fn a_record_that_cant_be_read_is_no_normal_start() {
        for bad in ["{", r#"{"format": 9, "current": "1.1.0"}"#] {
            let started = Install::with(bad).start().started();
            let Started::Unclear { message } = started else {
                panic!("{started:?}");
            };
            assert!(message.contains("launcher.json"), "{message}");
            assert!(message.contains("archive over it"), "{message}");
        }
    }

    /// Without a launcher the record is a file of its own, which may go.
    #[test]
    fn the_message_names_the_record_to_remove() {
        let install = Install::with("{}");
        let updates = install.0.join("data/updates");
        std::fs::create_dir_all(&updates).unwrap();
        std::fs::write(updates.join("update-state.json"), "{").unwrap();
        let here = Here::new(Installed {
            install_type: InstallType::WindowsInstaller,
            executable: install.0.join("folo.exe"),
            launched: false,
            ..install.start().installed
        });
        let Started::Unclear { message } = here.started() else {
            panic!("{:?}", here.started());
        };
        assert!(message.contains("update-state.json"), "{message}");
        assert!(message.contains("Remove that file"), "{message}");
    }
}
