//! RB-17 step 7's signature tests: valid, invalid and tampered, from the list
//! of releases to the checked artifact. The keys are made for each run.

use std::io::Cursor;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use folo_update::{
    ArtifactVerifier, Channel, InstallType, MARKER_FILE, MAX_MANIFEST_BYTES, ReleaseVersion,
    TrustedKeys, Update, UpdateError, newest, parse_releases,
};
use minisign::{KeyAlgorithm, KeyPair};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

const ARTIFACT: &[u8] = b"the headless archive of 1.2.0";

fn key() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

/// As Tauri writes a public key: the base64 of the `minisign.pub` file.
fn public(key: &KeyPair) -> String {
    STANDARD.encode(key.pk.to_box().unwrap().into_string())
}

fn trust(keys: &[&KeyPair]) -> TrustedKeys {
    let keys: Vec<String> = keys.iter().map(|k| public(k)).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    TrustedKeys::new(&keys).unwrap()
}

/// As Tauri writes a `.sig`: the base64 of the minisign signature.
fn sign(key: &KeyPair, bytes: &[u8]) -> String {
    let signature = minisign::sign(None, &key.sk, Cursor::new(bytes), Some("file:test"), None);
    STANDARD.encode(signature.unwrap().into_string())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, b| {
        write!(text, "{b:02x}").unwrap();
        text
    })
}

fn v(text: &str) -> ReleaseVersion {
    ReleaseVersion::parse(text).unwrap()
}

fn manifest(key: &KeyPair) -> Value {
    json!({
        "format": 1,
        "version": "1.2.0",
        "source_link": "1.4",
        "added_later": {"ignored": true},
        "artifacts": [
            {
                "install_type": "linux-headless",
                "arch": "x86_64",
                "file": "folo_1.2.0_linux_x64.tar.gz",
                "size": ARTIFACT.len(),
                "sha256": hex(&Sha256::digest(ARTIFACT)),
                "signature": sign(key, ARTIFACT),
            },
            {
                "install_type": "one-of-the-future",
                "arch": "riscv64",
                "file": "folo.bin",
                "size": 1,
                "sha256": "0".repeat(64),
                "signature": "",
            },
        ],
    })
}

/// Signs `manifest` and reads it as a stable x86-64 headless Linux node at 1.1.0.
fn read(manifest: &Value, key: &KeyPair) -> Result<Update, UpdateError> {
    let bytes = serde_json::to_vec(manifest).unwrap();
    read_as(
        &bytes,
        &sign(key, &bytes),
        &trust(&[key]),
        "1.1.0",
        InstallType::LinuxHeadless,
        "x86_64",
    )
}

fn read_as(
    bytes: &[u8],
    signature: &str,
    keys: &TrustedKeys,
    current: &str,
    install_type: InstallType,
    arch: &str,
) -> Result<Update, UpdateError> {
    Update::from_manifest(
        bytes,
        signature,
        keys,
        &v("1.2.0"),
        &v(current),
        Channel::Stable,
        install_type,
        arch,
    )
}

#[test]
fn a_signed_release_verifies_from_manifest_to_artifact() {
    let key = key();
    let update = read(&manifest(&key), &key).unwrap();
    assert_eq!(update.version, v("1.2.0"));
    assert_eq!(update.source_link, (1, 4));
    let artifact = update.artifact.unwrap();
    assert_eq!(artifact.file, "folo_1.2.0_linux_x64.tar.gz");
    artifact.verify(ARTIFACT).unwrap();
    // the same in chunks
    let mut verifier = artifact.verifier().unwrap();
    for chunk in ARTIFACT.chunks(7) {
        verifier.update(chunk).unwrap();
    }
    verifier.finish().unwrap();
}

#[test]
fn a_signature_by_the_minisign_tool_verifies() {
    // The published example of minisign-verify, in Tauri's wrapping
    let key = STANDARD.encode(
        "untrusted comment: minisign public key E7620F1842B4E81F\n\
         RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3",
    );
    let signature = STANDARD.encode(
        "untrusted comment: signature from minisign secret key\n\
         RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n\
         trusted comment: timestamp:1556193335\tfile:test\n\
         y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==",
    );
    let keys = TrustedKeys::new(&[&key]).unwrap();
    let read = |bytes: &[u8]| {
        read_as(
            bytes,
            &signature,
            &keys,
            "1.1.0",
            InstallType::Deb,
            "x86_64",
        )
        .unwrap_err()
    };
    // "test" is what it signs: it verifies, and only then fails to be JSON
    assert!(matches!(read(b"test"), UpdateError::BadManifest(_)));
    assert!(matches!(read(b"Test"), UpdateError::BadSignature));
}

