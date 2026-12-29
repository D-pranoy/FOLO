//! `folo run` (RB-06 steps 6, 7 and 9): takes the home's lock, reads the
//! settings and documents, makes sure the node has an identity, imports a
//! legacy `studio.json` on a first run, serves the node's port (RB-07),
//! supervises the effect engine, and stops cleanly on a signal.

use std::collections::BTreeMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use folo_identity::{Identity, fingerprint};
use folo_library::Library;
use folo_provider::Registry;
use folo_settings::{Launch, Layered, changes};
use folo_store::{Doc, Store};
use folo_supervisor::capture::{CaptureCommand, CaptureSink, CaptureSupervisor};
use folo_supervisor::config::{
    LOCAL_SOURCE, capture_of, capture_request, local_config, surfaces_left_out,
};
use folo_supervisor::{EngineCommand, LogSink, SourceLink, Supervisor};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::api::{self, Refused};
use crate::cli::{
    EXIT_FAILED, EXIT_NOT_HERE, EXIT_OK, EXIT_USAGE, Failure, HAS_LOCAL_SOURCE, LocationArgs,
    Place, RunArgs, env_var, fit_build, locate,
};
use crate::updates::apply::Next;
use crate::{
    access, auth_api, discovery, flash_warning, hue_sync, import, ingest, join, kept_config, live,
    lock, logs, output, pairing, providers, restore, server, source_links, switching, updates,
    zones,
};

/// How long the server has to finish its connections when the node stops.
const SERVER_STOP: Duration = Duration::from_secs(3);
/// How often and how far apart a node that starts over tries again.
const START_OVER_TRIES: u32 = 5;
const START_OVER_PAUSE: Duration = Duration::from_secs(1);
/// How long what the node was doing has to end before it starts over.
const START_OVER_WAIT: Duration = Duration::from_secs(30);

/// The node's settings while it runs.
struct Settings {
    /// What it runs with.
    running: Mutex<Layered>,
    /// Changed settings that wait for a restart.
    waiting: Mutex<Vec<&'static str>>,
    /// Held while `node.toml` is read, changed and written.
    file: Mutex<()>,
}

