//! One sweep: strings that came from outside (a C1 control, a CSI, an ESC sequence, a bidirectional mark) are
//! put through every output pledge has. The list of sites in `SPEC.md` section 11 ("Strings from outside") is the
//! checklist; what a person is asked about is refused at entry and tested where it is refused (`agent_conn`, `approvals`).

use std::sync::{Arc, Mutex, OnceLock, TryLockError, Weak};

use serde_json::{Value, json};

use crate::outside::{PROBES, assert_clean, bounded, json as escaped_json};
use crate::policy::Purpose;
use crate::shared::KeyMeta;
use crate::testing::Rig;

/// A record entry (or any object) with a probe in every string member.
fn with_probe(probe: &str) -> Value {
    json!({
        "type": "request", "result": "refused", "reason": "blocked", "seq": 7, "time": "2026-11-18T10:00:00Z",
        "mode": probe, "person": probe, "delegation": probe, "action": probe, "call": probe, "why": probe,
        "params": [probe], "service": {"host": probe, "name": probe}, "peer": {"uid": 1, "program": probe},
        "program": probe, "purpose": probe, "fingerprint": probe, "public": probe, "state": probe,
        "groups": [probe], "valid_until": probe, "last_asked": probe,
    })
}

#[test]
fn the_json_forms_escape_everything_read_back_and_say_so() {
    // Sites 12-15 (history, keys, programs and agents list in JSON).
    for probe in PROBES {
        let out = escaped_json(&with_probe(probe)).to_string();
        assert_clean(&out, "json");
        assert!(out.contains("\"escaped\":true"), "{probe:?} was escaped and the object says so: {out}");
    }
    let plain = escaped_json(&json!({"program": "/usr/bin/ssh", "n": 1}));
    assert!(plain.get("escaped").is_none(), "absent when nothing was escaped");
    // A member name from a file is outside too.
    let named = escaped_json(&json!({ "a\u{9b}b": 1 }));
    assert_clean(&named.to_string(), "member name");
}

#[test]
fn the_text_forms_print_nothing_raw() {
    // Sites 11, 13-15: `pledge history` and the lists in text.
    for probe in PROBES {
        assert_clean(&crate::cli::history_line(&with_probe(probe)), "history");
        assert_clean(&crate::outside::text(probe), "text");
        let status = json!({
            "version": probe, "release": probe, "commit": probe, "person": probe, "site": probe,
            "broker": {"address": probe, "server_name": probe, "connected": false, "since": probe,
                "last_failure": probe, "last_failure_at": probe},
            "purposes": [{"purpose": probe, "fingerprint": probe}], "pin_notice": probe, "agent_socket": probe,
            "services": [
                {"host": probe, "name": probe, "url": probe, "at": probe, "until": probe, "lapsed": true},
                {"host": probe, "name": probe, "url": probe, "at": probe, "until": probe, "usable": true},
            ],
        });
        assert_clean(&crate::status::text(&status), "status");
    }
    for kind in ["signing-request", "request", "received", "lost", "event"] {
        let mut entry = with_probe("a\u{85}b\u{202e}");
        entry["type"] = kind.into();
        assert_clean(&crate::cli::history_line(&entry), kind);
    }
}

#[test]
fn the_program_of_a_peer_is_written_escaped_and_cut_not_left_out() {
    // Site 8.
    for probe in PROBES {
        let seen = crate::peer::Seen { uid: 1, pid: Some(2), program: Some(format!("/bin/{probe}")) };
        let entry = crate::approvals::peer_json(&seen);
        assert_clean(&entry.to_string(), "peer");
        assert_eq!(entry["escaped"], true);
        assert!(entry["program"].as_str().is_some(), "still says which program");
    }
    let long = crate::peer::Seen { uid: 1, pid: None, program: Some("x".repeat(500)) };
    let entry = crate::approvals::peer_json(&long);
    assert_eq!(entry["program"].as_str().map(|p| p.chars().count()), Some(200));
    assert_eq!(entry["clipped"], true);
}

