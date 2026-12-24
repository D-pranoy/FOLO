//! What the tests share: signed updates, archives and installs in temporary
//! folders. The keys are made for each update and thrown away.
//! `tests/*.rs` include this file too, so it uses nothing of the crate.

#![allow(dead_code)] // each test program uses another part

use std::fs;
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folo_update::{Channel, InstallType, ReleaseVersion, TrustedKeys, Update};
use minisign::{KeyAlgorithm, KeyPair};
use sha2::{Digest as _, Sha256};

/// A folder of the test's own, removed at its end.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "folo-apply-{}-{nanos}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl std::ops::Deref for Folder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Holds `folo.lock` as a node does (`folo-node/src/lock.rs`).
pub fn home_lock(home: &Path) -> fs::File {
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.share_mode(1); // FILE_SHARE_READ
    }
    let file = options.open(home.join("folo.lock")).unwrap();
    #[cfg(unix)]
    file.try_lock().unwrap();
    file
}

pub fn v(text: &str) -> ReleaseVersion {
    ReleaseVersion::parse(text).unwrap()
}

pub fn key() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

pub fn trust(key: &KeyPair) -> TrustedKeys {
    let key = STANDARD.encode(key.pk.to_box().unwrap().into_string());
    TrustedKeys::new(&[&key]).unwrap()
}

/// As Tauri writes a `.sig`.
pub fn sign(key: &KeyPair, bytes: &[u8]) -> String {
    let signature = minisign::sign(None, &key.sk, Cursor::new(bytes), Some("file:test"), None);
    STANDARD.encode(signature.unwrap().into_string())
}

/// What a manifest says about an artifact, each part of other bytes if a
/// test wants so.
pub struct Claims<'a> {
    pub size: usize,
    pub sha256_of: &'a [u8],
    pub signature_of: &'a [u8],
}

impl<'a> Claims<'a> {
    pub fn of(bytes: &'a [u8]) -> Self {
        Self {
            size: bytes.len(),
            sha256_of: bytes,
            signature_of: bytes,
        }
    }
}

pub fn file_name(install_type: InstallType) -> &'static str {
    match install_type {
        InstallType::WindowsInstaller => "FOLO_x64-setup.exe",
        InstallType::WindowsPortable => "FOLO_x64-portable.zip",
        InstallType::WindowsHeadless => "folo_windows_x64.zip",
        InstallType::AppImage => "FOLO_x64.AppImage",
        _ => "folo_linux_x64.tar.gz",
    }
}

/// A manifest of `version` with one artifact, and its signature.
pub fn manifest(
    key: &KeyPair,
    version: &str,
    install_type: InstallType,
    claims: &Claims<'_>,
) -> (Vec<u8>, String) {
    let sha256 = Sha256::digest(claims.sha256_of)
        .iter()
        .fold(String::new(), |text, byte| format!("{text}{byte:02x}"));
    let manifest = serde_json::to_vec(&serde_json::json!({
        "format": 1,
        "version": version,
        "source_link": "1.4",
        "artifacts": [{
            "install_type": install_type.id(),
            "arch": "x86_64",
            "file": file_name(install_type),
            "size": claims.size,
            "sha256": sha256,
            "signature": sign(key, claims.signature_of),
        }],
    }))
    .unwrap();
    let signature = sign(key, &manifest);
    (manifest, signature)
}

/// An update from a signed manifest, for an x86-64 node at 1.1.0.
pub fn claimed(install_type: InstallType, version: &str, claims: &Claims<'_>) -> Update {
    let key = key();
    let (manifest, signature) = manifest(&key, version, install_type, claims);
    Update::from_manifest(
        &manifest,
        &signature,
        &trust(&key),
        &v(version),
        &v("1.1.0"),
        Channel::Stable,
        install_type,
        "x86_64",
    )
    .unwrap()
}

pub fn update(install_type: InstallType, version: &str, bytes: &[u8]) -> Update {
    claimed(install_type, version, &Claims::of(bytes))
}

/// Bytes that don't repeat, so a piece in the wrong place is noticed.
pub fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

pub type Entry<'a> = (&'a str, &'a [u8], u32);