impl Settings {
    fn new(layered: Layered) -> Self {
        Self {
            running: Mutex::new(layered),
            waiting: Mutex::default(),
            file: Mutex::default(),
        }
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why remote access wasn't changed.
pub(crate) enum NotSet {
    /// The caller's check refused the settings as they are now.
    Refused(Refused),
    Failed(String),
}

impl From<String> for NotSet {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// The running node, as the server's routes see it.
pub struct Node {
    pub started: SystemTime,
    pub place: Place,
    /// The node id.
    pub id: String,
    /// Its name in `/api/v1/info`: the computer's host name (ADR-0035 D9).
    pub name: String,
    /// The role and the address it listens on, as started: they change
    /// only with a restart.
    pub role: String,
    pub listen: SocketAddr,
    flags: Vec<(&'static str, String)>,
    settings: Settings,
    pub store: Store,
    pub supervisor: Supervisor,
    /// The display capture agent (RB-14, ADR-0037).
    pub capture: CaptureSupervisor,
    /// The content library: built-in, installed and local packs (RB-09).
    pub library: Arc<Library>,
    /// The live channel's connections.
    pub live: live::Hub,
    /// The controller's output: the zones' targets, the provider senders (RB-08).
    pub output: output::Output,
    /// What the node keeps of the providers' credentials (`secrets.json`).
    pub secrets: Arc<providers::SecretsFile>,
    /// Hue zone sync (RB-13).
    pub hue_sync: hue_sync::HueSync,
    /// The pairings under way (RB-13).
    pub pairings: pairing::Pairings,
    /// The node's static key, for the source link's Noise handshake.
    pub identity: Arc<Identity>,
    /// In the controller role: the invites, and the links of paired sources (RB-16).
    pub sources: source_links::SourceLinks,
    /// The programs that send surface frames (RB-16 step 8, ADR-0050).
    pub ingest: ingest::Ingest,
    /// The photosensitivity warning's answer, which the light output waits for (ADR-0049).
    pub flash_warning: flash_warning::FlashWarning,
    /// Client keys, their scopes and the wrong ones (RB-15).
    pub access: access::Access,
    /// The client keys waiting for an admin's approval (RB-15).
    pub requests: auth_api::Requests,
    /// In the source role: the link to its controller (RB-16).
    pub joiner: join::Joiner,
    /// In the source role: the configuration kept for its next start (ADR-0051).
    pub kept: Arc<kept_config::KeptConfig>,
    /// Held while the engine's and the sources' configurations and the wanted
    /// capture are worked out and set, so an older wish can't win.
    configuring: Mutex<()>,
    /// Changes of the role and of who owns a source (ADR-0056).
    pub switching: switching::Switching,
    /// How many surfaces each source left out when that was last logged (ADR-0057 D4).
    left_out: Mutex<BTreeMap<String, usize>>,
    /// Checking for updates, their approval and their order (RB-17).
    pub updates: updates::Updates,
}

impl Node {
    /// The settings as last read.
    pub fn settings(&self) -> MutexGuard<'_, Layered> {
        locked(&self.settings.running)
    }

    /// Whether the engine should run: always in the source role, while the
    /// local source is on in the controller role (ADR-0034 D9).
    fn engine_wanted(&self, settings: &Layered) -> bool {
        self.role == "source" || settings.settings.local_source.enabled
    }

    /// Whether the node runs its engine, the source `local`, now.
    #[must_use]
    pub fn engine_runs(&self) -> bool {
        self.engine_wanted(&self.settings())
    }

    /// The engine's configuration: built from the documents and what live
    /// clients watch in the controller role; none in the source role until
    /// its controller sends one (RB-16).
    fn engine_config(&self) -> Option<Value> {
        (self.role == "controller").then(|| {
            // The engine gets the effective activation, not the stored flags
            local_config(
                &zones::with_effective(&self.store.get(Doc::Zones)),
                &self.store.get(Doc::Show),
                &self.store.get(Doc::Sources),
                self.live.wanted(LOCAL_SOURCE),
            )
        })
    }

    /// Logs the zones the activation check suppressed: the check that runs
    /// on every load and write of the zones (ADR-0036 D3).
    pub fn check_zones(&self) {
        for (zone, holder) in zones::check(&self.store.get(Doc::Zones)).suppressed {
            log::warn!("zone {zone} is inactive: zone {holder} drives a target it shares");
        }
        self.check_surfaces();
    }

    /// Logs the sources with more surfaces than their configuration holds,
    /// when their number changed: the ones past it get no frames from them
    /// (ADR-0057 D4).
    pub fn check_surfaces(&self) {
        for (id, left_out) in self.newly_left_out() {
            log::warn!("source {id} has too many surfaces: {left_out} get no frames from it");
        }
    }

    /// The sources that leave out another number of surfaces than at the last
    /// call. Only the node's own engine while it runs, and paired sources, have
    /// a configuration.
    fn newly_left_out(&self) -> Vec<(String, usize)> {
        if self.role != "controller" {
            return Vec::new();
        }
        let mut known = locked(&self.left_out);
        let zones = zones::with_effective(&self.store.get(Doc::Zones));
        let sources = self.store.get(Doc::Sources);
        let paired = sources["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["public_key"].as_str().is_some_and(|key| !key.is_empty()))
            .filter_map(|s| s["id"].as_str())
            .filter(|id| *id != LOCAL_SOURCE);
        let now: BTreeMap<String, usize> = paired
            .chain(self.engine_runs().then_some(LOCAL_SOURCE))
            .map(|id| (id.to_owned(), surfaces_left_out(&zones, &sources, id)))
            .filter(|(_, left_out)| *left_out > 0)
            .collect();
        let mut changed = now.clone();
        changed.retain(|id, left_out| known.get(id) != Some(&*left_out));
        *known = now;
        changed.into_iter().collect()
    }

    /// Sends the engine its configuration again when it changed: after a
    /// document it comes from changed, or what live clients watch.
    /// So does every paired source. In the source role the controller's
    /// configuration stays.
    pub fn refresh_engine(&self) {
        let _order = locked(&self.configuring);
        if self.role == "controller" {
            self.supervisor.set_config(self.engine_config());
            self.sources.configure(self);
        }
        self.capture.set_wanted(self.capture_wanted());
    }

    /// Takes the configuration this source's controller sent (ADR-0043 D3), or
    /// the one kept from it, while it is linked.
    pub fn take_config(&self, config: Value) {
        // A refresh that read the older one must not set capture after this
        let _order = locked(&self.configuring);
        self.supervisor.set_config(Some(config));
        self.capture.set_wanted(self.capture_wanted());
    }

    /// Ends what this source does for its controller: without a link to it, it
    /// captures neither the screen nor sound (ADR-0051 D1).
    pub fn rest(&self) {
        let _order = locked(&self.configuring);
        self.supervisor.rest();
        self.capture.set_wanted(None);
        // Nor does what it approved go on (ADR-0052 D17)
        self.updates.owner_gone();
    }

    /// Forgets, in memory, the consent to capture the screen that somebody here
    /// gave for the controller there was (ADR-0056 D14). Whoever changes the
    /// controller removes it from `secrets.json` in the same write
    /// ([`switching::forget_consent`]).
    pub fn forget_consent(&self) {
        if self.role == "source" {
            self.rest();
        } else {
            let _order = locked(&self.configuring);
            self.capture.set_wanted(None);
        }
        self.capture.forget_consent();
    }

    /// Forgets the configuration this source's controller sent, on disk too,
    /// and ends what is done with it (ADR-0051 D6). It writes the disk: call it
    /// off the async threads.
    pub fn forget_config(&self) {
        self.rest();
        self.kept.forget();
    }

    /// The node's end of a source's link: its own engine's, while it runs one,
    /// or a paired source's.
    pub fn source_link(&self, id: &str) -> Option<SourceLink> {
        if id == LOCAL_SOURCE {
            return self.engine_runs().then(|| (*self.supervisor).clone());
        }
        self.sources.link(id)
    }

    /// Every source's link: the engine's, then the paired ones in the order of
    /// `sources.json`.
    pub fn source_links(&self) -> Vec<(String, SourceLink)> {
        let mut links = vec![(LOCAL_SOURCE.to_owned(), (*self.supervisor).clone())];
        links.extend(self.sources.links());
        links
    }

    /// What the capture agent should capture (ADR-0037 D3): something only
    /// while the node's own engine runs, which draws the Screen effect from
    /// the agent's frames. A source captures what its controller's
    /// configuration asks for.
    /// Nothing while the role changes (ADR-0056 D14).
    fn capture_wanted(&self) -> Option<Value> {
        if !self.engine_runs() || self.switching.closed() {
            return None;
        }
        if self.role != "controller" {
            return self.supervisor.with_config(|config| capture_of(config?));
        }
        // The effective activation, as the engine gets it: a zone that lost a target shows no screen
        capture_request(
            &zones::with_effective(&self.store.get(Doc::Zones)),
            &self.store.get(Doc::Show),
            &self.store.get(Doc::Sources),
        )
    }

    /// The changed settings that wait for a restart.
    #[must_use]
    pub fn restart_required(&self) -> Vec<&'static str> {
        locked(&self.settings.waiting).clone()
    }

    /// Writes remote access to `node.toml` and applies it as
    /// [`Node::reload`] does (ADR-0044 D8). Of the hosts, those `added` by a
    /// variable or a flag go into the file only if it has them already.
    /// `check` sees the settings as `GET /system` gives them, while no other
    /// change or reload can come in between.
    ///
    /// # Errors
    ///
    /// When `node.toml` can't be read or written, or the reload fails; the
    /// file is then as it was.
    pub(crate) fn set_remote_access(
        &self,
        enabled: Option<bool>,
        mut allowed_hosts: Vec<String>,
        added: &[String],
        check: impl FnOnce(&Value) -> Result<(), Refused>,
    ) -> Result<(), NotSet> {
        let _turn = locked(&self.settings.file);
        check(&api::system_of(self)).map_err(NotSet::Refused)?;
        let path = self.place.folders.settings_file();
        let failed = |why: String| format!("{}: {why}", path.display());
        let file = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(failed(error.to_string()).into()),
        };
        let before = file.as_deref().unwrap_or_default();
        let own = folo_settings::layer(Some(before), &|_| None, &[], Launch::Managed)
            .map_err(|e| failed(e.to_string()))?;
        let own = &own.settings.remote_access.allowed_hosts;
        allowed_hosts.retain(|host| {
            !added.contains(host) || own.iter().any(|theirs| theirs.as_str() == host)
        });
        let text = folo_settings::with_remote_access(before, enabled, &allowed_hosts)
            .map_err(|e| failed(e.to_string()))?;
        if text == before {
            return Ok(self.reload_in_turn().map(drop)?);
        }
        folo_store::files::write_atomic(&path, text.as_bytes(), false)
            .map_err(|e| failed(e.to_string()))?;
        let Err(why) = self.reload_in_turn() else {
            return Ok(());
        };
        // The reload reads the secrets and the documents too. When one can't be
        // read nothing was applied, so the file mustn't keep the change either:
        // the next start would take it
        let back = match &file {
            Some(text) => folo_store::files::write_atomic(&path, text.as_bytes(), false),
            None => std::fs::remove_file(&path),
        };
        Err(NotSet::Failed(match back {
            Ok(()) => why,
            Err(error) => format!("{why}; and {} keeps the change: {error}", path.display()),
        }))
    }

    /// Writes the role to `node.toml`, for the node's next start (ADR-0056).
    ///
    /// # Errors
    ///
    /// When `node.toml` can't be read or written; it is then as it was.
    pub fn set_role(&self, role: &str) -> Result<(), String> {
        let _turn = locked(&self.settings.file);
        let path = self.place.folders.settings_file();
        let failed = |why: String| format!("{}: {why}", path.display());
        let before = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(failed(error.to_string())),
        };
        let text = folo_settings::with_role(&before, role).map_err(|e| failed(e.to_string()))?;
        if text == before {
            return Ok(());
        }
        folo_store::files::write_atomic(&path, text.as_bytes(), false)
            .map_err(|e| failed(e.to_string()))
    }

    /// `folo reload` (ADR-0034 D7): reads `node.toml` and the documents
    /// again, applies what can change while running, and reports the rest.
    ///
    /// # Errors
    ///
    /// When `node.toml` or a document can't be read; nothing changes then.
    pub fn reload(&self) -> Result<Value, String> {
        // Not while a change of remote access is checked and written
        let _turn = locked(&self.settings.file);
        self.reload_in_turn()
    }

    /// [`Node::reload`] for a caller that holds the turn.
    fn reload_in_turn(&self) -> Result<Value, String> {
        let file_path = self.place.folders.settings_file();
        let file = match std::fs::read_to_string(&file_path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("{}: {error}", file_path.display())),
        };
        let fresh = folo_settings::layer(file.as_deref(), &env_var, &self.flags, self.place.launch)
            .map_err(|e| format!("{}: {e}", file_path.display()))?;
        let fresh = fit_build(fresh);
        // Read first: when this fails, nothing has changed
        self.secrets.load().map_err(|e| e.to_string())?;
        let documents = self.store.reload().map_err(|e| e.to_string())?;
        let found = {
            let mut settings = self.settings();
            let mut found = changes(&settings.json, &fresh.json);
            // A controller advertises itself, or not, from its start on
            let discovery = "discovery.enabled";
            if self.role == "controller" && found.applied.contains(&discovery) {
                found.applied.retain(|path| *path != discovery);
                found.restart_required.push(discovery);
            }
            // Settings that need a restart keep their running values until then
            let mut kept = fresh.clone();
            for path in &found.restart_required {
                set_at(&mut kept.json, path, at(&settings.json, path).clone());
            }
            kept.settings = serde_json::from_value(kept.json.clone())
                .map_err(|e| format!("{}: {e}", file_path.display()))?;
            *settings = kept;
            found
        };
        locked(&self.settings.waiting).clone_from(&found.restart_required);
        for warning in &fresh.warnings {
            log::warn!("{warning}");
        }
        if found.applied.contains(&"log_level") {
            logs::set_level(logs::level_of(
                fresh.json["log_level"].as_str().unwrap_or("info"),
            ));
        }
        if found.applied.contains(&"local_source.enabled") {
            self.supervisor.set_wanted(self.engine_wanted(&fresh));
        }
        if documents.contains(&Doc::Zones) {
            self.check_zones();
        } else if documents.contains(&Doc::Sources)
            || found.applied.contains(&"local_source.enabled")
        {
            self.check_surfaces();
        }
        if !documents.is_empty() || found.applied.contains(&"local_source.enabled") {
            self.refresh_engine();
        }
        let mut applied: Vec<String> = found.applied.iter().map(|s| (*s).to_owned()).collect();
        applied.extend(documents.iter().map(|d| d.file().to_owned()));
        let result = json!({"applied": applied, "restart_required": found.restart_required});
        log::info!("reloaded: {result}");
        Ok(result)
    }
}

