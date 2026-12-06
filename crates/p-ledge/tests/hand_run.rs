//! The operator's hand run on a Mac is one script, `mac/hand-test/run.sh`, and two pages say what each of its steps
//! runs and shows: the first signed run (`doc/holder-for-a-mac.md`) and the first approval
//! (`doc/first-approval-on-a-mac.md`). Nothing of the run is executed here: this holds the script and the pages to
//! the same steps, the same commands and the same expected words, so that neither changes without the other.

mod common;

use std::process::Command;

use common::{run, text};

#[test]
fn the_hand_run_script_and_its_pages_name_the_same_steps_and_words() {
    let out =
        run(Command::new("sh").args(["mac/hand-test/run.sh", "--check-pages"]).current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its pages differ:\n{}", text(&out));
}

#[test]
fn the_setup_hand_script_and_its_page_name_the_same_steps_and_words() {
    let out = run(Command::new("sh")
        .args(["mac/hand-test/setup-run.sh", "--check-pages"])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its page differ:\n{}", text(&out));
}

#[test]
fn the_vpn_hand_script_and_its_page_name_the_same_steps_and_words() {
    let out = run(Command::new("sh")
        .args(["mac/hand-test/vpn-run.sh", "--check-pages"])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its page differ:\n{}", text(&out));
}

/// What `mac/hand-test/control-call.pl` sent to a socket, and what it printed and exited with.
struct Called {
    sent: serde_json::Value,
    out: String,
    status: Option<i32>,
}

/// Runs the hand script's client against a socket that reads one line and answers it with `reply`.
fn call_against(name: &str, reply: &serde_json::Value, args: &[&str]) -> Called {
    let dir = common::Dir::new(name);
    let socket = dir.join("c.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
    let reply = format!("{reply}\n");
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut line).expect("a line");
        std::io::Write::write_all(&mut &stream, reply.as_bytes()).expect("answer");
        line
    });
    let out = run(Command::new("perl")
        .arg("mac/hand-test/control-call.pl")
        .arg(&socket)
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    let line = server.join().expect("the server thread");
    Called { sent: serde_json::from_str(&line).expect("one JSON line"), out: text(&out), status: out.status.code() }
}

#[test]
fn the_vpn_hand_scripts_client_sends_the_line_control_sock_reads_and_prints_what_the_script_expects() {
    use base64::Engine as _;
    let dir = common::Dir::new("cc-file");
    let file = dir.join("eva-lab.vpn");
    let bytes = b"{\"not\":\"a real certificate\"}";
    std::fs::write(&file, bytes).expect("a file");
    let reply = serde_json::json!({
        "schema_version": 1, "type": "reply", "ref": "1", "result": "ok",
        "data": {
            "site": "lab", "profiles": "written", "opened": true, "trusted": false,
            "identities": ["eva@admins.vpn.lab.example", "eva@users.vpn.lab.example"],
            "told": ["The profile `lab VPN` waits in System Settings.", "It shows as not verified."],
        },
    });
    let called = call_against("cc-ok", &reply, &["vpn.certificate", file.to_str().expect("utf-8")]);
    assert_eq!(
        called.sent,
        serde_json::json!({
            "schema_version": 1, "type": "command", "ref": "1", "name": "vpn.certificate",
            "args": {"file": base64::engine::general_purpose::STANDARD.encode(bytes)},
        })
    );
    assert_eq!(called.status, Some(0), "{}", called.out);
    for line in [
        "result: ok",
        "profiles: written",
        "opened: true",
        "trusted: false",
        "identities: eva@admins.vpn.lab.example",
        "identities: eva@users.vpn.lab.example",
        "told: The profile `lab VPN` waits in System Settings.",
    ] {
        assert!(called.out.lines().any(|l| l == line), "no line {line:?} in:\n{}", called.out);
    }
}

#[test]
fn the_vpn_hand_scripts_client_says_a_refusal_with_its_code_and_a_nonzero_status() {
    let reply = serde_json::json!({
        "schema_version": 1, "type": "reply", "ref": "1", "result": "error", "error": "not-newer",
    });
    let called = call_against("cc-no", &reply, &["status"]);
    assert_eq!(
        called.sent,
        serde_json::json!({"schema_version": 1, "type": "command", "ref": "1", "name": "status", "args": null})
    );
    assert_eq!(called.status, Some(1), "{}", called.out);
    assert!(called.out.lines().any(|l| l == "result: error") && called.out.lines().any(|l| l == "error: not-newer"));
}
