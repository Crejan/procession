//! `pledge serve` against the real programs: `ssh-add`, `ssh-keygen` (which
//! signs through the SSH agent socket with `-U`), and `ssh`.
//!
//! Each test starts its own `pledge serve` with its own directories. The
//! dialogs read their answers from the server's standard input, so a test
//! writes the answers it wants. Everything is under a directory where a Unix
//! socket can be bound (`$TMPDIR`, or `/tmp/claude` in the sandbox of this
//! development environment).

mod common;

use std::fs;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;

use common::{Dir, HANG_GUARD, PLEDGE, Server, ServerOnTerminal, end, finish, guard, pty_usable, run, spawn, text};
use p_ermit::testing::HeldPort;
use p_ledge::holder::ChildHolder;

/// A start that fails must show pledge's own words: here a settings file others can write.
#[test]
#[should_panic(expected = "can be written by someone other than its owner")]
fn a_failed_start_shows_the_exit_status_and_what_pledge_wrote() {
    let _ = Server::start_with("failed-start", None, |state, _| {
        let config = state.join("config.json");
        fs::write(&config, "{}").expect("write");
        fs::set_permissions(&config, std::os::unix::fs::PermissionsExt::from_mode(0o666)).expect("chmod");
    });
}

/// A key holder that `config.json` names and that cannot be started: pledge does not start, and never with keys in
/// files instead.
#[test]
fn a_key_holder_that_is_named_and_cannot_be_started_stops_the_start_and_keys_in_files_never_take_its_place() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = Dir::new("form-refused");
    let (state, sockets) = (dir.join("state"), dir.join("run"));
    fs::create_dir_all(&state).expect("state dir");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).expect("chmod");
    // A program the person can change: only root's are started. A script of the test's own, not a copy of a program of the
    // system: a Mac ends such a copy at its start.
    let own = dir.join("pledge-key-holder");
    fs::write(&own, "#!/bin/sh\nexit 0\n").expect("write");
    fs::set_permissions(&own, fs::Permissions::from_mode(0o755)).expect("chmod");
    let mut cases = vec![("/nonexistent/pledge-key-holder".to_owned(), "cannot be found")];
    if fs::metadata(&own).expect("meta").uid() != 0 {
        cases.push((own.display().to_string(), "not by root"));
    }
    for (holder, words) in cases {
        let config = state.join("config.json");
        fs::write(&config, serde_json::json!({"key_holder": holder}).to_string()).expect("write");
        fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).expect("chmod");
        let mut serve = Command::new(PLEDGE);
        serve.arg("serve").arg("--state-dir").arg(&state).arg("--socket-dir").arg(&sockets);
        // It must refuse: a pledge serve that goes on serving is still running when the guard ends the wait.
        let refused = run(&mut serve);
        let said = text(&refused);
        assert_eq!(refused.status.code(), Some(3), "{words}: {said}");
        assert!(said.contains("key_holder in config.json") && said.contains(words), "{said}");
        assert!(!state.join("keys").exists(), "{words}: a directory for keys in files was made");
        assert!(!sockets.join("agent.sock").exists(), "{words}: a socket was bound");
    }
}

/// The transport of the key holder (`doc/holder-protocol.md`, section 2), with the real program.
#[test]
fn the_key_holder_is_reached_over_a_socket_no_path_leads_to() {
    let dir = Dir::new("holder-path");
    let sockets = dir.join("run");
    fs::create_dir_all(&sockets).expect("dir");
    let mut holder = ChildHolder::spawn(Path::new(PLEDGE), &dir.join("keys"), &sockets).expect("the holder starts");
    assert!(holder.list().expect("list").is_empty());
    let left: Vec<_> = fs::read_dir(&sockets).expect("dir").collect();
    assert!(left.is_empty(), "something is left below the socket directory: {left:?}");
}

/// pledge keeps no copy of the listener: otherwise nothing would ever end its wait.
#[test]
fn a_key_holder_that_ends_before_it_accepts_ends_pledges_wait() {
    let dir = Dir::new("holder-gone");
    let sockets = dir.join("run");
    fs::create_dir_all(&sockets).expect("dir");
    let (said, heard) = mpsc::channel();
    thread::spawn(move || {
        let started = ChildHolder::spawn(Path::new("/usr/bin/true"), Path::new("unused"), &sockets);
        said.send(started.err().map(|e| e.to_string()))
    });
    let error = guard::recv("pledge ends its wait for the key holder", &heard).expect("started");
    assert!(error.contains("speaks no version"), "{error}");
}