#[test]
fn a_tampered_artifact_is_refused() {
    let key = key();
    let artifact = read(&manifest(&key), &key).unwrap().artifact.unwrap();
    for i in [0, ARTIFACT.len() / 2, ARTIFACT.len() - 1] {
        let mut bytes = ARTIFACT.to_vec();
        bytes[i] ^= 1;
        assert!(matches!(
            artifact.verify(&bytes[..]),
            Err(UpdateError::WrongChecksum)
        ));
    }
    assert!(matches!(
        artifact.verify(&ARTIFACT[1..]),
        Err(UpdateError::WrongSize { .. })
    ));
    assert!(matches!(
        artifact.verify(&[][..]),
        Err(UpdateError::WrongSize { .. })
    ));
}

#[test]
fn a_download_that_is_too_long_stops_at_once() {
    let key = key();
    let artifact = read(&manifest(&key), &key).unwrap().artifact.unwrap();
    let mut verifier: ArtifactVerifier<'_> = artifact.verifier().unwrap();
    verifier.update(ARTIFACT).unwrap();
    assert!(matches!(
        verifier.update(b"!"),
        Err(UpdateError::WrongSize { .. })
    ));
    // an endless reader ends too
    assert!(artifact.verify(std::io::repeat(0)).is_err());
}

#[test]
fn the_checksum_and_the_signature_are_both_needed() {
    let key = key();
    // the right checksum with the signature of other bytes
    let mut wrong = manifest(&key);
    wrong["artifacts"][0]["signature"] = sign(&key, b"something else").into();
    let artifact = read(&wrong, &key).unwrap().artifact.unwrap();
    assert!(matches!(
        artifact.verify(ARTIFACT),
        Err(UpdateError::BadSignature)
    ));
    // the right signature with another checksum
    let mut wrong = manifest(&key);
    wrong["artifacts"][0]["sha256"] = "0".repeat(64).into();
    let artifact = read(&wrong, &key).unwrap().artifact.unwrap();
    assert!(matches!(
        artifact.verify(ARTIFACT),
        Err(UpdateError::WrongChecksum)
    ));
    // an artifact signed by a stranger, or not at all
    let mut wrong = manifest(&key);
    wrong["artifacts"][0]["signature"] = sign(&self::key(), ARTIFACT).into();
    assert!(matches!(read(&wrong, &key), Err(UpdateError::UnknownKey)));
    wrong["artifacts"][0]["signature"] = "".into();
    assert!(matches!(
        read(&wrong, &key),
        Err(UpdateError::BadSignatureFormat)
    ));
}

#[test]
fn a_manifest_needs_a_trusted_signature() {
    let (key, stranger) = (key(), key());
    let bytes = serde_json::to_vec(&manifest(&key)).unwrap();
    let read = |bytes: &[u8], signature: &str| {
        read_as(
            bytes,
            signature,
            &trust(&[&key]),
            "1.1.0",
            InstallType::LinuxHeadless,
            "x86_64",
        )
        .unwrap_err()
    };
    assert!(matches!(
        read(&bytes, &sign(&stranger, &bytes)),
        UpdateError::UnknownKey
    ));
    let mut tampered = bytes.clone();
    *tampered.last_mut().unwrap() = b' ';
    assert!(matches!(
        read(&tampered, &sign(&key, &bytes)),
        UpdateError::BadSignature
    ));
    for junk in ["", "junk!", &STANDARD.encode("junk"), &"A".repeat(40_000)] {
        assert!(matches!(
            read(&bytes, junk),
            UpdateError::BadSignatureFormat
        ));
    }
    // a stranger who copies the trusted key's id
    let signature = String::from_utf8(STANDARD.decode(sign(&stranger, &bytes)).unwrap()).unwrap();
    let renamed = with_key_id_of(&signature, &sign(&key, &bytes));
    assert!(matches!(read(&bytes, &renamed), UpdateError::BadSignature));
}

