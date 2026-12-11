//! What the schedule's gates read from the machine: how long it has been idle, whether it is on external power,
//! whether it has a network ([`Platform`]), and whether a target answers ([`reachable`]).
//!
//! Every answer is an `Option`: `None` is "could not tell", which a gate takes as a reason to wait.
//!
//! Built for macOS only ([`MacOs`]), which asks the system's own commands at fixed paths and reads their output
//! strictly: output of a form it does not know is `None`. A server has no idle or power state, and no gate that
//! reads one is configured there.

use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use p_ermit::spawn::StdioOnly as _;

/// The machine's state, as far as the gates ask for it.
pub trait Platform: Send + Sync {
    /// How long there has been no input from the person.
    fn idle(&self) -> Option<Duration>;
    /// Whether the machine runs on external power.
    fn external_power(&self) -> Option<bool>;
    /// Whether the machine has a network.
    fn network(&self) -> Option<bool>;
}

/// A platform that answers what it holds: for tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fixed {
    pub idle: Option<Duration>,
    pub external_power: Option<bool>,
    pub network: Option<bool>,
}

impl Platform for Fixed {
    fn idle(&self) -> Option<Duration> {
        self.idle
    }

    fn external_power(&self) -> Option<bool> {
        self.external_power
    }

    fn network(&self) -> Option<bool> {
        self.network
    }
}

/// Whether this build can read the machine's state here.
pub const HAS_PLATFORM: bool = cfg!(target_os = "macos");

/// The Mac's state. On another system its commands are not there and every answer is `None`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacOs;

/// How long a command may take.
const COMMAND_DEADLINE: Duration = Duration::from_secs(10);
/// The most of a command's output that is read.
const COMMAND_OUTPUT: u64 = 4 * 1024 * 1024;

/// The standard output of `program`, run with `args` and an empty environment, if it exits 0 within the deadline.
fn output(program: &str, args: &[&str]) -> Option<String> {
    output_within(program, args, COMMAND_DEADLINE)
}

fn output_within(program: &str, args: &[&str], limit: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdio_only()
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    // Read beside the wait: a command that fills the pipe would otherwise never end.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(COMMAND_OUTPUT).read_to_end(&mut bytes).ok().map(|_| bytes)
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = reader.join().ok()??;
    status?.success().then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// `ioreg -c IOHIDSystem`: the first `"HIDIdleTime" = N`, in nanoseconds.
fn parse_idle(text: &str) -> Option<Duration> {
    let value = text.lines().find_map(|line| line.split_once("\"HIDIdleTime\" = "))?.1;
    value.trim().parse().ok().map(Duration::from_nanos)
}

/// `pmset -g batt`: its first line names the source in use.
fn parse_power(text: &str) -> Option<bool> {
    match text.lines().next()?.trim_end() {
        "Now drawing from 'AC Power'" => Some(true),
        "Now drawing from 'Battery Power'" | "Now drawing from 'UPS Power'" => Some(false),
        _ => None,
    }
}

/// `scutil --nwi`: one `REACH : flags ...` line per address family. A network is there if one family is reachable
/// with no connection still to be made.
fn parse_network(text: &str) -> Option<bool> {
    let mut any = None;
    for line in text.lines() {
        let Some(flags) = line.trim().strip_prefix("REACH : flags ") else { continue };
        let words = flags.split_once('(')?.1.strip_suffix(')')?;
        let words: Vec<&str> = words.split(',').map(str::trim).collect();
        let reachable = words.contains(&"Reachable") && !words.contains(&"Connection Required");
        any = Some(any == Some(true) || reachable);
    }
    any
}

impl Platform for MacOs {
    fn idle(&self) -> Option<Duration> {
        parse_idle(&output("/usr/sbin/ioreg", &["-c", "IOHIDSystem", "-d", "4"])?)
    }

    fn external_power(&self) -> Option<bool> {
        parse_power(&output("/usr/bin/pmset", &["-g", "batt"])?)
    }

    fn network(&self) -> Option<bool> {
        parse_network(&output("/usr/sbin/scutil", &["--nwi"])?)
    }
}

/// How long one address of a target may take to answer.
const CONNECT_DEADLINE: Duration = Duration::from_secs(5);
/// The addresses of a name that are tried.
const ADDRESSES: usize = 4;

/// Where a repository is, as far as it can be asked whether it answers.
#[derive(Debug, PartialEq, Eq)]
enum Location<'a> {
    Directory(&'a str),
    Server { host: &'a str, port: u16 },
}

/// `[user@]host[:port]`, with `[...]` around an IPv6 address.
fn authority(text: &str, port: u16) -> Option<Location<'_>> {
    let text = text.rsplit_once('@').map_or(text, |(_, host)| host);
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        match after.strip_prefix(':') {
            Some(given) => (host, given.parse().ok()?),
            None if after.is_empty() => (host, port),
            None => return None,
        }
    } else {
        match text.split_once(':') {
            Some((host, given)) => (host, given.parse().ok()?),
            None => (text, port),
        }
    };
    (!host.is_empty()).then_some(Location::Server { host, port })
}

/// A directory, an `opendal:sftp` endpoint or a `rest:` URL; `None` for anything else.
fn location<'a>(repository: &'a str, endpoint: Option<&'a str>) -> Option<Location<'a>> {
    if repository == "opendal:sftp" {
        let endpoint = endpoint?;
        let rest = match endpoint.split_once("://") {
            Some(("ssh", rest)) => rest,
            Some(_) => return None,
            None => endpoint,
        };
        return authority(rest.split('/').next()?, 22);
    }
    if let Some(url) = repository.strip_prefix("rest:") {
        let (scheme, rest) = url.split_once("://")?;
        let port = match scheme {
            "http" => 80,
            "https" => 443,
            _ => return None,
        };
        let host = rest.split(['/', '?', '#']).next()?;
        return authority(host, port);
    }
    // `name:...` is a backend of its own; a path has no colon before its first slash.
    if repository.split('/').next().is_some_and(|first| first.contains(':')) {
        return repository.strip_prefix("local:").map(Location::Directory);
    }
    (!repository.is_empty()).then_some(Location::Directory(repository))
}