#[test]
fn the_key_holder_serves_one_connection_and_no_other() {
    let dir = Dir::new("holder-one");
    let path = dir.join("h.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let mut first = UnixStream::connect(&path).expect("connect");
    let mut second = UnixStream::connect(&path).expect("connect");
    let mut command = Command::new(PLEDGE);
    command.arg("key-holder").arg("--keys-dir").arg(dir.join("keys")).stdin(Stdio::from(OwnedFd::from(listener)));
    let holder = spawn(&mut command);
    drop(command);
    // The second is closed without a byte while the first is still open.
    second.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
    match second.read(&mut [0]) {
        Ok(0) => {}
        Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
        other => panic!("the second connection: {other:?}"),
    }
    // Version 1 on the first. pledge then goes with the reply not all read, which ends the holder as any end does.
    first.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
    first.write_all(&[0, 0, 0, 5, 5, 0, 0, 0, 1]).expect("write");
    first.read_exact(&mut [0]).expect("the reply begins");
    drop(first);
    let out = finish("the key holder whose pledge has gone", holder);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
}

#[test]
fn a_key_holder_whose_standard_input_is_no_listening_socket_ends_before_it_touches_a_key() {
    let dir = Dir::new("holder-pipe");
    let keys = dir.join("keys");
    let out = run(Command::new(PLEDGE).arg("key-holder").arg("--keys-dir").arg(&keys));
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(text(&out).contains("no listening socket"), "{}", text(&out));
    assert!(!keys.exists(), "the keys were looked at");
}

/// The longest socket pledge binds is the one of an issuing, 34 bytes below the socket directory: a directory without
/// room for it is refused at the start, not at the first issuing.
#[test]
fn a_socket_directory_too_long_for_the_issuing_socket_is_refused_at_the_start() {
    let dir = Dir::new("long");
    let state = dir.join("state");
    let limit = if cfg!(target_os = "linux") { 107 } else { 103 };
    // One byte too long for the issuing socket; `service.sock` would fit.
    let sockets = dir.join(&"s".repeat(limit - 33 - dir.join("").as_os_str().len()));
    assert_eq!(sockets.join("issue-0123456789abcdef/issue.sock").as_os_str().len(), limit + 1);
    let out = run(Command::new(PLEDGE).arg("serve").arg("--state-dir").arg(&state).arg("--socket-dir").arg(&sockets));
    let said = text(&out);
    assert_eq!(out.status.code(), Some(3), "{said}");
    for words in [format!("at most {limit} bytes"), "--socket-dir".to_owned(), sockets.display().to_string()] {
        assert!(said.contains(&words), "no {words:?} in: {said}");
    }
    assert!(!sockets.exists() && !state.exists(), "nothing was made");
}

#[test]
fn it_says_at_start_that_the_form_protects_nothing() {
    let server = Server::start("warning", None);
    let line = server.wait_for("pledge: development form");
    assert!(line.contains("protects nothing"), "{line}");
}

#[test]
fn a_start_says_once_what_it_cut_off_and_removed() {
    let server = Server::start_with("record-start", None, |state, _| {
        let old =
            r#"{"event":"entry","prev":null,"schema_version":1,"seq":7,"time":"2020-01-01T00:00:00Z","type":"event"}"#;
        fs::write(state.join("record.jsonl"), format!("{old}\n{{\"seq\":8")).expect("write");
    });
    let history = server.history();
    let entry = |i: usize| (history[i]["event"].as_str().expect("event"), history[i]["seq"].as_u64().expect("seq"));
    assert_eq!([entry(0), entry(1), entry(2)], [("repaired", 8), ("trimmed", 9), ("started", 10)]);
    assert_eq!((history.len(), &history[0]["dropped_bytes"], &history[1]["count"]), (3, &8.into(), &1.into()));
}

#[test]
fn ssh_add_lists_nothing_then_the_key_pledge_made() {
    let mut server = Server::start("ssh-add", None);
    let empty = run(server.with_agent("ssh-add").arg("-l"));
    assert_eq!(empty.status.code(), Some(1), "{}", text(&empty));
    assert!(text(&empty).contains("no identities"), "{}", text(&empty));

    server.answer("y\n");
    let public = server.ok(&["keys", "create", "shared"]);
    assert!(public.starts_with("ssh-ed25519 AAAA"), "{public}");
    let listed = run(server.with_agent("ssh-add").arg("-l"));
    assert!(listed.status.success(), "{}", text(&listed));
    // The fingerprint ssh-add prints is the one pledge lists, and the one ssh-keygen computes.
    let keys: serde_json::Value =
        serde_json::from_str(&server.ok(&["keys", "list", "--format", "json"])).expect("json");
    let fingerprint = keys["keys"][0]["fingerprint"].as_str().expect("fingerprint").to_owned();
    assert!(text(&listed).contains(&fingerprint), "{} vs {fingerprint}", text(&listed));
    let file = server._dir.join("key.pub");
    fs::write(&file, &public).expect("write");
    let keygen = run(Command::new("ssh-keygen").arg("-lf").arg(&file));
    assert!(text(&keygen).contains(&fingerprint), "{}", text(&keygen));
    let full = run(server.with_agent("ssh-add").arg("-L"));
    assert_eq!(text(&full).trim(), public.trim());
}

/// What pledge names the program that asks, when the program is the system's `ssh-keygen`.
///
/// On Linux it is the connecting process, `ssh-keygen`. On a Mac `ssh-keygen` is Apple's own code, which pledge never
/// names (a decision about it would be a decision about everything of Apple's that can start it): it names the first
/// program above it that is not Apple's, which here is the one that started it, this test's own binary, signed ad hoc by
/// the linker.
fn assert_named_by_pledge(program: &str, shown: &str) {
    if cfg!(target_os = "macos") {
        let me = std::env::current_exe().expect("this test's program");
        let name = me.file_name().and_then(|n| n.to_str()).expect("a name");
        assert!(program.starts_with("adhoc:") && program.ends_with(&format!("/{name}")), "{shown}");
    } else {
        assert!(program.ends_with("/ssh-keygen"), "{shown}");
    }
}

/// Whether pledge can admit this test's program generally, and the chain it reads the answer from.
///
/// On a Mac "admit generally" is possible only where the walk by parents from the connecting process ends at `launchd`
/// unbroken (`Chain::reaches_launchd`): which depends on the processes above the test, the runner's, and not on the
/// test. The walk from `ssh-keygen` is this test's own walk plus `ssh-keygen`, so the test reads its own with the code
/// `pledge serve` uses, and says what it saw when a run goes differently. Elsewhere a program is its path and every
/// answer may be given.
#[cfg(target_os = "macos")]
fn general_admission_here() -> (bool, String) {
    let chain = p_ledge::code_identity::chain_of(i32::try_from(std::process::id()).expect("a process id"));
    let walk: Vec<String> = chain
        .hops
        .iter()
        .map(|hop| {
            format!("{} {}", hop.pid, hop.link.as_ref().map_or("unreadable", |l| l.path.as_deref().unwrap_or("?")))
        })
        .collect();
    let walk = format!("the walk by parents from this test: {}", walk.join(" < "));
    // One block to the test's output, which the release run's step `test` shows for a passing test too.
    if chain.reaches_launchd {
        println!("chain of parents: unbroken, reaches launchd; programs are admitted generally");
    } else {
        println!("chain of parents: BROKEN, programs are admitted once only: {}", chain.ended);
        for (n, hop) in chain.hops.iter().enumerate() {
            let path = hop.link.as_ref().map_or("unreadable", |l| l.path.as_deref().unwrap_or("?"));
            println!("  hop {n}: pid {} {path}", hop.pid);
        }
    }
    (chain.reaches_launchd, walk)
}

#[cfg(not(target_os = "macos"))]
fn general_admission_here() -> (bool, String) {
    (true, String::new())
}

#[test]
fn ssh_keygen_signs_through_pledge_after_the_person_admits_it_and_the_signature_verifies() {
    let (general, walk) = general_admission_here();
    let mut server = Server::start("sshsig", None);
    server.answer("y\n");
    let public = server.ok(&["keys", "create", "shared"]);
    let key_file = server._dir.join("key.pub");
    fs::write(&key_file, &public).expect("write");
    let data = server._dir.join("data.txt");
    fs::write(&data, "signed by pledge\n").expect("write");

    // The system's own, at the path pledge itself signs with, whatever else a PATH holds.
    let mut keygen = server.with_agent(p_act::keygen::KEYGEN_PATH);
    keygen.args(["-Y", "sign", "-n", "git", "-U", "-f"]).arg(&key_file).arg(&data);
    let child = spawn(keygen.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()));
    // An unknown program: pledge asks about it first, then for the presence check.
    let program_line = server.wait_for("program:");
    let program = program_line.rsplit("program: ").next().expect("program").trim().to_owned();
    assert_named_by_pledge(&program, &program_line);
    server.answer(&format!("g\n{program}\ny\n"));
    let output = finish("ssh-keygen signing through pledge", child);
    assert!(output.status.success(), "{}", text(&output));
    let signature = server._dir.join("data.txt.sig");
    assert!(fs::read_to_string(&signature).expect("sig").contains("BEGIN SSH SIGNATURE"));

    let verify = spawn(
        Command::new("ssh-keygen")
            .args(["-Y", "check-novalidate", "-n", "git", "-s"])
            .arg(&signature)
            .stdin(fs::File::open(&data).expect("data"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    );
    let verify = finish("ssh-keygen checking the signature", verify);
    assert!(verify.status.success() && text(&verify).contains("Good \"git\" signature"), "{}", text(&verify));

    // Admitted generally, the same program is asked only for the presence check. Where the chain of parents is broken
    // pledge admitted it once, as it says, and asks about it again: admitted once more, then declined.
    let (second, third) = if general { ("y\n", "n\n") } else { ("o\ny\n", "d\n") };
    server.answer(second);
    fs::write(&data, "second\n").expect("write");
    let again = run(server
        .with_agent(p_act::keygen::KEYGEN_PATH)
        .args(["-Y", "sign", "-n", "file", "-U", "-f"])
        .arg(&key_file)
        .arg(&data));
    assert!(again.status.success(), "general admission {general}; {walk}: {}", text(&again));
    // Declined: no signature.
    server.answer(third);
    let declined = run(server
        .with_agent(p_act::keygen::KEYGEN_PATH)
        .args(["-Y", "sign", "-n", "git", "-U", "-f"])
        .arg(&key_file)
        .arg(&data));
    assert!(!declined.status.success(), "{}", text(&declined));

    let history = server.history();
    let results: Vec<(&str, &str)> = history
        .iter()
        .filter(|e| e["type"] == "signing-request")
        .map(|e| (e["result"].as_str().expect("result"), e["namespace"].as_str().expect("namespace")))
        .collect();
    assert_eq!(results, [("approved", "git"), ("approved", "file"), ("declined", "git")]);
    assert!(history.iter().all(|e| e["type"] != "signing-request" || e["program"].as_str() == Some(program.as_str())));
    // programs list shows the decision, and a restart's file has it: a program admitted once is not in it.
    let kept = server.ok(&["programs", "list"]).contains(&format!("admitted {program}"));
    assert_eq!(kept, general, "{walk}");
}

#[test]
fn what_pledge_cannot_read_or_must_not_sign_is_refused_without_a_dialog() {
    let mut server = Server::start("refusals", None);
    server.answer("y\n");
    let public = server.ok(&["keys", "create", "shared"]);
    let key_file = server._dir.join("key.pub");
    fs::write(&key_file, &public).expect("write");
    let data = server._dir.join("data.txt");
    fs::write(&data, "x\n").expect("write");
    for namespace in ["approval-v1@procession", "call-v1@procession", "anything@procession", "other"] {
        let output = run(server
            .with_agent("ssh-keygen")
            .args(["-Y", "sign", "-n", namespace, "-U", "-f"])
            .arg(&key_file)
            .arg(&data));
        assert!(!output.status.success(), "{namespace}: {}", text(&output));
    }
    let history = server.history();
    let reasons: Vec<&str> = history
        .iter()
        .filter(|e| e["type"] == "signing-request")
        .map(|e| e["reason"].as_str().expect("reason"))
        .collect();
    assert_eq!(reasons, ["reserved-namespace", "reserved-namespace", "reserved-namespace", "key-not-offered"]);
    // No dialog was shown for any of them: only the key's own presence check printed a prompt.
    let mut dialogs = 0;
    while let Ok(line) = server.lines.try_recv() {
        dialogs += usize::from(line.contains("pledge: presence check") || line.contains("unknown program"));
    }
    assert_eq!(dialogs, 1, "only the dialog for making the key");
    assert!(!fs::exists(server._dir.join("data.txt.sig")).expect("exists"));
}

#[test]
fn a_blocked_program_stays_blocked_and_a_second_pledge_serve_is_refused() {
    let mut server = Server::start("block", None);
    server.answer("y\n");
    let public = server.ok(&["keys", "create", "shared"]);
    let key_file = server._dir.join("key.pub");
    fs::write(&key_file, &public).expect("write");
    let data = server._dir.join("data.txt");
    fs::write(&data, "x\n").expect("write");
    let mut keygen = server.with_agent("ssh-keygen");
    keygen.args(["-Y", "sign", "-n", "git", "-U", "-f"]).arg(&key_file).arg(&data);
    let child = spawn(keygen.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()));
    server.wait_for("program:");
    server.answer("b\n");
    assert!(!finish("ssh-keygen, whose program is blocked", child).status.success());
    assert!(server.ok(&["programs", "list"]).starts_with("blocked "));
    // Blocked: refused at once, nothing to answer.
    let output =
        run(server.with_agent("ssh-keygen").args(["-Y", "sign", "-n", "git", "-U", "-f"]).arg(&key_file).arg(&data));
    assert!(!output.status.success());
    // A second serve on the same directories does not start.
    let mut second = Command::new(PLEDGE);
    second.args(["serve", "--state-dir"]).arg(&server.state).arg("--socket-dir").arg(&server.sockets);
    let second = run(&mut second);
    assert_eq!(second.status.code(), Some(3), "{}", text(&second));
    assert!(text(&second).contains("in use"), "{}", text(&second));
    let history = server.history();
    let results: Vec<(String, String)> = history
        .iter()
        .filter(|e| e["type"] == "signing-request")
        .map(|e| (e["result"].as_str().unwrap_or("").to_owned(), e["reason"].as_str().unwrap_or("").to_owned()))
        .collect();
    assert_eq!(
        results,
        [("declined".to_owned(), String::new()), ("refused".to_owned(), "blocked".to_owned())],
        "the block is a decline of that signing request, later ones are refused: blocked"
    );
    assert!(history.iter().any(|e| e["event"] == "program-blocked"), "and the block itself is an event");
}

/// Admitting a program generally waits for the yes in the dialog of `pledge serve`, so a program that can only write to
/// the control socket cannot admit; the command line itself asks nothing.
#[test]
fn admitting_generally_waits_for_the_yes_in_the_dialog_of_pledge_serve() {
    let mut server = Server::start("admit-confirm", None);
    server.answer("n\n");
    let declined = run(&mut server.command(&["programs", "admit", "/usr/bin/git"]));
    assert_eq!(declined.status.code(), Some(4), "{}", text(&declined));
    assert!(text(&declined).contains("presence-denied"), "{}", text(&declined));
    assert!(!server.ok(&["programs", "list"]).contains("/usr/bin/git"));

    server.answer("y\n");
    let admitted = run(&mut server.command(&["programs", "admit", "/usr/bin/git"]));
    assert_eq!(admitted.status.code(), Some(0), "{}", text(&admitted));
    assert!(server.ok(&["programs", "list"]).contains("admitted /usr/bin/git"));
    server.wait_for("admit generally the program /usr/bin/git");
}

/// `pledge serve` on a terminal asks there, and the line typed while the dialog is open answers it.
#[test]
fn a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open() {
    if !pty_usable() {
        return;
    }
    let mut server = ServerOnTerminal::start("serve-terminal");
    let mut create = server.command(&["keys", "create", "shared"]);
    let client = spawn(create.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()));
    server.terminal.read_until("Allow? [y/N] ", HANG_GUARD).expect("the dialog");
    server.terminal.type_line("y").expect("type");
    let made = finish("pledge keys create", client);
    assert!(made.status.success(), "{}", text(&made));
    assert!(String::from_utf8_lossy(&made.stdout).starts_with("ssh-ed25519 AAAA"), "{}", text(&made));
}

