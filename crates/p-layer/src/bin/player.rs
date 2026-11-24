use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use p_layer::config::{self, Config};
use p_layer::server::{self, AppState};
use p_layer::view::Sampler;
use p_roc::Root;

#[derive(Parser)]
#[command(name = "player", version = concat!(env!("CARGO_PKG_VERSION"), " (built from ", env!("BUILT_FROM"), ")"), about = "A player for realtime hosts")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the daemon: the Unix socket, and the read-only TCP listener if `listen` is set.
    Serve {
        /// The configuration file (default /etc/p-layer.toml; a missing default file means the defaults).
        #[arg(short, long, value_name = "PATH")]
        config: Option<PathBuf>,
    },
    /// Read and check what `serve` would, without binding or making anything; exit as `serve` would.
    Check {
        /// The configuration file, as for `serve`.
        #[arg(short, long, value_name = "PATH")]
        config: Option<PathBuf>,
    },
    /// The service `player` of the approval system: the views for agents, under an account of its own.
    #[cfg(feature = "service")]
    #[command(subcommand)]
    Service(ServiceCommand),
}

#[cfg(feature = "service")]
#[derive(Subcommand)]
enum ServiceCommand {
    /// Serve MCP over HTTPS, approvals from the site's broker; never as root.
    Serve {
        /// The settings file (default /etc/player.json).
        #[arg(short, long, value_name = "PATH")]
        config: Option<PathBuf>,
    },
    /// Read and check what `serve` would, without binding or making anything.
    Check {
        #[arg(short, long, value_name = "PATH")]
        config: Option<PathBuf>,
    },
    /// Whether the service on this host is ready: the daemon answers, the broker settings load, `listen` accepts. Exit 0
    /// or 3.
    Status {
        #[arg(short, long, value_name = "PATH")]
        config: Option<PathBuf>,
    },
    /// Make the service's key and its certificate from the host key, or renew it.
    Setup {
        #[arg(short, long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Only when the certificate is due, as the timer runs it.
        #[arg(long)]
        if_due: bool,
    },
}

#[cfg(feature = "service")]
fn service(command: ServiceCommand) -> ExitCode {
    use p_layer::service::run;
    let done = match command {
        ServiceCommand::Serve { config } => run::serve(config).map(|()| Vec::new()),
        ServiceCommand::Check { config } => run::check(config),
        ServiceCommand::Status { config } => run::status(config).map(|line| vec![line]),
        ServiceCommand::Setup { config, if_due } => run::setup(config, if_due).map(|line| vec![line]),
    };
    match done {
        Ok(lines) => {
            if !lines.is_empty() {
                println!("{}", lines.join("\n"));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("player service: {}", run::shown(&e));
            ExitCode::from(3)
        }
    }
}

/// What a successful `player check` did not look at.
const NOT_CHECKED: &str = "player check: not checked: binding the socket and `listen` (an address in use, a port \
                           that cannot be bound, a path too long for a socket), what is at the socket's path, and \
                           whether a missing socket directory can be made";

async fn stop_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut term) => {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        Err(_) => drop(tokio::signal::ctrl_c().await),
    }
}

fn load(path: Option<PathBuf>) -> Result<Config, String> {
    let explicit = path.is_some();
    Config::load(&path.unwrap_or_else(|| config::DEFAULT_PATH.into()), explicit)
}

/// What `serve` refuses before it binds, with nothing made or bound: the settings, and the socket's directory with
/// the check `bind_unix` applies. The lines to print on success.
fn check(path: Option<PathBuf>) -> Result<Vec<String>, String> {
    let shown =
        path.as_ref().map_or_else(|| format!("{} or the defaults", config::DEFAULT_PATH), |p| p.display().to_string());
    let cfg = load(path)?;
    let bind_error = |e: std::io::Error| format!("{}: cannot bind the socket: {e}", cfg.socket.display());
    let dir = cfg.socket.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let mut lines = vec![format!("player check: `player serve` would start with {shown}")];
    if dir.exists() {
        server::check_socket_dir(dir, p_ermit::peer::own_uid()).map_err(bind_error)?;
    } else {
        // `bind_unix` makes one level only.
        let parent = dir.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
        std::fs::metadata(parent).map_err(bind_error)?;
        lines.push(format!(
            "player check: {} is not there: `player serve` makes it (0755); under systemd, RuntimeDirectory= makes it",
            dir.display()
        ));
    }
    lines.push(NOT_CHECKED.to_owned());
    Ok(lines)
}

fn serve(path: Option<PathBuf>) -> Result<(), String> {
    let cfg = load(path)?;
    let sampler = Sampler::new(Root::system(), cfg.sample_interval / 2);
    let state = Arc::new(AppState::new(sampler, cfg.sample_interval));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the runtime: {e}"))?;
    runtime.block_on(async {
        eprintln!("player: serving on {}", cfg.socket.display());
        server::run(state, &cfg.socket, cfg.listen, stop_signal()).await
    })
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Serve { config } => match serve(config) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("player: {e}");
                ExitCode::from(3)
            }
        },
        Command::Check { config } => match check(config) {
            Ok(lines) => {
                println!("{}", lines.join("\n"));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("player: {e}");
                ExitCode::from(3)
            }
        },
        #[cfg(feature = "service")]
        Command::Service(command) => service(command),
    }
}