/// A node for the server's unit tests: its documents in `dir`, its
/// settings from `node_toml`, and no engine.
#[cfg(test)]
pub(crate) fn for_tests(dir: &std::path::Path, node_toml: &str) -> Arc<Node> {
    for_update_tests(dir, node_toml, updates::Updates::new(dir, dir))
}

/// [`for_tests`] with an update service of the test's own.
#[cfg(test)]
pub(crate) fn for_update_tests(
    dir: &std::path::Path,
    node_toml: &str,
    updates: updates::Updates,
) -> Arc<Node> {
    use folo_settings::folders::{Folders, Mode};
    let layered = folo_settings::layer(Some(node_toml), &|_| None, &[], Launch::Foreground)
        .expect("the test's node.toml reads");
    let folders = Folders {
        mode: Mode::Custom,
        home: dir.to_path_buf(),
        data: dir.to_path_buf(),
        logs: dir.join("logs"),
    };
    let place = Place {
        folders,
        layered: layered.clone(),
        launch: Launch::Foreground,
        service: false,
        exe_dir: dir.to_path_buf(),
        cwd: dir.to_path_buf(),
    };
    let engine = EngineCommand {
        program: dir.join("no-engine"),
        args: Vec::new(),
    };
    let supervisor = Supervisor::start(engine, String::new(), Arc::new(EngineLog), false);
    let secrets = providers::SecretsFile::in_dir(dir, "abcd1234");
    let identity = Arc::new(Identity::generate().expect("the test's identity"));
    let capture = CaptureSupervisor::start(
        CaptureCommand::find(dir),
        String::new(),
        Arc::new(CaptureLog::new(Arc::clone(&secrets))),
        supervisor.screen_frames(),
        None,
        None,
    );
    let role = layered.json["role"].as_str().unwrap_or("controller");
    Arc::new(Node {
        started: SystemTime::now(),
        place,
        flash_warning: flash_warning::FlashWarning::open(dir, role),
        access: access::Access::in_dir(dir),
        requests: auth_api::Requests::default(),
        id: "0123456789abcdef".into(),
        name: "test".into(),
        role: role.into(),
        listen: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8777),
        flags: Vec::new(),
        settings: Settings::new(layered),
        store: Store::open(dir).expect("the test's data folder opens"),
        supervisor,
        capture,
        library: Arc::new(Library::open(dir.join("library"), library_version())),
        live: live::Hub::default(),
        output: output::Output::new(Registry::new()),
        joiner: join::Joiner::new(Arc::clone(&secrets), Arc::clone(&identity), "test"),
        kept: kept_config::KeptConfig::in_dir(dir),
        configuring: Mutex::default(),
        switching: switching::Switching::default(),
        left_out: Mutex::default(),
        sources: source_links::SourceLinks::default(),
        ingest: ingest::Ingest::default(),
        identity,
        secrets,
        hue_sync: hue_sync::HueSync::default(),
        pairings: pairing::Pairings::default(),
        updates,
    })
}

/// The node's version, which pack ranges are checked against.
fn library_version() -> semver::Version {
    env!("CARGO_PKG_VERSION")
        .parse()
        .expect("Cargo versions are semantic versions")
}

