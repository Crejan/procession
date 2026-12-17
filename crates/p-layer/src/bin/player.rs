use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use p_layer::config::{self, Config};
use p_layer::engine::Engine;
use p_layer::person;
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
enum WsCommand {
    /// The registered workspaces and the units of each.
    List(ViewArgs),
    /// Register a directory of `.service` files (`<dir>/<hostname>/` of it where that exists). It is named by the last
    /// component of its path. Written to ~/.config/p-layer/workspaces.toml by this command, without the daemon.
    Add {
        /// The directory.
        dir: PathBuf,
    },
    /// Forget a workspace, by its name or its directory. The directory and the links already made stay.
    Remove {
        /// The workspace's name, or its directory.
        which: String,
    },
}

#[derive(Args)]
struct UnitArgs {
    #[command(flatten)]
    view: ViewArgs,
    /// The unit, as `name` or `name.service`.
    unit: Option<String>,
    /// The workspace, where the unit's name is in more than one.
    #[arg(long, value_name = "NAME")]
    ws: Option<String>,
}

#[derive(Args)]
struct UnitVerb {
    #[command(flatten)]
    view: ViewArgs,
    /// The unit, as `name` or `name.service`.
    unit: String,
    /// The workspace, where the unit's name is in more than one.
    #[arg(long, value_name = "NAME")]
    ws: Option<String>,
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
    /// Change one of your own threads: its CPUs, policy, priority or nice, each checked by the daemon against the same
    /// rules as an agent's change. As an administrator (root, or a member of the daemon's `admin_group`) any thread,
    /// a kernel thread and an IRQ thread (`irqs` shows its tid) included, bound by no limit of the thread. The ids it
    /// prints are the ones `undo` takes.
    Tune {
        #[command(flatten)]
        view: ViewArgs,
        /// The thread (or give a unit).
        #[arg(long, conflicts_with = "unit")]
        tid: Option<i32>,
        /// A unit of your workspaces, as `name` or `name.service`: its tuning is written into its file in the
        /// workspace, and the threads of the running unit that still have the file's previous setting get the new one.
        unit: Option<String>,
        /// The workspace, where the unit's name is in more than one.
        #[arg(long, value_name = "NAME", requires = "unit")]
        ws: Option<String>,
        /// The CPUs it may run on, as a list: 0-3,6.
        #[arg(long)]
        cpus: Option<String>,
        /// The scheduling policy: other, fifo or rr.
        #[arg(long)]
        policy: Option<String>,
        /// The priority of a realtime policy (1 to 99); without --policy, of the thread's own.
        #[arg(long)]
        priority: Option<u8>,
        /// The nice value, -20 to 19.
        #[arg(long, allow_hyphen_values = true)]
        nice: Option<i32>,
    },
    /// Change the CPUs an IRQ may be served on (an administrator's act: root, or a member of the daemon's
    /// `admin_group`). The change is not kept over a reboot, and a boot-time pinning or irqbalance may undo it.
    /// The id it prints is the one `undo` takes.
    Irq {
        #[command(flatten)]
        view: ViewArgs,
        /// The IRQ, as the first column of `irqs`.
        irq: u32,
        /// The CPUs, as a list: 0-3,6.
        #[arg(long)]
        cpus: String,
    },
    /// Put a debug wrapper in front of a unit's command (strace, ltrace, valgrind, perf-record, heaptrack, or
    /// one the site configured), or take it away. It is a drop-in in your own systemd user configuration and takes effect
    /// at the unit's next start; its output is in `$XDG_RUNTIME_DIR/p-layer/`.
    Debug {
        #[command(flatten)]
        unit: UnitVerb,
        /// The wrapper.
        #[arg(required_unless_present = "clear", conflicts_with = "clear")]
        preset: Option<String>,
        /// Take the wrapper away.
        #[arg(long)]
        clear: bool,
    },
    /// The journal of a unit: its last entries, or with `-f` those that follow, until interrupted.
    Logs {
        #[command(flatten)]
        unit: UnitVerb,
        /// Keep printing what the journal gets.
        #[arg(short, long)]
        follow: bool,
    },
    /// Turn lingering on for an account, or off with `--off` (an administrator's act): its user units then outlive its
    /// login sessions.
    Linger {
        #[command(flatten)]
        view: ViewArgs,
        /// The account's login.
        login: String,
        /// Turn it off.
        #[arg(long)]
        off: bool,
    },
    /// Your recent changes, the oldest first, each with the id `undo` takes. They do not outlive the daemon.
    Changes(ViewArgs),
    /// Revert one of your changes (by default your last): the old value is put back, checked by the same rules as any
    /// change, so it is refused where they would refuse the old value.
    Undo {
        #[command(flatten)]
        view: ViewArgs,
        /// The id from `changes`, or its first eight or more characters.
        id: Option<String>,
    },
    /// Your workspaces: directories of `.service` files that `player` links into your systemd user manager.
    #[command(subcommand)]
    Ws(WsCommand),
    /// The units of your workspaces and their state: the link, active and sub state, main PID, restarts. Without a
    /// unit, every unit of every workspace (or of `--ws`).
    Status {
        #[command(flatten)]
        unit: UnitArgs,
    },
    /// Start a unit of a workspace in your user manager, linking it first where it is not. Waits for the manager's word.
    Start(UnitVerb),
    /// Stop a unit.
    Stop(UnitVerb),
    /// Restart a unit, linking it first where it is not.
    Restart(UnitVerb),
    /// Enable a unit (its `[Install]` section), linking it first where it is not. With `--replace`, a link to another
    /// file of that name is replaced; a file is never.
    Enable {
        #[command(flatten)]
        unit: UnitVerb,
        /// Replace a conflicting link.
        #[arg(long)]
        replace: bool,
    },
    /// Disable a unit. systemd takes the link made for it away too; a running unit keeps running, and `stop` still stops it.
    Disable(UnitVerb),
    /// The views live in a terminal (hosts, threads, IRQs, kernel parameters, units and their journal, your changes), and on
    /// the selected row the acts of the commands above. A change is made only after a screen that shows it as it will be
    /// sent and a `y`; any other key cancels. Runs as you, on the daemon's socket, like the commands.
    Tui(ViewArgs),
    /// What `serve` runs as the user to talk to the user's systemd manager; not for a person to run.
    #[command(name = "unit-helper", hide = true)]
    UnitHelper,
    /// The keys each settings file of this build accepts, one line per file: its path, then the keys in the order they
    /// are declared, a key of a nested table as `table.key`. Reads no file, asks no daemon.
    Keys,
    /// The service `player` of the approval system: the views for agents, under an account of its own.
    #[cfg(feature = "service")]
    #[command(subcommand)]
    Service(ServiceCommand),
    /// A browser session: reads the delegation `pledge agents start` writes from standard input, prints the address to
    /// open (its fragment holds the session's secret) and serves the pages on a socket of your own until the session
    /// ends. A change a page asks for is a call signed with the delegation, approved as an agent's is.
    #[cfg(feature = "web")]
    Web {
        /// The configuration file, as for `serve`: the daemon is read on its `socket`.
        #[arg(short, long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// The port of the address printed: the local port you forward the socket to (`ssh -L PORT:SOCKET host player web`).
        #[arg(long, default_value_t = p_layer::web::DEFAULT_PORT)]
        port: u16,
        /// The session's socket (default: player-web.sock in your runtime directory, /run/user/UID).
        #[arg(long, value_name = "PATH")]
        socket: Option<PathBuf>,
        /// The host of the bundle's service `player`, where the bundle names more than one.
        #[arg(long, value_name = "HOST")]
        host: Option<String>,
    },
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
    /// or 3. And whether it is in the broker's list of services, which changes no exit code.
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
        ServiceCommand::Status { config } => run::status(config),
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

/// A settings type's keys, from its serde derive.
type KeysOf = fn() -> Result<&'static [&'static str], p_ermit::settings::NotAStruct>;

