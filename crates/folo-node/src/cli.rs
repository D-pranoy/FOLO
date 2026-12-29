//! The `folo` command line (docs/architecture/control-plane.md#command-line):
//! the commands, their flags and exit statuses, and finding the home and
//! settings every command starts from.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory as _, Parser, Subcommand};
use folo_settings::folders::{self, Folders, Location, Platform};
use folo_settings::{Launch, Layered};

use crate::ask_cli::{self, AskArgs};

/// Exit statuses.
pub const EXIT_OK: u8 = 0;
pub const EXIT_FAILED: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
/// `run`: another node holds the home. `status`, `reload`: no node runs.
/// `config import`: the node runs.
pub const EXIT_NOT_HERE: u8 = 3;

/// Whether this build can run an effect engine and a capture agent on this
/// machine. A controller-only build can't (ADR-0055 D1).
pub const HAS_LOCAL_SOURCE: bool = cfg!(feature = "local-source");

/// Whether a client on loopback needs a key like any other: in the
/// controller-only build, where a proxy or a container network can make a
/// stranger look like this machine (ADR-0055 D8, provisional).
pub const LOOPBACK_NEEDS_KEY: bool = !HAS_LOCAL_SOURCE;

/// Whether many clients may share one address, as behind the gateway of a
/// container network: what one of them does wrong mustn't shut out the others
/// (ADR-0055 D11).
pub const SHARED_ADDRESSES: bool = !HAS_LOCAL_SOURCE;

#[derive(Parser, Debug)]
#[command(
    name = "folo",
    version,
    about = "The FOLO node. Without a command, it runs the node."
)]
pub struct Cli {
    #[command(flatten)]
    pub location: LocationArgs,
    #[command(subcommand)]
    pub command: Option<Command>,
    #[command(flatten)]
    pub run: RunArgs,
}

impl Cli {
    /// Parses the command line. `--home` and `--service` go anywhere; the
    /// node's own flags only without a command or after `run`. (clap's
    /// `args_conflicts_with_subcommands` would refuse `folo --home x status`.)
    ///
    /// # Errors
    ///
    /// A usage error, as clap reports it (exit status 2).
    pub fn try_parse_args<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let cli = Self::try_parse_from(args)?;
        if cli.command.is_some() && cli.run.is_given() {
            return Err(Self::command().error(
                ErrorKind::ArgumentConflict,
                "the node's flags go after `folo run`, or without a command",
            ));
        }
        Ok(cli)
    }
}

/// Where the node's home is; every command takes these.
#[derive(Args, Debug, Clone, Default)]
pub struct LocationArgs {
    /// Use this folder as the home: node.toml, the data and the logs.
    #[arg(long, global = true, value_name = "FOLDER")]
    pub home: Option<PathBuf>,
    /// Use the service's folders.
    #[arg(long, global = true)]
    pub service: bool,
}

/// `folo run`'s flags: the deployment overrides, and `--managed`.
#[derive(Args, Debug, Clone, Default)]
pub struct RunArgs {
    /// Started by the desktop app: node.toml only, no other flags.
    #[arg(long)]
    pub managed: bool,
    /// Try FOLO without lights: a temporary home, synthetic music and screen, and fake
    /// Hyperion, WLED and Hue devices on this computer. Takes --port and --log-level only.
    #[arg(long)]
    pub demo: bool,
    /// controller or source.
    #[arg(long, value_name = "ROLE")]
    pub role: Option<String>,
    /// The address to listen on while remote access is on.
    #[arg(long, value_name = "ADDRESS")]
    pub address: Option<String>,
    /// The port to listen on.
    #[arg(long, value_name = "PORT")]
    pub port: Option<String>,
    /// The data folder.
    #[arg(long = "data-dir", value_name = "FOLDER")]
    pub data_dir: Option<String>,
    /// Remote access: on or off.
    #[arg(long = "remote-access", value_name = "ON|OFF")]
    pub remote_access: Option<String>,
    /// A host name or address for the Host check; may be repeated.
    #[arg(long = "allowed-host", value_name = "HOST")]
    pub allowed_host: Vec<String>,
    /// error, warn, info, debug or trace.
    #[arg(long = "log-level", value_name = "LEVEL")]
    pub log_level: Option<String>,
    /// The local source: on or off.
    #[arg(long = "local-source", value_name = "ON|OFF")]
    pub local_source: Option<String>,
    /// Finding each other on the LAN over mDNS: on or off.
    #[arg(long, value_name = "ON|OFF")]
    pub discovery: Option<String>,
    /// Not a flag: a listener already bound to `127.0.0.1` and [`port`](Self::port), served
    /// instead of binding the port again. A test that picks a free port and lets go of it can
    /// lose it to another process before the node binds it.
    #[arg(skip)]
    pub listener: Option<Arc<std::net::TcpListener>>,
}

