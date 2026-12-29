//! The update table (ADR-0052 D5 to D7, D18): what is known of each node's
//! updates, and what may be done with them. Nothing here has effects.

use folo_update::{InstallType, ReleaseVersion};
use serde_json::{Value, json};

use super::feed::release_url;
use super::kept::Kept;
use super::policy::Mode;

/// What a node is doing with its update.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Activity {
    #[default]
    None,
    /// How much of it, from 0 to 1.
    Downloading(f64),
    /// Downloaded and checked.
    Ready,
    Installing,
}

/// A node, as far as updates go.
#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools)] // independent facts of a node
pub struct Row {
    pub node: String,
    pub role: &'static str,
    /// Another node, not this one.
    pub remote: bool,
    /// Another node's link is up; always true for this one.
    pub linked: bool,
    /// The version it runs, empty while unknown.
    pub current: String,
    /// The verified update it may go to.
    pub available: Option<ReleaseVersion>,
    /// Its update would cut off sources of this controller (ADR-0052 D21).
    pub cuts_off: bool,
    /// This node is a source, and its owner approved this update.
    pub ordered: bool,
    pub install_type: Option<InstallType>,
    /// Whether it can install an update itself.
    pub installs: bool,
    pub activity: Activity,
    pub message: String,
    pub checked: u64,
}

/// Why an approval, or a skip, is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NotFound,
    UpToDate,
    /// The node's update is this version, not the one named.
    OtherVersion(String),
    NotInstallable,
    /// This controller's sources couldn't link to that version.
    CutsOffSources,
    /// The policy only shows updates.
    NotifyOnly,
    /// Too late to skip it.
    Installing,
}

impl Refusal {
    /// The error's code (docs/specs/client-api.md#updates).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::UpToDate => "up_to_date",
            Self::OtherVersion(_) => "other_version",
            Self::NotInstallable => "not_installable",
            Self::CutsOffSources => "cuts_off_sources",
            Self::NotifyOnly => "notify_only",
            Self::Installing => "installing",
        }
    }
}

impl Row {
    /// The version it may go to, as text; empty when there is none.
    #[must_use]
    pub fn version(&self) -> String {
        let available = self.available.as_ref();
        available.map(ToString::to_string).unwrap_or_default()
    }

    /// Whether its update has been approved, and neither skipped nor failed since.
    #[must_use]
    pub fn approved(&self, kept: &Kept) -> bool {
        if self.available.is_none() || !self.installs || self.cuts_off {
            return false;
        }
        // What this node keeps from a time as a controller says nothing now
        if self.role == "source" && !self.remote {
            return self.ordered;
        }
        let version = self.version();
        let is = |other: Option<&String>| other == Some(&version);
        if self.set_aside(kept) {
            return false;
        }
        match kept.policy.mode {
            Mode::Notify => false,
            Mode::Approve => is(kept.approved.get(&self.node)),
            Mode::Automatic => is(kept.approved.get(&self.node)) || self.is_patch(),
        }
    }

    /// Whether its update is a patch release for it.
    fn is_patch(&self) -> bool {
        let current = ReleaseVersion::parse(&self.current);
        let available = self.available.as_ref();
        available.is_some_and(|to| current.is_ok_and(|from| to.is_patch_of(&from)))
    }