/// A settings file this build reads: its path, its keys, and those of its keys that are tables with keys of their own.
struct SettingsFile {
    path: &'static str,
    keys: KeysOf,
    nested: &'static [(&'static str, KeysOf)],
}

const SETTINGS_FILES: &[SettingsFile] = &[
    SettingsFile {
        path: config::DEFAULT_PATH,
        keys: p_ermit::settings::keys::<Config>,
        nested: &[("debug_wrapper", p_ermit::settings::keys::<config::DebugWrapper>)],
    },
    #[cfg(feature = "service")]
    SettingsFile {
        path: p_layer::service::settings::DEFAULT_FILE,
        keys: p_ermit::settings::keys::<p_layer::service::settings::Settings>,
        nested: &[("broker", p_ermit::settings::keys::<p_act::service::BrokerBlock>)],
    },
];

/// The lines of `player keys`: per settings file its path, then its keys, separated by single spaces.
fn keys_lines() -> Result<Vec<String>, String> {
    SETTINGS_FILES.iter().map(keys_line).collect()
}

fn keys_line(file: &SettingsFile) -> Result<String, String> {
    let top = (file.keys)().map_err(|e| format!("{}: {e}", file.path))?;
    if let Some((parent, _)) = file.nested.iter().find(|(parent, _)| !top.contains(parent)) {
        return Err(format!("{}: {parent} is not one of its keys", file.path));
    }
    let mut words = vec![file.path.to_owned()];
    for key in top {
        words.push((*key).to_owned());
        if let Some((_, nested)) = file.nested.iter().find(|(parent, _)| parent == key) {
            let inner = nested().map_err(|e| format!("{}: {key}: {e}", file.path))?;
            words.extend(inner.iter().map(|k| format!("{key}.{k}")));
        }
    }
    Ok(words.join(" "))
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
        Ok(Some(gid)) => {
            format!("player check: user_group {shown:?} is gid {gid}: its members may have their own threads changed")
        }
        Ok(None) => format!("player check: user_group: there is no group {shown:?}: no person may change anything"),
        Err(e) => {
            format!("player check: user_group: cannot look up the group {shown:?} ({e}); it is read at every act")
        }
    }
}

