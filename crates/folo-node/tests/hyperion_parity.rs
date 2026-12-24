//! RB-10 step 5: a migrated v1 configuration drives a fake Hyperion through the node's real
//! output path, and the `color` lines it records are the bytes the legacy sender writes for the
//! same frames (`tests/golden/hyperion/parity.json`, made by the legacy `JsonClient` from the
//! renderer goldens, with the legacy origin "Audio Effects").
//!
//! The fake engine is this test binary run again by the node, as in `api.rs`: the test
//! `fake_engine_replay` acts as an engine when the link's variables are set. It repeats the frame
//! of the plan that the test's `go` file names, and the test names the next one when Hyperion has
//! got that one. Neither side counts on time: the node only draws the newest frame, so of two
//! sent together after a stall the first would be lost.

mod support;

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use folo_node::cli::LocationArgs;
use folo_provider_hyperion::testing::{FakeHyperion, edge_leds};
use folo_supervisor::EngineCommand;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

/// Where the test tells the engine what to send (the engine is a process of its own).
const SCRATCH: &str = env!("CARGO_TARGET_TMPDIR");
const PLAN: &str = "hyperion-parity-plan.json";
/// Holds how many of the plan's frames may be sent so far.
const GO: &str = "hyperion-parity-go";
/// Where the engine notes the width it was last asked to publish.
const WIDTH: &str = "hyperion-parity-width";
/// How often the engine repeats its frame and that it is active, as a real one does. The node
/// goes black half a second after the last frame, and two seconds after the last report.
const INTERVAL_MS: u64 = 25;
/// The parity run counts frames, so no other node of this binary runs beside it.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rpc(value: &Value) -> Message {
    let mut bytes = vec![0x01];
    bytes.extend_from_slice(value.to_string().as_bytes());
    Message::Binary(bytes.into())
}

/// A surface frame (type byte included) of rgb8 cells.
fn surface_frame(index: u16, sequence: u32, levels: &[u8]) -> Message {
    let width = u16::try_from(levels.len() / 3).unwrap();
    let mut bytes = vec![0x02];
    bytes.extend_from_slice(b"FOLS");
    bytes.extend_from_slice(&[1, 1, 2, 0]);
    bytes.extend_from_slice(&index.to_le_bytes());
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&sequence.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(levels);
    Message::Binary(bytes.into())
}

async fn engine(url: &str, token: &str) -> i32 {
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        "folo.source-link.v1".parse().unwrap(),
    );
    let Ok((mut socket, _)) = tokio_tungstenite::connect_async(request).await else {
        return 1;
    };
    let hello = json!({
        "version": ["1.3"],
        "node": {"id": "folo-source", "name": "fake", "version": "0", "platform": "test"},
        "purpose": {"kind": "local", "token": token},
    });
    socket
        .send(Message::Text(hello.to_string().into()))
        .await
        .unwrap();
    let Some(Ok(Message::Text(welcome))) = socket.next().await else {
        return 1;
    };
    if serde_json::from_str::<Value>(&welcome).unwrap()["result"] != "ok" {
        return 1;
    }
    let plan: Value = serde_json::from_slice(
        &std::fs::read(Path::new(SCRATCH).join(PLAN)).expect("the test wrote the plan"),
    )
    .unwrap();
    let rows: Vec<Vec<u8>> = plan["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            row.as_array()
                .unwrap()
                .iter()
                .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
                .collect()
        })
        .collect();
    let mut surface: Option<u16> = None;
    let mut sequence = 0u32;
    let mut last_row = 0usize;
    let mut tick = tokio::time::interval(Duration::from_millis(INTERVAL_MS));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                // Read while it is written, the number may be cut short: that is an earlier frame
                // or none, and the next tick reads it again
                let go = std::fs::read_to_string(Path::new(SCRATCH).join(GO)).ok();
                let row = go
                    .and_then(|go| go.parse::<usize>().ok()?.checked_sub(1))
                    .filter(|row| *row >= last_row)
                    .and_then(|row| Some((row, rows.get(row)?)));
                let (Some(index), Some((row, levels))) = (surface, row) else { continue };
                last_row = row;
                let active = json!({"jsonrpc": "2.0", "method": "activity",
                    "params": {"active": true}});
                if socket.send(rpc(&active)).await.is_err() {
                    return 1;
                }
                sequence += 1;
                if socket.send(surface_frame(index, sequence, levels)).await.is_err() {
                    return 1;
                }
            }
            message = socket.next() => {
                let Some(Ok(Message::Binary(bytes))) = message else { return 1 };
                let request: Value = serde_json::from_slice(&bytes[1..]).unwrap();
                if request["method"] == "config.apply" {
                    surface = request["params"]["publish"]["surfaces"][0]["index"]
                        .as_u64()
                        .and_then(|i| u16::try_from(i).ok());
                    let width = &request["params"]["publish"]["surfaces"][0]["width"];
                    std::fs::write(Path::new(SCRATCH).join(WIDTH), width.to_string()).unwrap();
                }
                let reply = json!({"jsonrpc": "2.0", "id": request["id"], "result": {}});
                socket.send(rpc(&reply)).await.unwrap();
                if request["method"] == "restart" {
                    let _ = socket.close(None).await;
                    return 0;
                }
            }
        }
    }
}