    /// Why its update failed, if it did.
    fn failed<'a>(&self, kept: &'a Kept) -> Option<&'a str> {
        let failure = kept.failed.get(&self.node)?;
        (failure.version == self.version()).then_some(failure.message.as_str())
    }

    /// Whether its update was skipped or has failed: only a person who names it
    /// takes that back.
    #[must_use]
    pub fn set_aside(&self, kept: &Kept) -> bool {
        kept.skipped.get(&self.node) == Some(&self.version()) || self.failed(kept).is_some()
    }

    /// Whether it may be approved now; `version` is the one the client showed.
    ///
    /// # Errors
    ///
    /// [`Refusal`]
    pub fn may_approve(&self, version: Option<&str>) -> Result<(), Refusal> {
        if self.available.is_none() {
            return Err(Refusal::UpToDate);
        }
        if version.is_some_and(|version| version != self.version()) {
            return Err(Refusal::OtherVersion(self.version()));
        }
        if !self.installs {
            return Err(Refusal::NotInstallable);
        }
        if self.cuts_off {
            return Err(Refusal::CutsOffSources);
        }
        Ok(())
    }

    /// Whether it may be skipped now.
    ///
    /// # Errors
    ///
    /// [`Refusal`]
    pub fn may_skip(&self) -> Result<(), Refusal> {
        if self.activity == Activity::Installing {
            return Err(Refusal::Installing);
        }
        if self.available.is_none() {
            return Err(Refusal::UpToDate);
        }
        Ok(())
    }

    /// The API's `NodeUpdate`.
    #[must_use]
    pub fn json(&self, kept: &Kept, waiting: &str) -> Value {
        // Also before the first check has found that version again
        let earlier = || kept.failed.get(&self.node).map(|f| f.message.as_str());
        let failed = self.failed(kept);
        let failed = failed.or_else(|| earlier().filter(|_| self.available.is_none()));
        let (state, progress) = match self.activity {
            Activity::Downloading(part) => ("downloading", part.clamp(0.0, 1.0)),
            Activity::Ready => ("ready", 1.0),
            Activity::Installing => ("installing", 1.0),
            Activity::None if failed.is_some() => ("failed", 0.0),
            Activity::None if self.available.is_some() => ("available", 0.0),
            Activity::None => ("idle", 0.0),
        };
        let version = self.version();
        let skipped = self.available.is_some() && kept.skipped.get(&self.node) == Some(&version);
        json!({
            "node": self.node,
            "role": self.role,
            "current": self.current,
            "available": version,
            "state": state,
            "approved": self.approved(kept),
            "skipped": skipped,
            "waiting": waiting,
            "progress": progress,
            "release_url": self.available.as_ref().map(release_url).unwrap_or_default(),
            "install_type": self.install_type.map(InstallType::id).unwrap_or_default(),
            "installs": self.installs,
            "message": failed.filter(|why| !why.is_empty()).unwrap_or(&self.message),
            "checked": self.checked,
        })
    }
}

/// Drops what the service needn't keep any more: of nodes that are gone, and
/// approvals of versions their node has reached. True when something went.
pub fn tidy(kept: &mut Kept, rows: &[Row]) -> bool {
    let before = kept.clone();
    let row = |node: &str| rows.iter().find(|row| row.node == node);
    let reached = |node: &str, version: &str| {
        let running = row(node).and_then(|row| ReleaseVersion::parse(&row.current).ok());
        let version = ReleaseVersion::parse(version);
        running.is_some_and(|running| version.is_ok_and(|version| running >= version))
    };
    let keep = |node: &str, version: &str| row(node).is_some() && !reached(node, version);
    kept.approved.retain(|node, version| keep(node, version));
    kept.skipped.retain(|node, version| keep(node, version));
    kept.failed
        .retain(|node, failure| keep(node, &failure.version));
    let approved: Vec<String> = kept.approved.keys().cloned().collect();
    kept.retried.retain(|node, _| approved.contains(node));
    kept.speaks.retain(|node, _| row(node).is_some());
    *kept != before
}

#[cfg(test)]
mod tests {
    use super::super::kept::Failure;
    use super::*;

    fn row() -> Row {
        Row {
            node: "n".into(),
            role: "source",
            remote: true,
            linked: true,
            current: "1.1.0".into(),
            available: Some(ReleaseVersion::parse("1.2.0").unwrap()),
            install_type: Some(InstallType::AppImage),
            installs: true,
            ..Row::default()
        }
    }

    fn with(version: &str) -> std::collections::BTreeMap<String, String> {
        [("n".to_owned(), version.to_owned())].into()
    }

    #[test]
    fn an_approval_is_for_one_version() {
        let mut kept = Kept::default();
        assert!(!row().approved(&kept));
        kept.approved = with("1.1.9");
        assert!(!row().approved(&kept));
        kept.approved = with("1.2.0");
        assert!(row().approved(&kept));
        kept.skipped = with("1.2.0");
        assert!(!row().approved(&kept));
        kept.skipped.clear();
        let failure = Failure {
            version: "1.2.0".into(),
            message: "it broke".into(),
            at: 1,
        };
        kept.failed.insert("n".into(), failure);
        assert!(!row().approved(&kept));
        let shown = row().json(&kept, "");
        assert_eq!(
            (&shown["state"], &shown["message"]),
            (&json!("failed"), &json!("it broke"))
        );
    }