/// The value at a dotted settings path (`listen.port`), or null.
fn at<'a>(value: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(value, |value, key| &value[key])
}

/// Sets the value at a dotted settings path, making the objects on the way.
fn set_at(value: &mut Value, path: &str, new: Value) {
    let mut place = value;
    for key in path.split('.') {
        if !place.is_object() {
            *place = json!({});
        }
        place = &mut place[key];
    }
    *place = new;
}

/// The engine's output goes into the node's log.
struct EngineLog;

impl LogSink for EngineLog {
    fn engine_line(&self, line: &str) {
        logs::engine_line(line);
    }
}

/// The capture agent's output goes into the node's log, and the restore
/// token it returns into `secrets.json` (ADR-0037 D14).
struct CaptureLog {
    secrets: Arc<providers::SecretsFile>,
    /// The newest token, and one write of `secrets.json` at a time: a write
    /// that runs late still stores the newest.
    newest: Arc<Mutex<Option<String>>>,
}

impl CaptureLog {
    fn new(secrets: Arc<providers::SecretsFile>) -> Self {
        Self {
            secrets,
            newest: Arc::new(Mutex::new(None)),
        }
    }

    fn store(secrets: &providers::SecretsFile, token: &str) {
        let stored = secrets.update(|secrets| {
            secrets["capture"] = json!({"restore_token": token});
        });
        // The token is never in the message (ADR-0037 D9, D14)
        match stored {
            Ok(()) => log::debug!("kept the capture agent's new restore token"),
            Err(error) => log::error!("secrets.json can't take the restore token: {error}"),
        }
    }
}

impl CaptureSink for CaptureLog {
    fn agent_line(&self, line: &str) {
        logs::capture_line(line);
    }

    fn restore_token(&self, token: &str) {
        *self.newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(token.to_owned());
        let (secrets, newest) = (Arc::clone(&self.secrets), Arc::clone(&self.newest));
        // A file write with a sync, off the link's task
        let write = move || {
            let mut newest = newest.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(token) = newest.take() {
                Self::store(&secrets, &token);
            }
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::spawn_blocking(write);
        } else {
            write();
        }
    }

    fn forget_token(&self) {
        // After a write that has begun, which the caller then takes back
        *self.newest.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// `folo run` from the command line: a Tokio runtime, stopped by signals.
#[must_use]
pub fn main(location: &LocationArgs, args: &RunArgs) -> u8 {
    if args.demo && cfg!(not(feature = "demo")) {
        eprintln!("this controller-only build has no demo mode (ADR-0055 D1)");
        return EXIT_USAGE;
    }
    // The demo ignores them too: they may name a real node's folders
    if args.managed || args.demo {
        drop_folo_variables();
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("folo")
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("the node can't start its runtime: {error}");
            return EXIT_FAILED;
        }
    };
    #[cfg(feature = "demo")]
    if args.demo {
        return runtime.block_on(crate::demo::run(location, args, stop_signal()));
    }
    runtime.block_on(run(location, args, stop_signal()))
}

/// A managed launch removes the `FOLO_*` variables it inherited from its
/// environment (ADR-0010 D1, ADR-0034 D2), before the runtime starts any
/// thread.
#[allow(unsafe_code)] // see the SAFETY note
fn drop_folo_variables() {
    let names: Vec<std::ffi::OsString> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| folo_supervisor::is_folo_variable(name))
        .collect();
    for name in names {
        // SAFETY: the process has only this thread yet, so nothing reads
        // the environment while it changes.
        unsafe { std::env::remove_var(name) };
    }
}

/// Runs the node until `stop` completes; returns its exit status.
pub async fn run(
    location: &LocationArgs,
    args: &RunArgs,
    stop: impl Future<Output = ()> + Send,
) -> u8 {
    run_with(location, args, None, stop).await
}

/// [`run`] with the engine started by `engine` instead of `folo-source`,
/// as the tests do.
pub async fn run_with(
    location: &LocationArgs,
    args: &RunArgs,
    engine: Option<EngineCommand>,
    stop: impl Future<Output = ()> + Send,
) -> u8 {
    run_with_workers(location, args, engine, None, stop).await
}

/// [`run_with`] with the provider kinds in `registry`, or the built-in ones (Hyperion, WLED and
/// Hue, [`providers::built_in`]) when there is none; tests register a recording provider.
pub async fn run_with_providers(
    location: &LocationArgs,
    args: &RunArgs,
    engine: Option<EngineCommand>,
    registry: Registry,
    stop: impl Future<Output = ()> + Send,
) -> u8 {
    run_inner(location, args, engine, None, Some(registry), stop).await
}

/// [`run_with`], and the capture agent started by `capture` instead of
/// `folo-capture`.
pub async fn run_with_workers(
    location: &LocationArgs,
    args: &RunArgs,
    engine: Option<EngineCommand>,
    capture: Option<CaptureCommand>,
    stop: impl Future<Output = ()> + Send,
) -> u8 {
    run_inner(location, args, engine, capture, None, stop).await
}

pub(crate) async fn run_inner(
    location: &LocationArgs,
    args: &RunArgs,
    engine: Option<EngineCommand>,
    capture: Option<CaptureCommand>,
    registry: Option<Registry>,
    stop: impl Future<Output = ()> + Send,
) -> u8 {
    let launch = if args.managed {
        Launch::Managed
    } else {
        Launch::Foreground
    };
    let flags = args.flags();
    if launch == Launch::Managed
        && (!flags.is_empty() || location.home.is_some() || location.service)
    {
        eprintln!("--managed takes no other flags (ADR-0034 D2)");
        return EXIT_USAGE;
    }
    tokio::pin!(stop);
    // How often a node that starts over may still fail to start
    let mut tries = 0;
    loop {
        let started = start(
            location,
            flags.clone(),
            launch,
            engine.clone(),
            registry.clone(),
            capture.clone(),
            args,
        );
        match started.await {
            Ok((node, listeners, home_lock)) => {
                let ended = serve_until(node, listeners, stop.as_mut()).await;
                // Held until the node has stopped: a new version takes it itself
                drop(home_lock);
                match ended {
                    Ended::Stopped(status, None) => return status,
                    Ended::Stopped(status, Some(file)) => return relaunched(&file, status),
                    Ended::StartOver => tries = START_OVER_TRIES,
                }
            }
            Err(failure) => {
                if log::max_level() == log::LevelFilter::Off {
                    eprintln!("{}", failure.message);
                } else {
                    log::error!("{}", failure.message);
                }
                logs::close_file();
                if tries == 0 {
                    return failure.status;
                }
                tries -= 1;
                // The operating system may hold the port for a moment (ADR-0056 D3)
                tokio::select! {
                    () = tokio::time::sleep(START_OVER_PAUSE) => {}
                    () = stop.as_mut() => return failure.status,
                }
            }
        }
    }
}

