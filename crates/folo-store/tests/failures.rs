//! What the store does when things go wrong: a write that is interrupted or
//! fails partway, a file that is damaged, a disk with no room
//! (docs/specs/config-model.md#documents).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use folo_store::{Doc, SAVE_DELAY, Store, StoreError, files, read_secrets, write_secrets};
use serde_json::{Value, json};

/// Set in a child process of this test binary, to the folder it works in.
const CHILD: &str = "FOLO_STORE_TEST_CHILD";

/// A fresh folder under the system's temporary folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("folo-store-fail-{}", folo_store::new_id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// xorshift64*: the same damage on every run, so a failure can be repeated.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % limit.max(1) as u64).unwrap()
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn some_zones() -> Value {
    json!({"zones": [
        {"id": "z1", "name": "Desk", "beat_offset_ms": 40, "ambient": {"level": 0.5}},
        {"id": "z2", "name": "Shelf ☀", "bounds": {"z": 2.0}},
    ]})
}

/// The files of a data folder with two zones, a provider and an identity.
fn filled() -> TempDir {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).unwrap();
    store.replace(Doc::Zones, &some_zones()).unwrap();
    store
        .replace(
            Doc::Providers,
            &json!({"providers": [{"kind": "hyperion"}]}),
        )
        .unwrap();
    for doc in [Doc::Show, Doc::Sources, Doc::Clients] {
        store.replace(doc, &json!({})).unwrap();
    }
    store.close().unwrap();
    write_secrets(
        &dir.0,
        &json!({"identity": {"public_key": "pk", "private_key": "sk"}}),
        "abcd1234",
    )
    .unwrap();
    dir
}

const FILES: [&str; 6] = [
    "zones.json",
    "show.json",
    "providers.json",
    "sources.json",
    "clients.json",
    "secrets.json",
];

/// Reads `file` the way the node does at start.
fn load(dir: &Path, file: &str) -> Result<(), StoreError> {
    if file == "secrets.json" {
        read_secrets(dir).map(drop)
    } else {
        Store::open(dir).map(drop)
    }
}

/// `bytes` in place of `file` are either read or refused, and never changed.
fn read_or_refused(dir: &Path, file: &str, bytes: &[u8]) -> bool {
    let path = dir.join(file);
    fs::write(&path, bytes).unwrap();
    let result = load(dir, file);
    assert_eq!(
        fs::read(&path).unwrap(),
        bytes,
        "{file} was changed by reading it"
    );
    match result {
        Ok(()) => true,
        Err(error @ StoreError::Structural { .. }) => {
            assert!(error.to_string().contains(file), "{error}");
            false
        }
        Err(error) => panic!("{file}: {error}"),
    }
}

// ----------------------------------------------------------------- damage

#[test]
fn a_file_cut_short_anywhere_is_refused_and_left_as_it_is() {
    let dir = filled();
    for file in FILES {
        let whole = fs::read(dir.0.join(file)).unwrap();
        // Without only its final newline the document is still whole
        for length in 0..whole.len() - 1 {
            assert!(
                !read_or_refused(&dir.0, file, &whole[..length]),
                "{file} cut to {length} bytes was read"
            );
        }
        assert!(read_or_refused(&dir.0, file, &whole));
    }
}

#[test]
fn a_file_of_zeros_or_noise_is_refused() {
    // Zeros are what some file systems leave after a power cut
    let dir = filled();
    let mut rng = Rng(0x0051_0e5d);
    for file in FILES {
        let length = fs::read(dir.0.join(file)).unwrap().len();
        assert!(!read_or_refused(&dir.0, file, &vec![0; length]));
        let noise: Vec<u8> = (0..length).map(|_| rng.next().to_le_bytes()[0]).collect();
        assert!(!read_or_refused(&dir.0, file, &noise));
        let deep = "[".repeat(100_000);
        assert!(!read_or_refused(&dir.0, file, deep.as_bytes()));
        fs::remove_file(dir.0.join(file)).unwrap();
    }
}

