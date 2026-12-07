//! The tool of the hand script of preserve's first backup on a Mac (`crates/p-reserve/mac/hand-test/first-backup-run.sh`).
//! The script builds it, signs copies of it under the identifiers a check needs, runs them and removes them. It is never
//! installed or packaged.
//!
//!   mac-probe ask-target TEAM                asks pledge's target service for the backup target
//!   mac-probe impostor TEAM PORT HOSTKEY     answers under pledge's target service name with a target on this machine
//!   mac-probe list TEAM HOST PORT USER KNOWN_HOSTS DIR...
//!                                            logs in with preserve's bound key, as preserve does, and lists each DIR
//!
//! Nothing a caller says chooses what is sent to pledge: the one message is the command `backup.target`, and `list`
//! relays only what its own `ssh` asks, as preserve does. `list` only reads names of directories. That matters because the script
//! signs one copy under preserve's identifier, and whatever runs such a copy has preserve's login while it is there.
//! Exit code: 0 answered or listed, 3 not answered or no login, 2 usage.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    mac::main()
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("mac-probe is for macOS");
    std::process::ExitCode::from(2)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::PathBuf;
    use std::process::{ExitCode, Stdio};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use futures_util::StreamExt;
    use openssh_sftp_client::{Sftp, SftpOptions as ClientOptions};
    use p_ermit::xpc::{self, Event, Handler};
    use p_reserve_core::relay::{self, LibXpc, Relay};
    use p_reserve_core::sftp::{SftpOptions, ssh_arguments};

    /// pledge's Mach service for the backup target.
    const TARGET: &str = "de.c-it-work.procession.pledge.target";
    /// The one command of the target service.
    const COMMAND: &[u8] = br#"{"schema_version":1,"type":"command","ref":"1","name":"backup.target","args":{}}"#;
    /// How long an answer is waited for.
    const ANSWER: Duration = Duration::from_secs(10);

    pub fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match args.as_slice() {
            ["ask-target", team] => ask_target(team),
            ["impostor", team, port, host_key] => match port.parse() {
                Ok(port) => impostor(team, port, host_key),
                Err(_) => usage(),
            },
            ["list", team, host, port, user, known_hosts, dirs @ ..] if !dirs.is_empty() => match port.parse() {
                Ok(port) => list(team, host, port, user, known_hosts, dirs),
                Err(_) => usage(),
            },
            _ => usage(),
        }
    }

    fn usage() -> ExitCode {
        eprintln!(
            "usage: mac-probe ask-target TEAM | impostor TEAM PORT HOSTKEY | list TEAM HOST PORT USER KNOWN_HOSTS DIR..."
        );
        ExitCode::from(2)
    }

    /// The command to pledge's target service, with the requirement on pledge that preserve sets, and what comes back.
    fn ask_target(team: &str) -> ExitCode {
        let Some(requirement) = relay::requirement_on_pledge(team) else { return usage() };
        let (events, event) = mpsc::channel::<Result<usize, String>>();
        let handler: Handler = Box::new(move |event| {
            let _ = events.send(match event {
                Event::Data(bytes) => Ok(bytes.len()),
                Event::End(end) => Err(format!("{end:?}")),
            });
            true
        });
        let connection = match xpc::connect(TARGET, &requirement, handler) {
            Ok(connection) => connection,
            Err(why) => {
                println!("no connection: {why}");
                return ExitCode::from(3);
            }
        };
        connection.send(COMMAND);
        let first = event.recv_timeout(ANSWER);
        connection.cancel();
        match first {
            Ok(Ok(bytes)) => {
                println!("answered {bytes} bytes");
                ExitCode::SUCCESS
            }
            Ok(Err(end)) => {
                println!("not answered: {end}");
                ExitCode::from(3)
            }
            Err(_) => {
                println!("not answered: nothing within {} s", ANSWER.as_secs());
                ExitCode::from(3)
            }
        }
    }

    /// What a program that holds pledge's name would say: a target on this machine, where the script listens.
    fn impostor(team: &str, port: u16, host_key: &str) -> ExitCode {
        // Whoever connects is preserve, as far as this is concerned: what is shown is that preserve takes no answer.
        let Some(requirement) = xpc::developer_id_requirement(team, "de.c-it-work.procession.preserve") else {
            return usage();
        };
        let reply = serde_json::json!({
            "schema_version": 1, "type": "reply", "ref": "1", "result": "ok",
            "data": {
                "host": "127.0.0.1", "port": port, "user": "impostor", "path": "repo", "host_key": host_key,
                "fresh_within_hours": 24, "stale_after_hours": 48,
            },
        })
        .to_string();
        xpc::serve(
            TARGET,
            &requirement,
            Box::new(move |peer| {
                let reply = reply.clone();
                Box::new(move |event| {
                    if let Event::Data(_) = event {
                        eprintln!("impostor: asked by process {}", peer.process());
                        peer.send(reply.as_bytes());
                    }
                    false
                })
            }),
        )
    }

    /// The names in each of `dirs` of the account, over `ssh` with preserve's arguments and preserve's relay.
    fn list(team: &str, host: &str, port: u16, user: &str, known_hosts: &str, dirs: &[&str]) -> ExitCode {
        let failed = |why: String| {
            println!("no listing: {why}");
            ExitCode::from(3)
        };
        // The user's temporary directory, which the script passes as the system gave it.
        let Some(temporary) = std::env::var_os("TMPDIR").map(PathBuf::from) else {
            return failed("no TMPDIR".to_owned());
        };
        let Some(relay) = Relay::new(team, temporary, Arc::new(LibXpc)) else { return usage() };
        let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Ok(runtime) => runtime,
            Err(e) => return failed(e.to_string()),
        };
        let socket = match relay.bind() {
            Ok(socket) => socket,
            Err(e) => return failed(e.to_string()),
        };
        let mut options = SftpOptions::new(host, port, user, "", known_hosts, PathBuf::new());
        options.identity = None;
        let arguments = match ssh_arguments(&options.agent_socket(socket.path())) {
            Ok(arguments) => arguments,
            Err(e) => return failed(e.to_string()),
        };
        runtime.block_on(async move {
            let child = tokio::process::Command::new("/usr/bin/ssh")
                .args(&arguments)
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .kill_on_drop(true)
                .spawn();
            let mut child = match child {
                Ok(child) => child,
                Err(e) => return failed(e.to_string()),
            };
            let Some(serving) = child.id().and_then(|id| socket.serve(id).ok()) else {
                return failed("the agent socket of ssh is not served".to_owned());
            };
            let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
                return failed("ssh has no pipes".to_owned());
            };
            let hello = tokio::time::timeout(Duration::from_secs(40), Sftp::new(stdin, stdout, ClientOptions::new()));
            let sftp = match hello.await {
                Ok(Ok(sftp)) => sftp,
                _ => {
                    // Before `ssh` is reaped, as preserve does it.
                    serving.close();
                    let why = serving.failure().unwrap_or("the login or the protocol failed").to_owned();
                    return failed(why);
                }
            };
            println!("logged in");
            for dir in dirs {
                let mut fs = sftp.fs();
                match fs.canonicalize(dir).await {
                    Ok(real) => println!("dir {dir:?} is {real:?}"),
                    Err(e) => println!("dir {dir:?} has no path: {e}"),
                }
                let opened = match fs.open_dir(dir).await {
                    Ok(opened) => opened,
                    Err(e) => {
                        println!("  not listed: {e}");
                        continue;
                    }
                };
                let mut entries = Box::pin(opened.read_dir());
                while let Some(entry) = entries.next().await {
                    match entry {
                        // `Debug` shows a name of the server's with its control characters written out.
                        Ok(entry) => println!("  {:?}", entry.filename()),
                        Err(e) => {
                            println!("  the listing broke off: {e}");
                            break;
                        }
                    }
                }
            }
            serving.close();
            drop(sftp);
            let _ = child.start_kill();
            let _ = child.wait().await;
            ExitCode::SUCCESS
        })
    }
}
