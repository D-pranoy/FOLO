//! `folo run --demo` (docs/process/testing-policy.md#demo-mode): the node on a temporary home
//! with a seeded configuration, synthetic music and screen, and fake Hyperion, WLED and Hue
//! devices on loopback. It never reaches a real device: discovery finds the fakes only, and an
//! instance at any other address is refused, a Hyperion on this computer included.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use folo_protocol::generated::{ProviderInstance, ProviderSettings};
use folo_provider::{BoxFuture, ProviderError, Registry};
use folo_provider_hue::discovery::Candidate;
use folo_provider_hue::testing::fake_bridge::{BRIDGE_ID, CLIENT_KEY, FakeBridge, USERNAME};
use folo_provider_hue::trust::Anchors;
use folo_provider_hue::{HueKind, HueOptions};
use folo_provider_hyperion::HyperionKind;
use folo_provider_hyperion::testing::{FakeHyperion, edge_leds};
use folo_provider_wled::testing::{FakeDevice, FakeHttpServer, FakeUdpReceiver};
use folo_provider_wled::{Browse, ServiceAnswer, WledKind};
use folo_store::Doc;
use folo_supervisor::EngineCommand;
use folo_supervisor::capture::CaptureCommand;
use serde_json::{Value, json};

use crate::cli::{EXIT_FAILED, EXIT_USAGE, LocationArgs, RunArgs};
use crate::{flash_warning, node};

/// The demo's port: not the default one, where a real node may run.
pub const DEFAULT_PORT: u16 = 8778;
/// LEDs of the fake Hyperion's strip, and of the fake WLED device (its fixture's).
const HYPERION_LEDS: usize = 120;
const WLED_LEDS: usize = 60;
/// The commands, requests and datagrams each fake remembers.
const KEEP: usize = 256;
/// The id of the synthetic capture backend's screen.
const SCREEN: &str = "synthetic-0";
/// The scene the strips play: the core pack's default.
const STRIP_SCENE: &str = include_str!("../../../packs/folo/core/scenes/default.json");

/// The fake devices and the temporary home, which goes when this does.
pub struct Demo {
    pub hyperion: FakeHyperion,
    pub wled: Arc<FakeDevice>,
    /// What the WLED device gets over DDP and DNRGB.
    pub wled_udp: FakeUdpReceiver,
    wled_http: FakeHttpServer,
    pub hue: FakeBridge,
    home: PathBuf,
}

impl Drop for Demo {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.home) {
            eprintln!("the demo's folder {} stays: {error}", self.home.display());
        }
    }
}

/// mDNS as the demo has it: the fake device answers, and nothing goes to the network.
struct DemoBrowser(ServiceAnswer);

impl Browse for DemoBrowser {
    fn browse(&self) -> BoxFuture<'_, Result<Vec<ServiceAnswer>, ProviderError>> {
        Box::pin(async { Ok(vec![self.0.clone()]) })
    }
}

impl Demo {
    /// Starts the fakes and seeds a new home for them.
    ///
    /// # Errors
    ///
    /// When the home can't be written.
    ///
    /// # Panics
    ///
    /// When loopback can't be bound.
    pub async fn start() -> Result<Self, String> {
        let hyperion = FakeHyperion::start().await;
        hyperion.set_instance(0, "Demo strip", true, edge_leds(HYPERION_LEDS));
        hyperion.keep_last(KEEP);
        let wled = Arc::new(FakeDevice::fixture("rgb-strip"));
        wled.edit(|info, _, cfg| {
            info["name"] = json!("Demo shelf");
            info["ip"] = json!("127.0.0.1");
            cfg["id"]["name"] = json!("Demo shelf");
        });
        wled.keep_last(KEEP);
        let wled_http = FakeHttpServer::start(Arc::clone(&wled)).await;
        let wled_udp = FakeUdpReceiver::bind().await;
        wled_udp.keep_last(KEEP);
        let hue = FakeBridge::start().await;
        hue.keep_last(KEEP);
        let home = std::env::temp_dir().join(format!("folo-demo-{}", folo_store::new_id()));
        std::fs::create_dir(&home).map_err(|e| format!("{}: {e}", home.display()))?;
        let demo = Self {
            hyperion,
            wled,
            wled_udp,
            wled_http,
            hue,
            home,
        };
        demo.seed()?;
        Ok(demo)
    }