#[test]
fn fake_engine_replay() {
    let (Ok(url), Ok(token)) = (
        std::env::var("FOLO_SOURCE_LINK"),
        std::env::var("FOLO_SOURCE_TOKEN"),
    ) else {
        return; // an ordinary test run
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    std::process::exit(runtime.block_on(engine(&url, &token)));
}

/// The fake engine: this test binary run again.
fn replay_engine() -> EngineCommand {
    EngineCommand {
        program: std::env::current_exe().unwrap(),
        args: [
            "fake_engine_replay",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ]
        .map(Into::into)
        .to_vec(),
    }
}

/// A home holding a migrated configuration's documents, pointed at the fake Hyperion.
struct Home(PathBuf);

impl Home {
    fn migrated(config: &str, hyperion: &FakeHyperion, origin: &str) -> Self {
        let path = std::env::temp_dir().join(format!("folo-parity-{}", folo_store::new_id()));
        let out = root()
            .join("tests/golden/migration")
            .join(config)
            .join("out");
        copy_dir(&out, &path);
        let providers_file = path.join("providers.json");
        let mut providers: Value = read_json(&providers_file);
        let instance = &mut providers["providers"][0];
        instance["enabled"] = json!(true);
        instance["settings"]["host"] = json!(hyperion.host());
        instance["settings"]["port"] = json!(hyperion.port());
        instance["settings"]["origin"] = json!(origin);
        std::fs::write(&providers_file, providers.to_string()).unwrap();
        support::answer_the_warning(&path);
        // The migration's target `strip` is left as it is: it drives Hyperion instance 0
        Self(path)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn levels_of(line: &str) -> Vec<u8> {
    let command: Value = serde_json::from_str(line).unwrap();
    command["color"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| u8::try_from(v.as_u64().unwrap()).unwrap())
        .collect()
}

/// Runs the node on `home` with the built-in providers until the case's frames were sent, and
/// returns the `color` lines the fake Hyperion received, as [`compared`] reads them.
async fn run_case(config: &str, lines: &[String], origin: &str) -> Vec<String> {
    let hyperion = FakeHyperion::start().await;
    // As many LEDs as the configuration has, or the node would follow the fake's count
    hyperion.set_leds(0, edge_leds(levels_of(&lines[0]).len() / 3));
    let home = Home::migrated(config, &hyperion, origin);
    let rows: Vec<Vec<u8>> = lines.iter().map(|l| levels_of(l)).collect();
    std::fs::write(
        Path::new(SCRATCH).join(PLAN),
        json!({"rows": rows}).to_string(),
    )
    .unwrap();
    let _ = std::fs::remove_file(Path::new(SCRATCH).join(GO));
    let (args, _) = support::on_a_port_of_its_own();
    let location = LocationArgs {
        home: Some(home.0.clone()),
        service: false,
    };
    let command = replay_engine();
    let (stop, stopped) = oneshot::channel::<()>();
    let node = tokio::spawn(async move {
        folo_node::node::run_with(&location, &args, Some(command), async {
            let _ = stopped.await;
        })
        .await
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    while hyperion.connections() == 0 {
        assert!(
            Instant::now() < deadline,
            "{config}: the node never connected"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The sender is running once the node's idle black arrives
    while hyperion.color_frames().is_empty() {
        assert!(Instant::now() < deadline, "{config}: the sender never sent");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // One frame more each time Hyperion got the last one, then a moment more for any extra one.
    // At the deadline the caller's assertions report what is missing
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut allowed = 0;
    let mut named = Vec::new();
    loop {
        let arrived = compared(&hyperion, lines, &named).len();
        if arrived >= lines.len() || Instant::now() >= deadline {
            break;
        }
        if arrived + 1 > allowed {
            allowed = arrived + 1;
            // Taken before the engine can see it, so no frame of this number was sent earlier
            named.push((allowed, tokio::time::Instant::now()));
            std::fs::write(Path::new(SCRATCH).join(GO), allowed.to_string()).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let _ = stop.send(());
    assert_eq!(node.await.unwrap(), 0);
    let _ = std::fs::remove_file(Path::new(SCRATCH).join(GO));
    compared(&hyperion, lines, &named)
}

/// The node takes the engine's last frame for stale after this long (`folo_compositor::STALE_US`).
const STALE: Duration = Duration::from_millis(500);

/// The `color` lines the fake Hyperion got that are compared with `expected`. Left out are:
/// - consecutive repeats: keepalives, which the legacy sender also writes
/// - the idle black the node sends before the engine's first frame, as the studio's sender does
///   for silence
/// - a black that isn't expected and comes [`STALE`] or longer after the engine was told to send
///   the frame before it: the machine stalled, and the node rightly went dark. One that comes
///   sooner is an error and stays
///
/// `named` is when each number of frames was allowed. A stale black is at least [`STALE`] after
/// that, however late the fake reads. The time between two reads is no measure: after a stall,
/// lines sent half a second apart can be read together.
fn compared(
    hyperion: &FakeHyperion,
    expected: &[String],
    named: &[(usize, tokio::time::Instant)],
) -> Vec<String> {
    let dark = |line: &String| levels_of(line).iter().all(|v| *v == 0);
    let mut out: Vec<String> = Vec::new();
    for received in hyperion.color_frames() {
        if out.last() == Some(&received.line) {
            continue;
        }
        // Before the first frame is allowed, any black is the node's idle one
        let allowed_at = named.iter().rev().find(|(frames, _)| *frames <= out.len());
        let idle = allowed_at.is_none_or(|(_, at)| received.at.duration_since(*at) >= STALE);
        let wanted = expected.get(out.len()).is_some_and(dark);
        if idle && !wanted && dark(&received.line) {
            continue;
        }
        out.push(received.line);
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_led_count_rescales_the_stored_zones() {
    let _serial = ONE_AT_A_TIME.lock().await;
    let hyperion = FakeHyperion::start().await;
    let home = Home::migrated("builtin", &hyperion, "FOLO");
    let zones = |home: &Home| read_json(&home.0.join("zones.json"))["zones"][0].clone();
    let count = |home: &Home| {
        zones(home)["targets"][0]["geometry"]["count"]
            .as_u64()
            .unwrap()
    };
    let configured = usize::try_from(count(&home)).unwrap();
    hyperion.set_leds(0, edge_leds(configured));
    let (args, _) = support::on_a_port_of_its_own();
    let location = LocationArgs {
        home: Some(home.0.clone()),
        service: false,
    };
    std::fs::write(
        Path::new(SCRATCH).join(PLAN),
        json!({"rows": []}).to_string(),
    )
    .unwrap();
    let _ = std::fs::remove_file(Path::new(SCRATCH).join(WIDTH));
    let command = replay_engine();
    let (stop, stopped) = oneshot::channel::<()>();
    let node = tokio::spawn(async move {
        folo_node::node::run_with(&location, &args, Some(command), async {
            let _ = stopped.await;
        })
        .await
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    while hyperion.commands("serverinfo").len() < 2 {
        assert!(Instant::now() < deadline, "the node never described");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    hyperion.set_leds(0, edge_leds(configured * 2));
    let saved = || {
        let bytes = std::fs::read(home.0.join("led-counts.json")).ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()?["hyperion/0"]["count"].as_u64()
    };
    while saved() != Some((configured * 2) as u64) {
        assert!(Instant::now() < deadline, "the zones never followed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The zones are on disk by the time the count is
    assert_eq!(count(&home), (configured * 2) as u64);
    // And the engine is asked for the new width
    let width = || std::fs::read_to_string(Path::new(SCRATCH).join(WIDTH)).unwrap_or_default();
    while width() != (configured * 2).to_string() {
        assert!(Instant::now() < deadline, "the engine never got the width");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let zone = zones(&home);
    let doubled = json!({"start": 0, "count": configured * 2});
    assert_eq!(
        zone["targets"][0]["provider"]["address"]["count"],
        configured * 2
    );
    // The hand-set numbers stay; what they were written for is kept beside them
    assert_eq!(
        zone["mappings"][0]["ranges"][0]["elements"]["count"],
        configured
    );
    assert_eq!(zone["mappings"][0]["elements_count"], configured);
    assert_eq!(zone["surfaces"][0]["cells_width"], configured);
    assert_eq!(zone["surfaces"][0]["resolution"]["width"], doubled["count"]);
    let _ = stop.send(());
    assert_eq!(node.await.unwrap(), 0);
}

/// One request to the node, and the body of its answer.
fn request(port: u16, method: &str, path: &str, body: &[u8], status: u16) -> Vec<u8> {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
         Content-Type: application/zip\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&answer[..split]);
    assert!(head.starts_with(&format!("HTTP/1.1 {status} ")), "{head}");
    answer.split_off(split + 4)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_leaves_a_deliberately_short_target_short() {
    let _serial = ONE_AT_A_TIME.lock().await;
    let hyperion = FakeHyperion::start().await;
    let home = Home::migrated("builtin", &hyperion, "FOLO");
    let count = || {
        read_json(&home.0.join("zones.json"))["zones"][0]["targets"][0]["geometry"]["count"]
            .as_u64()
            .unwrap()
    };
    let short = count();
    // The strip was already twice as long as the target when the node last saw it
    let strip = usize::try_from(short * 2).unwrap();
    hyperion.set_leds(0, edge_leds(strip));
    std::fs::write(
        home.0.join("led-counts.json"),
        json!({"hyperion/0": {"count": strip}}).to_string(),
    )
    .unwrap();
    let (args, port) = support::on_a_port_of_its_own();
    let location = LocationArgs {
        home: Some(home.0.clone()),
        service: false,
    };
    let command = EngineCommand {
        program: home.0.join("no-engine"),
        args: Vec::new(),
    };
    let (stop, stopped) = oneshot::channel::<()>();
    let node = tokio::spawn(async move {
        folo_node::node::run_with(&location, &args, Some(command), async {
            let _ = stopped.await;
        })
        .await
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    let described = async |times: usize| {
        let from = hyperion.commands("serverinfo").len();
        while hyperion.commands("serverinfo").len() < from + times {
            assert!(Instant::now() < deadline, "the node never described");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    described(2).await;
    assert_eq!(count(), short);
    tokio::task::block_in_place(|| {
        let backup = request(port, "GET", "/api/v1/system/backup", &[], 200);
        request(port, "POST", "/api/v1/system/restore", &backup, 204);
    });
    described(2).await;
    let _ = stop.send(());
    assert_eq!(node.await.unwrap(), 0);
    assert_eq!(count(), short);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_migrated_configuration_sends_the_legacy_bytes_to_hyperion() {
    let _serial = ONE_AT_A_TIME.lock().await;
    let golden = read_json(&root().join("tests/golden/hyperion/parity.json"));
    let origin = golden["origin"].as_str().unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let config = case["config"].as_str().unwrap();
        let png = case["png"].as_str().unwrap();
        let expected: Vec<String> = case["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().trim_end().to_owned())
            .collect();
        let sent = run_case(config, &expected, origin).await;
        assert_eq!(
            sent.len(),
            expected.len(),
            "{config} {png}: how many frames"
        );
        for (i, (got, want)) in sent.iter().zip(&expected).enumerate() {
            assert_eq!(got, want, "{config} {png}: frame {i}");
        }
    }
}