impl RunArgs {
    /// Whether any of these flags was given.
    #[must_use]
    pub fn is_given(&self) -> bool {
        self.managed || self.demo || !self.flags().is_empty()
    }

    /// The overrides as setting paths and values.
    #[must_use]
    pub fn flags(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        let mut one = |path: &'static str, value: &Option<String>| {
            if let Some(value) = value {
                out.push((path, value.clone()));
            }
        };
        one("role", &self.role);
        one("listen.address", &self.address);
        one("listen.port", &self.port);
        one("data_dir", &self.data_dir);
        one("remote_access.enabled", &self.remote_access);
        one("log_level", &self.log_level);
        one("local_source.enabled", &self.local_source);
        one("discovery.enabled", &self.discovery);
        for host in &self.allowed_host {
            out.push(("remote_access.allowed_hosts", host.clone()));
        }
        out
    }
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Run the node until it is stopped.
    Run(RunArgs),
    /// Whether the node on this machine answers: exit status 0 or 1. For a container's
    /// health check.
    Health {
        /// The port the node listens on, if not node.toml's.
        #[arg(long, value_name = "PORT")]
        port: Option<String>,
    },
    /// The node's status, from the running node or from the home's files.
    Status {
        /// Print the status as JSON.
        #[arg(long)]
        json: bool,
        /// The port the node listens on, if not node.toml's.
        #[arg(long, value_name = "PORT")]
        port: Option<String>,
    },
    /// Apply node.toml and the documents to the running node.
    Reload {
        /// The port the node listens on, if not node.toml's.
        #[arg(long, value_name = "PORT")]
        port: Option<String>,
    },
    /// The configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// The master admin key: print it, or replace it and print the new one.
    Token {
        #[command(subcommand)]
        command: TokenCommand,
    },
    /// The photosensitivity warning: read it, see whether light output waits for its answer, and
    /// answer it.
    FlashWarning {
        /// Answer it: on turns the flash limiter on in every zone, off goes on without it.
        #[arg(long, value_name = "on|off", value_parser = ["on", "off"])]
        limiter: Option<String>,
        /// The port the node listens on, if not node.toml's.
        #[arg(long, value_name = "PORT")]
        port: Option<String>,
    },
    /// Pairing recovery.
    Pair {
        #[command(subcommand)]
        command: PairCommand,
    },
    /// The controllers this source finds on the network. Their names prove nothing.
    Controllers {
        /// Print them as JSON.
        #[arg(long)]
        json: bool,
        /// The port the node listens on, if not node.toml's.
        #[arg(long, value_name = "PORT")]
        port: Option<String>,
    },
    /// Ask a controller to let this source in without an invite, by a code that people compare
    /// on both screens.
    Ask(AskArgs),
    /// This controller's name, fingerprint, public key and addresses, for a source that asks.
    Identity {
        /// Print them as JSON.
        #[arg(long)]
        json: bool,
        /// The port the node listens on, if not node.toml's.
        #[arg(long, value_name = "PORT")]
        port: Option<String>,
    },
    /// Join a controller with an invite: this node must run as a source.
    Join {
        /// The invite link; without it, or with `-`, it is read from standard input.
        code: Option<String>,
        /// The port the node listens on, if not node.toml's.
        #[arg(long, value_name = "PORT")]
        port: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommand {
    /// Import a legacy studio.json, from the given file or else as a first run would.
    Import {
        /// The studio.json to import.
        path: Option<PathBuf>,
    },
}

#[derive(Subcommand, Debug)]
pub enum TokenCommand {
    Show,
    Rotate,
}

#[derive(Subcommand, Debug)]
pub enum PairCommand {
    /// Forget this source's controller. The node must be stopped.
    Reset,
}

/// A command that couldn't go on: its exit status and what to say.
#[derive(Debug)]
pub struct Failure {
    pub status: u8,
    pub message: String,
}

impl Failure {
    pub fn new(status: u8, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

/// Everything a command needs to know about its node: folders and settings.
#[derive(Debug, Clone)]
pub struct Place {
    pub folders: Folders,
    pub layered: Layered,
    pub launch: Launch,
    /// Launched with `--service`, whatever folders it uses.
    pub service: bool,
    pub exe_dir: PathBuf,
    pub cwd: PathBuf,
}

/// The environment, as the settings and folders read it.
#[must_use]
pub fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Finds the home and reads the settings: `node.toml`, then for a
/// foreground launch the variables and `flags`.
///
/// # Errors
///
/// When the home can't be found or `node.toml` can't be read.
pub fn locate(
    location: &LocationArgs,
    flags: &[(&'static str, String)],
    launch: Launch,
) -> Result<Place, Failure> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .unwrap_or_default();
    locate_from(exe_dir, location, flags, launch)
}

/// The folder a person put the program in, where `portable.ini` and a portable
/// install's `data` are: the launcher's for a program in a version's folder,
/// `<folder>/versions/<version>/`, which the next update deletes. Otherwise
/// the program's own (docs/architecture/control-plane.md#folders).
fn install_dir(exe_dir: &Path) -> PathBuf {
    // Any file of the version's folder will do
    folo_update_apply::launcher_folder(&exe_dir.join("folo")).unwrap_or_else(|| exe_dir.to_owned())
}

/// [`locate`] for the program in `exe_dir`.
fn locate_from(
    exe_dir: PathBuf,
    location: &LocationArgs,
    flags: &[(&'static str, String)],
    launch: Launch,
) -> Result<Place, Failure> {
    let install_dir = install_dir(&exe_dir);
    let cwd = std::env::current_dir().unwrap_or_default();
    let home_override = location.home.clone().or_else(|| match launch {
        Launch::Foreground => env_var("FOLO_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
        Launch::Managed => None,
    });
    let place = Location {
        home: home_override,
        service: location.service,
        portable: install_dir.join("portable.ini").is_file(),
        exe_dir: install_dir,
        cwd: cwd.clone(),
        env: &env_var,
        platform: Platform::current(),
    };
    let (mode, home) =
        folders::home(&place).map_err(|e| Failure::new(EXIT_FAILED, e.to_string()))?;
    let settings_file = home.join("node.toml");
    let file = match std::fs::read_to_string(&settings_file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(Failure::new(
                EXIT_FAILED,
                format!("{}: {error}", settings_file.display()),
            ));
        }
    };
    let layered = folo_settings::layer(file.as_deref(), &env_var, flags, launch)
        .map_err(|e| Failure::new(EXIT_FAILED, format!("{}: {e}", settings_file.display())))?;
    let layered = fit_build(layered);
    let folders = folders::folders(&place, mode, &home, &layered.settings.data_dir)
        .map_err(|e| Failure::new(EXIT_FAILED, e.to_string()))?;
    Ok(Place {
        folders,
        layered,
        launch,
        service: location.service,
        exe_dir,
        cwd,
    })
}

/// The settings this build can follow: a controller-only build has no local
/// source, whatever they say (ADR-0055 D1).
pub(crate) fn fit_build(mut layered: Layered) -> Layered {
    if HAS_LOCAL_SOURCE {
        return layered;
    }
    let asked =
        |o: &folo_settings::Override| o.setting == "local_source.enabled" && o.value == true;
    if layered.overrides.iter().any(asked) {
        layered.warnings.push(
            "local_source.enabled is ignored: this is a controller-only build, without an effect engine".into(),
        );
    }
    layered.json["local_source"]["enabled"] = false.into();
    layered.settings.local_source.enabled = false;
    layered
}

/// Runs the command line, as `main` does.
#[must_use]
pub fn main() -> ExitCode {
    let cli = Cli::try_parse_args(std::env::args_os()).unwrap_or_else(|error| error.exit());
    let status = match cli.command {
        None => crate::node::main(&cli.location, &cli.run),
        Some(Command::Run(run)) => crate::node::main(&cli.location, &run),
        Some(Command::Health { port }) => crate::status::health_command(&cli.location, port),
        Some(Command::Status { json, port }) => crate::status::command(&cli.location, port, json),
        Some(Command::Reload { port }) => crate::status::reload_command(&cli.location, port),
        Some(Command::Config {
            command: ConfigCommand::Import { path },
        }) => crate::import::command(&cli.location, path),
        Some(Command::Token { command }) => crate::access::command(&cli.location, &command),
        Some(Command::FlashWarning { limiter, port }) => {
            crate::flash_warning::command(&cli.location, port, limiter.as_deref())
        }
        Some(Command::Pair {
            command: PairCommand::Reset,
        }) => crate::join::reset_command(&cli.location),
        Some(Command::Controllers { json, port }) => {
            ask_cli::controllers_command(&cli.location, port, json)
        }
        Some(Command::Ask(args)) => ask_cli::ask_command(&cli.location, args),
        Some(Command::Identity { json, port }) => {
            ask_cli::identity_command(&cli.location, port, json)
        }
        Some(Command::Join { code, port }) => crate::join::command(&cli.location, port, code),
    };
    ExitCode::from(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The home and data folder of the program in `exe_dir`.
    fn folders_of(exe_dir: &Path) -> Folders {
        let anywhere = LocationArgs {
            home: None,
            service: false,
        };
        // Managed, so that this process's variables don't matter
        let place = locate_from(exe_dir.to_owned(), &anywhere, &[], Launch::Managed).unwrap();
        assert_eq!(place.exe_dir, exe_dir, "the workers are beside the program");
        place.folders
    }

    /// An update deletes the old version's folder: the data mustn't be in it.
    #[test]
    fn a_portable_install_keeps_its_data_when_its_version_changes() {
        let root = std::env::temp_dir().join(format!("folo-portable-{}", folo_store::new_id()));
        let old = root.join("versions").join("1.1.0");
        let new = root.join("versions").join("1.2.0-beta.1");
        for folder in [&old, &new] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(root.join("portable.ini"), "").unwrap();
        std::fs::write(root.join("launcher.json"), "{}").unwrap();
        for version in [&old, &new] {
            let folders = folders_of(version);
            assert_eq!(folders.home, root.join("data"), "{}", version.display());
            assert_eq!(folders.data, root.join("data"));
        }
        // The settings the person made are still read after the update
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("data/node.toml"), "log_level = \"debug\"\n").unwrap();
        std::fs::remove_dir_all(&old).unwrap();
        let settings = folders_of(&new).settings_file();
        let kept = std::fs::read_to_string(settings).unwrap();
        assert!(kept.contains("debug"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_a_launcher_portable_data_is_beside_the_program() {
        let root = std::env::temp_dir().join(format!("folo-portable-{}", folo_store::new_id()));
        let plain = root.join("FOLO");
        // Looks like a version's folder, but no launcher is there
        let lookalike = root.join("versions").join("1.1.0");
        for folder in [&plain, &lookalike] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("portable.ini"), "").unwrap();
            assert_eq!(folders_of(folder).home, folder.join("data"));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_command_runs_the_node_with_its_flags() {
        let cli = Cli::try_parse_args(["folo", "--role", "source", "--port", "9000"]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(
            cli.run.flags(),
            [
                ("role", "source".to_owned()),
                ("listen.port", "9000".to_owned())
            ]
        );
    }

    #[test]
    fn location_flags_work_with_every_command() {
        let cli = Cli::try_parse_args(["folo", "status", "--json", "--home", "x"]).unwrap();
        assert_eq!(cli.location.home, Some(PathBuf::from("x")));
        assert!(matches!(
            cli.command,
            Some(Command::Status { json: true, .. })
        ));
        let cli = Cli::try_parse_args(["folo", "--service", "reload"]).unwrap();
        assert!(cli.location.service);
        let cli = Cli::try_parse_args(["folo", "--home", "x", "config", "import"]).unwrap();
        assert_eq!(cli.location.home, Some(PathBuf::from("x")));
        let cli = Cli::try_parse_args(["folo", "--home", "x", "run", "--port", "9000"]).unwrap();
        assert_eq!(cli.location.home, Some(PathBuf::from("x")));
    }

    #[test]
    fn the_nodes_flags_need_run_or_no_command() {
        for args in [
            &["folo", "--port", "9000", "status"][..],
            &["folo", "--managed", "run"][..],
            &["folo", "--log-level", "debug", "reload"][..],
        ] {
            let error = Cli::try_parse_args(args).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::ArgumentConflict, "{args:?}");
            assert_eq!(error.exit_code(), i32::from(EXIT_USAGE), "{args:?}");
        }
        let cli = Cli::try_parse_args(["folo", "status", "--port", "9000"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Status { port: Some(_), .. })
        ));
    }

    #[test]
    fn demo_goes_after_run_or_without_a_command() {
        for args in [&["folo", "run", "--demo"][..], &["folo", "--demo"][..]] {
            let cli = Cli::try_parse_args(args).unwrap();
            let run = match cli.command {
                Some(Command::Run(run)) => run,
                _ => cli.run,
            };
            assert!(run.demo, "{args:?}");
        }
        assert!(Cli::try_parse_args(["folo", "--demo", "status"]).is_err());
    }

    #[test]
    fn list_flags_repeat() {
        let cli =
            Cli::try_parse_args(["folo", "run", "--allowed-host", "a", "--allowed-host", "b"])
                .unwrap();
        let Some(Command::Run(run)) = cli.command else {
            panic!("not run");
        };
        assert_eq!(
            run.flags(),
            [
                ("remote_access.allowed_hosts", "a".to_owned()),
                ("remote_access.allowed_hosts", "b".to_owned())
            ]
        );
    }

    #[test]
    fn every_flag_is_in_the_control_plane() {
        let text = include_str!("../../../docs/architecture/control-plane.md");
        for spec in &folo_settings::SETTINGS {
            assert!(
                text.contains(&format!("`{}`", spec.variable)),
                "{}",
                spec.variable
            );
            assert!(text.contains(&format!("`{}", spec.flag)), "{}", spec.flag);
        }
        for command in [
            "folo run",
            "folo health",
            "folo status",
            "folo reload",
            "folo config import",
            "folo controllers",
            "folo ask",
            "folo identity",
            "folo join",
            "folo pair reset",
            "folo flash-warning",
            "folo token show\\|rotate",
        ] {
            assert!(text.contains(&format!("`{command}")), "{command}");
        }
    }

    #[test]
    fn a_controller_to_ask_is_given_in_one_way() {
        for args in [
            &["folo", "ask"][..],
            &["folo", "ask", "k3xq-2mfa-q7tc-4pzr", "--port", "9000"],
            &["folo", "ask", "--address", "a:1", "--public-key", "-k"],
            &["folo", "ask", "--address", "a:1", "--public-key=-k"],
            &["folo", "ask", "--cancel"],
        ] {
            assert!(Cli::try_parse_args(args).is_ok(), "{args:?}");
        }
        for args in [
            &["folo", "ask", "--address", "a:1"][..],
            &["folo", "ask", "--public-key", "k"],
            &["folo", "ask", "x", "--address", "a:1", "--public-key", "k"],
            &["folo", "ask", "x", "--cancel"],
        ] {
            assert!(Cli::try_parse_args(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn the_warning_is_answered_with_a_choice() {
        for args in [
            &["folo", "flash-warning", "--limiter"][..],
            &["folo", "flash-warning", "--limiter", "yes"][..],
        ] {
            assert!(Cli::try_parse_args(args).is_err(), "{args:?}");
        }
        let cli = Cli::try_parse_args(["folo", "flash-warning", "--limiter", "on"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::FlashWarning { limiter: Some(choice), .. }) if choice == "on"
        ));
    }

    #[test]
    fn usage_errors_exit_with_2() {
        let error = Cli::try_parse_args(["folo", "--bogus"]).unwrap_err();
        assert_eq!(error.exit_code(), i32::from(EXIT_USAGE));
    }
}