    /// The temporary home.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    fn hue_address(&self) -> String {
        format!(
            "{}:{}",
            self.hue.endpoint.host, self.hue.endpoint.https_port
        )
    }

    /// The provider kinds, which find the fakes and reach nothing else.
    #[must_use]
    pub fn registry(&self) -> Registry {
        let mut registry = Registry::new();
        registry.register(Arc::new(HyperionKind));

        let authority = self.wled_http.authority();
        let (ip, port) = authority.rsplit_once(':').unwrap_or((&authority, "80"));
        let mac = self.wled.info()["mac"].as_str().unwrap_or_default().into();
        let browser = DemoBrowser(ServiceAnswer {
            instance: "Demo shelf".into(),
            port: port.parse().unwrap_or(80),
            addresses: ip.parse().into_iter().collect(),
            properties: vec![("mac".into(), mac)],
        });
        let udp = self.wled_udp.port();
        registry.register(Arc::new(
            WledKind::with_browser(Arc::new(browser)).with_ports(udp, udp),
        ));

        let mut options = HueOptions {
            anchors: Anchors::Custom(vec![self.hue.authority_der.clone()]),
            dtls_port: self.hue.endpoint.dtls_port,
            ..HueOptions::default()
        };
        options.discovery.fixed = Some(vec![Candidate {
            bridge_id: BRIDGE_ID.into(),
            host: self.hue.endpoint.host.clone(),
            https_port: self.hue.endpoint.https_port,
            name: "Demo bridge".into(),
        }]);
        registry.register(Arc::new(HueKind::new(options)));

        let (host, port) = (self.hyperion.host(), u64::from(self.hyperion.port()));
        let bridge = self.hue_address();
        registry.restrict(move |instance: &ProviderInstance| {
            let ours = match &instance.settings {
                ProviderSettings::HyperionSettings(s) => {
                    s.host.trim() == host && s.port.get() == port
                }
                ProviderSettings::WledSettings(s) => s.host.trim() == authority,
                ProviderSettings::HueSettings(s) => s.address.trim() == bridge,
            };
            if ours {
                Ok(())
            } else {
                Err("the demo only reaches its own simulated devices".into())
            }
        });
        registry
    }

    /// Writes the documents and the credentials of the fake bridge into the home.
    fn seed(&self) -> Result<(), String> {
        for (doc, value) in [
            (Doc::Providers, self.providers()),
            (Doc::Zones, zones()),
            (Doc::Show, show()?),
            (Doc::Sources, sources()),
        ] {
            let path = self.home.join(doc.file());
            std::fs::write(&path, value.to_string())
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        // Simulated devices only, so the light output isn't held (ADR-0049 D19)
        flash_warning::seed_demo(&self.home).map_err(|e| e.to_string())?;
        let secrets = json!({"providers": {
            "hue": {"app_key": USERNAME, "client_key": CLIENT_KEY},
        }});
        folo_store::write_secrets(&self.home, &secrets, "")
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn providers(&self) -> Value {
        json!({"schema_version": 2, "providers": [
            {"id": "hyperion", "kind": "hyperion", "name": "Hyperion", "rate_hz": 40, "settings": {
                "kind": "hyperion", "host": self.hyperion.host(), "port": self.hyperion.port(),
            }},
            {"id": "wled", "kind": "wled", "name": "WLED shelf", "rate_hz": 60, "settings": {
                "kind": "wled", "host": self.wled_http.authority(),
            }},
            {"id": "hue", "kind": "hue", "name": "Hue bridge", "rate_hz": 50, "settings": {
                "kind": "hue", "bridge_id": BRIDGE_ID, "address": self.hue_address(),
            }},
        ]})
    }

    /// Runs the node on this demo until `stop`, with the workers' commands given or the
    /// installed ones; returns its exit status. `args` gives the port and the log level.
    pub async fn run(
        &self,
        args: &RunArgs,
        engine: Option<EngineCommand>,
        capture: Option<CaptureCommand>,
        stop: impl Future<Output = ()> + Send,
    ) -> u8 {
        let location = LocationArgs {
            home: Some(self.home.clone()),
            service: false,
        };
        let args = RunArgs {
            port: Some(args.port.clone().unwrap_or(DEFAULT_PORT.to_string())),
            log_level: args.log_level.clone(),
            role: Some("controller".into()),
            remote_access: Some("off".into()),
            local_source: Some("on".into()),
            demo: true,
            ..RunArgs::default()
        };
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(PathBuf::from))
            .unwrap_or_default();
        node::run_inner(
            &location,
            &args,
            Some(engine.unwrap_or_else(|| engine_command(&exe_dir))),
            Some(capture.unwrap_or_else(|| capture_command(&exe_dir))),
            Some(self.registry()),
            stop,
        )
        .await
    }
}

