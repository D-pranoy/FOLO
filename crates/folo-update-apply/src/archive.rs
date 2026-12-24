//! Unpacking a version out of a release's archive (ADR-0053 D4,
//! docs/specs/archive-install.md#the-archive). The archive is signed, so
//! these rules guard against a mistake in the packaging, not only an attack.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use folo_store::files::sync_dir;

use crate::ApplyError;

/// What an archive may unpack to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub entries: usize,
    pub bytes: u64,
}

pub(crate) const LIMITS: Limits = Limits {
    entries: 50_000,
    bytes: 4 * 1024 * 1024 * 1024,
};

/// Longer names are refused.
const MAX_NAME: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Zip,
    TarGz,
}

/// Unpacks what `from` holds below `prefix` (such as `versions/1.2.0`) into
/// `into`, an empty folder, and flushes it to the disk. Entries elsewhere
/// follow the same rules but aren't written.
pub(crate) fn unpack(
    kind: Kind,
    mut from: &File,
    prefix: &str,
    into: &Path,
    limits: Limits,
) -> Result<(), ApplyError> {
    from.seek(SeekFrom::Start(0))?;
    let mut unpacker = Unpacker {
        prefix,
        into,
        limits,
        entries: 0,
        bytes: 0,
        files: HashSet::new(),
        folders: HashSet::from([into.to_owned()]),
    };
    match kind {
        Kind::Zip => unpacker.zip(from)?,
        Kind::TarGz => unpacker.tar_gz(from)?,
    }
    for folder in &unpacker.folders {
        sync_dir(folder);
    }
    Ok(())
}

enum What {
    Folder,
    File { executable: bool },
}

struct Unpacker<'a> {
    prefix: &'a str,
    into: &'a Path,
    limits: Limits,
    entries: usize,
    bytes: u64,
    /// Every file's name so far, in lower case.
    files: HashSet<String>,
    /// Every folder written to.
    folders: HashSet<PathBuf>,
}

impl Unpacker<'_> {
    fn zip(&mut self, from: &File) -> Result<(), ApplyError> {
        let bad = |why: zip::result::ZipError| ApplyError::BadArchive(why.to_string());
        let mut archive =
            zip::ZipArchive::new(std::io::BufReader::new(from.try_clone()?)).map_err(bad)?;
        if archive.len() > self.limits.entries {
            return Err(self.too_many());
        }
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).map_err(bad)?;
            let name = std::str::from_utf8(file.name_raw())
                .map_err(|_| refused("a name", "isn't UTF-8"))?
                .to_owned();
            // The type bits of a Unix mode; 0 when the archive has none
            let special = file
                .unix_mode()
                .is_some_and(|mode| !matches!(mode & 0o170_000, 0 | 0o100_000 | 0o040_000));
            if special || file.is_symlink() {
                return Err(refused(&name, "is a link or a device"));
            }
            let what = if file.is_dir() {
                What::Folder
            } else {
                What::File {
                    executable: file.unix_mode().is_some_and(|mode| mode & 0o111 != 0),
                }
            };
            self.entry(&name, &what, &mut file)?;
        }
        Ok(())
    }

    fn tar_gz(&mut self, from: &File) -> Result<(), ApplyError> {
        // Room for the headers too, so nothing the tar reader does by itself
        // (long names, skipped data) goes past a bound
        let room = self
            .limits
            .bytes
            .saturating_add(self.limits.entries as u64 * 4096);
        let gzip = flate2::read::GzDecoder::new(std::io::BufReader::new(from)).take(room);
        let mut archive = tar::Archive::new(gzip);
        let bad = |why: std::io::Error| ApplyError::BadArchive(why.to_string());
        for entry in archive.entries().map_err(bad)? {
            let mut entry = entry.map_err(bad)?;
            let name = String::from_utf8(entry.path_bytes().into_owned())
                .map_err(|_| refused("a name", "isn't UTF-8"))?;
            let what = match entry.header().entry_type() {
                tar::EntryType::Directory => What::Folder,
                tar::EntryType::Regular => What::File {
                    executable: entry.header().mode().map_err(bad)? & 0o111 != 0,
                },
                _ => return Err(refused(&name, "is a link, a device or of an unknown kind")),
            };
            self.entry(&name, &what, &mut entry)?;
        }
        // To the end, where gzip's own checksum is
        std::io::copy(&mut archive.into_inner(), &mut std::io::sink()).map_err(bad)?;
        Ok(())
    }

    fn entry(&mut self, name: &str, what: &What, data: &mut impl Read) -> Result<(), ApplyError> {
        self.entries += 1;
        if self.entries > self.limits.entries {
            return Err(self.too_many());
        }
        let path = match what {
            What::Folder => name.strip_suffix('/').unwrap_or(name),
            What::File { .. } => name,
        };
        if path.len() > MAX_NAME || !path.split('/').all(is_safe_part) {
            return Err(refused(name, "isn't a safe name"));
        }
        let target = path
            .strip_prefix(self.prefix)
            .and_then(|rest| {
                if rest.is_empty() {
                    Some("")
                } else {
                    rest.strip_prefix('/')
                }
            })
            .map(|rest| rest.split('/').filter(|part| !part.is_empty()))
            .map(|parts| parts.fold(self.into.to_owned(), |path, part| path.join(part)));
        match what {
            What::Folder => {
                if let Some(target) = target {
                    self.folder(&target)?;
                }
                Ok(())
            }
            What::File { executable } => {
                if !self.files.insert(path.to_lowercase()) {
                    return Err(refused(name, "appears twice"));
                }
                self.file(name, target.as_deref(), *executable, data)
            }
        }
    }

    fn folder(&mut self, target: &Path) -> Result<(), ApplyError> {
        fs::create_dir_all(target)?;
        let mut folder = target;
        // Its parents may be new too, up to the version's folder
        while self.folders.insert(folder.to_owned()) {
            match folder.parent() {
                Some(parent) => folder = parent,
                None => break,
            }
        }
        Ok(())
    }

    fn file(
        &mut self,
        name: &str,
        target: Option<&Path>,
        executable: bool,
        data: &mut impl Read,
    ) -> Result<(), ApplyError> {
        // Counted as it unpacks: the size an entry declares can be false
        let left = self.limits.bytes - self.bytes;
        let mut data = data.take(left + 1);
        let unreadable = |why: std::io::Error| match why.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::PermissionDenied => why.into(),
            _ => refused(name, &format!("can't be unpacked: {why}")),
        };
        let written = match target {
            None => std::io::copy(&mut data, &mut std::io::sink()).map_err(unreadable)?,
            Some(target) => {
                if let Some(parent) = target.parent() {
                    self.folder(parent)?;
                }
                // Never over something that is there
                let mut file = File::create_new(target)?;
                let written = std::io::copy(&mut data, &mut file).map_err(unreadable)?;
                set_mode(&file, executable)?;
                file.sync_all()?;
                written
            }
        };
        self.bytes += written;
        if written > left {
            return Err(ApplyError::BadArchive(format!(
                "it unpacks to more than {} bytes",
                self.limits.bytes
            )));
        }
        Ok(())
    }

    fn too_many(&self) -> ApplyError {
        ApplyError::BadArchive(format!("more than {} entries", self.limits.entries))
    }
}