/// `signature` (a minisign text) with the key id of `donor` (in Tauri's form).
fn with_key_id_of(signature: &str, donor: &str) -> String {
    let donor = String::from_utf8(STANDARD.decode(donor).unwrap()).unwrap();
    let id = STANDARD.decode(donor.lines().nth(1).unwrap()).unwrap()[2..10].to_vec();
    let mut lines: Vec<String> = signature.lines().map(str::to_owned).collect();
    let mut packet = STANDARD.decode(&lines[1]).unwrap();
    packet[2..10].copy_from_slice(&id);
    lines[1] = STANDARD.encode(packet);
    STANDARD.encode(lines.join("\n"))
}

#[test]
fn a_changed_trusted_comment_is_refused() {
    let key = key();
    let bytes = serde_json::to_vec(&manifest(&key)).unwrap();
    let text = String::from_utf8(STANDARD.decode(sign(&key, &bytes)).unwrap()).unwrap();
    let signature = STANDARD.encode(text.replace("file:test", "file:best"));
    assert!(matches!(
        read_as(
            &bytes,
            &signature,
            &trust(&[&key]),
            "1.1.0",
            InstallType::Deb,
            "x86_64"
        ),
        Err(UpdateError::BadSignature)
    ));
}

#[test]
fn both_keys_of_a_rotation_are_trusted() {
    let (old, new) = (key(), key());
    let keys = trust(&[&old, &new]);
    for key in [&old, &new] {
        let bytes = serde_json::to_vec(&manifest(key)).unwrap();
        let update = read_as(
            &bytes,
            &sign(key, &bytes),
            &keys,
            "1.1.0",
            InstallType::LinuxHeadless,
            "x86_64",
        );
        update.unwrap().artifact.unwrap().verify(ARTIFACT).unwrap();
    }
}

#[test]
fn without_keys_nothing_is_trusted() {
    assert!(matches!(TrustedKeys::new(&[]), Err(UpdateError::NoKeys)));
    assert!(matches!(
        TrustedKeys::new(&["junk"]),
        Err(UpdateError::BadKey)
    ));
}

#[test]
fn an_old_release_under_a_new_tag_is_refused() {
    let key = key();
    let mut old = manifest(&key);
    old["version"] = "1.0.0".into();
    assert!(matches!(
        read(&old, &key),
        Err(UpdateError::WrongVersion { .. })
    ));
}

#[test]
fn a_manifest_never_downgrades_or_leaves_the_channel() {
    let key = key();
    let bytes = serde_json::to_vec(&manifest(&key)).unwrap();
    for current in ["1.2.0", "1.3.0-beta.1", "2.0.0"] {
        assert!(matches!(
            read_as(
                &bytes,
                &sign(&key, &bytes),
                &trust(&[&key]),
                current,
                InstallType::LinuxHeadless,
                "x86_64"
            ),
            Err(UpdateError::NotEligible(_))
        ));
    }
    let mut beta = manifest(&key);
    beta["version"] = "1.2.0-beta.1".into();
    let bytes = serde_json::to_vec(&beta).unwrap();
    let on = |channel| {
        Update::from_manifest(
            &bytes,
            &sign(&key, &bytes),
            &trust(&[&key]),
            &v("1.2.0-beta.1"),
            &v("1.1.0"),
            channel,
            InstallType::LinuxHeadless,
            "x86_64",
        )
    };
    assert!(matches!(
        on(Channel::Stable),
        Err(UpdateError::NotEligible(_))
    ));
    assert!(on(Channel::Beta).is_ok());
}

#[test]
fn a_signed_manifest_still_keeps_the_rules() {
    let key = key();
    let broken = |path: &str, value: Value| {
        let mut manifest = manifest(&key);
        *manifest.pointer_mut(path).unwrap() = value;
        matches!(read(&manifest, &key), Err(UpdateError::BadManifest(_)))
    };
    assert!(broken("/format", 2.into()));
    assert!(broken("/source_link", "one".into()));
    assert!(broken("/artifacts", json!({})));
    assert!(broken("/artifacts/0/file", "../folo".into()));
    assert!(broken("/artifacts/0/size", 0.into()));
    assert!(broken("/artifacts/0/size", (3_u64 << 30).into()));
    assert!(broken("/artifacts/0/size", (-1).into()));
    assert!(broken("/artifacts/0/sha256", "abc".into()));
    // the same install type and architecture twice
    let mut twice = manifest(&key);
    let entry = twice["artifacts"][0].clone();
    twice["artifacts"].as_array_mut().unwrap().push(entry);
    assert!(matches!(
        read(&twice, &key),
        Err(UpdateError::BadManifest(_))
    ));
    // too long, whatever it says
    let long = vec![b' '; MAX_MANIFEST_BYTES + 1];
    assert!(matches!(
        read_as(
            &long,
            "",
            &trust(&[&key]),
            "1.1.0",
            InstallType::Deb,
            "x86_64"
        ),
        Err(UpdateError::BadManifest(_))
    ));
}

