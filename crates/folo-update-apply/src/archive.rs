//! Unpacking a version out of a release's archive (ADR-0053 D4,
//! docs/specs/archive-install.md#the-archive). The archive is signed, so
//! these rules guard against a mistake in the packaging, not only an attack.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek as _, SeekFrom};
use std::path::Path;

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

/// Unpacks `from` into `into`, an empty folder, without the one folder
/// `wrapper` that everything in it must be in, and flushes it to the disk.
///
/// `version` names the folder `versions/<version>` that an archive may have
/// inside: a link there must stay in it, any other link in `into`.
pub(crate) fn unpack(
    kind: Kind,
    mut from: &File,
    wrapper: &str,
    version: &str,
    into: &Path,
    limits: Limits,
) -> Result<(), ApplyError> {
    from.seek(SeekFrom::Start(0))?;
    let mut unpacker = Unpacker {
        kind,
        wrapper,
        into,
        limits,
        entries: 0,
        bytes: 0,
        files: HashSet::new(),
        folders: HashSet::new(),
        links: BTreeMap::new(),
    };
    match kind {
        Kind::Zip => unpacker.zip(from)?,
        Kind::TarGz => unpacker.tar_gz(from)?,
    }
    unpacker.make_links(&format!("versions/{version}"))?;
    for folder in &unpacker.folders {
        sync_dir(&into.join(folder));
    }
    sync_dir(into);
    Ok(())
}

enum What {
    Folder,
    File { executable: bool },
}

/// How many links one path may lead through, as on Linux.
const MAX_HOPS: usize = 40;

struct Unpacker<'a> {
    kind: Kind,
    wrapper: &'a str,
    into: &'a Path,
    limits: Limits,
    entries: usize,
    bytes: u64,
    /// Every file so far, by its [`key`](Self::key).
    files: HashSet<String>,
    /// Every folder that a file, a folder or a link needs.
    folders: HashSet<String>,
    /// Every link and where it leads. They are made last, so nothing is ever
    /// written through one.
    links: BTreeMap<String, String>,
}