/// Whether [`reachable`] knows how to ask about this repository.
pub fn can_ask(repository: &str, endpoint: Option<&str>) -> bool {
    location(repository, endpoint).is_some()
}

/// Whether the target answers: its directory is there, or its server takes a TCP connection. Nothing is said about
/// the repository, the key or the password; a run finds that out. `None` where it cannot be told: a form this does
/// not know, a name that does not resolve, a directory that cannot be looked at.
pub fn reachable(repository: &str, endpoint: Option<&str>) -> Option<bool> {
    match location(repository, endpoint)? {
        Location::Directory(path) => match std::fs::metadata(Path::new(path)) {
            Ok(meta) => Some(meta.is_dir()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        },
        Location::Server { host, port } => server_reachable(host, port),
    }
}

/// Whether the server takes a TCP connection on `port`; `None` where the name does not resolve.
pub fn server_reachable(host: &str, port: u16) -> Option<bool> {
    let addresses = (host, port).to_socket_addrs().ok()?;
    Some(addresses.take(ADDRESSES).any(|a| TcpStream::connect_timeout(&a, CONNECT_DEADLINE).is_ok()))
}

#[cfg(test)]
mod tests {
    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;

    // The samples are written from the commands' documented and commonly seen output, not captured on a Mac.

    #[test]
    fn the_idle_time_is_read_in_nanoseconds_and_nothing_else_is_guessed() {
        let text = "+-o IOHIDSystem  <class IOHIDSystem>\n    {\n      \"HIDIdleTime\" = 90500000000\n    }\n";
        assert_eq!(parse_idle(text), Some(Duration::from_millis(90_500)));
        for other in ["", "\"HIDIdleTime\" = soon\n", "\"IdleTime\" = 5\n"] {
            assert_eq!(parse_idle(other), None, "{other:?}");
        }
    }

    #[test]
    fn only_the_named_power_sources_are_believed() {
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged\n";
        assert_eq!(parse_power(ac), Some(true));
        assert_eq!(parse_power("Now drawing from 'Battery Power'\n"), Some(false));
        assert_eq!(parse_power("Now drawing from 'UPS Power'\n"), Some(false));
        for other in ["", "Now drawing from 'Something'\n", "AC Power\n"] {
            assert_eq!(parse_power(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_network_is_one_address_family_that_is_reachable_now() {
        let text = |v4: &str, v6: &str| {
            format!(
                "Network information\n\nIPv4 network interface information\n   REACH : flags 0x2 ({v4})\n\n\
                 IPv6 network interface information\n   REACH : flags 0x0 ({v6})\n"
            )
        };
        assert_eq!(parse_network(&text("Reachable", "Not Reachable")), Some(true));
        assert_eq!(parse_network(&text("Not Reachable", "Reachable,Transient Connection")), Some(true));
        assert_eq!(parse_network(&text("Not Reachable", "Not Reachable")), Some(false));
        assert_eq!(parse_network(&text("Reachable,Connection Required", "Not Reachable")), Some(false));
        assert_eq!(parse_network("Network information\n"), None);
        assert_eq!(parse_network("   REACH : flags 0x2\n"), None);
    }

    #[test]
    fn a_target_is_asked_where_its_form_says_where_it_is() {
        let server = |host, port| Some(Location::Server { host, port });
        assert_eq!(location("/srv/repo", None), Some(Location::Directory("/srv/repo")));
        assert_eq!(location("local:/srv/repo", None), Some(Location::Directory("/srv/repo")));
        assert_eq!(location("opendal:sftp", Some("ssh://u@box.example:2222")), server("box.example", 2222));
        assert_eq!(location("opendal:sftp", Some("u@box.example")), server("box.example", 22));
        assert_eq!(location("opendal:sftp", Some("ssh://[::1]:23")), server("::1", 23));
        assert_eq!(location("rest:https://u:p@box.example/repo", None), server("box.example", 443));
        assert_eq!(location("rest:http://box.example:8000/", None), server("box.example", 8000));
        for unknown in ["rclone:remote:path", "opendal:s3", "rest:box.example", ""] {
            assert!(!can_ask(unknown, None), "{unknown}");
        }
        assert!(!can_ask("opendal:sftp", None));
        assert!(!can_ask("opendal:sftp", Some("ssh://host:port")));
    }

    #[test]
    fn a_directory_and_a_server_answer_or_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap();
        assert_eq!(reachable(path, None), Some(true));
        assert_eq!(reachable(&format!("{path}/gone"), None), Some(false));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("rest:http://127.0.0.1:{port}/repo");
        assert_eq!(reachable(&url, None), Some(true));
        // A port that takes no connection: the near end of one, which listens nowhere and is the test's while it lives.
        // A listener that was just closed could still be held by a command another test is starting.
        let near = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let closed = near.local_addr().unwrap().port();
        assert_eq!(reachable(&format!("rest:http://127.0.0.1:{closed}/repo"), None), Some(false));
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("report");
        let leak = Leak::new();
        assert!(output_within("/bin/sh", &["-c", &leak.script(&report)], crate::guard::HANG_GUARD).is_some());
        assert_free(&report, "ioreg and pmset");
    }
}
