//! The launcher with real processes (ADR-0053 D5 and D6): the trial, one
//! attempt only, and the rollback. This test program is the node: a copy of it
//! sits in each version's folder and does what the file `behaviour` says.

#[path = "../src/testing.rs"]
mod testing;

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use folo_update::InstallType;
use folo_update_apply::{EXIT_RESTART, Installed, Launcher, Startup, launcher_folder, startup};
use serde_json::json;
use testing::{Folder, PROGRAM, read_state, v, write_state};

const KIND: InstallType = if cfg!(windows) {
    InstallType::WindowsHeadless
} else {
    InstallType::LinuxHeadless
};

/// Not a test of its own: the node that the launcher starts. In a normal run
/// this program isn't in a version folder, and nothing happens.
#[test]
fn fake_node() {
    let executable = std::env::current_exe().unwrap();
    let Some(root) = launcher_folder(&executable) else {
        return;
    };
    let folder = executable.parent().unwrap();
    let version = folder.file_name().unwrap().to_str().unwrap();
    let mut log = fs::File::options()
        .append(true)
        .create(true)
        .open(root.join("starts"))
        .unwrap();
    writeln!(log, "{version}").unwrap();
    let start = || {
        let (home, data) = (root.join("home"), root.join("data"));
        let installed = Installed::detect(home, data, v(version), false);
        startup(&installed.unwrap().unwrap()).unwrap()
    };
    let behaviour = fs::read_to_string(folder.join("behaviour")).unwrap();
    let status = match behaviour.as_str() {
        "crash" => 9,
        "newer documents, then crash" => {
            // As a first start of a version with new schemas would
            fs::write(root.join("data/zones.json"), "newer").unwrap();
            fs::write(root.join("data/sources.json"), "newer").unwrap();
            fs::write(root.join("home/node.toml"), "newer").unwrap();
            9
        }
        #[cfg(unix)]
        "wait for a stop" => {
            fs::write(root.join("pid.new"), std::process::id().to_string()).unwrap();
            fs::rename(root.join("pid.new"), root.join("pid")).unwrap();
            std::thread::sleep(Duration::from_secs(120));
            0
        }
        #[cfg(unix)]
        "stop the launcher, then update" => {
            let trial = json!({"previous": version, "started": false});
            write_state(&root, &json!({"current": "1.2.0", "trial": trial}));
            let launcher = rustix::process::getppid().unwrap();
            rustix::process::kill_process(launcher, rustix::process::Signal::TERM).unwrap();
            // The signal it passes on may end this process first
            std::thread::sleep(Duration::from_millis(200));
            i32::from(EXIT_RESTART)
        }
        "crash on trial" => {
            assert!(matches!(start(), Startup::Trial(_)));
            9
        }
        "exit" => 0,
        "hang" => {
            std::thread::sleep(Duration::from_secs(120));
            0
        }
        "rolled back, then hang" => {
            write_state(&root, &json!({"current": "1.1.0", "failed": "1.2.0"}));
            std::thread::sleep(Duration::from_secs(120));
            0
        }
        "healthy" => {
            let Startup::Trial(trial) = start() else {
                panic!("not on trial");
            };
            trial.healthy().unwrap();
            4
        }
        "give up" => {
            let Startup::Trial(trial) = start() else {
                panic!("not on trial");
            };
            assert_eq!(
                trial.unhealthy().unwrap(),
                folo_update_apply::AfterTrial::Exit
            );
            i32::from(EXIT_RESTART)
        }
        "report" => match start() {
            Startup::Normal => 5,
            Startup::Failed(failed) if failed.rolled_back => 6,
            _ => 7,
        },
        "restart" => i32::from(EXIT_RESTART),
        "update" => {
            let trial = json!({"previous": version, "started": false});
            write_state(&root, &json!({"current": "1.2.0", "trial": trial}));
            i32::from(EXIT_RESTART)
        }
        other => panic!("unknown behaviour {other}"),
    };
    std::process::exit(status);
}

/// A link rather than a copy: these files are large, and Linux doesn't start
/// a file that is still open for writing, which another test's new process
/// can cause. A copy is only for another drive.
fn place(from: &Path, to: &Path) {
    if fs::hard_link(from, to).is_err() {
        fs::copy(from, to).unwrap();
    }
}

/// An install whose versions behave as told.
fn install(state: &serde_json::Value, versions: &[(&str, &str)]) -> Folder {
    install_in(Folder::new(), state, versions)
}