impl Unpacker<'_> {
    fn zip(&mut self, from: &File) -> Result<(), ApplyError> {
        let bad = |why: zip::result::ZipError| ApplyError::BadArchive(why.to_string());
        let mut archive =
            zip::ZipArchive::new(std::io::BufReader::new(from.try_clone()?)).map_err(bad)?;
        // The library keeps the last of two entries with one name
        if archive.has_duplicate_names() {
            return Err(refused("a name", "appears twice"));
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
                tar::EntryType::Symlink => {
                    let target = entry.link_name_bytes().map(std::borrow::Cow::into_owned);
                    let target = target
                        .and_then(|target| String::from_utf8(target).ok())
                        .ok_or_else(|| refused(&name, "is a link without a readable target"))?;
                    self.link(&name, target)?;
                    continue;
                }
                _ => {
                    return Err(refused(
                        &name,
                        "is a hard link, a device or of an unknown kind",
                    ));
                }
            };
            self.entry(&name, &what, &mut entry)?;
        }
        // To the end, where gzip's own checksum is
        std::io::copy(&mut archive.into_inner(), &mut std::io::sink()).map_err(bad)?;
        Ok(())
    }

    /// Counts an entry and gives its path without the wrapper: empty for the
    /// wrapper itself.
    fn path(&mut self, name: &str, folder: bool) -> Result<String, ApplyError> {
        self.entries += 1;
        if self.entries > self.limits.entries {
            return Err(ApplyError::BadArchive(format!(
                "more than {} entries",
                self.limits.entries
            )));
        }
        let path = if folder {
            name.strip_suffix('/').unwrap_or(name)
        } else {
            name
        };
        if path.len() > MAX_NAME || !path.split('/').all(is_safe_part) {
            return Err(refused(name, "isn't a safe name"));
        }
        if folder && path == self.wrapper {
            return Ok(String::new());
        }
        path.strip_prefix(self.wrapper)
            .and_then(|rest| rest.strip_prefix('/'))
            .map(str::to_owned)
            .ok_or_else(|| refused(name, &format!("isn't in the folder {}", self.wrapper)))
    }

    fn entry(&mut self, name: &str, what: &What, data: &mut impl Read) -> Result<(), ApplyError> {
        match what {
            What::Folder => {
                let path = self.path(name, true)?;
                self.folder(&path)?;
                Ok(())
            }
            What::File { executable } => {
                let path = self.path(name, false)?;
                if !self.files.insert(self.key(&path)) {
                    return Err(refused(name, "appears twice"));
                }
                self.folder(parent(&path))?;
                self.file(name, &path, *executable, data)
            }
        }
    }

    /// What two names must not share. Windows ignores case; a Linux package
    /// may have two files that differ in nothing else.
    fn key(&self, path: &str) -> String {
        match self.kind {
            Kind::Zip => path.to_lowercase(),
            Kind::TarGz => path.to_owned(),
        }
    }

    /// Makes a folder and those above it.
    fn folder(&mut self, path: &str) -> Result<(), ApplyError> {
        fs::create_dir_all(self.into.join(path))?;
        let mut path = path;
        while !path.is_empty() && self.folders.insert(path.to_owned()) {
            path = parent(path);
        }
        Ok(())
    }

    fn file(
        &mut self,
        name: &str,
        path: &str,
        executable: bool,
        data: &mut impl Read,
    ) -> Result<(), ApplyError> {
        // Counted as it unpacks: the size an entry declares can be false
        let left = self.limits.bytes - self.bytes;
        // Never over something that is there
        let mut file = File::create_new(self.into.join(path))?;
        let written =
            std::io::copy(&mut data.take(left + 1), &mut file).map_err(|why| match why.kind() {
                std::io::ErrorKind::StorageFull | std::io::ErrorKind::PermissionDenied => {
                    why.into()
                }
                _ => refused(name, &format!("can't be unpacked: {why}")),
            })?;
        set_mode(&file, executable)?;
        file.sync_all()?;
        self.bytes += written;
        if written > left {
            return Err(ApplyError::BadArchive(format!(
                "it unpacks to more than {} bytes",
                self.limits.bytes
            )));
        }
        Ok(())
    }

    /// Takes note of a link: whether it is allowed shows when everything it
    /// could lead to is known.
    fn link(&mut self, name: &str, target: String) -> Result<(), ApplyError> {
        let path = self.path(name, false)?;
        let safe = target.len() <= MAX_NAME
            && target
                .split('/')
                .all(|part| matches!(part, "." | "..") || is_safe_part(part));
        // An absolute target begins with an empty part, which isn't safe
        if !safe {
            return Err(refused(name, "is a link to an unsafe name"));
        }
        if self.links.insert(path, target).is_some() {
            return Err(refused(name, "appears twice"));
        }
        Ok(())
    }

    /// Checks every link against the whole archive, then makes them all.
    fn make_links(&mut self, version: &str) -> Result<(), ApplyError> {
        let links = self.links.clone();
        for path in links.keys() {
            self.folder(parent(path))?;
        }
        for (path, target) in &links {
            // As a folder it would have other entries behind it: they would
            // be somewhere else than their names say
            if self.files.contains(path) || self.folders.contains(path) {
                return Err(refused(path, "is a link and something else too"));
            }
            if path == version || is_below(version, path) {
                return Err(refused(path, "is a link in place of the version"));
            }
            let base = if is_below(path, version) { version } else { "" };
            if !self.stays_inside(path, target, base) {
                return Err(refused(
                    path,
                    &format!("is a link to {target:?}, which isn't in its folder"),
                ));
            }
        }
        for (path, target) in &links {
            make_link(target, &self.into.join(path))?;
        }
        Ok(())
    }

    /// Follows a link as the system would, through other links too. Every
    /// step must exist in the archive and be below `base`.
    fn stays_inside(&self, path: &str, target: &str, base: &str) -> bool {
        let depth = parts(base).count();
        let mut at: Vec<&str> = parts(parent(path)).collect();
        let mut ahead: Vec<&str> = target.split('/').rev().collect();
        let mut hops = 0;
        while let Some(part) = ahead.pop() {
            match part {
                "." => continue,
                ".." => {
                    if at.len() <= depth {
                        return false;
                    }
                    at.pop();
                    continue;
                }
                part => at.push(part),
            }
            let here = at.join("/");
            if let Some(target) = self.links.get(&here) {
                hops += 1;
                if hops > MAX_HOPS {
                    return false;
                }
                at.pop();
                ahead.extend(target.split('/').rev());
            } else if !(self.folders.contains(&here)
                || (ahead.is_empty() && self.files.contains(&here)))
            {
                return false;
            }
        }
        true
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|part| !part.is_empty())
}