/// How serving the node ended.
enum Ended {
    /// With this exit status, and after an update the program to start instead.
    Stopped(u8, Option<PathBuf>),
    /// The node has another role now, and starts again from its files (ADR-0056 D3).
    StartOver,
}

/// Starts the updated program with this one's arguments.
fn relaunched(file: &std::path::Path, status: u8) -> u8 {
    let arguments = std::env::args_os().skip(1);
    match std::process::Command::new(file).args(arguments).spawn() {
        Ok(_) => status,
        Err(why) => {
            eprintln!("{} can't be started: {why}", file.display());
            EXIT_FAILED
        }
    }
}

/// Everything up to serving: the lock, the settings, the log, the first
/// run, the documents, the identity, the listeners and the supervisor.
#[allow(clippy::too_many_lines)] // the node is put together here, part by part
async fn start(
    location: &LocationArgs,
    flags: Vec<(&'static str, String)>,
    launch: Launch,
    engine: Option<EngineCommand>,
    registry: Option<Registry>,
    capture: Option<CaptureCommand>,
    args: &RunArgs,
) -> Result<(Arc<Node>, Vec<TcpListener>, lock::HomeLock), Failure> {
    let place = locate(location, &flags, launch)?;
    let folders = &place.folders;
    std::fs::create_dir_all(&folders.home)
        .map_err(|e| Failure::new(EXIT_FAILED, format!("{}: {e}", folders.home.display())))?;
    let home_lock = lock::acquire(&folders.lock_file()).map_err(|error| match error {
        lock::LockError::Held(_) => Failure::new(
            EXIT_NOT_HERE,
            format!("{error}: {}", folders.home.display()),
        ),
        lock::LockError::Io(_) => Failure::new(EXIT_FAILED, error.to_string()),
    })?;
    logs::init(logs::level_of(
        place.layered.json["log_level"].as_str().unwrap_or("info"),
    ));
    if let Err(error) = logs::open_file(&folders.log_file()) {
        log::warn!(
            "the log file {} can't be written: {error}",
            folders.log_file().display()
        );
    }
    for warning in &place.layered.warnings {
        log::warn!("{warning}");
    }
    log::info!(
        "FOLO node {} starting ({} launch, {} folders): home {}, data {}",
        env!("CARGO_PKG_VERSION"),
        launch.name(),
        folders.mode.name(),
        folders.home.display(),
        folders.data.display()
    );
    let role = role_of(&place.layered);
    if role == "source" && !HAS_LOCAL_SOURCE {
        return Err(Failure::new(
            EXIT_FAILED,
            "this controller-only build can't be a source: it has no effect engine (ADR-0055 D1)",
        ));
    }
    let engine = engine.unwrap_or_else(|| EngineCommand::find(&place.exe_dir));
    std::fs::create_dir_all(&folders.data)
        .map_err(|e| Failure::new(EXIT_FAILED, format!("{}: {e}", folders.data.display())))?;
    // First of all: a new version that can't even read the documents is on trial by then
    let updates = update_service(&place, args.demo);
    // Before the first-run check and the documents: a restore may be half done
    finish_restore(&folders.data).map_err(|e| after_update(&updates, e))?;
    if !folders.data.join(Doc::Zones.file()).exists() {
        import::first_run(&engine, &folders.home, &place.cwd, &folders.data);
    }
    let store = Store::open(&folders.data)
        .map_err(|e| Failure::new(EXIT_FAILED, e.to_string()))
        .map_err(|e| after_update(&updates, e))?;
    let identity = ensure_identity(&store).map_err(|e| after_update(&updates, e))?;
    let identity = Arc::new(identity);
    let secrets = load_secrets(&store).map_err(|e| after_update(&updates, e))?;
    let registry = registry.unwrap_or_else(|| providers::built_in(&secrets));
    let first_start = access::ensure_master(&role, &place.folders.data);
    let (listeners, listen) = bind(&place.layered, args.listener.as_deref()).await?;
    let url = format!("ws://127.0.0.1:{}/api/v1/source-link", listen.port());
    let wanted = role == "source" || place.layered.settings.local_source.enabled;
    let supervisor = Supervisor::start(engine, url, Arc::new(EngineLog), wanted);
    let capture = capture.unwrap_or_else(|| CaptureCommand::find(&place.exe_dir));
    let capture_url = format!("ws://127.0.0.1:{}/api/v1/capture-link", listen.port());
    let restore_token = ensure_secrets(&store)?["capture"]["restore_token"]
        .as_str()
        .map(str::to_owned);
    // The agent runs in the user's session (ADR-0037 D3): a service has none
    let no_session = place
        .service
        .then(|| "the node runs as a service, outside the user's session; the desktop app starts the capture agent".to_owned());
    let capture = CaptureSupervisor::start(
        capture,
        capture_url,
        Arc::new(CaptureLog::new(Arc::clone(&secrets))),
        supervisor.screen_frames(),
        restore_token,
        no_session,
    );
    let node = Arc::new(Node {
        started: SystemTime::now(),
        flash_warning: flash_warning::FlashWarning::open(&place.folders.data, &role),
        access: access::Access::in_dir(&place.folders.data),
        requests: auth_api::Requests::default(),
        id: identity.node_id(),
        joiner: join::Joiner::new(Arc::clone(&secrets), Arc::clone(&identity), &host_name()),
        kept: kept_config::KeptConfig::in_dir(&place.folders.data),
        configuring: Mutex::default(),
        switching: switching::Switching::default(),
        left_out: Mutex::default(),
        sources: source_links::SourceLinks::default(),
        ingest: ingest::Ingest::default(),
        identity,
        name: host_name(),
        role,
        listen,
        flags,
        updates,
        settings: Settings::new(place.layered.clone()),
        library: Arc::new(Library::open(
            place.folders.data.join("library"),
            library_version(),
        )),
        place,
        store,
        supervisor,
        capture,
        live: live::Hub::default(),
        output: output::Output::new(registry),
        secrets,
        hue_sync: hue_sync::HueSync::default(),
        pairings: pairing::Pairings::default(),
    });
    node.check_zones();
    if node.role == "source" {
        // Ready for its controller, and not used before that one is linked
        node.kept.load(&ensure_secrets(&node.store)?);
    }
    node.refresh_engine();
    use_folo_join(&node, launch);
    log::info!(
        "node {} ({}) listening on {listen}",
        fingerprint(&node.id),
        node.role
    );
    if first_start && !HAS_LOCAL_SOURCE {
        for step in first_steps(&node) {
            log::info!("{step}");
        }
    }
    Ok((node, listeners, home_lock))
}

/// What someone who starts a controller-only node for the first time does next
/// (RB-22 step 4). It says how to read the admin key and never holds it, since
/// a container's log goes to many places (ADR-0044 D2, ADR-0055 D5).
fn first_steps(node: &Node) -> Vec<String> {
    let port = node.listen.port();
    let mut steps = vec![
        "first start, step 1: read the admin key with `folo token show`; in a container, `docker exec <container> folo token show`".to_owned(),
        format!("first start, step 2: open http://<this machine>:{port} and give it that key; every client needs one, on this machine too"),
        "first start, step 3: create an invite for each computer that plays or shows something, on the Sources page or with POST /api/v1/sources/invites, and give it to `folo join` there".to_owned(),
    ];
    if node.listen.ip().is_loopback() {
        steps.push("remote access is off, so only this machine (or this container) reaches the node: FOLO_REMOTE_ACCESS_ENABLED=on lets the LAN in".to_owned());
    }
    steps
}

/// Updates for the node at `place`. The demo runs from a real install, but
/// takes no updates and leaves that install's alone.
fn update_service(place: &Place, demo: bool) -> updates::Updates {
    let updates = updates::Updates::new(&place.folders.data, &place.exe_dir);
    if demo {
        updates.hold("The demo takes no updates.");
        return updates;
    }
    let folders = &place.folders;
    match updates::adapter::here(&folders.home, &folders.data, place.service) {
        Some(applier) => updates.applying(applier),
        None => updates,
    }
}

/// Why the node can't start, and after a failed update also what to do about
/// it: the new version may have saved documents this one can't read, and
/// without the node nobody can look that up in the UI.
fn after_update(updates: &updates::Updates, failure: Failure) -> Failure {
    match updates.last_failure() {
        Some(what) => Failure::new(failure.status, format!("{}\n{what}", failure.message)),
        None => failure,
    }
}

/// The role the settings give the node.
fn role_of(layered: &Layered) -> String {
    let role = layered.json["role"].as_str();
    role.unwrap_or("controller").to_owned()
}

/// The computer's host name, which is the node's name (ADR-0035 D9).
fn host_name() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

/// Uses the invite in `FOLO_JOIN` (ADR-0040 D6). Its value never goes to the log.
fn use_folo_join(node: &Node, launch: Launch) {
    let code = env_var("FOLO_JOIN").filter(|code| !code.trim().is_empty());
    let Some(code) = code.filter(|_| launch == Launch::Foreground) else {
        return;
    };
    if node.role != "source" {
        log::warn!(
            "FOLO_JOIN is ignored: this node is a controller (FOLO_ROLE=source makes it a source)"
        );
        return;
    }
    match node.joiner.join_from_environment(&code) {
        Ok(true) => log::info!("joining the controller FOLO_JOIN names"),
        Ok(false) => log::info!("FOLO_JOIN is ignored: this source is paired already"),
        Err(error) => log::error!("FOLO_JOIN can't be used: {error}"),
    }
}

/// The node's identity from `secrets.json`, made on the first run. Keys
/// that don't fit together stop the node rather than changing its id. It runs before anything
/// else writes `secrets.json` (`providers::SecretsFile` is made after it).
/// Finishes a restore that was interrupted, or refuses to start.
fn finish_restore(data: &std::path::Path) -> Result<(), Failure> {
    restore::recover(data).map_err(|e| {
        Failure::new(
            EXIT_FAILED,
            format!("the interrupted restore can't be finished: {e}"),
        )
    })
}

fn ensure_identity(store: &Store) -> Result<Identity, Failure> {
    let failed = |message: String| Failure::new(EXIT_FAILED, message);
    let dir = store.dir();
    let mut secrets = folo_store::read_secrets(dir).map_err(|e| failed(e.to_string()))?;
    let stored = &secrets["identity"];
    let private = stored["private_key"].as_str().unwrap_or_default();
    if !private.is_empty() {
        let public = stored["public_key"].as_str().unwrap_or_default();
        return Identity::from_stored(private, public)
            .map_err(|e| failed(format!("secrets.json: the node's identity: {e}")));
    }
    let identity = Identity::generate().map_err(|e| failed(e.to_string()))?;
    secrets["identity"] = json!({
        "public_key": identity.public_key(),
        "private_key": identity.private_key(),
    });
    folo_store::write_secrets(dir, &secrets, store.server_id())
        .map_err(|e| failed(e.to_string()))?;
    log::info!(
        "made the node's identity: {}",
        fingerprint(&identity.node_id())
    );
    Ok(identity)
}

/// The shared secrets, read once, so that the providers' credentials are known.
fn load_secrets(store: &Store) -> Result<Arc<providers::SecretsFile>, Failure> {
    let secrets = providers::SecretsFile::of(store);
    let failed = |e: folo_store::StoreError| Failure::new(EXIT_FAILED, e.to_string());
    secrets.load().map_err(failed)?;
    Ok(secrets)
}

/// `secrets.json` as the node last wrote it.
fn ensure_secrets(store: &Store) -> Result<Value, Failure> {
    folo_store::read_secrets(store.dir()).map_err(|e| Failure::new(EXIT_FAILED, e.to_string()))
}

/// Serves a listener the caller has bound ([`RunArgs::listener`]).
fn adopt(bound: &std::net::TcpListener) -> Result<(Vec<TcpListener>, SocketAddr), Failure> {
    let adopted = || {
        let listener = bound.try_clone()?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        Ok((vec![TcpListener::from_std(listener)?], address))
    };
    adopted().map_err(|e: std::io::Error| {
        Failure::new(EXIT_FAILED, format!("can't use the given listener: {e}"))
    })
}

/// Binds the node's port: loopback only while remote access is off
/// (ADR-0034 D6); otherwise `listen.address`, plus `127.0.0.1` for the
/// local link and the command line when that address doesn't take it.
/// `bound` is served instead when there is one ([`RunArgs::listener`]).
async fn bind(
    layered: &Layered,
    bound: Option<&std::net::TcpListener>,
) -> Result<(Vec<TcpListener>, SocketAddr), Failure> {
    if let Some(bound) = bound {
        return adopt(bound);
    }
    let port = u16::try_from(layered.settings.listen.port.get()).unwrap_or(u16::MAX);
    // A source listens on loopback only, whatever remote access says (ADR-0040 D9)
    let source = layered.json["role"] == "source";
    let remote = layered.settings.remote_access.enabled && !source;
    if layered.settings.remote_access.enabled && source {
        log::warn!("remote access is ignored: a source listens on 127.0.0.1 only");
    }
    let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let mut addresses = Vec::new();
    if remote {
        let host = layered.settings.listen.address.as_str();
        let resolved = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| Failure::new(EXIT_FAILED, format!("listen.address {host}: {e}")))?;
        let first = resolved.into_iter().next().ok_or_else(|| {
            Failure::new(EXIT_FAILED, format!("listen.address {host} has no address"))
        })?;
        addresses.push(first);
        // 0.0.0.0 and 127.0.0.1 take it; so does :: on Linux, where it's
        // dual-stack, but not on Windows, where it's IPv6 only
        let takes_loopback = match first.ip() {
            IpAddr::V4(ip) => ip.is_unspecified() || ip.is_loopback(),
            IpAddr::V6(ip) => ip.is_unspecified() && !cfg!(windows),
        };
        if !takes_loopback {
            addresses.push(loopback);
        }
    } else {
        addresses.push(loopback);
    }
    let mut listeners = Vec::with_capacity(addresses.len());
    for address in &addresses {
        let listener = TcpListener::bind(address)
            .await
            .map_err(|e| Failure::new(EXIT_FAILED, format!("can't listen on {address}: {e}")))?;
        listeners.push(listener);
    }
    Ok((listeners, addresses[0]))
}