/// What `serve` refuses before it binds, with nothing made or bound: the settings, and the socket's directory and its
/// ancestors with the checks `bind_unix` applies. The lines to print on success.
fn check(path: Option<PathBuf>) -> Result<Vec<String>, String> {
    let shown =
        path.as_ref().map_or_else(|| format!("{} or the defaults", config::DEFAULT_PATH), |p| p.display().to_string());
    let cfg = load(path)?;
    let change = cfg.change_access()?;
    let bind_error = |e: std::io::Error| format!("{}: cannot bind the socket: {e}", cfg.socket.display());
    let (dir, uid) = (server::socket_dir(&cfg.socket), p_ermit::peer::own_uid());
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
        server::check_socket_dir(dir, uid).map_err(bind_error)?;
    } else {
        // Also a missing parent: `bind_unix` makes one level only.
        server::check_socket_ancestors(dir, uid).map_err(bind_error)?;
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
    // One engine, so that the record of the changes is one: what an agent did is what `changes` shows and `undo` reverts.
    let engine = Arc::new(Engine::new(&cfg, person::System, Root::system(), p_roc::usher::CONFIG_PATH));
    let access = cfg.change_access()?;
    let sampler = Sampler::new(Root::system(), cfg.sample_interval / 2);
    let wrappers = cfg
        .debug_wrapper
        .iter()
        .map(|w| p_layer::unitfile::Wrapper { id: w.id.clone(), command: w.command.clone() })
        .collect();
    let engine_for_change = Arc::clone(&engine);
    let mut state = AppState::new(sampler, cfg.sample_interval).with_changes(engine).with_debug_wrappers(wrappers);
    // The unit routes run this program as the person; without its path they are not served.
    match std::env::current_exe() {
        Ok(helper) => state = state.with_units(helper),
        Err(e) => eprintln!("player: the unit routes are off: cannot find this program ({})", e.kind()),
    }
    let manage =
        state.units.clone().map(|units| p_layer::manage::Manage { units, wrappers: state.debug_wrappers.clone() });
    let change = access.map(|access| server::ChangeSocket { access, engine: Arc::clone(&engine_for_change), manage });
    let state = Arc::new(state);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the runtime: {e}"))?;
    runtime.block_on(async {
        eprintln!("player: serving on {}", cfg.socket.display());
        server::run(state, &cfg.socket, change, cfg.listen, stop_signal()).await
    })
}

/// How long the daemon may take for one view. An act waits `units::ACT_TIMEOUT`.
const VIEW_TIMEOUT: Duration = Duration::from_secs(10);

/// Why a view command did not print its view: exit 3, or 4.
enum Failure {
    Failed(String),
    Refused(String),
}

