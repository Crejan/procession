use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use p_layer::config::{self, Config};
use p_layer::server::{self, AppState};
use p_layer::view::Sampler;
use p_layer::{client, table};
use p_roc::Root;

/// A player for realtime hosts. Exit codes: 0 ok, 3 failed (also: the daemon cannot be reached), 4 refused (a usage
/// error, a request the daemon refuses).
#[derive(Parser)]
#[command(name = "player", version = concat!(env!("CARGO_PKG_VERSION"), " (built from ", env!("BUILT_FROM"), ")"))]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Copy, Clone, ValueEnum)]
enum Format {
    Text,
    Json,
}

#[derive(Args)]
struct ViewArgs {
    /// The configuration file, as for `serve`: the daemon is asked on its `socket`.
    #[arg(short, long, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Output format: tables, or the record of the daemon's route as it came.
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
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
    /// The host view of the running daemon: CPUs with their role and load, the load average, isolation.
    Host(ViewArgs),
    /// The threads view of the running daemon; the filters are the route's, which checks them.
    Threads {
        #[command(flatten)]
        view: ViewArgs,
        /// Only threads of this kind (user, kernel, kworker, irq, softirq, ksoftirqd, rcu, migration).
        #[arg(long)]
        kind: Option<String>,
        /// Only threads whose allowed set holds this CPU.
        #[arg(long)]
        cpu: Option<String>,
        /// Only threads of this policy (other, fifo, rr, batch, idle, deadline).
        #[arg(long)]
        policy: Option<String>,
        /// Only threads of this unit (the daemon refuses it: not built).
        #[arg(long)]
        unit: Option<String>,
        /// Only threads with this text in the name or the command line, letter case ignored.
        #[arg(long)]
        text: Option<String>,
    },
    /// The IRQs view of the running daemon: affinity, IRQ thread, counts per CPU, rates.
    Irqs(ViewArgs),
    /// The kernel view of the running daemon: command line parameters, isolation, RT throttling, irqbalance.
    Kernel(ViewArgs),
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
                           that cannot be bound, a path too long for a socket), what is at the socket's path, \
                           whether a missing socket directory can be made, and giving the change socket to its group";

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

/// What `user_group` entitles now. Never a refusal: `serve` starts without the group, which is read at every act.
fn user_group_line(cfg: &Config) -> String {
    let Some(group) = cfg.user_group() else {
        return "player check: user_group is not set: no person may change anything".into();
    };
    let shown = p_ermit::text::escape_clipped(group, 64).text;
    match p_ermit::peer::group_id(group) {
        Ok(Some(gid)) => format!(
            "player check: user_group {shown:?} is gid {gid}: its members may have their own threads changed"
        ),
        Ok(None) => format!("player check: user_group: there is no group {shown:?}: no person may change anything"),
        Err(e) => format!("player check: user_group: cannot look up the group {shown:?} ({e}); it is read at every act"),
    }
}

/// What `serve` refuses before it binds, with nothing made or bound: the settings, and the socket's directory with
/// the check `bind_unix` applies. The lines to print on success.
fn check(path: Option<PathBuf>) -> Result<Vec<String>, String> {
    let shown =
        path.as_ref().map_or_else(|| format!("{} or the defaults", config::DEFAULT_PATH), |p| p.display().to_string());
    let cfg = load(path)?;
    let change = cfg.change_access()?;
    let bind_error = |e: std::io::Error| format!("{}: cannot bind the socket: {e}", cfg.socket.display());
    let dir = server::socket_dir(&cfg.socket);
    let mut lines = vec![format!("player check: `player serve` would start with {shown}")];
    lines.push(match change {
        Some(c) => format!(
            "player check: the change socket {} would admit uid {} only, group {} 0660",
            server::change_socket_path(&cfg.socket).display(),
            c.uid,
            c.gid
        ),
        None => "player check: no change socket (change_socket_account and change_socket_group are not set)".into(),
    });
    lines.push(user_group_line(&cfg));
    if dir.exists() {
        server::check_socket_dir(dir, p_ermit::peer::own_uid()).map_err(bind_error)?;
    } else {
        // `bind_unix` makes one level only.
        let parent = server::socket_dir(dir);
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
    let change = cfg.change_access()?;
    let sampler = Sampler::new(Root::system(), cfg.sample_interval / 2);
    let state = Arc::new(AppState::new(sampler, cfg.sample_interval));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the runtime: {e}"))?;
    runtime.block_on(async {
        eprintln!("player: serving on {}", cfg.socket.display());
        server::run(state, &cfg.socket, change, cfg.listen, stop_signal()).await
    })
}

/// How long the daemon may take for one view.
const VIEW_TIMEOUT: Duration = Duration::from_secs(10);

/// Why a view command did not print its view: exit 3, or 4.
enum Failure {
    Failed(String),
    Refused(String),
}

/// The record of `path` from the daemon at the configuration's socket, printed in `format` by `text`.
fn view(args: ViewArgs, path: &str, query: &str, text: fn(&serde_json::Value) -> String) -> Result<(), Failure> {
    let cfg = load(args.config).map_err(Failure::Failed)?;
    let socket = table::shown(&cfg.socket.display().to_string());
    let route = if query.is_empty() { path.to_owned() } else { format!("{path}?{query}") };
    let reply = client::get(&cfg.socket, &route, VIEW_TIMEOUT).map_err(|why| {
        Failure::Failed(format!("{socket}: cannot read {path} from the daemon ({why}); is `player serve` running?"))
    })?;
    let said = || format!("{}: {}", reply.check(), reply.message());
    match reply.status {
        200 => {}
        400..=499 => return Err(Failure::Refused(format!("{socket}: the daemon refused {path}: {}", said()))),
        status => {
            return Err(Failure::Failed(format!("{socket}: the daemon answered {path} with {status}: {}", said())));
        }
    }
    let not_a_record = || Failure::Failed(format!("{socket}: the answer to {path} is not a record fit to be shown"));
    if p_ermit::text::check(&reply.body).is_err() {
        return Err(not_a_record());
    }
    let record: serde_json::Value = serde_json::from_str(&reply.body).map_err(|_| not_a_record())?;
    match args.format {
        Format::Json => println!("{}", reply.body),
        Format::Text => print!("{}", text(&record)),
    }
    Ok(())
}

/// The threads filter as the route's query string, in the order of the command line's options.
fn thread_query(filters: [(&str, Option<String>); 5]) -> String {
    let pairs: Vec<(&str, String)> = filters.into_iter().filter_map(|(k, v)| Some((k, v?))).collect();
    serde_urlencoded::to_string(pairs).unwrap_or_default()
}

fn exit(done: Result<(), Failure>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Failed(e)) => {
            eprintln!("player: {e}");
            ExitCode::from(3)
        }
        Err(Failure::Refused(e)) => {
            eprintln!("player: {e}");
            ExitCode::from(4)
        }
    }
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(if e.use_stderr() { 4 } else { 0 });
        }
    };
    match cli.command {
        Command::Host(args) => exit(view(args, "/api/host", "", table::host)),
        Command::Threads { view: args, kind, cpu, policy, unit, text } => {
            let query =
                thread_query([("kind", kind), ("cpu", cpu), ("policy", policy), ("unit", unit), ("text", text)]);
            exit(view(args, "/api/threads", &query, table::threads))
        }
        Command::Irqs(args) => exit(view(args, "/api/irqs", "", table::irqs)),
        Command::Kernel(args) => exit(view(args, "/api/kernel", "", table::kernel)),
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