/// Says that the sshd login test did not run. With `PLEDGE_REQUIRE_SSHD=1` in the
/// environment, not running it is a failure, so that a pass means it ran.
fn skipped(why: &str) {
    eprintln!("SKIPPED ssh login test: {why}");
    assert!(
        std::env::var_os("PLEDGE_REQUIRE_SSHD").is_none(),
        "PLEDGE_REQUIRE_SSHD is set, and the sshd login test could not run: {why}"
    );
}

/// A login with the real `ssh` against a local `sshd`. It needs to bind a TCP
/// port and an `sshd` binary; where it cannot, it says so and does nothing.
///
/// Linux's: the `sshd` runs as the person who runs the test, and it runs the login's command through that person's
/// shell and their startup files, and `ssh` offers the keys of their `~/.ssh` beside the agent's. On a Mac that is a
/// person's own account and not a builder's, so there the test says SKIPPED; the login through the agent's socket is
/// tested there in process (`agent_conn`) and, as the person, by the hand session.
#[test]
fn ssh_logs_in_through_pledge_to_a_local_sshd_or_is_skipped() {
    if cfg!(target_os = "macos") {
        eprintln!("SKIPPED ssh login test: Linux's, where sshd runs as an account made for builds, not a person's");
        return;
    }
    // sshd takes no port 0 and says no port: it is given one that stays this test's until it ends.
    let Ok(held) = HeldPort::new() else {
        skipped("binding a local TCP port is not allowed here, so no sshd can run");
        return;
    };
    let port = held.port();
    let sshd = ["/usr/sbin/sshd", "/usr/bin/sshd"].into_iter().find(|p| Path::new(p).exists());
    let Some(sshd) = sshd else {
        skipped("no sshd found");
        return;
    };
    let dir = Dir::new("sshd");
    let host_key = dir.join("host_key");
    assert!(
        run(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&host_key)).status.success()
    );
    let host_pub = fs::read_to_string(dir.join("host_key.pub")).expect("host pub");
    let known_hosts = dir.join("known_hosts");
    fs::write(&known_hosts, format!("[127.0.0.1]:{port} {}", host_pub.trim())).expect("known_hosts");

    let mut server = Server::start("ssh-login", Some(&known_hosts));
    server.answer("y\n");
    let public = server.ok(&["keys", "create", "shared"]);
    let authorized = dir.join("authorized_keys");
    fs::write(&authorized, &public).expect("authorized");
    let config = dir.join("sshd_config");
    fs::write(
        &config,
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile {}\nAuthorizedKeysFile {}\nUsePAM no\nPasswordAuthentication no\nStrictModes no\n",
            host_key.display(),
            dir.join("sshd.pid").display(),
            authorized.display()
        ),
    )
    .expect("config");
    let mut daemon = spawn(
        Command::new(sshd)
            .args(["-D", "-e", "-f"])
            .arg(&config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped()),
    );
    // sshd says when it listens; ssh must not be started before that.
    let said = daemon.stderr.take().expect("stderr of sshd");
    let (up, listening) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for line in std::io::BufRead::lines(std::io::BufReader::new(said)).map_while(Result::ok) {
            if line.contains("Server listening on") {
                let _ = up.send(());
            }
        }
    });
    guard::recv("sshd listens", &listening);
    let user = std::env::var("USER").expect("USER");
    let mut ssh = server.with_agent("ssh");
    ssh.args(["-F", "/dev/null", "-p", &port.to_string(), "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes"])
        .arg("-o")
        .arg(format!("UserKnownHostsFile={}", known_hosts.display()))
        .arg("-o")
        .arg(format!("IdentityAgent={}", server.agent().display()))
        .arg(format!("{user}@127.0.0.1"))
        .arg("true");
    let child = spawn(ssh.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()));
    let program = server.wait_for("program:").rsplit("program: ").next().expect("program").trim().to_owned();
    let shown = server.wait_for("host:");
    assert!(shown.contains("127.0.0.1"), "the dialog names the verified host: {shown}");
    server.answer(&format!("g\n{program}\ny\n"));
    let output = finish("ssh logging in through pledge", child);
    end("sshd", &mut daemon);
    assert!(output.status.success(), "{}", text(&output));
    let login = server.history().into_iter().find(|e| e["use"] == "login").expect("a login was recorded");
    assert_eq!((login["result"].as_str(), login["host_verified"].as_bool()), (Some("approved"), Some(true)));
}