/// Serves until `stop` or an update's restart, then stops the output, the
/// engine, the server and the store. Returns the exit status, and the program
/// to start instead of this one.
async fn serve_until(
    node: Arc<Node>,
    listeners: Vec<TcpListener>,
    stop: std::pin::Pin<&mut (impl Future<Output = ()> + Send)>,
) -> Ended {
    let (halt, halted) = tokio::sync::watch::channel(false);
    let (output_halt, output_halted) = tokio::sync::watch::channel(false);
    let sync_task = tokio::spawn(hue_sync::run(Arc::clone(&node), output_halted.clone()));
    let output_task = tokio::spawn(output::Output::run(Arc::clone(&node), output_halted));
    let (join_halt, join_halted) = tokio::sync::watch::channel(false);
    let join_task = tokio::spawn(join::Joiner::run(Arc::clone(&node), join_halted));
    let updates_task = tokio::spawn(updates::run(Arc::clone(&node), halted.clone()));
    let mut servers = tokio::task::JoinSet::new();
    let advertiser = discovery::advertise(&node);
    for listener in listeners {
        let mut halted = halted.clone();
        servers.spawn(server::serve(listener, Arc::clone(&node), async move {
            let _ = halted.wait_for(|h| *h).await;
        }));
    }
    let (mut status, mut over, mut relaunch) = (EXIT_OK, false, None);
    // A new version proves itself, and an installer finishes, before the node
    // starts over: the next start would take either for a failed update
    let start_over = async {
        node.switching.wanted().await;
        node.updates.undisturbed().await;
    };
    tokio::select! {
        () = stop => log::info!("stopping"),
        () = start_over => {
            log::info!("stopping, to start over in another role");
            over = true;
        }
        next = node.updates.leaving() => {
            log::info!("stopping for an update");
            match next {
                Next::Exit(code) => status = code,
                Next::Relaunch(file) => relaunch = Some(file),
                Next::Installer => {}
            }
        }
        ended = servers.join_next() => {
            log::error!("the server stopped: {ended:?}");
            status = EXIT_FAILED;
        }
    }
    if let Some(advertiser) = advertiser {
        advertiser.stop().await;
    }
    node.live.stop();
    node.pairings.stop();
    node.sources.stop();
    node.ingest.stop();
    node.requests.stop();
    let _ = join_halt.send(true);
    let _ = join_task.await;
    node.joiner.asking.stop().await;
    let kept = Arc::clone(&node.kept);
    let _ = tokio::task::spawn_blocking(move || kept.flush()).await;
    // The output stops stepping, then its senders release their targets while the engine stops
    let _ = output_halt.send(true);
    let _ = output_task.await;
    let _ = sync_task.await;
    // The agent first: no frames are left to forward to a stopping engine
    node.capture.shutdown().await;
    tokio::join!(node.supervisor.shutdown(), node.output.shutdown());
    let _ = halt.send(true);
    let _ = updates_task.await;
    node.updates.stop();
    if tokio::time::timeout(SERVER_STOP, async {
        while servers.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        log::warn!("closing connections the server couldn't finish");
        servers.shutdown().await;
    }
    // What goes on in this process could write after the next start has read
    if over && !alone(&node, START_OVER_WAIT).await {
        log::error!("something of the node still runs; exiting instead of starting over");
        (status, over) = (EXIT_FAILED, false);
    }
    if over {
        // The agent is gone, so no other token comes: whatever came late goes
        node.capture.forget_consent();
        if let Err(error) = node.secrets.update(switching::forget_consent) {
            log::error!("the consent to capture can't be removed: {error}");
        }
    }
    if let Err(error) = node.store.flush() {
        log::error!("{error}");
        status = EXIT_FAILED;
    }
    log::info!("stopped");
    logs::close_file();
    if over {
        Ended::StartOver
    } else {
        Ended::Stopped(status, relaunch)
    }
}

/// Waits until nothing else holds the node: no request, task or blocking write
/// of it runs any more. False after `limit`.
async fn alone(node: &Arc<Node>, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Arc::strong_count(node) > 1 {
        if Instant::now() > deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}

/// Completes on SIGINT or SIGTERM, or on the Windows console's Ctrl+C,
/// Ctrl+Break, close and shutdown events (RB-06 step 7). The Windows
/// service's stop arrives with the service in RB-20.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let Ok(mut term) = signal(SignalKind::terminate()) else {
            let _ = tokio::signal::ctrl_c().await;
            return;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};
        accept_ctrl_c();
        let (Ok(mut brk), Ok(mut close), Ok(mut shutdown)) =
            (ctrl_break(), ctrl_close(), ctrl_shutdown())
        else {
            let _ = tokio::signal::ctrl_c().await;
            return;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = brk.recv() => {}
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
    }
}