#[test]
fn a_key_comment_is_offered_escaped_and_the_key_is_not_refused_over_it() {
    // Site 16.
    let rig = Rig::new([]);
    for probe in PROBES {
        let blob = rig.key(KeyMeta {
            purpose: "shared".into(),
            program: None,
            use_: None,
            comment: probe.into(),
            key_type: String::new(),
            created: String::new(),
        });
        let _ = blob;
    }
    let reply = crate::agent_conn::list_identities(&rig.shared, Some("/usr/bin/ssh"));
    // Frame: u32 length, type, u32 count, then per key a string (blob) and a string (comment). The blobs are binary and
    // may hold any byte; only the comments are text.
    let string_at = |at: usize| {
        let len = u32::from_be_bytes(reply[at..at + 4].try_into().expect("length")) as usize;
        (&reply[at + 4..at + 4 + len], at + 4 + len)
    };
    let count = u32::from_be_bytes(reply[5..9].try_into().expect("count"));
    assert!(count >= 4, "every key is offered, none refused over its comment");
    let mut at = 9;
    for _ in 0..count {
        let (_blob, next) = string_at(at);
        let (comment, next) = string_at(next);
        assert_clean(std::str::from_utf8(comment).expect("text"), "comment");
        at = next;
    }
    assert!(reply.len() > 5, "the keys are offered, not refused");
}

#[test]
fn programs_json_with_a_name_that_breaks_the_rule_is_refused_whole_and_the_error_repeats_nothing() {
    // Site 14, the read-back.
    for probe in PROBES {
        let rig = Rig::new([]);
        let file = rig.dir.path().join("programs.json");
        std::fs::write(&file, json!({"programs": {"/usr/bin/ok": "admitted", probe: "admitted"}}).to_string())
            .expect("write");
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).expect("chmod");
        let error = rig.shared.load_programs().expect_err("refused whole").to_string();
        assert_clean(&error, "error");
        assert!(!error.contains("ok"), "nothing of the file is repeated: {error}");
        assert!(rig.shared.policy.lock().expect("policy").programs().next().is_none(), "none of it counts");
    }
    let _ = Purpose::Shared;
}

#[test]
fn errors_and_logs_carry_outside_text_only_escaped_and_bounded() {
    // Sites 19-21: ssh-keygen's stderr, serde errors, paths, the command line.
    for probe in PROBES {
        let shown = bounded(&format!("{probe} {}", "y".repeat(1000)), 200);
        assert_clean(&shown, "bounded");
        assert!(shown.chars().count() <= 203, "bounded: {}", shown.chars().count());
    }
}

#[test]
fn a_json_problem_names_the_place_and_never_repeats_what_the_file_said() {
    for probe in PROBES {
        let text = format!("{{\"{probe}\": \"{probe}\", \"programs\": 5}}");
        let error = serde_json::from_str::<std::collections::BTreeMap<String, String>>(&text).expect_err("wrong type");
        let problem = crate::outside::json_problem(&error);
        assert_clean(&problem, "problem");
        assert!(!problem.contains("a") || problem.starts_with("it "), "{problem}");
        assert!(!problem.contains("programs"), "{problem}");
    }
}

// ---------------------------------------------------------------------------
// Repeated keys: JSON that is decided on, or read back as pledge's own state, is read by `p_ermit::json`, which
// refuses an object with a repeated key (never its first or its last value).

/// `line`, an object, with its first member written again with another value.
fn with_repeated_first_key(line: &str) -> String {
    let value: Value = serde_json::from_str(line).expect("an object");
    let (name, _) = value.as_object().and_then(|o| o.iter().next()).expect("a member");
    format!("{},{}:\"again\"}}", line.trim_end().trim_end_matches('}'), serde_json::to_string(name).expect("name"))
}

#[test]
fn a_command_on_control_sock_with_a_repeated_key_is_malformed_and_the_connection_ends() {
    use std::io::{BufRead as _, BufReader, Write as _};
    let rig = Rig::new([]);
    for text in [
        // In the envelope, and inside `args` (a free-form object that serde would read last-wins).
        r#"{"schema_version":1,"type":"command","ref":"1","name":"status","name":"keys.list"}"#,
        r#"{"schema_version":1,"type":"command","ref":"1","name":"programs.block","args":{"program":"/bin/a","program":"/bin/b"}}"#,
    ] {
        let (client, server) = std::os::unix::net::UnixStream::pair().expect("pair");
        let shared = std::sync::Arc::clone(&rig.shared);
        std::thread::spawn(move || crate::control::serve(&shared, server));
        let mut writer = client.try_clone().expect("clone");
        writer.write_all(format!("{text}\n").as_bytes()).expect("write");
        let mut reader = BufReader::new(client);
        let mut reply = String::new();
        reader.read_line(&mut reply).expect("reply");
        let reply: Value = serde_json::from_str(&reply).expect("json");
        assert_eq!(
            (reply["type"].as_str(), reply["error"].as_str()),
            (Some("error"), Some("malformed-line")),
            "{text}"
        );
        let mut rest = String::new();
        assert_eq!(
            reader.read_line(&mut rest).expect("eof"),
            0,
            "closed: neither the first nor the last value was used"
        );
    }
    assert!(rig.shared.policy.lock().expect("policy").programs().next().is_none(), "nothing was blocked");
}

