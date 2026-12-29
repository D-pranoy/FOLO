//! The photosensitivity warning (ADR-0049, proposed): the node keeps the
//! answer in `flash-warning.json`, and a controller holds its light output
//! until there is one. With it goes the choice to limit flashes in every
//! zone, which nothing here ever takes from a zone (ADR-0033 D6).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::extract::State as Shared;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use folo_store::{Doc, StoreError, files};
use serde_json::{Value, json};

use crate::access::unix_now;
use crate::api;
use crate::cli::{EXIT_FAILED, EXIT_NOT_HERE, EXIT_OK, LocationArgs};
use crate::node::Node;
use crate::server::error;
use crate::status::{place_for, port_of};
use crate::{client, lock};

/// Its file in the data folder.
pub const FILE: &str = "flash-warning.json";
const PATH: &str = "/api/v1/system/flash-warning";

/// The warning, word for word as ADR-0033 D5 has it.
pub const WARNING: &str = "Photosensitivity warning. Lights driven by FOLO can flash quickly and in \
    patterns. For a small number of people, flashing lights can trigger seizures, including in \
    people with no history of epilepsy. Stop using FOLO and see a doctor if you or anyone watching \
    feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation or \
    loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a \
    doctor before use, and turn on the flash limiter, which keeps large brightness changes to 3 a \
    second or fewer.";

/// Where the warning stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Unanswered: a controller drives no light.
    Held,
    /// Unanswered, and nothing is held: the demo's home only (D19).
    Demo,
    Answered,
}

/// What the file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Answer {
    stage: Stage,
    /// The flash limiter was chosen for all zones, those added later included.
    limiter: bool,
    /// Unix seconds; 0 before the first answer.
    answered_at: u64,
}

impl Answer {
    const fn none(stage: Stage) -> Self {
        Self {
            stage,
            limiter: false,
            answered_at: 0,
        }
    }

    /// `None` for anything the node doesn't write itself.
    fn of(value: &Value) -> Option<Self> {
        let stage = match value["state"].as_str()? {
            "held" => Stage::Held,
            "demo" => Stage::Demo,
            "answered" => Stage::Answered,
            _ => return None,
        };
        Some(Self {
            stage,
            limiter: value["limiter"].as_bool()?,
            answered_at: value["answered_at"].as_u64()?,
        })
    }

    fn write(self, data: &Path) -> io::Result<()> {
        let state = match self.stage {
            Stage::Held => "held",
            Stage::Demo => "demo",
            Stage::Answered => "answered",
        };
        let value =
            json!({"state": state, "limiter": self.limiter, "answered_at": self.answered_at});
        files::write_atomic(&data.join(FILE), &folo_store::encode(&value), false)
    }

    /// The contract's `FlashWarning`. Only a controller drives lights (D18).
    fn view(self, controller: bool) -> Value {
        json!({
            "answered": self.stage == Stage::Answered,
            "held": controller && self.stage == Stage::Held,
            "limiter": self.limiter,
            "answered_at": self.answered_at,
        })
    }
}