/// The record of `path` from the daemon at the configuration's socket, printed in `format` by `text`.
fn view(args: ViewArgs, path: &str, query: &str, text: fn(&serde_json::Value) -> String) -> Result<(), Failure> {
    let cfg = load(args.config).map_err(Failure::Failed)?;
    let route = if query.is_empty() { path.to_owned() } else { format!("{path}?{query}") };
    let reply = client::get(&cfg.socket, &route, VIEW_TIMEOUT);
    shown_reply(&cfg, args.format, path, reply, text)
}

/// A change: `POST path` with `body` on the view socket, with a descriptor on its first message.
fn change(args: ViewArgs, path: &str, body: &str, text: fn(&serde_json::Value) -> String) -> Result<(), Failure> {
    let cfg = load(args.config).map_err(Failure::Failed)?;
    let reply = client::post_change(&cfg.socket, path, body, p_layer::units::ACT_TIMEOUT);
    shown_reply(&cfg, args.format, path, reply, text)
}

fn shown_reply(
    cfg: &Config,
    format: Format,
    path: &str,
    reply: Result<client::Reply, client::GetError>,
    text: fn(&serde_json::Value) -> String,
) -> Result<(), Failure> {
    let (body, record) = record_of(cfg, path, reply)?;
    match format {
        Format::Json => println!("{body}"),
        Format::Text => print!("{}", text(&record)),
    }
    Ok(())
}

/// The daemon's answer as a record, or why there is none.
fn record_of(
    cfg: &Config,
    path: &str,
    reply: Result<client::Reply, client::GetError>,
) -> Result<(String, serde_json::Value), Failure> {
    let socket = table::shown(&cfg.socket.display().to_string());
    let reply = reply.map_err(|why| {
        Failure::Failed(format!("{socket}: cannot read {path} from the daemon ({why}); is `player serve` running?"))
    })?;
    let said = || format!("{}: {}", reply.check(), reply.message());
    match reply.status {
        200 => {}
        400..=499 => {
            // What a refused tuning had done before it stopped is shown, with the ids `undo` takes.
            if let Ok(refusal) = serde_json::from_str::<serde_json::Value>(&reply.body)
                && refusal["applied"].is_array()
                && p_ermit::text::check(&reply.body).is_ok()
            {
                print!("{}", table::done(&serde_json::json!({ "changes": refusal["applied"] })));
            }
            return Err(Failure::Refused(format!("{socket}: the daemon refused {path}: {}", said())));
        }
        status => {
            return Err(Failure::Failed(format!("{socket}: the daemon answered {path} with {status}: {}", said())));
        }
    }
    let not_a_record = || Failure::Failed(format!("{socket}: the answer to {path} is not a record fit to be shown"));
    if p_ermit::text::check(&reply.body).is_err() {
        return Err(not_a_record());
    }
    let record: serde_json::Value = serde_json::from_str(&reply.body).map_err(|_| not_a_record())?;
    Ok((reply.body, record))
}

/// `undo`: the change named, or the caller's last.
fn undo(args: ViewArgs, id: Option<String>) -> Result<(), Failure> {
    let id = match id {
        Some(id) => id,
        None => {
            let cfg = load(args.config.clone()).map_err(Failure::Failed)?;
            let socket = table::shown(&cfg.socket.display().to_string());
            let reply = client::get(&cfg.socket, "/api/changes", VIEW_TIMEOUT).map_err(|why| {
                Failure::Failed(format!(
                    "{socket}: cannot read /api/changes from the daemon ({why}); is `player serve` running?"
                ))
            })?;
            let record: serde_json::Value = serde_json::from_str(&reply.body).unwrap_or_default();
            let last = record["changes"].as_array().and_then(|c| c.last()).and_then(|c| c["id"].as_str());
            match (reply.status, last) {
                (200, Some(id)) => id.to_owned(),
                (200, None) => return Err(Failure::Refused("you have no change to undo".into())),
                _ => {
                    return Err(Failure::Failed(format!(
                        "{socket}: the daemon answered /api/changes with {}",
                        reply.status
                    )));
                }
            }
        }
    };
    change(args, &format!("/api/changes/{id}/revert"), "", table::done)
}