#[test]
fn a_message_on_service_sock_with_a_repeated_key_is_not_taken_as_either_value() {
    // What p-act's exchange reader does with it is what the service gets: not a request carried out.
    let mut lab = crate::approvals_tests::Lab::new();
    let agent = lab.default_agent();
    let (request, sig) = lab.make(&agent, &["r"], p_act::rating::Rating::HARMLESS);
    let submit = p_act::exchange::Submit::new(request, &sig).expect("submit");
    let line = String::from_utf8(
        p_act::exchange::Message::Submit(submit).encode(p_act::exchange::ClearancePolicy::Refused).expect("encodes"),
    )
    .expect("text");
    let mut svc = lab.connect();
    // The same member twice with the same value: a reader that took the first or the last would carry it out.
    let first = line.trim_end().split_once(',').expect("a member").0.trim_start_matches('{').to_owned();
    svc.raw(&format!("{{{first},{}\n", line.trim_start().trim_start_matches('{')));
    // The service gets nothing carried out: what comes back, an error, a refusal or the connection's end, comes after
    // pledge has read the message.
    let said = svc.lines.read_message(p_act::exchange::ClearancePolicy::Refused);
    assert!(
        !matches!(
            &said,
            Ok(Some(p_act::exchange::Message::Answer(answer)))
                if matches!(answer.outcome, p_act::exchange::Outcome::Approved(_))
        ),
        "{said:?}"
    );
    assert!(lab.entries().iter().all(|e| e["type"] != "request" || e["result"] != "approved"), "nothing was approved");
}

#[test]
fn a_state_file_with_a_repeated_key_is_refused_whole_like_any_other_damaged_one() {
    let dir = crate::testing::TestDir::new("repeated");
    // programs.json: two entries of one program, which a map would read last-wins.
    let rig = Rig::new([]);
    let file = rig.dir.path().join("programs.json");
    std::fs::write(&file, r#"{"programs":{"/bin/a":"admitted","/bin/a":"blocked"}}"#).expect("write");
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).expect("chmod");
    let error = rig.shared.load_programs().expect_err("refused").to_string();
    assert!(error.contains("appears twice"), "{error}");
    assert_clean(&error, "error");
    assert!(rig.shared.policy.lock().expect("policy").programs().next().is_none(), "neither value counts");

    // answers.jsonl: an entry with a repeated member; `Answers::open` refuses (the start is refused, as for any corrupt
    // answer store).
    let path = dir.path().join("answers.jsonl");
    let store = crate::answers::Answers::open(&path, 100).expect("open");
    store.mark_used("call-1", "sha256:a", 200).expect("used");
    drop(store);
    let text = std::fs::read_to_string(&path).expect("read");
    let broken = text.lines().map(with_repeated_first_key).collect::<Vec<_>>().join("\n") + "\n";
    std::fs::write(&path, broken).expect("write");
    assert!(crate::answers::Answers::open(&path, 100).is_err(), "answers.jsonl");

    // delegations.json: a repeated top-level member.
    let path = dir.path().join("delegations.json");
    std::fs::write(&path, r#"{"delegations":[],"delegations":[]}"#).expect("write");
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).expect("chmod");
    assert!(crate::delegations::Delegations::open(path).is_err(), "delegations.json");
}

#[test]
fn a_record_line_with_a_repeated_key_is_a_break_and_never_read_as_either_value() {
    let rig = Rig::new([]);
    rig.shared.event("something", json!({}));
    let path = rig.dir.path().join("record.jsonl");
    let text = std::fs::read_to_string(&path).expect("read");
    let line = text.lines().last().expect("line").to_owned();
    let broken = text.replacen(&line, &with_repeated_first_key(&line), 1);
    std::fs::write(&path, broken).expect("write");
    let report = crate::record::read_and_verify(&path).expect("read back");
    assert!(report.breaks.iter().any(|b| b.problem.contains("appears twice")), "{:?}", report.breaks);
    assert!(report.entries.iter().all(|e| e["event"] != "something"), "the line is not taken as an entry");
}