/// `folo-source` with its synthetic player, seeded.
fn engine_command(exe_dir: &Path) -> EngineCommand {
    let mut command = EngineCommand::find(exe_dir);
    command.args = ["--demo", "--seed", "1"].map(Into::into).to_vec();
    command
}

/// `folo-capture` with its synthetic screen. It needs no desktop portal, so no scope either.
fn capture_command(exe_dir: &Path) -> CaptureCommand {
    let mut command = CaptureCommand::find(exe_dir);
    let backend = ["--backend", "synthetic"];
    command.run_args = backend.map(Into::into).to_vec();
    command
        .list_args
        .splice(0..0, backend.map(std::ffi::OsString::from));
    command.scope_launcher = None;
    command
}

/// The flags the demo doesn't take: they could point it at a real node's folders or open it to
/// the network.
fn refused(location: &LocationArgs, args: &RunArgs) -> bool {
    let only = RunArgs {
        port: None,
        log_level: None,
        demo: false,
        ..args.clone()
    };
    location.home.is_some() || location.service || only.is_given()
}

/// `folo run --demo` until `stop`; returns its exit status.
pub async fn run(
    location: &LocationArgs,
    args: &RunArgs,
    stop: impl Future<Output = ()> + Send,
) -> u8 {
    if refused(location, args) {
        eprintln!("--demo makes its own temporary home: it takes only --port and --log-level");
        return EXIT_USAGE;
    }
    match Demo::start().await {
        Ok(demo) => demo.run(args, None, None, stop).await,
        Err(why) => {
            eprintln!("the demo can't start: {why}");
            EXIT_FAILED
        }
    }
}

/// A music zone with one strip of `count` LEDs, which the provider `instance` calls `light`.
fn strip_zone(id: &str, name: &str, instance: &str, light: &str, count: usize) -> Value {
    let surface = format!("{id}-strip");
    json!({
        "id": id, "name": name, "type": "music",
        "targets": [{
            "id": light, "name": format!("{name} strip"), "kind": "line",
            "provider": {"instance": instance, "address": {"start": 0, "count": count}},
            "geometry": {"kind": "line", "count": count, "path": [
                {"x": -1.5, "y": 1.9, "z": 1.0}, {"x": 1.5, "y": 1.9, "z": 1.0},
            ]},
        }],
        "surfaces": [{
            "id": surface, "kind": "strip", "resolution": {"width": count, "height": 1},
            "role": "strip.main", "sources": ["local"],
        }],
        "mappings": [{
            "id": format!("{id}-mapping"), "surface": surface, "target": light,
            "method": "manual", "ranges": [{
                "cells": {"start": 0, "count": count}, "elements": {"start": 0, "count": count},
            }],
        }],
    })
}