/// The file's answer, `None` without a file: nobody has answered, on a new home as on one from
/// before there was such a file (D6, D7).
fn read(data: &Path) -> Result<Option<Answer>, String> {
    let path = data.join(FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .ok()
            .and_then(|value| Answer::of(&value))
            .map(Some)
            .ok_or_else(|| format!("{} isn't an answer", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Makes a home whose light output isn't held, though nobody has answered:
/// the demo's, which has simulated devices only (D19).
#[cfg(any(feature = "demo", test))]
pub(crate) fn seed_demo(data: &Path) -> io::Result<()> {
    Answer::none(Stage::Demo).write(data)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The running node's side of the warning.
pub struct FlashWarning {
    data: PathBuf,
    controller: bool,
    now: Mutex<Answer>,
    /// Held over a whole answer, and over a restore.
    answering: Mutex<()>,
    /// Counts the answers since the start, for the live channel.
    changes: AtomicU64,
}

impl FlashWarning {
    /// Reads the file in `data`. One that can't be read, or isn't there,
    /// holds the light output (D4).
    #[must_use]
    pub fn open(data: &Path, role: &str) -> Self {
        let controller = role == "controller";
        let answer = match read(data) {
            Ok(answer) => answer.unwrap_or(Answer::none(Stage::Held)),
            Err(why) => {
                log::error!("the answer to the photosensitivity warning can't be read: {why}");
                Answer::none(Stage::Held)
            }
        };
        if controller && answer.stage == Stage::Held {
            log::warn!(
                "light output is off until the photosensitivity warning is answered, once on every \
                 setup: open FOLO in a browser, or run `folo flash-warning`"
            );
        }
        Self {
            data: data.to_path_buf(),
            controller,
            now: Mutex::new(answer),
            answering: Mutex::default(),
            changes: AtomicU64::new(0),
        }
    }

    /// Whether the light output waits for the answer.
    #[must_use]
    pub fn held(&self) -> bool {
        self.controller && locked(&self.now).stage == Stage::Held
    }

    /// Whether a zone that is added gets the flash limiter (D9).
    #[must_use]
    pub fn limits_new_zones(&self) -> bool {
        locked(&self.now).limiter
    }

    /// The contract's `FlashWarning`.
    #[must_use]
    pub fn view(&self) -> Value {
        locked(&self.now).view(self.controller)
    }

    /// How often it was answered since the start.
    #[must_use]
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }

    /// Keeps answers out while a restore replaces the zones.
    pub(crate) fn no_answers(&self) -> MutexGuard<'_, ()> {
        locked(&self.answering)
    }
}

/// Answers the warning. The zones are limited and saved before the answer
/// is, and the output is released last (D9): the output task looks at
/// [`FlashWarning::held`] before it reads the zones.
///
/// # Errors
///
/// When the zones or the answer can't be saved. The output stays as it was;
/// zones that were limited stay so.
fn answer(node: &Node, limiter: bool) -> Result<Value, StoreError> {
    let warning = &node.flash_warning;
    let _turn = locked(&warning.answering);
    let before = *locked(&warning.now);
    let result = if limiter {
        // First, so that a zone added meanwhile is limited one way or the other
        locked(&warning.now).limiter = true;
        limit_all(node)
    } else {
        Ok(())
    };
    let next = Answer {
        stage: Stage::Answered,
        limiter,
        answered_at: unix_now(),
    };
    let saved = result.and_then(|()| {
        next.write(&warning.data).map_err(|error| StoreError::Io {
            file: warning.data.join(FILE),
            error,
        })
    });
    *locked(&warning.now) = if saved.is_ok() { next } else { before };
    saved?;
    warning.changes.fetch_add(1, Ordering::AcqRel);
    log::info!(
        "the photosensitivity warning is answered: the flash limiter is {}",
        if limiter {
            "on in every zone"
        } else {
            "left as each zone has it"
        }
    );
    Ok(warning.view())
}

/// Why the zones weren't written.
enum Unwritten {
    AllLimited,
    Failed(StoreError),
}

impl From<StoreError> for Unwritten {
    fn from(error: StoreError) -> Self {
        Self::Failed(error)
    }
}

/// Turns the limiter on in every zone, and saves the zones.
fn limit_all(node: &Node) -> Result<(), StoreError> {
    let written = node.store.update(Doc::Zones, |zones| {
        let mut next = zones.clone();
        if limit(&mut next, |_| true) {
            Ok(next)
        } else {
            Err(Unwritten::AllLimited)
        }
    });
    match written {
        Ok(_) => api::written(node, Doc::Zones),
        Err(Unwritten::AllLimited) => {}
        Err(Unwritten::Failed(error)) => return Err(error),
    }
    // Zones limited a moment ago may wait to be written still
    node.store.save(Doc::Zones)
}

/// Turns the limiter on in the zones `wanted` picks; whether one was off.
fn limit(zones: &mut Value, wanted: impl Fn(&Value) -> bool) -> bool {
    let mut changed = false;
    for zone in zones["zones"].as_array_mut().into_iter().flatten() {
        if zone["flash_limiter"]["enabled"] != true && wanted(zone) {
            zone["flash_limiter"] = json!({"enabled": true});
            changed = true;
        }
    }
    changed
}

/// Keeps `next`, which replaces the zones `now`, from turning a limiter off
/// (D14, D15): a zone that is limited now stays so, and one that isn't there
/// now is limited when `all` was chosen. Whether that changed anything.
pub(crate) fn keep_limiters(now: &Value, all: bool, next: &mut Value) -> bool {
    limit(next, |zone| {
        let mut same = now["zones"].as_array().into_iter().flatten();
        same.find(|own| own["id"] == zone["id"])
            .map_or(all, |own| own["flash_limiter"]["enabled"] == true)
    })
}

/// Runs `migrate`, which replaces the documents in `data`, with the light output held (D15): it
/// is held on disk before anything is written, and the answer is put back once the imported zones
/// are limited and saved. Whatever ends the import before that leaves the output held. So does a
/// limiter of the replaced zones that can't be read: the zones are imported then, and what to
/// tell the person is returned.
///
/// # Errors
///
/// What `migrate` returns, or when a file can't be written.
pub(crate) fn around_import(
    data: &Path,
    migrate: impl FnOnce() -> Result<(), String>,
) -> Result<Option<String>, String> {
    // Without one that can be read, the output is held already
    let answer = read(data).ok().flatten();
    let release = |answer: Option<Answer>| match answer {
        Some(answer) if answer.stage != Stage::Held => answer
            .write(data)
            .map_err(|e| format!("{FILE} can't be written: {e}")),
        _ => Ok(()),
    };
    let written = zones_file(data);
    let (before, all_known) = limiters_before(data, written.as_deref());
    if let Some(answer) = answer.filter(|answer| answer.stage != Stage::Held) {
        let held = Answer {
            stage: Stage::Held,
            ..answer
        };
        held.write(data)
            .map_err(|e| format!("nothing is imported: {FILE} can't be written: {e}"))?;
    }
    let imported = migrate();
    if let Err(why) = imported {
        // It never came to the zones, so the answer is still about them
        if written.is_some() && zones_file(data) == written {
            release(answer)?;
            return Err(why);
        }
        return Err(still_held(&why));
    }
    let all = answer.is_some_and(|answer| answer.limiter);
    limit_imported(&before, all, data).map_err(|why| still_held(&why))?;
    if !all_known {
        return Ok(Some(still_held(
            "the zones there were can't be read, so which of them had the flash limiter on isn't known",
        )));
    }
    release(answer).map_err(|why| still_held(&why))?;
    Ok(None)
}

/// The zones an import is about to replace, as far as their limiters can be read, and whether all
/// of them can. `file` is [`zones_file`]'s. A document the node can't use (damaged, or from a
/// newer FOLO) is read as it stands.
fn limiters_before(data: &Path, file: Option<&[u8]>) -> (Value, bool) {
    if let Ok(zones) = folo_store::read(data, Doc::Zones) {
        return (zones, true);
    }
    let raw: Value = file
        .and_then(|bytes| serde_json::from_slice(bytes).ok())
        .unwrap_or_default();
    let known = raw["zones"].as_array().is_some_and(|zones| {
        let readable =
            |zone: &Value| zone["id"].is_string() && zone["flash_limiter"]["enabled"].is_boolean();
        zones.iter().all(readable)
    });
    (raw, known)
}

fn still_held(why: &str) -> String {
    format!("{why}; light output is off until the photosensitivity warning is answered")
}

/// The zones' file: its bytes, empty without one; `None` when it can't be read.
fn zones_file(data: &Path) -> Option<Vec<u8>> {
    match std::fs::read(data.join(Doc::Zones.file())) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Vec::new()),
        read => read.ok(),
    }
}

/// [`keep_limiters`] for the zones an import wrote over `before`.
fn limit_imported(before: &Value, all: bool, data: &Path) -> Result<(), String> {
    let mut zones = folo_store::read(data, Doc::Zones).map_err(|e| e.to_string())?;
    if keep_limiters(before, all, &mut zones) {
        let path = data.join(Doc::Zones.file());
        files::write_atomic(&path, &folo_store::encode(&zones), false)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// The `FlashWarning` of a node that doesn't run. It reads only.
pub(crate) fn of_files(data: &Path, role: &str) -> Value {
    let answer = match read(data) {
        Ok(answer) => answer.unwrap_or(Answer::none(Stage::Held)),
        Err(why) => {
            eprintln!("{why}");
            Answer::none(Stage::Held)
        }
    };
    answer.view(role == "controller")
}

// ---------------------------------------------------------------- the API

/// `409 output_held`, for a request that would light something (D3).
#[must_use]
pub fn output_held() -> Response {
    error(
        StatusCode::CONFLICT,
        "output_held",
        "light output is off until the photosensitivity warning is answered",
    )
}

pub async fn get(Shared(node): Shared<Arc<Node>>) -> Json<Value> {
    Json(node.flash_warning.view())
}

pub async fn post(Shared(node): Shared<Arc<Node>>, body: api::Body) -> Response {
    let body = match api::read_json(body) {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    // No default: the choice is the person's (D9)
    let fields = body.as_object().filter(|fields| fields.len() == 1);
    let Some(limiter) = fields.and_then(|fields| fields.get("limiter")?.as_bool()) else {
        return error(
            StatusCode::BAD_REQUEST,
            "bad_body",
            "the body must be {\"limiter\": true | false}",
        );
    };
    if node.role != "controller" {
        return error(
            StatusCode::CONFLICT,
            "not_a_controller",
            "a source drives no lights: the warning is answered on its controller",
        );
    }
    // It writes two files: off the async threads
    match tokio::task::spawn_blocking(move || answer(&node, limiter)).await {
        Ok(Ok(now)) => Json(now).into_response(),
        Ok(Err(why)) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &why.to_string(),
        ),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the answer can't be saved",
        ),
    }
}

// ---------------------------------------------------------------- the command

/// The state of a `FlashWarning`, for people.
pub(crate) fn in_words(warning: &Value) -> &'static str {
    match (&warning["answered"], &warning["held"], &warning["limiter"]) {
        (Value::Bool(true), _, Value::Bool(true)) => {
            "answered, with the flash limiter for all zones"
        }
        (Value::Bool(true), ..) => "answered, without the flash limiter for all zones",
        (_, Value::Bool(true), _) => "not answered: light output is off until it is",
        _ => "not answered",
    }
}

/// `folo flash-warning [--limiter on|off]`: 0 when printed or answered, 1 on
/// a failure, 3 when no node runs.
#[must_use]
pub fn command(location: &LocationArgs, port: Option<String>, limiter: Option<&str>) -> u8 {
    let place = match place_for(location, port) {
        Ok(place) => place,
        Err(failure) => {
            eprintln!("{}", failure.message);
            return failure.status;
        }
    };
    println!("{WARNING}\n");
    if lock::holder(&place.folders.lock_file()).is_none() {
        eprintln!(
            "no node runs on {}: start it, then answer",
            place.folders.home.display()
        );
        return EXIT_NOT_HERE;
    }
    let port = port_of(&place);
    let answer = limiter.map(|choice| json!({"limiter": choice == "on"}).to_string());
    let method = if answer.is_some() { "POST" } else { "GET" };
    match client::command(&place, method, PATH, answer.as_deref()) {
        Ok((200, body)) => {
            let warning: Value = serde_json::from_str(&body).unwrap_or_default();
            println!("{}", in_words(&warning));
            if warning["answered"] != true {
                println!(
                    "To answer: `folo flash-warning --limiter on` turns the flash limiter on in \
                     every zone; `--limiter off` goes on without it."
                );
            }
            EXIT_OK
        }
        Ok((code, body)) => {
            eprintln!("the node answered {code}: {body}");
            EXIT_FAILED
        }
        Err(error) => {
            eprintln!("the node doesn't answer on port {port}: {error}");
            EXIT_FAILED
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("folo-warning-{}", folo_store::new_id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn zone(id: &str, limited: bool) -> Value {
        json!({"id": id, "flash_limiter": {"enabled": limited}})
    }

    fn zones(all: &[Value]) -> Value {
        json!({"schema_version": 2, "zones": all})
    }

    fn limited(zones: &Value) -> Vec<bool> {
        let all = zones["zones"].as_array().unwrap().iter();
        all.map(|z| z["flash_limiter"]["enabled"] == true).collect()
    }

    #[test]
    fn the_warning_is_the_text_of_adr_0033() {
        let adr = include_str!("../../../docs/decisions/ADR-0033-flash-limiter-off-by-default.md");
        let quoted = adr.lines().find_map(|line| line.trim().strip_prefix("> "));
        assert_eq!(quoted.unwrap().replace("**", ""), WARNING);
    }

    #[test]
    fn what_cant_be_read_is_held() {
        let folder = Folder::new();
        assert!(FlashWarning::open(&folder.0, "controller").held());
        for damaged in [
            "",
            "{}",
            "[]",
            r#"{"state": "answered"}"#,
            r#"{"state": "yes", "limiter": false, "answered_at": 1}"#,
            // Unmerged builds let a setup from before the hold go on with this
            r#"{"state": "due", "limiter": false, "answered_at": 0}"#,
            r#"{"state": "answered", "limiter": "no", "answered_at": 1}"#,
        ] {
            std::fs::write(folder.0.join(FILE), damaged).unwrap();
            let warning = FlashWarning::open(&folder.0, "controller");
            assert!(warning.held(), "{damaged}");
            assert_eq!(warning.view()["answered"], false, "{damaged}");
        }
    }

    #[test]
    fn a_source_and_the_demo_hold_nothing() {
        let folder = Folder::new();
        assert!(!FlashWarning::open(&folder.0, "source").held());
        seed_demo(&folder.0).unwrap();
        let demo = FlashWarning::open(&folder.0, "controller");
        assert!(!demo.held());
        assert_eq!(demo.view()["answered"], false);
    }

    #[test]
    fn an_answer_survives_a_start() {
        let folder = Folder::new();
        let given = Answer {
            stage: Stage::Answered,
            limiter: true,
            answered_at: 1_766_600_000,
        };
        given.write(&folder.0).unwrap();
        assert_eq!(read(&folder.0), Ok(Some(given)));
        let warning = FlashWarning::open(&folder.0, "controller");
        assert!(!warning.held() && warning.limits_new_zones());
    }

    #[test]
    fn replaced_zones_never_lose_their_limiter() {
        let now = zones(&[zone("on", true), zone("off", false)]);
        let backup = || zones(&[zone("on", false), zone("off", false), zone("new", false)]);
        let mut next = backup();
        assert!(keep_limiters(&now, false, &mut next));
        assert_eq!(limited(&next), [true, false, false]);
        // Chosen for all zones: the one switched off by hand stays off
        let mut next = backup();
        keep_limiters(&now, true, &mut next);
        assert_eq!(limited(&next), [true, false, true]);
        // One the backup has on stays on
        let mut next = zones(&[zone("off", true)]);
        assert!(!keep_limiters(&now, false, &mut next));
        assert_eq!(limited(&next), [true]);
    }

    /// A home whose person chose the limiter for all zones, or didn't.
    fn answered(limiter: bool) -> Folder {
        let folder = Folder::new();
        let given = Answer {
            stage: Stage::Answered,
            limiter,
            answered_at: 1,
        };
        given.write(&folder.0).unwrap();
        folder
    }

    /// Writes one zone without a limiter, as the migration does.
    fn write_zone(data: &Path) {
        let imported = zones(&[zone("strip", false)]);
        std::fs::write(data.join("zones.json"), imported.to_string()).unwrap();
    }

    fn held(data: &Path) -> bool {
        FlashWarning::open(data, "controller").held()
    }

    #[test]
    fn an_import_keeps_the_choice() {
        for (chosen, before, limit) in [
            (false, None, false),
            (false, Some(true), true),
            (true, None, true),
            (true, Some(false), false),
        ] {
            let folder = answered(chosen);
            if let Some(on) = before {
                let own = zones(&[zone("strip", on)]);
                std::fs::write(folder.0.join("zones.json"), own.to_string()).unwrap();
            }
            around_import(&folder.0, || {
                write_zone(&folder.0);
                Ok(())
            })
            .unwrap();
            let now = folo_store::read(&folder.0, Doc::Zones).unwrap();
            assert_eq!(limited(&now), [limit], "{chosen} {before:?}");
            assert!(!held(&folder.0));
        }
    }

    /// The node doesn't start on such a file, which is when a person imports again.
    #[test]
    fn an_import_over_zones_that_cant_be_read_keeps_what_it_can_and_holds_the_rest() {
        // From a newer FOLO, but every limiter can be read; one can't; nothing can
        let newer = |zones: Value| json!({"schema_version": 99, "zones": zones}).to_string();
        let on = zone("strip", true);
        for (before, limit, holds) in [
            (newer(json!([on])), true, false),
            (newer(json!([zone("strip", false)])), false, false),
            (newer(json!([on, {"id": "b"}])), true, true),
            (
                newer(json!([{"id": "strip", "flash_limiter": "on"}])),
                false,
                true,
            ),
            (newer(json!({"strip": on})), false, true),
            (r#"{"zones": [{"id": "strip", "fla"#.to_owned(), false, true),
            (String::new(), false, true),
        ] {
            let folder = answered(false);
            std::fs::write(folder.0.join("zones.json"), &before).unwrap();
            assert!(folo_store::read(&folder.0, Doc::Zones).is_err(), "{before}");
            let told = around_import(&folder.0, || {
                write_zone(&folder.0);
                Ok(())
            })
            .unwrap();
            assert_eq!(told.is_some(), holds, "{before}");
            assert_eq!(held(&folder.0), holds, "{before}");
            let now = folo_store::read(&folder.0, Doc::Zones).unwrap();
            assert_eq!(limited(&now), [limit], "{before}");
        }
    }

    /// Killed, or without power: nothing after the zones runs.
    #[test]
    fn an_import_killed_after_the_zones_leaves_the_output_held() {
        for chosen in [false, true] {
            let folder = answered(chosen);
            let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                around_import(&folder.0, || {
                    // Before anything is written, as a kill can come at any time after
                    assert!(held(&folder.0));
                    write_zone(&folder.0);
                    panic!("killed");
                })
            }));
            assert!(killed.is_err());
            assert!(held(&folder.0));
            // What was chosen isn't forgotten: the next import follows it
            let open = FlashWarning::open(&folder.0, "controller");
            assert_eq!(open.limits_new_zones(), chosen);
        }
    }

    #[test]
    fn an_import_that_fails_gives_the_answer_back_only_without_new_zones() {
        let folder = answered(true);
        assert!(around_import(&folder.0, || Err("no such file".into())).is_err());
        assert!(!held(&folder.0));
        let half = around_import(&folder.0, || {
            write_zone(&folder.0);
            Err("the disk is full".into())
        });
        assert!(half.unwrap_err().contains("light output is off"));
        assert!(held(&folder.0));

        // Zones that can't be read can't be limited
        let folder = answered(true);
        let unreadable = around_import(&folder.0, || {
            std::fs::write(folder.0.join("zones.json"), "not JSON").unwrap();
            Ok(())
        });
        assert!(unreadable.is_err() && held(&folder.0));
    }

    /// Open elsewhere without sharing its replacement: it can be read, but not written.
    #[cfg(windows)]
    #[test]
    fn an_import_that_cant_hold_the_output_imports_nothing() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        let folder = answered(true);
        let mut sharing = std::fs::OpenOptions::new();
        sharing.read(true).share_mode(FILE_SHARE_READ);
        let open = sharing.open(folder.0.join(FILE)).unwrap();
        let refused = around_import(&folder.0, || panic!("it imported"));
        assert!(refused.unwrap_err().starts_with("nothing is imported"));
        drop(open);
        assert!(!held(&folder.0));
    }

    #[tokio::test]
    async fn answering_limits_every_zone_and_releases_the_output() {
        let folder = Folder::new();
        let node = crate::node::for_tests(&folder.0, "");
        let stored = zones(&[zone("a", false), zone("b", true)]);
        node.store.replace(Doc::Zones, &stored).unwrap();
        assert!(node.flash_warning.held());
        let now = answer(&node, true).unwrap();
        assert_eq!(
            (&now["answered"], &now["held"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(limited(&node.store.get(Doc::Zones)), [true, true]);
        // On disk before the answer was
        let saved = folo_store::read(&folder.0, Doc::Zones).unwrap();
        assert_eq!(limited(&saved), [true, true]);
        // Taking the choice back leaves the zones limited
        assert_eq!(answer(&node, false).unwrap()["limiter"], false);
        assert_eq!(limited(&node.store.get(Doc::Zones)), [true, true]);
        assert!(!node.flash_warning.limits_new_zones());
        assert_eq!(node.flash_warning.changes(), 2);
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
    }

    #[tokio::test]
    async fn an_answer_that_cant_be_saved_changes_nothing() {
        let folder = Folder::new();
        let node = crate::node::for_tests(&folder.0, "");
        // A folder that isn't empty, where the file goes
        std::fs::create_dir_all(folder.0.join(FILE).join("in-the-way")).unwrap();
        assert!(answer(&node, true).is_err());
        assert!(node.flash_warning.held() && !node.flash_warning.limits_new_zones());
        assert_eq!(node.flash_warning.changes(), 0);
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
    }
}