fn refused(name: &str, why: &str) -> ApplyError {
    let name: String = name.chars().take(200).collect();
    ApplyError::BadArchive(format!("{name:?} {why}"))
}

/// Only "executable" of an entry's mode is kept: nothing else in it is
/// anyone's business, set-user-id least of all.
#[cfg_attr(windows, allow(clippy::unnecessary_wraps))]
fn set_mode(file: &File, executable: bool) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if executable { 0o755 } else { 0o644 };
        file.set_permissions(fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (file, executable);
        Ok(())
    }
}

/// One part of a path that means the same file, below its folder, on every
/// system: Windows reads some names as devices, streams or other names.
pub(crate) fn is_safe_part(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 255
        && !part.ends_with(['.', ' '])
        && !part.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
        && !is_device(part)
}

/// `CON`, `nul.txt` and the like, with any extension.
fn is_device(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let Some(number) = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
    else {
        return false;
    };
    let mut digits = number.chars();
    matches!(
        (digits.next(), digits.next()),
        (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Entry, Folder, gzip, tar_entry, tar_gz, zip};

    const PREFIX: &str = "versions/1.2.0";
    const SMALL: Limits = Limits {
        entries: 5,
        bytes: 1000,
    };

    fn try_unpack(kind: Kind, archive: &[u8]) -> (Folder, Result<(), ApplyError>) {
        let folder = Folder::new();
        let path = folder.join("archive");
        fs::write(&path, archive).unwrap();
        let into = folder.join("into");
        fs::create_dir(&into).unwrap();
        let result = unpack(kind, &File::open(path).unwrap(), PREFIX, &into, SMALL);
        (folder, result)
    }

    /// Both formats with the same entries.
    fn both(entries: &[Entry<'_>]) -> [(Kind, Vec<u8>); 2] {
        [(Kind::Zip, zip(entries)), (Kind::TarGz, tar_gz(entries))]
    }

    fn assert_refused(kind: Kind, archive: &[u8], what: &str) {
        let (folder, result) = try_unpack(kind, archive);
        assert!(
            matches!(result, Err(ApplyError::BadArchive(_))),
            "{what}: {result:?}"
        );
        // Whatever it held, nothing went outside the folder
        let mut names: Vec<_> = fs::read_dir(&*folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["archive", "into"], "{what}");
    }

    #[test]
    fn only_the_version_s_folder_is_unpacked() {
        let entries: &[Entry<'_>] = &[
            ("folo", b"a launcher", 0o755),
            ("versions/1.2.0/folo", b"the node", 0o755),
            ("versions/1.2.0/lib/deep/x", b"x", 0o600),
            ("versions/1.2.0-beta.1/folo", b"another", 0o755),
        ];
        for (kind, archive) in both(entries) {
            let (folder, result) = try_unpack(kind, &archive);
            result.unwrap();
            let into = folder.join("into");
            assert_eq!(fs::read(into.join("folo")).unwrap(), b"the node");
            assert_eq!(fs::read(into.join("lib/deep/x")).unwrap(), b"x");
            assert_eq!(fs::read_dir(&into).unwrap().count(), 2);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = |name| fs::metadata(into.join(name)).unwrap().permissions().mode();
                assert_eq!(mode("folo") & 0o7777, 0o755);
                assert_eq!(mode("lib/deep/x") & 0o7777, 0o644);
            }
        }
    }

    #[test]
    fn names_that_lead_elsewhere_are_refused() {
        for name in [
            "../outside",
            "versions/1.2.0/../../../outside",
            "versions/1.2.0/./x",
            "versions//1.2.0/x",
            "/outside",
            "C:/outside",
            "C:outside",
            "versions/1.2.0/x:stream",
            "versions\\1.2.0\\..\\x",
            "versions/1.2.0/NUL",
            "versions/1.2.0/com1.txt",
            "versions/1.2.0/x.",
            "versions/1.2.0/x ",
            "versions/1.2.0/a\nb",
        ] {
            for (kind, archive) in both(&[(name, b"x", 0o644)]) {
                assert_refused(kind, &archive, name);
            }
        }
    }

    /// Also outside the version's folder, where nothing would be written.
    #[test]
    fn links_and_devices_are_refused() {
        for name in ["versions/1.2.0/link", "link"] {
            for kind in [
                tar::EntryType::Symlink,
                tar::EntryType::Link,
                tar::EntryType::Char,
                tar::EntryType::Block,
                tar::EntryType::Fifo,
            ] {
                let archive = gzip(&[tar_entry(name, kind, b"", 0o777)]);
                assert_refused(Kind::TarGz, &archive, &format!("{name} as {kind:?}"));
            }
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default();
            writer.add_symlink(name, "/etc", options).unwrap();
            let archive = writer.finish().unwrap().into_inner();
            assert_refused(Kind::Zip, &archive, name);
        }
    }

    #[test]
    fn a_name_that_differs_only_in_case_is_refused() {
        let entries: &[Entry<'_>] = &[
            ("versions/1.2.0/Folo", b"one", 0o644),
            ("versions/1.2.0/folo", b"two", 0o644),
        ];
        for (kind, archive) in both(entries) {
            assert_refused(kind, &archive, "case");
        }
        let twice = tar_entry("versions/1.2.0/x", tar::EntryType::Regular, b"x", 0o644);
        assert_refused(Kind::TarGz, &gzip(&[twice.clone(), twice]), "twice");
    }

    #[test]
    fn too_much_is_refused() {
        // Zeros pack to almost nothing: only counting while unpacking helps
        let zeros = vec![0; 1001];
        for name in ["versions/1.2.0/big", "elsewhere"] {
            for (kind, archive) in both(&[(name, &zeros, 0o644)]) {
                assert_refused(kind, &archive, "bytes");
            }
        }
        let names: Vec<String> = (0..6).map(|n| format!("versions/1.2.0/{n}")).collect();
        let many: Vec<Entry<'_>> = names
            .iter()
            .map(|name| (&**name, &b""[..], 0o644))
            .collect();
        for (kind, archive) in both(&many) {
            assert_refused(kind, &archive, "entries");
        }
    }

    #[test]
    fn a_broken_archive_is_refused() {
        let entries: &[Entry<'_>] = &[("versions/1.2.0/x", &[7; 900], 0o644)];
        for (kind, archive) in both(entries) {
            assert_refused(kind, &archive[..archive.len() / 2], "half");
            assert_refused(kind, b"not an archive", "something else");
        }
        // gzip's checksum, after everything was unpacked
        let mut archive = tar_gz(entries);
        let at = archive.len() - 6;
        archive[at] ^= 1;
        assert_refused(Kind::TarGz, &archive, "checksum");
    }

    #[test]
    fn device_names_are_known() {
        for bad in [
            "CON",
            "nul",
            "Aux.txt",
            "COM0",
            "lpt9.log",
            "com\u{b9}",
            "CON .x",
        ] {
            assert!(!is_safe_part(bad), "{bad}");
        }
        for good in ["console", "com", "com10", "nullable.txt", ".hidden", "a b"] {
            assert!(is_safe_part(good), "{good}");
        }
    }
}