/// Two music zones, on Hyperion and WLED, and a TV zone on the Hue lights.
fn zones() -> Value {
    // The fake bridge's lights by their ids, in the order the provider numbers their channels
    let lamp = json!({
        "id": "svc-lamp", "name": "Desk lamp", "kind": "point",
        "provider": {"instance": "hue", "address": {"channels": [0]}},
        "geometry": {"kind": "point", "position": {"x": -1.0, "y": 1.9, "z": 1.0}},
    });
    let gradient = json!({
        "id": "svc-strip", "name": "Gradient strip", "kind": "line",
        "provider": {"instance": "hue", "address": {"count": 3, "channels": [1, 2, 3]}},
        "geometry": {"kind": "line", "count": 3, "path": [
            {"x": -0.6, "y": 1.9, "z": 1.3}, {"x": 0.6, "y": 1.9, "z": 1.3},
        ]},
    });
    let on_screen = |target: &str| {
        json!({
            "id": format!("{target}-mapping"), "surface": "tv-screen", "target": target,
            "method": "plane", "kernel": {"type": "area", "radius": 0.5}, "edge": "clamp",
        })
    };
    let tv = json!({
        "id": "tv", "name": "TV", "type": "screen",
        "reference": {"kind": "tv", "position": {"x": 0.0, "y": 1.9, "z": 1.0}},
        "targets": [lamp, gradient],
        "surfaces": [{
            "id": "tv-screen", "kind": "canvas", "resolution": {"width": 64, "height": 36},
            "role": "canvas.screen", "sources": ["local"],
            "placement": {"kind": "plane", "plane": {
                "origin": {"x": -0.6, "y": 1.9, "z": 1.34},
                "u": {"x": 1.2, "y": 0.0, "z": 0.0}, "v": {"x": 0.0, "y": 0.0, "z": -0.68},
            }},
        }],
        "mappings": [on_screen("svc-lamp"), on_screen("svc-strip")],
    });
    json!({"schema_version": 2, "zones": [
        strip_zone("living-room", "Living room", "hyperion", "0", HYPERION_LEDS),
        strip_zone("shelf", "Shelf", "wled", "strip", WLED_LEDS),
        tv,
    ]})
}

fn show() -> Result<Value, String> {
    let mut strip: Value =
        serde_json::from_str(STRIP_SCENE).map_err(|e| format!("the default scene: {e}"))?;
    let mut strip = strip["scene"].take();
    strip["id"] = json!("music");
    strip["name"] = json!("Music");
    let screen = json!({
        "id": "screen", "name": "Screen", "layers_by_role": {"canvas.screen": [{
            "id": "1", "name": "Screen", "effect": {"id": "screen", "version": "1.0.0"},
            "params": {}, "region": {"kind": "rect"}, "blend": "max",
        }]},
    });
    Ok(json!({
        "schema_version": 2,
        "active": {"living-room": "music", "shelf": "music", "tv": "screen"},
        "scenes": [strip, screen],
    }))
}