/// Takes Ctrl+C back when the node's parent had it turned off, which its
/// children inherit (a new process group starts with it off), as the
/// effect engine does.
#[cfg(windows)]
#[allow(unsafe_code)] // one Win32 call without pointers
fn accept_ctrl_c() {
    // SAFETY: without a handler, SetConsoleCtrlHandler only sets whether
    // this process ignores Ctrl+C.
    let _ = unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0) };
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// A source captures while its controller is linked, and only then.
    #[tokio::test]
    async fn without_its_controller_a_source_wants_no_capture() {
        let dir = std::env::temp_dir().join(format!("folo-rest-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = for_tests(&dir, "role = \"source\"\n");
        let layer = json!({"id": "l", "effect": {"id": "screen"}, "enabled": true});
        let config = json!({
            "inputs": {"screens": [{"id": "one", "enabled": true}]},
            "surfaces": [{"index": 0, "scene": "s", "role": "canvas.screen"}],
            "scenes": [{"id": "s", "layers_by_role": {"canvas.screen": [layer]}}],
            "publish": {"surfaces": [{"index": 0, "width": 16, "height": 9}]},
        });
        node.take_config(config);
        assert!(node.capture_wanted().is_some());
        // Nor while the role changes, whoever refreshes the wishes then
        node.switching.close(true);
        node.refresh_engine();
        assert_eq!(node.capture.screen_live()["state"], "off");
        node.switching.close(false);
        assert!(node.capture_wanted().is_some());
        node.rest();
        assert_eq!(node.capture_wanted(), None);
        assert!(node.supervisor.with_config(|config| config.is_none()));
        node.refresh_engine();
        assert_eq!(node.capture.screen_live()["state"], "off");
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A node for a test, in a folder of its own.
    fn node_of(node_toml: &str) -> (std::path::PathBuf, Arc<Node>) {
        let dir = std::env::temp_dir().join(format!("folo-node-test-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = for_tests(&dir, node_toml);
        (dir, node)
    }

    async fn end(dir: std::path::PathBuf, node: Arc<Node>) {
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A refresh works out what to capture from the configuration it reads: a new one waits
    /// until that is set, or the refresh could switch a capture on again that it ended.
    #[tokio::test]
    async fn a_new_configuration_waits_for_a_refresh_under_way() {
        let (dir, node) = node_of("role = \"source\"\n");
        let refresh = locked(&node.configuring);
        let (taken, after) = mpsc::channel();
        let other = Arc::clone(&node);
        let taking = std::thread::spawn(move || {
            other.take_config(json!({"surfaces": []}));
            taken.send(()).unwrap();
        });
        assert!(
            after.recv_timeout(Duration::from_secs(1)).is_err(),
            "the configuration didn't wait"
        );
        assert!(node.supervisor.with_config(|config| config.is_none()));
        drop(refresh);
        after.recv_timeout(Duration::from_secs(30)).unwrap();
        taking.join().unwrap();
        assert!(node.supervisor.with_config(|config| config.is_some()));
        end(dir, node).await;
    }

    #[tokio::test]
    async fn surfaces_left_out_are_told_once_and_only_of_sources_in_use() {
        let (dir, node) = node_of("");
        let zone = |surfaces: usize| {
            let surface = |n| json!({"id": format!("s{n}"), "sources": ["local", "desk", "old"]});
            let surfaces: Vec<Value> = (0..surfaces).map(surface).collect();
            json!({"zones": [{"id": "a", "surfaces": surfaces[..surfaces.len().min(40)]},
                {"id": "b", "surfaces": surfaces[surfaces.len().min(40)..]}]})
        };
        let write = |doc, value: &Value| {
            let written = node
                .store
                .update(doc, |_| Ok::<_, folo_store::StoreError>(value.clone()));
            written.unwrap();
        };
        let told = |ids: &[&str], left_out| -> Vec<(String, usize)> {
            ids.iter().map(|id| ((*id).to_owned(), left_out)).collect()
        };
        // `old` came back from a backup without its key: it isn't paired
        write(
            Doc::Sources,
            &json!({"sources": [{"id": "desk", "public_key": "a2V5"}, {"id": "old"}]}),
        );
        write(Doc::Zones, &zone(64));
        assert_eq!(node.newly_left_out(), told(&[], 0));
        write(Doc::Zones, &zone(66));
        assert_eq!(node.newly_left_out(), told(&["desk", "local"], 2));
        assert!(node.newly_left_out().is_empty(), "nothing changed since");
        write(Doc::Zones, &zone(67));
        assert_eq!(node.newly_left_out(), told(&["desk", "local"], 3));
        // Unpaired, then too many again after it was fine
        write(Doc::Sources, &json!({"sources": []}));
        write(Doc::Zones, &zone(10));
        assert_eq!(node.newly_left_out(), told(&[], 0));
        write(Doc::Zones, &zone(67));
        assert_eq!(node.newly_left_out(), told(&["local"], 3));
        end(dir, node).await;

        let (dir, off) = node_of("[local_source]\nenabled = false\n");
        let written = off
            .store
            .update(Doc::Zones, |_| Ok::<_, folo_store::StoreError>(zone(67)));
        written.unwrap();
        assert!(off.newly_left_out().is_empty(), "the engine is off");
        end(dir, off).await;
    }

    /// A node starts over only once nothing of it runs that could still write.
    #[tokio::test]
    async fn starting_over_waits_for_what_holds_the_node() {
        let dir = std::env::temp_dir().join(format!("folo-alone-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let node = for_tests(&dir, "");
        let limit = Duration::from_millis(100);
        let work = Arc::clone(&node);
        assert!(
            !alone(&node, limit).await,
            "it gives up on work that goes on"
        );
        let done = tokio::spawn(async move {
            tokio::time::sleep(limit).await;
            drop(work);
        });
        assert!(alone(&node, limit * 100).await);
        assert!(done.is_finished() || done.await.is_ok());
        node.capture.shutdown().await;
        node.supervisor.shutdown().await;
        drop(node);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn capture_token_waits_for_a_provider_transaction_and_both_survive() {
        let dir =
            std::env::temp_dir().join(format!("folo-shared-secrets-{}", folo_store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = providers::SecretsFile::in_dir(&dir, "abcd1234");
        let capture = CaptureLog::new(Arc::clone(&secrets));
        let updates = secrets.observe_updates();
        let (read, after_read) = mpsc::channel();
        let (commit, before_commit) = mpsc::channel();
        let timeout = Duration::from_secs(5);

        std::thread::scope(|threads| {
            let provider_secrets = Arc::clone(&secrets);
            let provider = threads.spawn(move || {
                provider_secrets.update(|document| {
                    document["providers"]["hue"] = json!({"app_key": "test-app-key"});
                    document["pinned_certificates"]["ecb5fafffe000001"] = json!("07".repeat(32));
                    // Hold the read-modify-write transaction open until capture tries to update.
                    read.send(()).unwrap();
                    before_commit.recv_timeout(timeout * 2).unwrap();
                })
            });
            updates.recv_timeout(timeout).unwrap();
            after_read.recv_timeout(timeout).unwrap();
            let token = threads.spawn(|| capture.restore_token("test-restore-token"));
            // This event is before the shared lock: capture has attempted its transaction,
            // while the provider still holds the document it read. No sleeps or races.
            let attempted = updates.recv_timeout(timeout);
            commit.send(()).unwrap();
            provider.join().unwrap().unwrap();
            token.join().unwrap();
            attempted.expect("capture must use the shared secrets transaction");
        });

        let stored = folo_store::read_secrets(&dir).unwrap();
        assert_eq!(stored["providers"]["hue"]["app_key"], "test-app-key");
        assert_eq!(
            stored["pinned_certificates"]["ecb5fafffe000001"],
            "07".repeat(32)
        );
        assert_eq!(stored["capture"]["restore_token"], "test-restore-token");
        let _ = std::fs::remove_dir_all(dir);
    }
}