fn is_below(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn make_link(target: &str, at: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, at)
    }
    #[cfg(not(unix))]
    {
        // Only Linux archives have links
        let _ = (target, at);
        Err(std::io::ErrorKind::Unsupported.into())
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
    use tar::EntryType;

    use super::*;
    use crate::testing::{Entry, Folder, gzip, tar_entry, tar_gz, zip};

    const SMALL: Limits = Limits {
        entries: 5,
        bytes: 1000,
    };

    /// Unpacks version 1.2.0 out of the folder `folo`.
    fn try_unpack(kind: Kind, archive: &[u8]) -> (Folder, Result<(), ApplyError>) {
        let folder = Folder::new();
        let path = folder.join("archive");
        fs::write(&path, archive).unwrap();
        let into = folder.join("into");
        fs::create_dir(&into).unwrap();
        let from = File::open(path).unwrap();
        let result = unpack(kind, &from, "folo", "1.2.0", &into, SMALL);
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
    fn only_the_wrapper_is_taken_off() {
        let entries: &[Entry<'_>] = &[
            ("folo/", b"", 0o755),
            ("folo/folo", b"the node", 0o755),
            ("folo/lib/deep/x", b"x", 0o600),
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
            "x",
            "folo",
            "folo2/x",
            "Folo/x",
            "../outside",
            "folo/../../outside",
            "folo/./x",
            "folo//x",
            "/folo/x",
            "C:/folo/x",
            "folo/C:x",
            "folo/x:stream",
            "folo\\..\\x",
            "folo/NUL",
            "folo/com1.txt",
            "folo/x.",
            "folo/x ",
            "folo/a\nb",
        ] {
            for (kind, archive) in both(&[(name, b"x", 0o644)]) {
                assert_refused(kind, &archive, name);
            }
        }
    }

    #[test]
    fn hard_links_devices_and_links_in_a_zip_are_refused() {
        for kind in [
            EntryType::Link,
            EntryType::Char,
            EntryType::Block,
            EntryType::Fifo,
        ] {
            let file = tar_entry("folo/x", EntryType::Regular, b"x", 0o644);
            let archive = gzip(&[file, tar_entry("folo/y", kind, b"folo/x", 0o644)]);
            assert_refused(Kind::TarGz, &archive, &format!("{kind:?}"));
        }
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("folo/x", options).unwrap();
        writer.add_symlink("folo/y", "x", options).unwrap();
        let archive = writer.finish().unwrap().into_inner();
        assert_refused(Kind::Zip, &archive, "a link in a zip");
    }

    /// `files` and `links` (name and target) below the wrapper, as a tar.
    fn linked(files: &[&str], links: &[(&str, &str)]) -> Vec<u8> {
        let mut parts = Vec::new();
        for (name, target) in links {
            parts.push(tar_entry(
                &format!("folo/{name}"),
                EntryType::Symlink,
                target.as_bytes(),
                0o777,
            ));
        }
        for name in files {
            let name = format!("folo/{name}");
            parts.push(tar_entry(&name, EntryType::Regular, b"x", 0o644));
        }
        gzip(&parts)
    }

    /// What it shows, the files, and the links with where they lead.
    type Case<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, &'a str)]);

    #[test]
    fn links_that_lead_out_or_nowhere_are_refused() {
        let cases: &[Case<'_>] = &[
            ("absolute", &["x"], &[("y", "/etc/passwd")]),
            ("above", &["x"], &[("y", "../outside")]),
            ("above, further down", &["a/x"], &[("a/y", "../../outside")]),
            ("out and back in", &["x"], &[("y", "../into/x")]),
            ("nowhere", &["x"], &[("y", "z")]),
            ("empty", &["x"], &[("y", "")]),
            ("backslashes", &["x"], &[("y", "..\\x")]),
            ("a drive", &["x"], &[("y", "C:x")]),
            ("through a file", &["x"], &[("y", "x/../x")]),
            ("itself", &["x"], &[("y", "y")]),
            ("a circle", &["x"], &[("y", "z"), ("z", "y")]),
            // Each is harmless by its text; together they lead out
            (
                "through another link",
                &["a/b/x"],
                &[("up", "a/b"), ("y", "up/../../../outside")],
            ),
            (
                "up through a link's own place",
                &["a/b/x", "c/x"],
                &[("c/deep", "../a"), ("c/y", "deep/../../outside")],
            ),
            // Written through: `d/x` would be `a/x`
            ("a file behind a link", &["a/x", "d/x"], &[("d", "a")]),
            (
                "a link behind a link",
                &["a/x"],
                &[("d", "a"), ("d/y", "x")],
            ),
            (
                "the version's own place",
                &["versions/1.1.0/x"],
                &[("versions/1.2.0", "1.1.0")],
            ),
            (
                "above the version",
                &["other/1.2.0/x"],
                &[("versions", "other")],
            ),
            ("a file's place", &["x", "y"], &[("y", "x")]),
            ("twice", &["x"], &[("y", "x"), ("y", "x")]),
            (
                "out of the version, into the first install's files",
                &["x", "versions/1.2.0/x"],
                &[("versions/1.2.0/y", "../../x")],
            ),
        ];
        for (what, files, links) in cases {
            assert_refused(Kind::TarGz, &linked(files, links), what);
        }
    }

    /// As `PyInstaller` makes them on Linux.
    #[cfg(unix)]
    #[test]
    fn links_inside_the_version_are_kept() {
        let archive = linked(
            &["_internal/libs/libx.so.1", "_internal/y"],
            &[
                ("_internal/libx.so", "libs/libx.so.1"),
                ("_internal/libs/y", "../y"),
                ("_internal/again", "libs/../libx.so"),
            ],
        );
        let (folder, result) = try_unpack(Kind::TarGz, &archive);
        result.unwrap();
        let internal = folder.join("into/_internal");
        for name in ["libx.so", "libs/y", "again"] {
            let path = internal.join(name);
            assert!(fs::symlink_metadata(&path).unwrap().is_symlink(), "{name}");
            assert_eq!(fs::read(&path).unwrap(), b"x", "{name}");
        }
        let target = fs::read_link(internal.join("libx.so")).unwrap();
        assert_eq!(target, Path::new("libs/libx.so.1"));
    }

    #[test]
    fn a_name_that_appears_twice_is_refused() {
        let entries: &[Entry<'_>] = &[("folo/X", b"one", 0o644), ("folo/x", b"two", 0o644)];
        assert_refused(Kind::Zip, &zip(entries), "case");
        // Made as two names and then renamed: the library doesn't write this
        let mut same = zip(&[("folo/x", b"one", 0o644), ("folo/y", b"two", 0o644)]);
        for at in 0..same.len() - 6 {
            if &same[at..at + 6] == b"folo/y" {
                same[at + 5] = b'x';
            }
        }
        assert_refused(Kind::Zip, &same, "exactly the same");
        let twice = tar_entry("folo/x", EntryType::Regular, b"x", 0o644);
        assert_refused(Kind::TarGz, &gzip(&[twice.clone(), twice]), "twice");
    }

    #[test]
    fn too_much_is_refused() {
        // Zeros pack to almost nothing: only counting while unpacking helps
        let zeros = vec![0; 1001];
        for (kind, archive) in both(&[("folo/big", &zeros, 0o644)]) {
            assert_refused(kind, &archive, "bytes");
        }
        let names: Vec<String> = (0..6).map(|n| format!("folo/{n}")).collect();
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
        let entries: &[Entry<'_>] = &[("folo/x", &[7; 900], 0o644)];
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
