use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use p_roc::Root;
use p_usher::accounts::SystemAccounts;
use p_usher::config::{self, Config, SelfProtection};
use p_usher::control::{self, Command, Request};
use p_usher::engine::{Engine, Env, SystemSetter};
use p_usher::event::Event;
use p_usher::procfs::ProcFs;
use p_usher::status::{self, Snapshot, StatusFile};
use p_usher::throttle::SystemClock;
use p_usher::watchdog::system::{CanaryPool, SystemActuator, SystemLookup, sample};
use p_usher::watchdog::{Cpus, Sentinel, SentinelEnv, Watchdog, start_warning};
use p_usher::{log_error, log_info, log_warn, sys};

const USAGE: &str = "\
usage: p-usher [-c|--config PATH] [--once] [--check]
       p-usher canary status
       p-usher canary start|stop CPUS|housekeeping|all

  -c, --config PATH  configuration file (default /etc/p-usher.toml)
      --once         scan once and exit
      --check        read the configuration and the password file as the daemon would, report every refusal, exit non-zero if any
  -V, --version      print the version
  canary ...         ask the running daemon (its control socket) for the canaries' state, or start or stop canaries";

struct Args {
    config: PathBuf,
    explicit: bool,
    once: bool,
    check: bool,
}

enum Cmd {
    Daemon(Args),
    Canary(Request),
}

fn parse_args() -> Result<Option<Cmd>> {
    let mut args = Args { config: config::DEFAULT_PATH.into(), explicit: false, once: false, check: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-c" | "--config" => {
                args.config = it.next().context("--config needs a path")?.into();
                args.explicit = true;
            }
            "--once" => args.once = true,
            "--check" => args.check = true,
            "-V" | "--version" => {
                println!("p-usher {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "canary" => {
                let rest: Vec<String> = it.collect();
                let req = match rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                    ["status"] => Request::Status,
                    ["start", cpus] => Request::Start { cpus: cpus.into() },
                    ["stop", cpus] => Request::Stop { cpus: cpus.into() },
                    _ => bail!("canary: status, start CPUS or stop CPUS\n{USAGE}"),
                };
                return Ok(Some(Cmd::Canary(req)));
            }
            other => bail!("unknown argument {other:?}\n{USAGE}"),
        }
    }
    Ok(Some(Cmd::Daemon(args)))
}

fn protect_self(cfg: &SelfProtection, pin: Option<u32>) {
    if cfg.mlockall
        && let Err(e) = sys::mlockall()
    {
        log_warn!("mlockall: {e}");
    }
    if cfg.pin {
        match pin {
            Some(cpu) => {
                if let Err(e) = sys::set_affinity(0, &[cpu].into_iter().collect()) {
                    log_warn!("pinning to CPU {cpu}: {e}");
                }
            }
            None => log_warn!("no housekeeping CPU to pin to"),
        }
    }
    if cfg.priority > 0
        && let Err(e) = sys::set_fifo(0, cfg.priority)
    {
        log_warn!("SCHED_FIFO {}: {e}", cfg.priority);
    }
}

fn canary(req: &Request) -> Result<()> {
    let reply = control::request(Path::new(control::SOCKET), req)?;
    if let Some(e) = reply.error {
        bail!("{e}");
    }
    println!("watched: {}", reply.watched);
    println!("running: {}", reply.running);
    for (cpu, secs) in &reply.staleness {
        println!("cpu {cpu}: stale {secs:.3}s");
    }
    Ok(())
}

/// The watchdog with its control socket; `None` from the socket when it could not be bound.
struct Running {
    dog: Watchdog,
    commands: Option<mpsc::Receiver<Command>>,
    check_interval: Duration,
}

fn start_watchdog(cfg: &Config, engine: &Engine, accounts: &SystemAccounts) -> Result<Running> {
    let w = &cfg.watchdog;
    let sentinel = Sentinel::new(
        cfg.watchdog_settings(engine.settings(), sys::clock_ticks()),
        SentinelEnv {
            lookup: Box::new(SystemLookup { root: Root::system() }),
            actuator: Box::new(SystemActuator { root: Root::system() }),
            accounts: Box::new(SystemAccounts),
        },
    );
    let cpus = cpus(engine);
    let dog = Watchdog::new(
        sentinel,
        Box::new(CanaryPool::new(w.canary_interval)),
        &w.canary_cpus,
        &cpus.online,
        &cpus.housekeeping,
    );
    if let Some(warning) = start_warning(&cpus.housekeeping) {
        log_warn!("watchdog: {warning}");
    }
    log_info!(
        "watchdog: canaries on CPUs {} (canary_cpus {}), demote {}, irq_move {}",
        dog.watched(),
        w.canary_cpus,
        w.demote,
        w.irq_move
    );
    let control_gid = cfg.control_gid(accounts)?;
    let commands = match control::bind(Path::new(control::SOCKET), control_gid) {
        Ok(listener) => {
            let (tx, rx) = mpsc::channel();
            control::serve(listener, control_gid, tx)?;
            Some(rx)
        }
        Err(e) => {
            log_error!("control socket: {e:#}; canaries cannot be started or stopped at runtime");
            None
        }
    };
    Ok(Running { dog, commands, check_interval: w.check_interval })
}