/// The unit's file name: `name` is `name.service`.
fn unit_file_name(unit: &str) -> String {
    if unit.ends_with(".service") { unit.to_owned() } else { format!("{unit}.service") }
}

fn local_failure(p: p_layer::workspaces::Problem) -> Failure {
    match p.check {
        "workspaces_file" | "account" => Failure::Failed(format!("{p}")),
        _ => Failure::Refused(format!("{p}")),
    }
}

/// `ws add` and `ws remove`: the person's own file, written by this command as that person.
fn ws_edit(add: Option<PathBuf>, which: String) -> Result<(), Failure> {
    let home = p_layer::workspaces::home_of(p_ermit::peer::own_uid()).map_err(local_failure)?;
    if let Some(dir) = add {
        let w = p_layer::workspaces::add(&home.dir, &dir).map_err(local_failure)?;
        println!("registered {} ({})", table::shown(&w.name), table::shown(&w.dir.display().to_string()));
    } else {
        let w = p_layer::workspaces::remove(&home.dir, &which).map_err(local_failure)?;
        println!(
            "forgot {} ({}); the directory and the links already made are as they were",
            table::shown(&w.name),
            table::shown(&w.dir.display().to_string())
        );
    }
    Ok(())
}

/// The workspaces of the daemon's answer to `/api/workspaces`.
fn workspace_names(cfg: &Config) -> Result<Vec<(String, Vec<String>)>, Failure> {
    let reply = client::get(&cfg.socket, "/api/workspaces", VIEW_TIMEOUT);
    let (_, record) = record_of(cfg, "/api/workspaces", reply)?;
    Ok(record["workspaces"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|w| {
            let units = w["units"].as_array()?.iter().filter_map(|u| u.as_str().map(str::to_owned)).collect();
            Some((w["name"].as_str()?.to_owned(), units))
        })
        .collect())
}

/// The workspace that holds `unit`: the one `ws` names, or the only one that has it.
fn workspace_of(cfg: &Config, unit: &str, ws: Option<&str>) -> Result<String, Failure> {
    let all = workspace_names(cfg)?;
    let holding: Vec<&str> = all
        .iter()
        .filter(|(name, units)| ws.is_none_or(|w| w == name) && units.iter().any(|u| u == unit))
        .map(|(n, _)| n.as_str())
        .collect();
    match holding.as_slice() {
        [one] => Ok((*one).to_owned()),
        [] => Err(Failure::Refused(format!(
            "no {} holds {}; `player ws list` shows what is registered",
            ws.map_or("workspace".to_owned(), |w| format!("workspace named {}", table::shown(w))),
            table::shown(unit)
        ))),
        many => Err(Failure::Refused(format!(
            "{} is in more than one workspace ({}); name one with --ws",
            table::shown(unit),
            many.join(", ")
        ))),
    }
}

/// `start`, `stop`, `restart`, `enable`, `disable`: the act on the unit's workspace.
fn unit_act(args: UnitVerb, verb: p_layer::units::Verb) -> Result<(), Failure> {
    let cfg = load(args.view.config.clone()).map_err(Failure::Failed)?;
    let unit = unit_file_name(&args.unit);
    let ws = workspace_of(&cfg, &unit, args.ws.as_deref())?;
    change(args.view, &format!("/api/units/{ws}/{unit}/{}", verb.as_str()), "", table::unit_done)
}

/// `tune UNIT`: the unit's file and its running threads.
fn unit_tune(args: UnitVerb, body: &str) -> Result<(), Failure> {
    let cfg = load(args.view.config.clone()).map_err(Failure::Failed)?;
    let unit = unit_file_name(&args.unit);
    let ws = workspace_of(&cfg, &unit, args.ws.as_deref())?;
    change(args.view, &format!("/api/units/{ws}/{unit}/tuning"), body, table::unit_tuned)
}

/// `debug`: a wrapper in front of the unit's command, or none.
fn unit_debug(args: UnitVerb, preset: Option<String>) -> Result<(), Failure> {
    let cfg = load(args.view.config.clone()).map_err(Failure::Failed)?;
    let unit = unit_file_name(&args.unit);
    let ws = workspace_of(&cfg, &unit, args.ws.as_deref())?;
    let path = format!("/api/units/{ws}/{unit}/debug");
    let Some(preset) = preset else {
        let reply = client::delete_change(&cfg.socket, &path, p_layer::units::ACT_TIMEOUT);
        return shown_reply(&cfg, args.view.format, &path, reply, table::unit_debug);
    };
    change(args.view, &path, &serde_json::json!({ "preset": preset }).to_string(), table::unit_debug)
}

