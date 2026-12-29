//! `folo run --demo` (docs/process/testing-policy.md#demo-mode): the node on its temporary home
//! connects to the fake Hyperion, WLED and Hue devices, and with the real effect engine and
//! capture agent all three get light from the synthetic music and screen.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use folo_node::cli::RunArgs;
use folo_node::client;
use folo_node::demo::Demo;
use folo_provider_wled::testing::DdpPacket;
use folo_supervisor::EngineCommand;
use folo_supervisor::capture::CaptureCommand;
use serde_json::{Value, json};
use tokio::sync::oneshot;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn call(port: u16, method: &'static str, path: &'static str, body: Option<Value>) -> Value {
    let answer = tokio::task::spawn_blocking(move || {
        let body = body.map(|b| b.to_string());
        client::request(port, method, path, body.as_deref())
    })
    .await
    .unwrap();
    match answer {
        Ok((200..=299, body)) => serde_json::from_str(&body).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

async fn until(what: &str, seconds: u64, mut check: impl AsyncFnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !check().await {
        assert!(Instant::now() < deadline, "never: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

struct Running {
    demo: Arc<Demo>,
    port: u16,
    stop: oneshot::Sender<()>,
    node: tokio::task::JoinHandle<u8>,
}

async fn start(engine: Option<EngineCommand>, capture: Option<CaptureCommand>) -> Running {
    let demo = Arc::new(Demo::start().await.unwrap());
    let port = free_port();
    let (stop, stopped) = oneshot::channel::<()>();
    let node = {
        let demo = Arc::clone(&demo);
        tokio::spawn(async move {
            let args = RunArgs {
                port: Some(port.to_string()),
                ..RunArgs::default()
            };
            demo.run(&args, engine, capture, async {
                let _ = stopped.await;
            })
            .await
        })
    };
    Running {
        demo,
        port,
        stop,
        node,
    }
}

impl Running {
    /// Stops the node, and checks that it gave the lights back and left no folder.
    async fn finish(self) {
        let _ = self.stop.send(());
        assert_eq!(self.node.await.unwrap(), 0);
        assert_eq!(self.demo.hyperion.priorities(0), []);
        let home = self.demo.home().to_owned();
        drop(self.demo);
        assert!(!home.exists(), "{} stays", home.display());
    }
}

/// Without workers: the providers connect to the fakes, and discovery finds them.
#[tokio::test(flavor = "multi_thread")]
async fn the_node_connects_to_the_fakes() {
    let missing = PathBuf::from("no-such-program");
    let engine = EngineCommand {
        program: missing.clone(),
        args: Vec::new(),
    };
    let mut capture = CaptureCommand::find(&missing);
    capture.program.clone_from(&missing);
    capture.list_program = missing;
    capture.scope_launcher = None;
    let running = start(Some(engine), Some(capture)).await;
    let (demo, port) = (&running.demo, running.port);
    until("the Hyperion strip is driven", 60, async || {
        !demo.hyperion.color_frames().is_empty()
    })
    .await;
    until("the WLED device is driven", 60, async || {
        !demo.wled_udp.datagrams().is_empty()
    })
    .await;
    until("the Hue lights are streamed to", 60, async || {
        demo.hue.dtls.observed.lock().unwrap().handshakes > 0
    })
    .await;
    let zones = call(port, "GET", "/api/v1/zones", None).await;
    let zones = zones["zones"].as_array().or(zones.as_array()).unwrap();
    assert_eq!(zones.len(), 3, "{zones:?}");
    let kinds = json!({"kinds": ["hyperion", "wled", "hue"]});
    let found = call(port, "POST", "/api/v1/providers/discover", Some(kinds)).await;
    assert_eq!(found.as_array().map(Vec::len), Some(2), "{found}");
    running.finish().await;
}

/// `folo-capture` as cargo built it, beside the test's folder.
fn built_capture() -> Option<PathBuf> {
    let deps = std::env::current_exe().ok()?.parent()?.to_owned();
    let name = format!("folo-capture{}", std::env::consts::EXE_SUFFIX);
    Some(deps.parent()?.join(name)).filter(|path| path.is_file())
}

/// It runs when `FOLO_E2E=1` and `folo-source` is on the `PATH`, as in `real_engine.rs`.
#[tokio::test(flavor = "multi_thread")]
async fn synthetic_music_and_screen_light_every_device() {
    if std::env::var("FOLO_E2E").as_deref() != Ok("1") {
        eprintln!("skipped: set FOLO_E2E=1 with folo-source on the PATH");
        return;
    }
    let agent = built_capture();
    if agent.is_none() {
        eprintln!("no folo-capture was built: the Hue lights aren't checked");
    }
    let capture = agent.clone().map(|program| {
        let backend = ["--backend", "synthetic"].map(Into::into).to_vec();
        let mut list_args = backend.clone();
        list_args.extend(["screens", "--json"].map(Into::into));
        CaptureCommand {
            list_program: program.clone(),
            program,
            run_args: backend,
            list_args,
            scope_launcher: None,
        }
    });
    let running = start(None, capture).await;
    let demo = &running.demo;
    until("music on the Hyperion strip", 60, async || {
        let frames = demo.hyperion.color_frames();
        frames.iter().any(|f| f.levels().iter().any(|v| *v > 60))
    })
    .await;
    until("music on the WLED device", 60, async || {
        demo.wled_udp.datagrams().iter().any(|d| {
            DdpPacket::parse(d)
                .is_ok_and(|p| p.data.len() == 60 * 3 && p.data.iter().any(|v| *v > 60))
        })
    })
    .await;
    if agent.is_some() {
        // HueStream: a 52-byte header, then per channel its id and three 16-bit colours
        until("the screen on the Hue lights", 60, async || {
            demo.hue.dtls.datagrams().iter().any(|d| {
                d.starts_with(b"HueStream")
                    && d.get(52..).is_some_and(|channels| {
                        channels.chunks(7).any(|c| c[1..].iter().any(|v| *v > 60))
                    })
            })
        })
        .await;
    }
    let port = running.port;
    until("the fake player is shown", 30, async || {
        call(port, "GET", "/api/v1/sources/local/media", None)
            .await
            .to_string()
            .contains("Demo Player")
    })
    .await;
    let inputs = call(port, "GET", "/api/v1/sources/local/inputs", None).await;
    assert_eq!(inputs["default_output"], "Demo speakers", "{inputs}");
    if agent.is_some() {
        assert_eq!(inputs["screens"][0]["id"], "synthetic-0", "{inputs}");
    }
    running.finish().await;
}

#[test]
fn the_command_refuses_a_home_and_network_flags() {
    for extra in [&["--home", "x"][..], &["--remote-access", "on"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_folo"))
            .args(["run", "--demo"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{extra:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("temporary home"));
    }
}
