//! Golden tests of the program as others run it: its exit codes and messages, the catalogue, the dispatcher's audit lines,
//! the constants that are forms, the settings, the audit line's quoting, and what `probe setup` writes. Files are in
//! `tests/golden/` (see its README); `GOLDEN_UPDATE=1` rewrites them. They call the program and the library's public
//! items only, so that they pass unchanged after the service core moves, with only imports edited.
//!
//! What cannot be fixed is masked, and said at the place: times, the host name, a duration, the size of an answer, and
//! the words of `ssh-keygen` (they differ by platform).

mod scratch;

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROBE: &str = env!("CARGO_BIN_EXE_probe");

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn check(name: &str, actual: &str) {
    let path = golden_dir().join(name);
    if std::env::var("GOLDEN_UPDATE").is_ok_and(|v| v == "1") {
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (GOLDEN_UPDATE=1 writes it)", path.display()));
    assert!(
        expected == actual,
        "\n--- the golden file {name} says ---\n{expected}\n--- the program now gives ---\n{actual}\n--- (GOLDEN_UPDATE=1 rewrites the file, and the diff is the review) ---\n"
    );
}

fn suffix() -> &'static str {
    if cfg!(feature = "test-verbs") { ".test-verbs" } else { "" }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn probe(args: &[&str], sandbox: Option<&Path>) -> Output {
    let mut command = Command::new(PROBE);
    command.args(args).env_clear().env("SUDO_USER", "jan");
    if let Some(dir) = sandbox {
        command.env("PROBE_TEST_SANDBOX", dir);
    }
    command.output().unwrap()
}

/// The program with only its audit lines put into `file` (`PROBE_TEST_AUDIT`, test-verbs): not the sandbox, so the check
/// that the process is root stays.
#[cfg(feature = "test-verbs")]
fn probe_audit_to(args: &[&str], file: &Path) -> Output {
    Command::new(PROBE).args(args).env_clear().env("SUDO_USER", "jan").env("PROBE_TEST_AUDIT", file).output().unwrap()
}

// ---- constants that are forms ---------------------------------------------------------------------------------------

#[test]
fn golden_the_constants_that_others_depend_on() {
    use p_robe::{answer, audit, config, dispatch, mcp, prover, runner, service, text_rule};
    let mut out = String::new();
    let mut line = |name: &str, value: String| {
        let _ = writeln!(out, "{name} = {value}");
    };
    line("service name (a call's service.name; the principal is <name>@<host>)", service::SERVICE_NAME.into());
    line("syslog tag", audit::TAG.into());
    line("syslog priority", audit::PRIORITY.into());
    line("audit: longest value a refusal line copies", audit::CLIP.to_string());
    line("MCP protocol version", mcp::PROTOCOL_VERSION.into());
    line("MCP keepalive seconds", mcp::KEEPALIVE.as_secs().to_string());
    line("MCP body max", mcp::BODY_MAX.to_string());
    line("MCP message max", mcp::MESSAGE_MAX.to_string());
    line("MCP description max", mcp::DESCRIPTION_MAX.to_string());
    line("MCP records in text blocks", mcp::RECORDS_IN_TEXT.to_string());
    line("dispatcher exit: unavailable", dispatch::RC_UNAVAILABLE.to_string());
    line("dispatcher exit: refused", dispatch::RC_REFUSED.to_string());
    line("dispatcher exit: failed", dispatch::RC_FAILED.to_string());
    line("dispatcher exit: busy", dispatch::RC_BUSY.to_string());
    line("dispatcher exit: expired", dispatch::RC_EXPIRED.to_string());
    line("dispatcher: --until at most this many seconds ahead", dispatch::UNTIL_MAX_AHEAD_SECONDS.to_string());
    line("dispatcher: lock wait seconds (a call with --call)", dispatch::LOCK_WAIT.as_secs().to_string());
    line("answer cap", answer::ANSWER_CAP.to_string());
    line("answer: kept for the truncated record", answer::TRUNCATED_MAX.to_string());
    line("answer: kept for the closing record", answer::CLOSING_MAX.to_string());
    line("a string field's longest, in bytes of escaped text", text_rule::FIELD_MAX.to_string());
    line("prover path", prover::PROVER_PATH.into());
    line("prover object limit", prover::OBJECT_LIMIT.to_string());
    line("run limit seconds", runner::RUN_LIMIT.as_secs().to_string());
    line("settings file", config::DEFAULT_FILE.into());
    line("host key", config::DEFAULT_HOST_KEY.into());
    line("service key", config::DEFAULT_SERVICE_KEY.into());
    line("a certificate is valid (ssh-keygen -V)", p_robe::setup::VALIDITY.into());
    line("renewed when this many days or fewer remain", p_robe::setup::RENEW_WHEN_DAYS_LEFT.to_string());
    check("constants.txt", &out);
}

#[test]
fn golden_the_settings_members_and_their_defaults() {
    let minimal = r#"{"person":"jan","confirmed_key":"/k/c.pub","automatic_key":"/k/a.pub","pledge_socket":"/run/p/service.sock"}"#;
    let mut out = String::new();
    let _ = writeln!(out, "minimal: {:#?}", p_robe::config::Config::parse(minimal).unwrap());
    let full = r#"{"host":"h","host_key":"/hk","person":"jan","confirmed_key":"/k/c.pub","automatic_key":"/k/a.pub","service_key":"/sk","pledge_socket":"/run/p/service.sock","pledge_uid":1000,"used_dir":"/u","listen":"127.0.0.1:1","max_waiting":3,"probe":"/p"}"#;
    let _ = writeln!(out, "every member: {:#?}", p_robe::config::Config::parse(full).unwrap());
    for (what, text) in [
        (
            "an unknown member",
            r#"{"person":"jan","confirmed_key":"a","automatic_key":"b","pledge_socket":"c","nonsense":1}"#,
        ),
        (
            "a member given twice",
            r#"{"person":"jan","person":"x","confirmed_key":"a","automatic_key":"b","pledge_socket":"c"}"#,
        ),
        ("a member missing", r#"{"person":"jan"}"#),
        ("not an object", "[]"),
        // Refusals that the shared settings of `p_act::service` add (they were not rules of the file before):
        (
            "a host name that is not a name",
            r#"{"host":"a b","person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c"}"#,
        ),
        (
            "a person's name over 64 characters",
            &format!(
                r#"{{"person":"{}","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c"}}"#,
                "p".repeat(65)
            ),
        ),
        ("a relative path", r#"{"person":"jan","confirmed_key":"a","automatic_key":"/b","pledge_socket":"/c"}"#),
        (
            "the two approval keys the same file",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/a","pledge_socket":"/c"}"#,
        ),
        (
            "max_waiting 0",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c","max_waiting":0}"#,
        ),
        (
            "listen: a host name",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c","listen":"localhost:8765"}"#,
        ),
        (
            "listen: no port",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c","listen":"127.0.0.1"}"#,
        ),
        (
            "listen: port 0",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c","listen":"127.0.0.1:0"}"#,
        ),
        (
            "listen: every address",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c","listen":"0.0.0.0:8765"}"#,
        ),
        (
            "listen: an IPv4-mapped IPv6 address",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c","listen":"[::ffff:127.0.0.1]:8765"}"#,
        ),
        (
            "listen: another machine",
            r#"{"person":"jan","confirmed_key":"/a","automatic_key":"/b","pledge_socket":"/c","listen":"10.0.0.1:8765"}"#,
        ),
    ] {
        let _ = writeln!(out, "{what}: {}", p_robe::config::Config::parse(text).unwrap_err());
    }
    // The broker form (a `broker` member): what it is made of, and the refusals that are its own.
    let block = r#""broker":{"address":"broker.example:8443","tls_root":"/etc/probe/root.pem","site_ca":"/etc/probe/site-ca.pub"}"#;
    let _ = writeln!(out, "broker form: {:#?}", p_robe::config::Form::parse(&format!("{{{block}}}")).unwrap());
    for (what, text) in [
        ("broker with a local member", format!(r#"{{{block},"person":"jan"}}"#)),
        ("broker with two local members", format!(r#"{{{block},"pledge_socket":"/c","confirmed_key":"/a"}}"#)),
        ("broker: an unknown member", format!(r#"{{{block},"nonsense":1}}"#)),
        ("broker: a block member that is not known", r#"{"broker":{"nonsense":1}}"#.to_string()),
        ("broker: a block member missing", r#"{"broker":{"address":"b:1"}}"#.to_string()),
        ("broker: a member given twice", format!(r#"{{{block},"broker":{{}}}}"#)),
    ] {
        let _ = writeln!(out, "{what}: {}", p_robe::config::Form::parse(&text).unwrap_err());
    }
    check("settings.txt", &out);
}

#[test]
fn golden_the_audit_line_and_its_quoting() {
    use p_robe::audit::{clip, line, quote};
    let mut out = String::new();
    for value in [
        "",
        "plain-word_1.2:/x=+@%,",
        "two words",
        "it's",
        "back\\slash",
        "ä",
        "a\u{85}b",
        "a\u{202e}b",
        "new\nline",
        "tab\t",
    ] {
        let _ = writeln!(out, "quote {value:?} -> {}", quote(value));
    }
    let _ = writeln!(out, "clip -> {}", clip(&"é".repeat(150), 100));
    let _ = writeln!(
        out,
        "line -> {}",
        line(
            "refused",
            &[
                ("reason", "above-approved: rated a against b"),
                ("identity", "jan"),
                ("from", "-"),
                ("cmd", "sys kit"),
                ("call", "x y")
            ]
        )
    );
    check("audit-format.txt", &out);
}

// ---- the program's exit codes and messages -------------------------------------------------------------------------------

fn run_line(out: &mut String, label: &str, args: &[&str], sandbox: Option<&Path>) -> Output {
    let result = probe(args, sandbox);
    let _ = writeln!(out, "$ probe {} -> exit {}", args.join(" "), result.status.code().unwrap_or(-1));
    let _ = writeln!(out, "  ({label})");
    for line in text(&result.stderr).lines() {
        let _ = writeln!(out, "  stderr: {line}");
    }
    result
}

#[test]
fn golden_exit_codes_and_messages_of_the_commands() {
    let mut out = String::new();
    // No verb is run here: a verb outside sudo is refused at the entrance (64) by a call that writes its refusal to the
    // audit sink, which in a build without test-verbs is the system log. That case is a test of the next section: in
    // the test-verbs golden with the sink in a file, and in process, for both builds.
    run_line(&mut out, "no arguments: the usage", &[], None);
    run_line(&mut out, "the usage of serve", &["serve", "--bogus"], None);
    run_line(
        &mut out,
        "serve with a settings file that is not there",
        &["serve", "--config", "/nonexistent/probe.json"],
        None,
    );
    run_line(&mut out, "the usage of setup", &["setup", "--bogus"], None);
    run_line(
        &mut out,
        "setup with a host key that is not there fails after the check of ssh-keygen (the words of ssh-keygen are the platform's and are masked)",
        &["setup", "--host-key", "/nonexistent/hostkey", "--out", "/nonexistent/out"],
        None,
    );
    for (label, args) in [
        ("the catalogue as text", vec!["catalog"]),
        ("the catalogue as records", vec!["catalog", "--format", "json"]),
        ("one noun's catalogue", vec!["rt"]),
    ] {
        let result = probe(&args, None);
        let _ = writeln!(out, "$ probe {} -> exit {} ({label})", args.join(" "), result.status.code().unwrap());
    }
    // `ssh-keygen` words and the message about the path differ by platform: only the first words are pinned.
    let masked: String = out
        .lines()
        .map(|l| {
            if l.contains("stderr: probe setup: ") {
                "  stderr: probe setup: <masked: the words of ssh-keygen and of the path>".to_string()
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    check("exit-codes.txt", &masked);
    check_catalogue();
}

/// A verb outside sudo (not root), as the binary meets it: refused at the entrance, exit 64, one line on stderr, one
/// `event=refused` line in the audit sink. In process, so that the sink is a file in either build: the binary writes
/// to the system log unless the test-verbs build is told otherwise (the golden of the dispatcher, below, runs it so).
#[test]
fn a_verb_outside_sudo_is_refused_at_the_entrance_with_its_exit_code_and_message() {
    use p_robe::audit::FileAudit;
    use p_robe::dispatch::{Caller, Dispatcher, RC_REFUSED};
    let dir = scratch::new("outside-sudo");
    let audit = FileAudit(dir.join("audit.log"));
    let dispatcher = Dispatcher::new(&audit, dir.join("locks"));
    let caller = Caller { euid: 1000, sudo_user: Some("jan".into()), from: None };
    let argv: Vec<std::ffi::OsString> = ["sys", "kit"].iter().map(Into::into).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let rc = dispatcher.run(&caller, &argv, &mut out, &mut err);
    assert_eq!(rc, RC_REFUSED);
    assert_eq!(rc, 64);
    assert_eq!(text(&err), "probe: refused: no entrance: not running as root\n");
    assert!(out.is_empty());
    let written = std::fs::read_to_string(dir.join("audit.log")).unwrap();
    assert_eq!(written.lines().count(), 1, "{written}");
    assert!(written.starts_with("event=refused reason='no entrance: not running as root' identity=jan "), "{written}");
}

fn check_catalogue() {
    let table = probe(&["catalog"], None);
    check(&format!("catalog{}.txt", suffix()), &text(&table.stdout));
    let records = probe(&["catalog", "--format", "json"], None);
    check(&format!("catalog-records{}.txt", suffix()), &text(&records.stdout));
    let noun = probe(&["rt"], None);
    check(&format!("catalog-noun{}.txt", suffix()), &text(&noun.stdout));
}

/// The names of the members of each record, in order, and nothing of the values: what a reader of an answer relies on.
#[cfg(feature = "test-verbs")]
fn shape(stdout: &str) -> String {
    let mut out = String::new();
    for line in stdout.lines() {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        // The keys of a `serde_json` object come in alphabetical order; the order of the members on the wire is the
        // line's own, which is read from the text.
        let mut keys = Vec::new();
        let (mut depth, mut in_string, mut escaped, mut start) = (0, false, false, 0);
        for (index, c) in line.char_indices() {
            if in_string {
                match (escaped, c) {
                    (true, _) => escaped = false,
                    (false, '\\') => escaped = true,
                    (false, '"') => {
                        in_string = false;
                        if depth == 1 && line[index + 1..].starts_with(':') {
                            keys.push(line[start + 1..index].to_string());
                        }
                    }
                    _ => {}
                }
            } else {
                match c {
                    '"' => {
                        in_string = true;
                        start = index;
                    }
                    '{' | '[' => depth += 1,
                    '}' | ']' => depth -= 1,
                    _ => {}
                }
            }
        }
        let _ = writeln!(out, "{}: {}", value["type"].as_str().unwrap_or("?"), keys.join(","));
    }
    out
}

/// Masks what cannot be fixed in a line of the dispatcher's audit: how long it took, and how many bytes (which hold the
/// host's name).
#[cfg(feature = "test-verbs")]
fn masked_audit(line: &str) -> String {
    line.split(' ')
        .map(|word| match word.split_once('=') {
            Some((key @ ("duration" | "waited" | "bytes"), _)) => format!("{key}=<masked>"),
            _ => word.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(feature = "test-verbs")]
#[test]
fn golden_the_dispatcher_through_the_test_sandbox_exit_codes_audit_lines_and_record_shapes() {
    let dir = scratch::new("golden");
    std::fs::create_dir_all(dir.join("locks")).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let call = "3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11";
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("a verb that runs", vec!["sys", "kit"]),
        ("a harmless test verb", vec!["test", "echo", "a=1", "b"]),
        ("a verb that was started and gave no usable result", vec!["test", "fail", "2"]),
        ("a verb that exits 0 by itself", vec!["test", "fail", "0"]),
        ("a verb that cannot run here", vec!["rt", "jitter"]),
        ("an unknown verb", vec!["sys", "nope"]),
        ("an unknown noun", vec!["nope", "x"]),
        ("the fallback command", vec!["run", "command"]),
        ("an argument that is not allowed", vec!["test", "echo", "a b"]),
        ("a verb that takes no arguments, given one", vec!["sys", "kit", "x"]),
        ("with the approved rating (four tokens)", vec!["--within", "secret,lasting,outage,text", "sys", "kit"]),
        ("three tokens", vec!["--within", "secret,lasting,outage", "sys", "kit"]),
        ("a marked verb approved as plain", vec!["--within", "secret,lasting,outage,plain", "sys", "kit"]),
        ("above the approved rating", vec!["--within", "open,none,none,plain", "test", "peak"]),
        ("the waiting form", vec!["--call", call, "--until", "9999999999", "sys", "kit"]),
        ("a deadline more than ten minutes ahead", vec!["--call", call, "--until", "9999999999999", "sys", "kit"]),
        ("a deadline already past", vec!["--call", call, "--until", "1", "sys", "kit"]),
        ("--until without --call", vec!["--until", "1", "sys", "kit"]),
        ("a flag twice", vec!["--call", call, "--call", call, "sys", "kit"]),
        ("a flag after the noun", vec!["sys", "kit", "--within", "open,none,none,text"]),
    ];
    let mut out = String::new();
    for (label, args) in &cases {
        let _ = std::fs::remove_file(dir.join("audit.log"));
        let result = probe(args, Some(&dir));
        let _ = writeln!(out, "$ probe {} -> exit {}   ({label})", args.join(" "), result.status.code().unwrap_or(-1));
        for line in text(&result.stderr).lines() {
            let _ = writeln!(out, "  stderr: {line}");
        }
        if !result.stdout.is_empty() {
            for line in shape(&text(&result.stdout)).lines() {
                let _ = writeln!(out, "  record {line}");
            }
        }
        for line in std::fs::read_to_string(dir.join("audit.log")).unwrap_or_default().lines() {
            let _ = writeln!(out, "  audit: {}", masked_audit(line));
        }
    }
    // Not through sudo, not root, and no sandbox (which would waive the check): the entrance refuses, and the one thing
    // that moves is the audit sink, into a file, so that the refusal does not go to the system log of whoever runs the test.
    let file = dir.join("outside.log");
    let outside = probe_audit_to(&["sys", "kit"], &file);
    let _ = writeln!(
        out,
        "$ probe sys kit, outside sudo and not root, only the audit sink in a file -> exit {}   (a verb outside sudo)",
        outside.status.code().unwrap_or(-1)
    );
    for line in text(&outside.stderr).lines() {
        let _ = writeln!(out, "  stderr: {line}");
    }
    for line in std::fs::read_to_string(&file).unwrap_or_default().lines() {
        let _ = writeln!(out, "  audit: {}", masked_audit(line));
    }
    // The identity is busy: another call holds its lock (75), and the waiting form that cannot wait (the lock held past its wait).
    let held = p_robe::lock::take(&dir.join("locks"), "jan").unwrap();
    let _ = std::fs::remove_file(dir.join("audit.log"));
    let busy = probe(&["sys", "kit"], Some(&dir));
    let _ = writeln!(
        out,
        "$ probe sys kit, the identity's lock held by another -> exit {}",
        busy.status.code().unwrap_or(-1)
    );
    for line in text(&busy.stderr).lines() {
        let _ = writeln!(out, "  stderr: {line}");
    }
    for line in std::fs::read_to_string(dir.join("audit.log")).unwrap_or_default().lines() {
        let _ = writeln!(out, "  audit: {}", masked_audit(line));
    }
    drop(held);
    check("dispatcher.test-verbs.txt", &out);
}

// ---- what `probe setup` writes ---------------------------------------------------------------------------------------------

/// The days between the two times of `ssh-keygen -L`'s `Valid: from A to B` line (both in the same zone).
fn days_between(valid: &str) -> f64 {
    let words: Vec<&str> = valid.split_whitespace().collect();
    let (from, to) = (words[2], words[4]);
    let secs = |t: &str| {
        let (date, time) = t.split_once('T').unwrap();
        let d: Vec<i64> = date.split('-').map(|n| n.parse().unwrap()).collect();
        let h: Vec<i64> = time.split(':').map(|n| n.parse().unwrap()).collect();
        // days from civil (Howard Hinnant's algorithm)
        let (y, m, day) = (if d[1] <= 2 { d[0] - 1 } else { d[0] }, d[1], d[2]);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy;
        days * 86_400 + h[0] * 3600 + h[1] * 60 + h[2]
    };
    (secs(to) - secs(from)) as f64 / 86_400.0
}

fn listing(dir: &Path) -> String {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
        .iter()
        .map(|n| format!("{n} {:o}", std::fs::metadata(dir.join(n)).unwrap().permissions().mode() & 0o777))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[test]
fn golden_probe_setup_what_it_writes_and_says() {
    let dir = scratch::new("golden-setup");
    let host = dir.join("host");
    let made = Command::new("/usr/bin/ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "", "-f"])
        .arg(&host)
        .output()
        .unwrap();
    assert!(made.status.success());
    let out_dir = dir.join("probe");
    let mut out = String::new();
    // The modes of what `setup` writes follow the umask of whoever runs it (b2 sets them explicitly afterwards), so the child
    // is run with 022: **fixed by injection**, and a finding (see the report): `setup` itself does not write the modes.
    let setup = |args: &[&str]| {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new(PROBE);
        command.arg("setup").args(args).env_clear();
        // SAFETY: `umask` only changes the child's own mask, between fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::umask(0o022);
                Ok(())
            });
        }
        command.output().unwrap()
    };
    let (host_arg, out_arg) = (host.to_str().unwrap(), out_dir.to_str().unwrap());
    let first = setup(&["--host-key", host_arg, "--host", "testhost", "--out", out_arg]);
    let _ = writeln!(
        out,
        "first run -> exit {}\n  stdout: {}  stderr: {}",
        first.status.code().unwrap(),
        text(&first.stdout).trim_end().replace(&dir.display().to_string(), "<dir>"),
        text(&first.stderr)
    );
    let _ = writeln!(out, "files (name, mode):\n{}", listing(&out_dir));
    let describe = |label: &str, out: &mut String| {
        let listed = Command::new("/usr/bin/ssh-keygen")
            .arg("-L")
            .arg("-f")
            .arg(out_dir.join("service-key-cert.pub"))
            .output()
            .unwrap();
        let _ = writeln!(
            out,
            "{label}: ssh-keygen -L (masked: the path, the fingerprints, the times; the length of validity is computed)"
        );
        for line in text(&listed.stdout).lines() {
            let t = line.trim_start();
            let shown = if line.ends_with(':') && line.contains("service-key-cert.pub") {
                "<path>:".to_string()
            } else if t.starts_with("Public key:") {
                "Public key: <fingerprint>".into()
            } else if t.starts_with("Signing CA:") {
                "Signing CA: <fingerprint>".into()
            } else if t.starts_with("Valid:") {
                format!("Valid: {:.0} days (from now)", days_between(t))
            } else {
                t.trim_end().to_string()
            };
            let _ = writeln!(out, "  {shown}");
        }
    };
    describe("after the first run", &mut out);
    let key_before = std::fs::read(out_dir.join("service-key")).unwrap();
    let second = setup(&["--host-key", host_arg, "--host", "testhost", "--out", out_arg]);
    let _ = writeln!(
        out,
        "second run (a renewal) -> exit {}\n  stdout: {}  stderr: {}",
        second.status.code().unwrap(),
        text(&second.stdout).trim_end(),
        text(&second.stderr)
    );
    let _ = writeln!(out, "the key is kept: {}", std::fs::read(out_dir.join("service-key")).unwrap() == key_before);
    let _ = writeln!(out, "files after the renewal (name, mode):\n{}", listing(&out_dir));
    describe("after the renewal", &mut out);
    let due = setup(&["--if-due", "--host-key", host_arg, "--host", "testhost", "--out", out_arg]);
    // **Masked:** `29` or `30`: the unit counts whole days, so a run just after the certificate was made may say either.
    let note = text(&due.stdout).replace("29 days", "<29|30> days").replace("30 days", "<29|30> days");
    let _ = writeln!(
        out,
        "--if-due right after -> exit {}\n  stdout: {}  stderr: {}",
        due.status.code().unwrap(),
        note.trim_end(),
        text(&due.stderr)
    );
    check("setup.txt", &out);
}