#[test]
fn randomly_damaged_files_never_stop_the_process() {
    // Pieces that are likely to leave valid JSON with a value out of place
    const PIECES: [&str; 14] = [
        "null",
        "true",
        "-1",
        "0",
        "1e400",
        "-1e400",
        "18446744073709551616",
        "\"\"",
        "\"..\"",
        "{}",
        "[]",
        ",",
        "}",
        "\u{fffd}",
    ];
    let dir = filled();
    let mut rng = Rng(0x00da_4a6e);
    for file in FILES {
        let whole = fs::read(dir.0.join(file)).unwrap();
        for _ in 0..600 {
            let mut bytes = whole.clone();
            for _ in 0..=rng.below(3) {
                if bytes.is_empty() {
                    break;
                }
                let at = rng.below(bytes.len());
                let end = (at + rng.below(12)).min(bytes.len());
                match rng.below(4) {
                    0 => bytes[at] ^= 1 << rng.below(8),
                    1 => drop(bytes.drain(at..end)),
                    2 => {
                        let piece = PIECES[rng.below(PIECES.len())];
                        drop(bytes.splice(at..end, piece.bytes()));
                    }
                    _ => {
                        let from = rng.below(bytes.len());
                        let copy = bytes[from..(from + 40).min(bytes.len())].to_vec();
                        drop(bytes.splice(at..at, copy));
                    }
                }
            }
            read_or_refused(&dir.0, file, &bytes);
        }
        fs::write(dir.0.join(file), &whole).unwrap();
    }
}

#[test]
fn a_damaged_file_is_not_overwritten_by_reload_or_close() {
    let dir = filled();
    let store = Store::open(&dir.0).unwrap();
    let before = store.get(Doc::Zones);
    let path = dir.0.join("zones.json");
    fs::write(&path, b"{\"zones\": [").unwrap();
    assert!(matches!(store.reload(), Err(StoreError::Structural { .. })));
    assert_eq!(store.get(Doc::Zones), before);
    store.close().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"{\"zones\": [");
}

// ------------------------------------------------------- interrupted writes

#[test]
fn a_half_written_temporary_file_is_ignored() {
    let dir = filled();
    let zones = fs::read(dir.0.join("zones.json")).unwrap();
    fs::write(dir.0.join(".zones.json.0badc0de.tmp"), &zones[..20]).unwrap();
    fs::write(dir.0.join(".secrets.json.0badc0de.tmp"), b"{").unwrap();
    let store = Store::open(&dir.0).unwrap();
    assert_eq!(store.get(Doc::Zones)["zones"][0]["name"], "Desk");
    assert_eq!(
        read_secrets(&dir.0).unwrap()["identity"]["public_key"],
        "pk"
    );
    store.replace(Doc::Zones, &json!({})).unwrap();
    store.close().unwrap();
    let store = Store::open(&dir.0).unwrap();
    assert_eq!(store.get(Doc::Zones)["zones"], json!([]));
}

fn payload(byte: u8) -> Vec<u8> {
    vec![byte; 256 * 1024]
}

/// Run in a child process: writes one file over and over until killed.
#[test]
fn child_writes_until_killed() {
    let Some(dir) = std::env::var_os(CHILD).map(PathBuf::from) else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    for byte in (*b"ba").into_iter().cycle() {
        // A failure here (a scanner holding the file) only means fewer writes
        let _ = files::write_atomic(&dir.join("target"), &payload(byte), false);
        let _ = fs::write(dir.join("running"), b"");
        if Instant::now() > deadline {
            return;
        }
    }
}

fn child(test: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test, "--nocapture"]);
    command
}

#[test]
fn a_process_killed_while_writing_leaves_the_old_file_or_the_new_one() {
    let mut rng = Rng(0x0000_c4a5);
    for round in 0..25 {
        let dir = TempDir::new();
        files::write_atomic(&dir.0.join("target"), &payload(b'a'), false).unwrap();
        let mut writer = child("child_writes_until_killed")
            .env(CHILD, &dir.0)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !dir.0.join("running").exists() {
            if let Some(status) = writer.try_wait().unwrap() {
                panic!("round {round}: the writer stopped at once: {status}");
            }
            assert!(
                Instant::now() < deadline,
                "round {round}: the writer never started"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_micros(rng.next() % 20_000));
        writer.kill().unwrap();
        writer.wait().unwrap();
        let left = fs::read(dir.0.join("target")).unwrap();
        assert!(
            left == payload(b'a') || left == payload(b'b'),
            "round {round}: {} bytes left",
            left.len()
        );
    }
}

// ---------------------------------------------------------- failed writes

/// A folder where `file` should be makes its replacement fail, on every
/// platform and for every user.
fn block(dir: &Path, file: &str) {
    let path = dir.join(file);
    let _ = fs::remove_file(&path);
    fs::create_dir_all(path.join("in-the-way")).unwrap();
}

fn unblock(dir: &Path, file: &str) {
    fs::remove_dir_all(dir.join(file)).unwrap();
}

#[test]
fn a_failed_write_keeps_the_change_and_writes_the_other_documents() {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).unwrap();
    block(&dir.0, "zones.json");
    store.replace(Doc::Zones, &some_zones()).unwrap();
    store.replace(Doc::Show, &json!({})).unwrap();
    let error = store.flush().expect_err("zones.json can't be replaced");
    assert!(matches!(error, StoreError::Io { .. }), "{error}");
    assert!(error.to_string().contains("zones.json"), "{error}");
    assert_eq!(store.get(Doc::Zones)["zones"][0]["name"], "Desk");
    // The other document was written, and no temporary file is left
    assert_eq!(names(&dir.0), ["show.json", "zones.json"]);
    assert!(dir.0.join("show.json").is_file());
    unblock(&dir.0, "zones.json");
    store.flush().unwrap();
    let written = folo_store::read(&dir.0, Doc::Zones).unwrap();
    assert_eq!(written["zones"][0]["name"], "Desk");
    store.close().unwrap();
}