/// How often `logs -f` asks for what is new.
const FOLLOW_EVERY: Duration = Duration::from_secs(1);

/// `logs`: a page, and with `follow` the pages after it, by cursor, until the process is ended.
fn unit_logs(args: UnitVerb, follow: bool) -> Result<(), Failure> {
    let cfg = load(args.view.config.clone()).map_err(Failure::Failed)?;
    let unit = unit_file_name(&args.unit);
    let ws = workspace_of(&cfg, &unit, args.ws.as_deref())?;
    let path = format!("/api/units/{ws}/{unit}/logs");
    let mut cursor: Option<String> = None;
    loop {
        let route = cursor.as_ref().map_or_else(
            || path.clone(),
            |c| format!("{path}?{}", serde_urlencoded::to_string([("cursor", c)]).unwrap_or_default()),
        );
        let reply = client::get(&cfg.socket, &route, VIEW_TIMEOUT);
        let (body, record) = record_of(&cfg, &path, reply)?;
        match args.view.format {
            Format::Json => println!("{body}"),
            Format::Text => print!("{}", table::logs(&record)),
        }
        if !follow {
            return Ok(());
        }
        if let Some(next) = record["cursor"].as_str() {
            cursor = Some(next.to_owned());
        }
        // A page that is full has more behind it.
        if record["entries"].as_array().is_none_or(|e| e.len() < 200) {
            std::thread::sleep(FOLLOW_EVERY);
        }
    }
}