#[test]
fn each_install_gets_its_own_artifact_or_is_only_told() {
    let key = key();
    let bytes = serde_json::to_vec(&manifest(&key)).unwrap();
    let read = |install_type, arch| {
        read_as(
            &bytes,
            &sign(&key, &bytes),
            &trust(&[&key]),
            "1.1.0",
            install_type,
            arch,
        )
    };
    for (install_type, arch) in [
        (InstallType::LinuxHeadless, "aarch64"),
        (InstallType::AppImage, "x86_64"),
    ] {
        assert!(matches!(
            read(install_type, arch),
            Err(UpdateError::NoArtifact { .. })
        ));
    }
    for told in [
        InstallType::Deb,
        InstallType::Rpm,
        InstallType::Aur,
        InstallType::Docker,
    ] {
        assert!(!told.updates_itself());
        assert!(read(told, "x86_64").unwrap().artifact.is_none());
    }
}

#[test]
fn the_marker_names_the_install_type() {
    for install_type in InstallType::ALL {
        for end in ["", "\n", "\r\n"] {
            let text = format!("{}{end}", install_type.id());
            assert_eq!(InstallType::parse(&text).unwrap(), install_type);
        }
    }
    for bad in ["", "Deb", " deb", "msi"] {
        assert!(matches!(
            InstallType::parse(bad),
            Err(UpdateError::BadMarker(_))
        ));
    }
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("marker-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    assert_eq!(InstallType::beside(&folder).unwrap(), None);
    std::fs::write(folder.join(MARKER_FILE), "appimage\n").unwrap();
    assert_eq!(
        InstallType::beside(&folder).unwrap(),
        Some(InstallType::AppImage)
    );
    std::fs::write(folder.join(MARKER_FILE), "x".repeat(10_000)).unwrap();
    assert!(InstallType::beside(&folder).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_newest_complete_release_of_the_channel_is_picked() {
    let release = |tag: &str, draft: bool, files: &[&str]| {
        let assets: Vec<Value> = files
            .iter()
            .map(|name| json!({"name": name, "browser_download_url": format!("https://example.test/{tag}/{name}")}))
            .collect();
        json!({"tag_name": tag, "draft": draft, "prerelease": false, "assets": assets})
    };
    let both = &["folo-update.json", "folo-update.json.sig"][..];
    let releases = json!([
        release("v0.9.0-legacy", false, both),
        release("v1.10.0-beta.2", false, both),
        release("v1.9.0", false, both),
        release("v1.10.0-beta.10", false, both),
        release("v1.9.2", false, &both[..1]),
        release("v1.9.1", false, both),
        release("v3.0.0", true, both),
        release("nightly", false, both),
    ]);
    let releases = parse_releases(&serde_json::to_vec(&releases).unwrap()).unwrap();
    let pick = |channel, current: &str| {
        newest(&releases, channel, &v(current)).map(|r| r.version.to_string())
    };
    assert_eq!(pick(Channel::Stable, "1.0.0").as_deref(), Some("1.9.1"));
    assert_eq!(
        pick(Channel::Beta, "1.0.0").as_deref(),
        Some("1.10.0-beta.10")
    );
    assert_eq!(pick(Channel::Stable, "1.9.1"), None);
    assert_eq!(pick(Channel::Beta, "1.10.0"), None);
    assert_eq!(
        releases[1]
            .asset("folo-update.json")
            .unwrap()
            .browser_download_url,
        "https://example.test/v1.9.0/folo-update.json"
    );
    assert!(parse_releases(b"{\"message\": \"rate limited\"}").is_err());
}