fn install_in(root: Folder, state: &serde_json::Value, versions: &[(&str, &str)]) -> Folder {
    let this = std::env::current_exe().unwrap();
    for (version, behaviour) in versions {
        let folder = root.join("versions").join(version);
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join(PROGRAM);
        place(&this, &program);
        fs::write(folder.join("install-type"), KIND.id()).unwrap();
        fs::write(folder.join("behaviour"), behaviour).unwrap();
    }
    write_state(&root, state);
    root
}

fn on_trial(started: bool) -> serde_json::Value {
    json!({"current": "1.2.0", "trial": {"previous": "1.1.0", "started": started}})
}

fn args() -> Vec<OsString> {
    ["fake_node", "--exact", "--nocapture"]
        .map(OsString::from)
        .to_vec()
}

/// Runs the launcher until it ends, and returns its status.
fn launch(root: &Path) -> i32 {
    launch_within(root, Duration::from_secs(100))
}

fn launch_within(root: &Path, limit: Duration) -> i32 {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(
            Launcher::new(root.to_owned())
                .with_limit(limit)
                .run(&args()),
        )
        .unwrap()
}

/// The versions that were started, in order.
fn starts(root: &Path) -> Vec<String> {
    fs::read_to_string(root.join("starts"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn assert_rolled_back(root: &Path) {
    let state = read_state(root);
    assert_eq!(state["current"], "1.1.0");
    assert_eq!(state["failed"], "1.2.0");
    assert!(state.get("trial").is_none(), "{state}");
}

#[test]
fn a_node_s_status_is_passed_on() {
    let root = install(&json!({"current": "1.1.0"}), &[("1.1.0", "crash")]);
    assert_eq!(launch(&root), 9);
    assert_eq!(starts(&root), ["1.1.0"]);
}

#[test]
fn an_update_restarts_into_the_new_version() {
    let root = install(
        &json!({"current": "1.1.0"}),
        &[("1.1.0", "update"), ("1.2.0", "healthy")],
    );
    assert_eq!(launch(&root), 4);
    assert_eq!(starts(&root), ["1.1.0", "1.2.0"]);
    let state = read_state(&root);
    assert_eq!(state["current"], "1.2.0");
    assert!(state.get("trial").is_none() && state.get("failed").is_none());
}

#[test]
fn asking_for_a_restart_without_an_update_ends_the_launcher() {
    let root = install(&json!({"current": "1.1.0"}), &[("1.1.0", "restart")]);
    assert_eq!(launch(&root), i32::from(EXIT_RESTART));
    assert_eq!(starts(&root), ["1.1.0"]);
}

/// Each way to end a trial without a healthy report: one start of the new
/// version, and the old one runs again and knows it.
#[test]
fn an_unhealthy_version_is_rolled_back_once() {
    for behaviour in ["crash", "crash on trial", "give up"] {
        let root = install(
            &on_trial(false),
            &[("1.1.0", "report"), ("1.2.0", behaviour)],
        );
        assert_eq!(launch(&root), 6, "{behaviour}");
        assert_eq!(starts(&root), ["1.2.0", "1.1.0"], "{behaviour}");
        assert_rolled_back(&root);
    }
}

/// An install with documents of its own, on trial.
fn install_with_documents(new: &str) -> Folder {
    let root = Folder::new();
    let (home, data) = (root.join("home"), root.join("data"));
    let mut state = on_trial(false);
    state["trial"]["documents"] = json!({"home": home, "data": data});
    let root = install_in(root, &state, &[("1.1.0", "report"), ("1.2.0", new)]);
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(home.join("node.toml"), "old").unwrap();
    fs::write(data.join("zones.json"), "old").unwrap();
    root
}

/// The program goes back, the documents don't: they stay as the new version
/// left them, and the copy from before is there for a person.
#[test]
fn a_rollback_keeps_a_copy_of_the_documents_and_leaves_them_alone() {
    let root = install_with_documents("newer documents, then crash");
    assert_eq!(launch(&root), 6);
    assert_eq!(starts(&root), ["1.2.0", "1.1.0"]);
    assert_rolled_back(&root);
    let read = |name: &str| fs::read_to_string(root.join(name)).ok();
    assert_eq!(read("data/zones.json").as_deref(), Some("newer"));
    assert_eq!(read("data/sources.json").as_deref(), Some("newer"));
    assert_eq!(read("home/node.toml").as_deref(), Some("newer"));
    let copy = root.join("data/updates/before-update");
    // An administrator gets none (ADR-0053 D12): CI's Windows runner is one
    if copy.exists() {
        assert_eq!(fs::read(copy.join("zones.json")).unwrap(), b"old");
        assert_eq!(fs::read(copy.join("node.toml")).unwrap(), b"old");
        assert!(!copy.join("sources.json").exists());
    }

    // And no later start touches them either
    fs::write(root.join("data/zones.json"), "weeks later").unwrap();
    assert_eq!(launch(&root), 6);
    assert_eq!(read("data/zones.json").as_deref(), Some("weeks later"));
}

/// The launcher was ended, and its node runs on: neither the trial nor the
/// documents are touched, before the trial and after its start.
#[test]
fn a_node_that_still_runs_is_left_alone() {
    let root = install_with_documents("healthy");
    let lock = testing::home_lock(&root.join("home"));
    for started in [false, true] {
        let mut state = read_state(&root);
        state["trial"]["started"] = json!(started);
        write_state(&root, &state);
        assert_eq!(launch(&root), 3);
        assert_eq!(starts(&root), [""; 0]);
        assert_eq!(read_state(&root), state);
        assert!(!root.join("data/updates").exists());
    }
    drop(lock);
    let mut state = read_state(&root);
    state["trial"]["started"] = json!(false);
    write_state(&root, &state);
    assert_eq!(launch(&root), 4);
    assert_eq!(starts(&root), ["1.2.0"]);
    // Healthy: the copy is no longer needed
    assert!(!root.join("data/updates/before-update").exists());
}

/// One that is just ending is waited for.
#[test]
fn a_node_that_is_ending_is_waited_for() {
    let root = install_with_documents("healthy");
    let lock = testing::home_lock(&root.join("home"));
    let ending = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        drop(lock);
    });
    assert_eq!(launch(&root), 4);
    ending.join().unwrap();
    assert_eq!(starts(&root), ["1.2.0"]);
}

/// A person has read the notice of a failed update: the copy stays, also
/// after more starts.
#[test]
fn reading_the_notice_keeps_the_copy() {
    let root = install_with_documents("newer documents, then crash");
    assert_eq!(launch(&root), 6);
    let copy = root.join("data/updates/before-update");
    let made = copy.exists(); // not for an administrator
    let mut state = read_state(&root);
    state.as_object_mut().unwrap().remove("failed");
    write_state(&root, &state);
    assert_eq!(launch(&root), 5);
    assert_eq!(copy.exists(), made);
}

/// Without room for the copy the new version doesn't start.
#[test]
fn an_update_without_its_copy_does_not_start() {
    let root = install_with_documents("newer documents, then crash");
    fs::remove_file(root.join("data/zones.json")).unwrap();
    fs::create_dir(root.join("data/zones.json")).unwrap();
    let code = launch(&root);
    if starts(&root) == ["1.2.0", "1.1.0"] {
        return; // an administrator's launcher makes no copy
    }
    assert_eq!(code, 6);
    assert_eq!(starts(&root), ["1.1.0"]);
    assert_rolled_back(&root);
}

#[cfg(unix)]
mod signals {
    use std::process::{Child, Stdio};

    use rustix::process::{Pid, Signal, kill_process, test_kill_process};

    use super::*;

    fn start_launcher(root: &Path) -> Child {
        let program = root.join(PROGRAM);
        place(Path::new(env!("CARGO_BIN_EXE_folo-launcher")), &program);
        Command::new(&program)
            .args(args())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn wait(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(60), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// systemd stops a service like this. The node gets the signal, the
    /// launcher waits for it, and nothing is left or started again.
    #[test]
    fn a_termination_signal_reaches_the_node() {
        let root = install(
            &json!({"current": "1.1.0"}),
            &[("1.1.0", "wait for a stop")],
        );
        let mut launcher = start_launcher(&root);
        let node = || fs::read_to_string(root.join("pid")).ok()?.parse().ok();
        wait("the node starts", || node().is_some());
        let node = Pid::from_raw(node().unwrap()).unwrap();
        kill_process(Pid::from_child(&launcher), Signal::TERM).unwrap();
        wait("the launcher ends", || {
            launcher.try_wait().unwrap().is_some()
        });
        assert!(test_kill_process(node).is_err(), "the node still runs");
        assert_eq!(starts(&root), ["1.1.0"]);
    }

    /// The signal comes as one version ends and before the next one starts.
    #[test]
    fn a_termination_signal_between_two_versions_stops_there() {
        let root = install(
            &json!({"current": "1.1.0"}),
            &[
                ("1.1.0", "stop the launcher, then update"),
                ("1.2.0", "healthy"),
            ],
        );
        let mut launcher = start_launcher(&root);
        wait("the launcher ends", || {
            launcher.try_wait().unwrap().is_some()
        });
        assert_eq!(starts(&root), ["1.1.0"]);
        // The update waits for the next start
        assert_eq!(read_state(&root)["trial"]["started"], false);
    }
}

#[test]
fn a_version_that_hangs_is_stopped_and_rolled_back() {
    let root = install(&on_trial(false), &[("1.1.0", "report"), ("1.2.0", "hang")]);
    let start = Instant::now();
    assert_eq!(launch_within(&root, Duration::from_secs(10)), 6);
    assert!(start.elapsed() < Duration::from_secs(100));
    assert_eq!(starts(&root), ["1.2.0", "1.1.0"]);
    assert_rolled_back(&root);
}

/// The power went during the trial: the next start doesn't try again.
#[test]
fn a_trial_cut_short_is_not_repeated() {
    let root = install(
        &on_trial(true),
        &[("1.1.0", "report"), ("1.2.0", "healthy")],
    );
    assert_eq!(launch(&root), 6);
    assert_eq!(starts(&root), ["1.1.0"]);
    assert_rolled_back(&root);
}

/// Keeps `launcher.json` as it is, as a full disk would. Returns whether
/// that works: not for a superuser.
fn freeze(root: &Path, frozen: bool) -> bool {
    // What the fake node and the launcher write to is there before
    for name in ["starts", "launcher.lock"] {
        fs::File::options()
            .append(true)
            .create(true)
            .open(root.join(name))
            .unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if frozen { 0o555 } else { 0o755 };
        fs::set_permissions(root, fs::Permissions::from_mode(mode)).unwrap();
        !frozen || fs::write(root.join("probe"), "").is_err()
    }
    #[cfg(windows)]
    {
        let state = root.join("launcher.json");
        let mut rights = fs::metadata(&state).unwrap().permissions();
        rights.set_readonly(frozen);
        fs::set_permissions(&state, rights).unwrap();
        true
    }
}

/// The old version runs although nothing can be written down: at the start
/// that finds the failed trial, at every later one, and before a trial.
#[test]
fn a_state_that_cannot_be_saved_still_starts_the_old_version() {
    for started in [true, false] {
        let state = on_trial(started);
        let root = install(&state, &[("1.1.0", "report"), ("1.2.0", "crash")]);
        if !freeze(&root, true) {
            return;
        }
        let codes = [launch(&root), launch(&root)];
        let after = read_state(&root);
        freeze(&root, false);
        // 5: to the old version nothing has happened yet
        assert_eq!(codes, [5, 5]);
        assert_eq!(starts(&root), ["1.1.0", "1.1.0"]);
        assert_eq!(after["trial"]["started"], started, "nothing was written");
        // Once it can be written, the update ends as usual
        if started {
            assert_eq!(launch(&root), 6);
            assert_rolled_back(&root);
        }
    }
}

/// Stopped on purpose: the update is given up, and nothing starts again.
#[test]
fn a_clean_stop_during_the_trial_stays_stopped() {
    let root = install(&on_trial(false), &[("1.1.0", "report"), ("1.2.0", "exit")]);
    assert_eq!(launch(&root), 0);
    assert_eq!(starts(&root), ["1.2.0"]);
    assert_rolled_back(&root);
}

/// A new version that isn't a program at all.
#[test]
fn a_version_that_cannot_start_is_rolled_back() {
    let root = install(&on_trial(false), &[("1.1.0", "report"), ("1.2.0", "exit")]);
    let program = root.join("versions/1.2.0").join(PROGRAM);
    fs::remove_file(&program).unwrap();
    assert_eq!(launch(&root), 6);
    assert_eq!(starts(&root), ["1.1.0"]);
    assert_rolled_back(&root);
}

/// Without the old version there is nothing to go back to: the new one stays,
/// and is started normally.
#[test]
fn a_missing_old_version_is_survived() {
    let root = install(&on_trial(false), &[("1.2.0", "crash")]);
    assert_eq!(launch(&root), 9);
    assert_eq!(starts(&root), ["1.2.0", "1.2.0"]);
    assert_eq!(read_state(&root)["current"], "1.2.0");
}

/// Its node looks at the trial, as every node does, and gets none of it.
#[test]
fn a_second_node_is_not_on_trial() {
    let root = install(&on_trial(true), &[("1.1.0", "crash"), ("1.2.0", "report")]);
    let lock = fs::File::create(root.join("launcher.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(launch(&root), 5);
    assert_eq!(read_state(&root), {
        let mut state = on_trial(true);
        state["format"] = json!(1);
        state["program"] = json!(PROGRAM);
        state
    });
}

/// The trial is gone from the file, but because someone went back: that is
/// no healthy report, and the version the file names runs next.
#[test]
fn a_rollback_by_someone_else_is_not_a_healthy_report() {
    let root = install(
        &on_trial(false),
        &[("1.1.0", "report"), ("1.2.0", "rolled back, then hang")],
    );
    assert_eq!(launch_within(&root, Duration::from_secs(10)), 6);
    assert_eq!(starts(&root), ["1.2.0", "1.1.0"]);
    assert_rolled_back(&root);
}

/// A second launcher, or a command such as `folo status`, runs the current
/// version and leaves the trial to the first.
#[test]
fn a_second_launcher_leaves_the_trial_alone() {
    let root = install(&on_trial(true), &[("1.1.0", "report"), ("1.2.0", "crash")]);
    let lock = fs::File::create(root.join("launcher.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(launch(&root), 9);
    assert_eq!(starts(&root), ["1.2.0"]);
    assert_eq!(read_state(&root)["trial"]["started"], true);
}

/// Installed by hand under `/usr/lib/folo`, for a service that may only read
/// it: the node runs, without a lock and without calling anything an error.
#[cfg(unix)]
#[test]
fn a_read_only_install_runs_without_a_lock() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = install(&json!({"current": "1.1.0"}), &[("1.1.0", "crash")]);
    let program = root.join(PROGRAM);
    place(Path::new(env!("CARGO_BIN_EXE_folo-launcher")), &program);
    fs::write(root.join("starts"), "").unwrap();
    fs::set_permissions(&*root, fs::Permissions::from_mode(0o555)).unwrap();
    let superuser = fs::write(root.join("probe"), "").is_ok();
    let output = Command::new(&program).args(args()).output().unwrap();
    fs::set_permissions(&*root, fs::Permissions::from_mode(0o755)).unwrap();
    if superuser {
        return; // may write everywhere
    }
    assert_eq!(output.status.code(), Some(9));
    assert!(!root.join("launcher.lock").exists());
    let text = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<_> = text.lines().filter(|l| l.contains("launcher:")).collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(lines[0].contains("may not write"), "{text}");
}

/// `folo status` while a trial is open and no node runs: it takes no lock,
/// so a node started meanwhile is watched, and it ends no trial.
#[test]
fn a_command_is_not_the_node() {
    let root = install(&on_trial(true), &[("1.1.0", "report"), ("1.2.0", "crash")]);
    let run = |command: &str| {
        let mut args = args();
        args.push(OsString::from(command));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(Launcher::new(root.to_path_buf()).run(&args))
            .unwrap()
    };
    // The test program takes the word as one more name of a test to run
    assert_eq!(run("status"), 9);
    assert!(!root.join("launcher.lock").exists());
    assert_eq!(starts(&root), ["1.2.0"]);
    assert_eq!(read_state(&root)["trial"]["started"], true);
}

/// The program itself, as the packages will have it.
#[test]
fn the_launcher_program_starts_the_current_version() {
    let root = install(&json!({"current": "1.1.0"}), &[("1.1.0", "crash")]);
    let program = root.join(PROGRAM);
    place(Path::new(env!("CARGO_BIN_EXE_folo-launcher")), &program);
    let status = Command::new(&program).args(args()).status().unwrap();
    assert_eq!(status.code(), Some(9));
    assert_eq!(starts(&root), ["1.1.0"]);

    fs::write(root.join("launcher.json"), "broken").unwrap();
    let output = Command::new(&program).args(args()).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(text.contains("launcher.json"), "{text}");
}