/// `status`: the units of one workspace or all, or one unit.
fn status(args: UnitArgs) -> Result<(), Failure> {
    let cfg = load(args.view.config.clone()).map_err(Failure::Failed)?;
    let unit = args.unit.as_deref().map(unit_file_name);
    let wanted: Vec<String> = match &unit {
        Some(unit) => vec![workspace_of(&cfg, unit, args.ws.as_deref())?],
        None => workspace_names(&cfg)?
            .into_iter()
            .map(|(n, _)| n)
            .filter(|n| args.ws.as_deref().is_none_or(|w| w == n))
            .collect(),
    };
    if wanted.is_empty() {
        return Err(Failure::Refused("no workspace is registered; `player ws add <dir>` registers one".into()));
    }
    let mut records = Vec::new();
    for ws in wanted {
        let path = format!("/api/units/{ws}");
        let reply = client::get(&cfg.socket, &path, VIEW_TIMEOUT);
        let (_, mut record) = record_of(&cfg, &path, reply)?;
        if let (Some(unit), Some(all)) = (&unit, record["units"].as_array().cloned()) {
            record["units"] = all.into_iter().filter(|u| u["name"] == unit.as_str()).collect();
        }
        records.push(record);
    }
    match args.view.format {
        Format::Json => println!("{}", serde_json::Value::Array(records)),
        Format::Text => {
            for (i, record) in records.iter().enumerate() {
                if i > 0 {
                    println!();
                }
                print!("{}", table::units(record));
            }
        }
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

/// `tui`: the screen, until the person quits.
fn tui(args: ViewArgs) -> Result<(), Failure> {
    let cfg = load(args.config).map_err(Failure::Failed)?;
    p_layer::tui::term::run(&cfg.socket).map_err(|e| match e {
        p_layer::tui::term::RunError::Refused(why) => Failure::Refused(why),
        p_layer::tui::term::RunError::Failed(why) => Failure::Failed(why),
    })
}

#[cfg(feature = "web")]
fn web(config: Option<PathBuf>, port: u16, socket: Option<PathBuf>, host: Option<String>) -> Result<(), String> {
    let cfg = load(config)?;
    p_layer::web::run(&p_layer::web::Options { daemon: cfg.socket, socket, port, host })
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
        Command::Tune { view: args, tid, unit, ws, cpus, policy, priority, nice } => {
            let body = p_layer::tui::tuning_body(cpus, policy, priority, nice);
            match (tid, unit) {
                (Some(tid), None) => exit(change(args, &format!("/api/threads/{tid}/tuning"), &body, table::done)),
                (None, Some(unit)) => exit(unit_tune(UnitVerb { view: args, unit, ws }, &body)),
                _ => exit(Err(Failure::Refused("name the thread (--tid) or the unit to tune".into()))),
            }
        }
        Command::Debug { unit, preset, clear } => exit(unit_debug(unit, if clear { None } else { preset })),
        Command::Logs { unit, follow } => exit(unit_logs(unit, follow)),
        Command::Linger { view: args, login, off } => {
            let body = serde_json::json!({ "enable": !off }).to_string();
            exit(change(args, &format!("/api/users/{login}/linger"), &body, table::linger_done))
        }
        Command::Irq { view: args, irq, cpus } => {
            let body = serde_json::json!({ "cpus": cpus }).to_string();
            exit(change(args, &format!("/api/irqs/{irq}/affinity"), &body, table::done))
        }
        Command::Changes(args) => exit(view(args, "/api/changes", "", table::changes)),
        Command::Undo { view: args, id } => exit(undo(args, id)),
        Command::Kernel(args) => exit(view(args, "/api/kernel", "", table::kernel)),
        Command::Ws(WsCommand::List(args)) => exit(view(args, "/api/workspaces", "", table::workspaces)),
        Command::Ws(WsCommand::Add { dir }) => exit(ws_edit(Some(dir), String::new())),
        Command::Ws(WsCommand::Remove { which }) => exit(ws_edit(None, which)),
        Command::Status { unit } => exit(status(unit)),
        Command::Start(args) => exit(unit_act(args, p_layer::units::Verb::Start)),
        Command::Stop(args) => exit(unit_act(args, p_layer::units::Verb::Stop)),
        Command::Restart(args) => exit(unit_act(args, p_layer::units::Verb::Restart)),
        Command::Enable { unit, replace } => {
            exit(unit_act(unit, if replace { p_layer::units::Verb::ForceEnable } else { p_layer::units::Verb::Enable }))
        }
        Command::Disable(args) => exit(unit_act(args, p_layer::units::Verb::Disable)),
        Command::Tui(args) => exit(tui(args)),
        Command::UnitHelper => p_layer::units::helper_main(),
        Command::Serve { config } => match serve(config) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("player: {e}");
                ExitCode::from(3)
            }
        },
        Command::Keys => match keys_lines() {
            Ok(lines) => {
                println!("{}", lines.join("\n"));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("player keys: {e}");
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
        #[cfg(feature = "web")]
        Command::Web { config, port, socket, host } => match web(config, port, socket, host) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("player web: {e}");
                ExitCode::from(3)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// A key no settings type has.
    const PROBE: &str = "zz_probe";

    /// The value a key is probed with.
    #[derive(Clone, Copy)]
    enum Form {
        Text,
        Table,
        Tables,
    }

    /// The words of the line `player keys` prints for `path`, after the path.
    fn printed(path: &str) -> Vec<String> {
        let lines = keys_lines().expect("player keys");
        let line = lines
            .iter()
            .find_map(|l| l.strip_prefix(path)?.strip_prefix(' '))
            .unwrap_or_else(|| panic!("no line for {path}: {lines:?}"));
        line.split(' ').map(str::to_owned).collect()
    }

    /// The names an error offers in place of the probe, if the loader refused the probe as an unknown key.
    fn offered(error: &str) -> Option<BTreeSet<String>> {
        let (_, rest) = error.split_once(&format!("unknown field `{PROBE}`"))?;
        Some(rest.split('`').skip(1).step_by(2).map(str::to_owned).collect())
    }

    /// Each printed top-level key loads or fails on its value only, and a key that holds a table of fixed keys (or a list
    /// of them) is followed by exactly those keys: what the loader names when the probe is put inside it.
    fn assert_the_loader_accepts(path: &str, probe: impl Fn(&str, Form) -> Result<(), String>) {
        let words = printed(path);
        let top: Vec<&str> = words.iter().map(String::as_str).filter(|w| !w.contains('.')).collect();
        for word in words.iter().filter(|w| w.contains('.')) {
            assert!(top.iter().any(|t| word.split('.').next() == Some(t)), "{path}: {word} has no parent");
        }
        for key in &top {
            if let Err(e) = probe(key, Form::Text) {
                assert!(!e.contains("unknown field"), "{path}: {key}: {e}");
            }
            let nested: BTreeSet<String> =
                words.iter().filter_map(|w| w.strip_prefix(key)?.strip_prefix('.')).map(str::to_owned).collect();
            let inside = [Form::Table, Form::Tables].into_iter().find_map(|f| offered(&probe(key, f).err()?));
            assert_eq!(inside.unwrap_or_default(), nested, "{path}: the keys of {key}");
        }
    }

    /// The keys of a TOML example, commented-out ones included: `key = ...` lines and table headers, with or without `#`.
    fn toml_example_keys(text: &str) -> BTreeSet<String> {
        let identifier = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
        let mut table = String::new();
        let mut keys = BTreeSet::new();
        for line in text.lines() {
            let line = line.trim_start().trim_start_matches('#').trim();
            if line.starts_with('[') {
                table = line.trim_matches(|c| c == '[' || c == ']').trim().to_owned();
                keys.insert(table.clone());
            } else if let Some((key, _)) = line.split_once('=').filter(|(k, _)| identifier(k.trim())) {
                let key = key.trim();
                keys.insert(if table.is_empty() { key.to_owned() } else { format!("{table}.{key}") });
            }
        }
        keys
    }

    /// The keys of a JSON example: its members, and the members of an object (or a list of objects) as `member.key`.
    #[cfg(feature = "service")]
    fn json_example_keys(text: &str) -> BTreeSet<String> {
        let value: serde_json::Value = serde_json::from_str(text).expect("the example is JSON");
        let mut keys = BTreeSet::new();
        for (key, inner) in value.as_object().expect("one object") {
            keys.insert(key.clone());
            let objects = match inner {
                serde_json::Value::Array(items) => items.iter().collect(),
                other => vec![other],
            };
            for name in objects.into_iter().filter_map(serde_json::Value::as_object).flat_map(|o| o.keys()) {
                keys.insert(format!("{key}.{name}"));
            }
        }
        keys
    }

    fn assert_the_example_is_covered(path: &str, example: &BTreeSet<String>) {
        let words: BTreeSet<String> = printed(path).into_iter().collect();
        let missing: Vec<&String> = example.difference(&words).collect();
        assert!(
            missing.is_empty(),
            "{path}: keys of the shipped example that `player keys` does not print: {missing:?}"
        );
    }

    #[test]
    fn player_keys_are_the_keys_its_loaders_accept() {
        let lines = keys_lines().expect("player keys");
        assert_eq!(lines.len(), if cfg!(feature = "service") { 2 } else { 1 }, "{lines:?}");
        assert!(lines[0].starts_with("/etc/p-layer.toml "), "{lines:?}");

        let example = toml_example_keys(include_str!("../../contrib/p-layer.toml"));
        assert!(example.contains("user_group"), "a commented-out key is read: {example:?}");
        assert_the_example_is_covered("/etc/p-layer.toml", &example);
        assert_the_loader_accepts("/etc/p-layer.toml", |key, form| {
            let text = match form {
                Form::Text => format!("{key} = \"x\"\n"),
                Form::Table => format!("{key} = {{ {PROBE} = 1 }}\n"),
                Form::Tables => format!("{key} = [{{ {PROBE} = 1 }}]\n"),
            };
            p_ermit::settings::parse_toml::<Config>(text.as_bytes()).map(drop).map_err(|e| e.to_string())
        });

        #[cfg(feature = "service")]
        {
            assert!(lines[1].starts_with("/etc/player.json "), "{lines:?}");
            let example = json_example_keys(include_str!("../../contrib/player.json"));
            assert_the_example_is_covered("/etc/player.json", &example);
            assert_the_loader_accepts("/etc/player.json", |key, form| {
                let value = match form {
                    Form::Text => serde_json::json!("x"),
                    Form::Table => serde_json::json!({ PROBE: 1 }),
                    Form::Tables => serde_json::json!([{ PROBE: 1 }]),
                };
                p_layer::service::settings::Settings::parse(&serde_json::json!({ key: value }).to_string()).map(drop)
            });
        }

        #[derive(serde::Deserialize)]
        struct Flattened {
            _name: String,
            #[serde(flatten)]
            _rest: config::DebugWrapper,
        }
        assert!(p_ermit::settings::keys::<Flattened>().is_err(), "a flattened type is refused");
    }
}
