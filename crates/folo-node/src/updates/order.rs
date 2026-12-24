//! What an approved update waits for (ADR-0052 D10, D13, D14): the controller
//! goes first when a release may change the source link.

use folo_supervisor::link::REMOTE_VERSIONS;
use folo_update::ReleaseVersion;

use super::kept::Kept;
use super::table::{Activity, Row};

/// What the order goes by.
pub struct Order {
    /// This node's own version has proved itself: it isn't on trial, about to
    /// go back, or known not to run properly.
    pub settled: bool,
    /// Updates may start installing now.
    pub window_open: bool,
    /// The version this node runs.
    pub running: Option<ReleaseVersion>,
    /// The release this node's own check verified, and its source-link version.
    pub found: Option<(ReleaseVersion, (u32, u32))>,
    /// The source-link version this node speaks.
    pub speaks: Option<(u32, u32)>,
}

/// A source-link version, `(major, minor)`.
#[must_use]
pub fn link_version(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// The newest source-link version this build speaks.
#[must_use]
pub fn speaks() -> Option<(u32, u32)> {
    link_version(REMOTE_VERSIONS[0])
}

/// The newest source link an update may speak without cutting off a node that
/// speaks `peer`: a release also speaks the minor version before its own, and
/// no other major version (docs/specs/README.md#versioning).
#[must_use]
pub fn reach_from(peer: (u32, u32)) -> (u32, u32) {
    (peer.0, peer.1.saturating_add(1))
}

/// Whether a release that speaks `source_link` is within `reach`.
#[must_use]
pub fn within(source_link: (u32, u32), reach: Option<(u32, u32)>) -> bool {
    reach.is_none_or(|(major, minor)| source_link.0 == major && source_link.1 <= minor)
}

impl Order {
    /// Whether this controller has to update before a source goes to
    /// `version`: unless it runs that version or a newer one, or knows from a
    /// verified manifest that both speak the same.
    fn controller_first(&self, version: &ReleaseVersion) -> bool {
        if self.running.as_ref().is_some_and(|own| version <= own) {
            return false;
        }
        let same = self.found.as_ref().is_some_and(|(found, source_link)| {
            found == version && Some(*source_link) == self.speaks
        });
        !same
    }

    /// What a node's approved update waits for, as `NodeUpdate`'s `waiting`:
    /// empty for nothing, and for an update that isn't approved.
    #[must_use]
    pub fn waits_for(&self, row: &Row, kept: &Kept) -> &'static str {
        let Some(version) = row.available.as_ref().filter(|_| row.approved(kept)) else {
            return "";
        };
        if row.activity == Activity::Installing {
            return "";
        }
        if !row.linked {
            return "offline";
        }
        // A controller that may still go back mustn't take its sources along
        if row.remote && (!self.settled || self.controller_first(version)) {
            return "controller";
        }
        if !self.window_open {
            return "window";
        }
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> ReleaseVersion {
        ReleaseVersion::parse(text).unwrap()
    }

    /// A controller at 1.1.0 that speaks 1.7, and has found `found`.
    fn order(found: Option<(&str, (u32, u32))>) -> Order {
        Order {
            settled: true,
            window_open: true,
            running: Some(v("1.1.0")),
            found: found.map(|(version, link)| (v(version), link)),
            speaks: Some((1, 7)),
        }
    }

    /// An approved row, and what is kept of it.
    fn approved(remote: bool, version: &str) -> (Row, Kept) {
        let row = Row {
            node: "n".into(),
            remote,
            linked: true,
            current: "1.0.0".into(),
            available: Some(v(version)),
            installs: true,
            ..Row::default()
        };
        let mut kept = Kept::default();
        kept.approved.insert("n".into(), version.into());
        (row, kept)
    }

    #[test]
    fn an_update_may_go_one_minor_version_of_the_link_further() {
        let reach = Some(reach_from((1, 7)));
        for (source_link, is) in [
            ((1, 6), true),
            ((1, 8), true),
            ((1, 9), false),
            ((2, 0), false),
        ] {
            assert_eq!(within(source_link, reach), is, "{source_link:?}");
            assert!(within(source_link, None));
        }
    }

    #[test]
    fn this_build_knows_the_source_link_it_speaks() {
        assert!(speaks().is_some());
    }

    #[test]
    fn a_source_waits_for_the_controller_only_when_the_protocol_may_change() {
        let (row, kept) = approved(true, "1.2.0");
        for (found, waits) in [
            (Some(("1.2.0", (1, 7))), ""),
            (Some(("1.2.0", (1, 8))), "controller"),
            (Some(("1.2.0", (2, 0))), "controller"),
            // What the controller knows nothing about may change it
            (Some(("1.3.0", (1, 7))), "controller"),
            (None, "controller"),
        ] {
            assert_eq!(order(found).waits_for(&row, &kept), waits, "{found:?}");
        }
        // The controller has updated, so its sources may
        let mut updated = order(None);
        updated.running = Some(v("1.2.0"));
        assert_eq!(updated.waits_for(&row, &kept), "");
        // A source that lags behind may always catch up
        let (behind, kept) = approved(true, "1.1.0");
        assert_eq!(order(None).waits_for(&behind, &kept), "");
    }

    #[test]
    fn sources_wait_while_the_controller_may_still_go_back() {
        let (row, kept) = approved(true, "1.1.0");
        let mut order = order(None);
        assert_eq!(order.waits_for(&row, &kept), "");
        order.settled = false;
        assert_eq!(order.waits_for(&row, &kept), "controller");
        let (own, kept) = approved(false, "1.2.0");
        assert_eq!(order.waits_for(&own, &kept), "");
    }

    #[test]
    fn the_controller_itself_waits_for_the_window_only() {
        let (row, kept) = approved(false, "1.2.0");
        let mut order = order(Some(("1.2.0", (2, 0))));
        assert_eq!(order.waits_for(&row, &kept), "");
        order.window_open = false;
        assert_eq!(order.waits_for(&row, &kept), "window");
        let installing = Row {
            activity: Activity::Installing,
            ..row.clone()
        };
        assert_eq!(order.waits_for(&installing, &kept), "");
        assert_eq!(order.waits_for(&row, &Kept::default()), "", "not approved");
    }

    #[test]
    fn a_source_that_isnt_linked_waits_for_its_link() {
        let (row, kept) = approved(true, "1.1.0");
        let row = Row {
            linked: false,
            ..row
        };
        assert_eq!(order(None).waits_for(&row, &kept), "offline");
    }
}
