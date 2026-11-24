use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use p_layer::config::{self, Config};
use p_layer::server::{self, AppState};
use p_layer::view::Sampler;
use p_roc::Root;

#[derive(Parser)]
#[command(name = "player", version, about = "A player for realtime hosts")]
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
}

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

fn serve(path: Option<PathBuf>) -> Result<(), String> {
    let explicit = path.is_some();
    let cfg = Config::load(&path.unwrap_or_else(|| config::DEFAULT_PATH.into()), explicit)?;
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
    }
}