fn sources() -> Value {
    json!({"schema_version": 2, "sources": [{
        "id": "local", "name": "This computer", "role": "owner",
        "surfaces": ["living-room-strip", "shelf-strip", "tv-screen"],
        "inputs": {
            "audio": {"device": "default"},
            "media": {"enabled": true},
            "screens": [{"id": SCREEN, "enabled": true}],
        },
    }]})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The instances of a providers document, as the store hands them to the registry.
    fn instances(document: &Value) -> Vec<ProviderInstance> {
        let stored = folo_store::parse(Doc::Providers, document.to_string().as_bytes()).unwrap();
        serde_json::from_value(stored["providers"].clone()).unwrap()
    }

    fn instance(settings: &Value) -> ProviderInstance {
        let one = json!({"id": "x", "kind": settings["kind"], "settings": settings});
        instances(&json!({"schema_version": 2, "providers": [one]})).remove(0)
    }

    #[test]
    fn it_takes_only_a_port_and_a_log_level() {
        let demo = RunArgs {
            demo: true,
            ..RunArgs::default()
        };
        let none = LocationArgs::default();
        let port = RunArgs {
            port: Some("9000".into()),
            log_level: Some("debug".into()),
            ..demo.clone()
        };
        assert!(!refused(&none, &demo) && !refused(&none, &port));
        let home = LocationArgs {
            home: Some("x".into()),
            service: false,
        };
        assert!(refused(&home, &demo));
        for args in [
            RunArgs {
                managed: true,
                ..demo.clone()
            },
            RunArgs {
                data_dir: Some("x".into()),
                ..demo.clone()
            },
            RunArgs {
                remote_access: Some("on".into()),
                ..demo.clone()
            },
        ] {
            assert!(refused(&none, &args), "{args:?}");
        }
    }

    #[test]
    fn the_workers_run_on_synthetic_inputs() {
        let dir = Path::new("nowhere");
        assert_eq!(engine_command(dir).args, ["--demo", "--seed", "1"]);
        let capture = capture_command(dir);
        assert_eq!(capture.run_args, ["--backend", "synthetic"]);
        assert_eq!(
            capture.list_args,
            ["--backend", "synthetic", "screens", "--json"]
        );
        assert!(capture.scope_launcher.is_none());
    }

    #[test]
    fn the_seed_is_clamped_to_itself() {
        // Whatever the store would change in a seeded value is a mistake in the seed
        for (doc, value) in [
            (Doc::Zones, zones()),
            (Doc::Show, show().unwrap()),
            (Doc::Sources, sources()),
        ] {
            let stored = folo_store::parse(doc, value.to_string().as_bytes()).unwrap();
            contains(&stored, &value, doc.file());
        }
        assert_eq!(crate::zones::check(&zones()).suppressed, []);
    }

    /// Everything in `part` is in `whole`, which may have more keys.
    fn contains(whole: &Value, part: &Value, at: &str) {
        match (whole, part) {
            (Value::Object(whole), Value::Object(part)) => {
                for (key, value) in part {
                    let found = whole
                        .get(key)
                        .unwrap_or_else(|| panic!("{at}.{key} is gone"));
                    contains(found, value, &format!("{at}.{key}"));
                }
            }
            (Value::Array(whole), Value::Array(part)) => {
                assert_eq!(whole.len(), part.len(), "{at}");
                for (i, (a, b)) in whole.iter().zip(part).enumerate() {
                    contains(a, b, &format!("{at}[{i}]"));
                }
            }
            (Value::Number(a), Value::Number(b)) => assert_eq!(a.as_f64(), b.as_f64(), "{at}"),
            _ => assert_eq!(whole, part, "{at}"),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_pairs_with_its_own_bridge_only() {
        let demo = Demo::start().await.unwrap();
        // A second bridge stands for a real one on the network
        let elsewhere = FakeBridge::start().await;
        let other = instance(&json!({
            "kind": "hue", "bridge_id": BRIDGE_ID,
            "address": format!("127.0.0.1:{}", elsewhere.endpoint.https_port),
        }));
        let registry = demo.registry();
        let request = folo_provider::PairRequest {
            device_name: "demo".into(),
            ..folo_provider::PairRequest::default()
        };
        let (waiting, _told) = tokio::sync::mpsc::channel(1);
        let refused = registry.pair(&other, request, waiting).unwrap().await;
        let Err(folo_provider::PairFailure::Failed(why)) = refused else {
            panic!("pairing elsewhere wasn't refused");
        };
        assert!(why.contains("simulated"), "{why}");
        // Nor does it ask who is there
        let asked = registry.probe(&other).unwrap().await;
        let why = asked.expect_err("a probe elsewhere is refused");
        assert!(why.to_string().contains("simulated"), "{why}");
        assert_eq!(elsewhere.requests(), Vec::<String>::new());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_reaches_and_finds_only_its_fakes_and_cleans_up() {
        let demo = Demo::start().await.unwrap();
        let registry = demo.registry();
        for own in instances(&demo.providers()) {
            let made = registry.create(&own, None);
            assert!(made.is_ok(), "{own:?}: {:?}", made.err());
        }
        for other in [
            json!({"kind": "hyperion"}), // localhost:19444, which may be a real one
            json!({"kind": "hyperion", "host": demo.hyperion.host(), "port": 19444}),
            json!({"kind": "wled", "host": "192.0.2.1"}),
            json!({"kind": "wled", "host": "127.0.0.1"}),
            json!({"kind": "hue", "bridge_id": BRIDGE_ID, "address": "192.0.2.1"}),
            json!({"kind": "hue", "bridge_id": BRIDGE_ID, "address": "127.0.0.1"}),
        ] {
            let refused = registry.create(&instance(&other), None).err();
            let why = refused.unwrap_or_else(|| panic!("{other} was allowed"));
            assert!(why.to_string().contains("simulated"), "{why}");
        }
        let kinds: Vec<_> = registry.kinds().collect();
        let found = registry.discover(&kinds).await;
        let addresses: Vec<&str> = found.iter().map(|d| d.address.as_str()).collect();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(addresses.contains(&demo.wled_http.authority().as_str()));
        assert!(addresses.contains(&demo.hue_address().as_str()));

        let home = demo.home().to_owned();
        assert!(home.join("zones.json").is_file());
        drop(demo);
        assert!(!home.exists());
    }
}