    #[test]
    fn only_patch_releases_are_approved_by_themselves() {
        let mut kept = Kept::default();
        let patch = Row {
            available: Some(ReleaseVersion::parse("1.1.1").unwrap()),
            ..row()
        };
        assert!(!patch.approved(&kept), "manual by default");
        kept.policy.mode = Mode::Automatic;
        assert!(patch.approved(&kept));
        assert!(!row().approved(&kept), "1.2.0 is no patch of 1.1.0");
        let unknown = Row {
            current: String::new(),
            ..patch.clone()
        };
        assert!(!unknown.approved(&kept));
        let told = Row {
            installs: false,
            ..patch.clone()
        };
        assert!(!told.approved(&kept));
        let failure = Failure {
            version: "1.1.1".into(),
            ..Failure::default()
        };
        kept.failed.insert("n".into(), failure);
        assert!(!patch.approved(&kept), "it isn't tried twice");
        kept = Kept {
            approved: with("1.2.0"),
            ..Kept::default()
        };
        kept.policy.mode = Mode::Notify;
        assert!(!row().approved(&kept));
    }

    #[test]
    fn a_source_goes_by_its_owners_word() {
        let ordered = Row {
            ordered: true,
            remote: false,
            ..row()
        };
        assert!(ordered.approved(&Kept::default()));
        // And by nothing it kept itself
        let mut kept = Kept {
            approved: with("1.2.0"),
            ..Kept::default()
        };
        kept.policy.mode = Mode::Automatic;
        let own = Row {
            ordered: false,
            ..ordered
        };
        assert!(!own.approved(&kept));
    }

    #[test]
    fn a_failed_update_is_shown_before_it_is_found_again() {
        let failure = Failure {
            version: "1.2.0".into(),
            message: "it went back".into(),
            at: 1,
        };
        let kept = Kept {
            failed: [("n".to_owned(), failure)].into(),
            ..Kept::default()
        };
        let row = Row {
            available: None,
            ..row()
        };
        let shown = row.json(&kept, "");
        assert_eq!(shown["state"], "failed");
        assert_eq!(shown["message"], "it went back");
    }

    #[test]
    fn what_cant_be_approved_or_skipped_says_why() {
        assert_eq!(row().may_approve(None), Ok(()));
        assert_eq!(row().may_approve(Some("1.2.0")), Ok(()));
        let other = Refusal::OtherVersion("1.2.0".into());
        assert_eq!(row().may_approve(Some("1.1.9")), Err(other));
        let told = Row {
            installs: false,
            ..row()
        };
        assert_eq!(told.may_approve(None), Err(Refusal::NotInstallable));
        assert_eq!(told.may_skip(), Ok(()));
        let current = Row {
            available: None,
            ..row()
        };
        assert_eq!(current.may_approve(None), Err(Refusal::UpToDate));
        assert_eq!(current.may_skip(), Err(Refusal::UpToDate));
        let busy = Row {
            activity: Activity::Installing,
            ..row()
        };
        assert_eq!(busy.may_skip(), Err(Refusal::Installing));
    }

    #[test]
    fn a_reached_version_and_a_node_that_is_gone_are_forgotten() {
        let mut kept = Kept {
            approved: with("1.2.0"),
            ..Kept::default()
        };
        kept.skipped.insert("gone".into(), "1.2.0".into());
        assert!(tidy(&mut kept, &[row()]));
        assert!(kept.skipped.is_empty());
        assert!(!tidy(&mut kept, &[row()]), "not reached yet");
        // A source that hasn't linked yet runs an unknown version
        let unknown = Row {
            current: String::new(),
            ..row()
        };
        assert!(!tidy(&mut kept, &[unknown]));
        let updated = Row {
            current: "1.2.0".into(),
            available: None,
            ..row()
        };
        assert!(tidy(&mut kept, &[updated]));
        assert_eq!(kept, Kept::default());
    }
}