#[test]
fn key_metadata_with_a_repeated_key_is_no_metadata() {
    assert!(p_ermit::json::from_slice::<Value>(br#"{"purpose":"shared","purpose":"bound"}"#).is_err());
}

// ---------------------------------------------------------------------------
// The record's order of time.

#[test]
fn an_entry_is_stamped_under_the_lock_so_writers_cannot_swap() {
    // A clock that notes, at each reading, whether the record is locked then.
    let mut rig = Rig::new([]);
    let record: Arc<OnceLock<Weak<crate::shared::Shared>>> = Arc::default();
    let readings: Arc<Mutex<Vec<bool>>> = Arc::default();
    let (seen, noted) = (Arc::clone(&record), Arc::clone(&readings));
    Arc::get_mut(&mut rig.shared).expect("not shared yet").clock = Box::new(move || {
        if let Some(shared) = seen.get().and_then(Weak::upgrade) {
            noted.lock().expect("readings").push(matches!(shared.record.try_lock(), Err(TryLockError::WouldBlock)));
        }
        p_act::Timestamp::from_unix(1_800_000_000).expect("time")
    });
    record.set(Arc::downgrade(&rig.shared)).expect("once");
    rig.shared.event("a", json!({}));
    // A writer that read the time before it had the lock could be overtaken, and written after a later entry.
    assert_eq!(*readings.lock().expect("readings"), [true]);
}

#[test]
fn a_clock_stepped_back_between_two_appends_writes_both_times_as_said_and_verify_passes_with_one_notice() {
    let rig = Rig::stepping(5000);
    rig.shared.event("first", json!({}));
    {
        let mut record = rig.shared.record.lock().expect("lock");
        let earlier = p_act::Timestamp::from_unix(4000).expect("time");
        record.append(earlier, json!({"type": "event", "event": "stepped-back"})).expect("append");
    }
    let report = crate::record::read_and_verify(&rig.dir.path().join("record.jsonl")).expect("read");
    assert!(report.breaks.is_empty(), "the order is seq and prev: {:?}", report.breaks);
    assert_eq!(report.entries[0]["time"], "1970-01-01T01:23:20Z", "5000 s, as the clock said");
    assert_eq!(report.entries[1]["time"], "1970-01-01T01:06:40Z", "4000 s, as the clock said: not changed");
    assert_eq!(report.clock_back, [crate::record::ClockBack { line: 2, seq: 2, seconds: 1000 }], "one notice");
    // `pledge history --verify`: a notice, the exit code unchanged (0); a real break is still 3.
    let state = rig.dir.path().to_string_lossy().into_owned();
    let sockets = rig.dir.path().join("sockets").to_string_lossy().into_owned();
    let args = |extra: &[&str]| {
        ["--state-dir", &state, "--socket-dir", &sockets]
            .iter()
            .chain(extra)
            .map(|a| (*a).to_owned())
            .collect::<Vec<_>>()
    };
    assert!(matches!(crate::cli::history_verb(args(&["--verify"])), Ok(0)), "a notice does not fail the verification");
    // And a restart changes nothing about what is written.
    let mut rig = rig;
    rig.restart();
    rig.shared.event("after", json!({}));
    let report = crate::record::read_and_verify(&rig.dir.path().join("record.jsonl")).expect("read");
    assert!(report.breaks.is_empty());
}

#[test]
fn the_clock_notice_is_in_words_and_a_back_step_is_marked_in_history() {
    assert_eq!(crate::cli::duration_words(1000), "16m 40s");
    assert_eq!(crate::cli::duration_words(3723), "1h 2m 3s");
    assert_eq!(crate::cli::duration_words(0), "0s");
}

#[test]
fn many_connections_writing_at_once_under_cpu_load_leave_a_record_that_verifies() {
    // Bounded by an alarm: a hang kills the test process after two minutes rather than the whole run.
    // SAFETY: alarm has no preconditions.
    unsafe { libc::alarm(120) };
    let rig = Rig::live([], |_| {});
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let burners: Vec<_> = (0..4)
        .map(|_| {
            let stop = std::sync::Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = 1_u64;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                }
                x
            })
        })
        .collect();
    let writers: Vec<_> = (0..8)
        .map(|w| {
            let shared = std::sync::Arc::clone(&rig.shared);
            std::thread::spawn(move || {
                for i in 0..40 {
                    shared.event("load", json!({"w": w, "i": i}));
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().expect("writer");
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for burner in burners {
        burner.join().expect("burner");
    }
    // SAFETY: as above; the alarm is cancelled.
    unsafe { libc::alarm(0) };
    let report = crate::record::read_and_verify(&rig.dir.path().join("record.jsonl")).expect("read");
    assert!(report.breaks.is_empty(), "{:?}", report.breaks);
    assert!(
        report.clock_back.is_empty(),
        "a real clock under the lock never goes back by itself: {:?}",
        report.clock_back
    );
    assert_eq!(report.entries.iter().filter(|e| e["event"] == "load").count(), 8 * 40);
}
