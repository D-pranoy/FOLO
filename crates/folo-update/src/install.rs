//! How this node was installed (ADR-0047 D2): the packaging writes a marker
//! file beside the node's executable.

use std::io::Read as _;
use std::path::Path;

use crate::UpdateError;

/// The marker's file name, in the folder of the node's executable.
pub const MARKER_FILE: &str = "install-type";
/// More than any install type needs; a longer marker is refused.
const MAX_MARKER_BYTES: u64 = 64;

/// The install types of docs/architecture/updates.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallType {
    WindowsInstaller,
    WindowsPortable,
    WindowsHeadless,
    LinuxHeadless,
    AppImage,
    Deb,
    Rpm,
    Aur,
    Docker,
}

impl InstallType {
    pub const ALL: [Self; 9] = [
        Self::WindowsInstaller,
        Self::WindowsPortable,
        Self::WindowsHeadless,
        Self::LinuxHeadless,
        Self::AppImage,
        Self::Deb,
        Self::Rpm,
        Self::Aur,
        Self::Docker,
    ];

    /// The name in the marker and in the manifest.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::WindowsInstaller => "windows-installer",
            Self::WindowsPortable => "windows-portable",
            Self::WindowsHeadless => "windows-headless",
            Self::LinuxHeadless => "linux-headless",
            Self::AppImage => "appimage",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::Aur => "aur",
            Self::Docker => "docker",
        }
    }

    /// Whether the node applies updates itself. The others are only told:
    /// a package or container manager updates them (ADR-0020 D1).
    #[must_use]
    pub fn updates_itself(self) -> bool {
        !matches!(self, Self::Deb | Self::Rpm | Self::Aur | Self::Docker)
    }

    /// Reads a marker's content: the id, with or without a line end.
    ///
    /// # Errors
    ///
    /// When it names no known install type.
    pub fn parse(text: &str) -> Result<Self, UpdateError> {
        let id = text.trim_end_matches(['\r', '\n']);
        Self::ALL
            .into_iter()
            .find(|t| t.id() == id)
            .ok_or_else(|| UpdateError::BadMarker(id.to_owned()))
    }

    /// The install type of the node in `folder`. `None` without a marker: a
    /// build that no package installed, which isn't updated.
    ///
    /// # Errors
    ///
    /// When the marker can't be read or names no known install type.
    pub fn beside(folder: &Path) -> Result<Option<Self>, UpdateError> {
        let file = match std::fs::File::open(folder.join(MARKER_FILE)) {
            Ok(file) => file,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(why.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_MARKER_BYTES).read_to_end(&mut bytes)?;
        Self::parse(&String::from_utf8_lossy(&bytes)).map(Some)
    }
}