pub fn zip(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes, mode) in entries {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(*mode);
        if name.ends_with('/') {
            writer.add_directory(*name, options).unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

/// One tar entry with any name and type: the library's own builder refuses
/// the bad ones.
pub fn tar_entry(name: &str, kind: tar::EntryType, bytes: &[u8], mode: u32) -> Vec<u8> {
    let mut header = tar::Header::new_gnu();
    header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_size(bytes.len() as u64);
    if matches!(kind, tar::EntryType::Symlink | tar::EntryType::Link) {
        // For a link, `bytes` is where it leads
        header.as_old_mut().linkname[..bytes.len()].copy_from_slice(bytes);
        header.set_size(0);
    }
    header.set_cksum();
    let mut entry = header.as_bytes().to_vec();
    if header.size().unwrap() > 0 {
        entry.extend_from_slice(bytes);
    }
    entry.resize(entry.len().next_multiple_of(512), 0);
    entry
}

pub fn gzip(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for part in parts {
        writer.write_all(part).unwrap();
    }
    writer.write_all(&[0; 1024]).unwrap();
    writer.finish().unwrap()
}

pub fn tar_gz(entries: &[Entry<'_>]) -> Vec<u8> {
    let parts: Vec<_> = entries
        .iter()
        .map(|(name, bytes, mode)| {
            let kind = if name.ends_with('/') {
                tar::EntryType::Directory
            } else {
                tar::EntryType::Regular
            };
            tar_entry(name, kind, bytes, *mode)
        })
        .collect();
    gzip(&parts)
}

pub const PROGRAM: &str = if cfg!(windows) { "folo.exe" } else { "folo" };

/// The one folder in the archive: its name without the suffix.
pub fn wrapper(install_type: InstallType) -> &'static str {
    let file = file_name(install_type);
    file.strip_suffix(".tar.gz")
        .or_else(|| file.strip_suffix(".zip"))
        .unwrap()
}

/// An archive as `scripts/archives.py` makes them: one folder with the
/// version's files in it, and no entries for folders. `program` is the node.
pub fn package(install_type: InstallType, program: &[u8]) -> Vec<u8> {
    archive(install_type, "", program, &[])
}

/// The same for a first install too: the launcher, its state, and the
/// version's files in `versions/<version>`.
pub fn first_install(install_type: InstallType, version: &str, program: &[u8]) -> Vec<u8> {
    let top = format!("{}/", wrapper(install_type));
    let (launcher, state) = (format!("{top}{PROGRAM}"), format!("{top}launcher.json"));
    let more: &[Entry<'_>] = &[
        (&launcher, b"a newer launcher", 0o755),
        (&state, b"{}", 0o644),
    ];
    archive(install_type, &format!("versions/{version}/"), program, more)
}

fn archive(install_type: InstallType, below: &str, program: &[u8], more: &[Entry<'_>]) -> Vec<u8> {
    let at = |name: &str| format!("{}/{below}{name}", wrapper(install_type));
    let (exe, marker, library, portable) = (
        at(PROGRAM),
        at("install-type"),
        at("lib/engine.bin"),
        at("portable.ini"),
    );
    let content = format!("{}\n", install_type.id());
    let mut entries: Vec<Entry<'_>> = vec![
        (&library, b"the engine", 0o644),
        (&exe, program, 0o755),
        (&marker, content.as_bytes(), 0o644),
    ];
    if install_type == InstallType::WindowsPortable && below.is_empty() {
        entries.push((&portable, b"", 0o644));
    }
    entries.extend(more);
    if install_type == InstallType::LinuxHeadless {
        tar_gz(&entries)
    } else {
        zip(&entries)
    }
}

/// An archive install at 1.1.0 in `root`. Returns the node's executable.
pub fn archive_install(root: &Path, install_type: InstallType) -> PathBuf {
    let folder = root.join("versions").join("1.1.0");
    fs::create_dir_all(&folder).unwrap();
    fs::write(root.join(PROGRAM), "the launcher").unwrap();
    fs::write(folder.join("install-type"), install_type.id()).unwrap();
    let program = folder.join(PROGRAM);
    fs::write(&program, "the old node").unwrap();
    make_executable(&program);
    write_state(root, &serde_json::json!({"current": "1.1.0"}));
    program
}

pub fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let _ = path;
}

/// Writes `launcher.json`: `members` and the ones every file has.
pub fn write_state(root: &Path, members: &serde_json::Value) {
    let mut state = serde_json::json!({"format": 1, "program": PROGRAM});
    for (name, value) in members.as_object().unwrap() {
        state[name] = value.clone();
    }
    fs::write(root.join("launcher.json"), state.to_string()).unwrap();
}

pub fn read_state(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(root.join("launcher.json")).unwrap()).unwrap()
}