fn cpus(engine: &Engine) -> Cpus {
    Cpus { online: engine.online(), allowed: engine.allowed(), housekeeping: engine.housekeeping() }
}

fn daemon(args: &Args) -> Result<()> {
    let accounts = SystemAccounts;
    let host = p_usher::text::clean(&p_roc::text::from_os(&nix::unistd::gethostname()?), p_usher::text::NAME_MAX);
    if args.check {
        // Every file the daemon would read, every refusal; nothing is changed or started.
        let problems = p_usher::check::problems(&args.config, args.explicit, &host, &accounts);
        for p in &problems {
            println!("refused: {p}");
        }
        if problems.is_empty() {
            println!("configuration ok");
            return Ok(());
        }
        bail!("{} problem(s); the daemon would not start", problems.len());
    }
    let cfg = Config::load(&args.config, args.explicit)?;
    let settings = cfg.settings(host, &accounts)?;
    let notifiers = cfg.notifiers(&accounts)?;
    let mut engine = Engine::new(
        settings,
        Env {
            procfs: ProcFs::system(),
            setter: Box::new(SystemSetter),
            clock: Arc::new(SystemClock),
            accounts: Box::new(SystemAccounts),
            notifiers,
        },
    );
    engine.refresh_sets()?;
    protect_self(&cfg.self_protection, engine.housekeeping().first());
    if args.once {
        // One scan, nothing else: no watchdog, no status file, no socket of a daemon that may be running.
        log_info!("started (pid {}, once)", std::process::id());
        if let Err(e) = engine.tick() {
            log_error!("scan: {e:#}");
        }
        engine.shutdown();
        log_info!("stopped");
        return Ok(());
    }

    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(sig, Arc::clone(&stop))?;
    }
    let mut status = StatusFile::new(status::PATH);
    if let Some(dir) = status.path().parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        log_warn!("{}: {e}", dir.display());
    }
    let mut watchdog = if cfg.watchdog.enabled { Some(start_watchdog(&cfg, &engine, &accounts)?) } else { None };
    log_info!("started (pid {}, interval {})", std::process::id(), humantime::format_duration(cfg.interval));

    let root = Root::system();
    let (mut next_scan, mut next_check) = (Instant::now(), Instant::now());
    let mut status_failed = false;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= next_scan {
            match engine.tick() {
                Ok(events) => events.into_iter().for_each(|ev| status.push(Event::Intervention(ev))),
                Err(e) => log_error!("scan: {e:#}"),
            }
            next_scan = now + cfg.interval;
        }
        let mut next = next_scan;
        if let Some(w) = &mut watchdog {
            let cpus = cpus(&engine);
            for cmd in w.commands.iter().flat_map(|rx| rx.try_iter()) {
                let _ = cmd.reply.send(w.dog.command(&cmd.request, cmd.uid, &cpus));
            }
            if now >= next_check {
                for ev in w.dog.check(Instant::now(), SystemTime::now(), &cpus, sample(&root)) {
                    engine.publish_watchdog(&ev);
                    status.push(Event::Watchdog(ev));
                }
                engine.publish_staleness(w.dog.staleness());
                next_check = now + w.check_interval;
            }
            next = next.min(next_check);
        }
        let snapshot = Snapshot {
            mode: engine.mode(),
            allowed: engine.allowed(),
            housekeeping: engine.housekeeping(),
            watched: watchdog.as_ref().map(|w| w.dog.watched().clone()),
            staleness: watchdog.as_ref().map(|w| w.dog.staleness().clone()).unwrap_or_default(),
        };
        match status.write(&snapshot) {
            Ok(_) => status_failed = false,
            Err(e) if !status_failed => {
                status_failed = true;
                log_warn!("status file: {e:#}");
            }
            Err(_) => {}
        }
        // Sleep in slices so SIGTERM and control requests are served promptly.
        while !stop.load(Ordering::Relaxed) && Instant::now() < next {
            thread::sleep(next.saturating_duration_since(Instant::now()).min(Duration::from_millis(100)));
        }
    }
    engine.shutdown();
    log_info!("stopped");
    Ok(())
}

fn run() -> Result<()> {
    match parse_args()? {
        None => Ok(()),
        Some(Cmd::Canary(req)) => canary(&req),
        Some(Cmd::Daemon(args)) => daemon(&args),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log_error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}
