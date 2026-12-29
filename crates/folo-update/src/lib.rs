//! The update core (RB-17 steps 1 and 2, ADR-0020, ADR-0047,
//! docs/architecture/updates.md): which release a node may update to, and
//! whether what it downloaded is that release. It does no network I/O: the
//! caller fetches, this crate decides.
//!
//! 1. [`InstallType::beside`] reads the packaging's marker.
//! 2. [`parse_releases`] and [`newest`] pick a release from GitHub's list.
//! 3. [`Update::from_manifest`] verifies the release's `folo-update.json` and
//!    finds this install's artifact.
//! 4. [`ArtifactVerifier`] checks the download's size, SHA-256 and signature.
//!
//! Nothing here can skip a check: an [`Update`] only comes from a manifest
//! whose signature verified, and an artifact passes only all three checks.

mod error;
mod install;
mod manifest;
mod release;
mod schedule;
mod verify;
mod version;

pub use error::UpdateError;
pub use install::{InstallType, MARKER_FILE};
pub use manifest::{Artifact, FORMAT, MAX_ARTIFACT_BYTES, MAX_MANIFEST_BYTES, Update};
pub use release::{
    Asset, MANIFEST_FILE, MANIFEST_SIGNATURE_FILE, Release, newest, offered, parse_releases,
};
pub use schedule::{first_check, next_check};
pub use verify::{ArtifactVerifier, MAX_SIGNATURE_BYTES, TrustedKeys};
pub use version::{Channel, ReleaseVersion};