#[test]
fn a_failed_write_is_tried_again_without_another_change() {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).unwrap();
    block(&dir.0, "zones.json");
    store.replace(Doc::Zones, &some_zones()).unwrap();
    std::thread::sleep(SAVE_DELAY * 3);
    unblock(&dir.0, "zones.json");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dir.0.join("zones.json").is_file() {
        assert!(Instant::now() < deadline, "never tried again");
        std::thread::sleep(Duration::from_millis(100));
    }
    store.close().unwrap();
}

#[test]
fn closing_reports_a_write_that_fails() {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).unwrap();
    block(&dir.0, "zones.json");
    store.replace(Doc::Zones, &some_zones()).unwrap();
    assert!(matches!(store.close(), Err(StoreError::Io { .. })));
    assert_eq!(names(&dir.0), ["zones.json"]);
}

#[test]
fn a_failed_secrets_write_leaves_no_copy_of_the_secrets() {
    let dir = TempDir::new();
    block(&dir.0, "secrets.json");
    let result = write_secrets(&dir.0, &json!({}), "abcd1234");
    assert!(matches!(result, Err(StoreError::Io { .. })));
    assert_eq!(names(&dir.0), ["secrets.json"]);
}

#[test]
fn a_data_folder_that_is_a_file_is_an_error() {
    let dir = TempDir::new();
    let path = dir.0.join("data");
    fs::write(&path, b"not a folder").unwrap();
    assert!(files::write_atomic(&path.join("zones.json"), b"{}", false).is_err());
    assert!(write_secrets(&path, &json!({}), "abcd1234").is_err());
    assert_eq!(fs::read(&path).unwrap(), b"not a folder");
}

// ------------------------------------------------------------- full disk

/// Run in a child process whose files may not grow past a few hundred bytes,
/// so every write fails partway, as it does on a full disk.
#[cfg(unix)]
#[test]
fn child_writes_with_no_room() {
    let Some(dir) = std::env::var_os(CHILD).map(PathBuf::from) else {
        return;
    };
    let zones = fs::read(dir.join("zones.json")).unwrap();
    let secrets = fs::read(dir.join("secrets.json")).unwrap();
    let before = names(&dir);

    let store = Store::open(&dir).unwrap();
    let many: Vec<Value> = (0..40)
        .map(|i| json!({"name": format!("Zone {i}")}))
        .collect();
    store.replace(Doc::Zones, &json!({"zones": many})).unwrap();
    assert!(matches!(store.flush(), Err(StoreError::Io { .. })));
    assert_eq!(store.get(Doc::Zones)["zones"].as_array().unwrap().len(), 40);
    assert!(matches!(store.close(), Err(StoreError::Io { .. })));

    let key = "k".repeat(128);
    let providers: serde_json::Map<String, Value> = (0..10)
        .map(|i| (format!("p{i}"), json!({"app_key": key})))
        .collect();
    let result = write_secrets(&dir, &json!({"providers": providers}), "abcd1234");
    assert!(matches!(result, Err(StoreError::Io { .. })), "{result:?}");

    assert_eq!(fs::read(dir.join("zones.json")).unwrap(), zones);
    assert_eq!(fs::read(dir.join("secrets.json")).unwrap(), secrets);
    assert_eq!(names(&dir), before, "a partial file was left");
    fs::write(dir.join("done"), b"").unwrap_or_default();
}

#[cfg(unix)]
#[test]
fn a_full_disk_leaves_the_old_files_and_no_partial_ones() {
    let dir = filled();
    // Ignoring SIGXFSZ turns a write past the limit into an error
    let status = Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 1; exec \"$0\" \"$@\""])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "child_writes_with_no_room", "--nocapture"])
        .env(CHILD, &dir.0)
        .status()
        .unwrap();
    assert!(status.success(), "{status}");
    assert!(dir.0.join("done").exists(), "the child did not run");
}
