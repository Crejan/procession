//! The command line: every command against a real SQLite database in a new directory, as different people, with a
//! fixed clock; time parsing; exit codes; JSON; escaping; and the real binary.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use jiff::Timestamp;
use jiff::tz::{self, TimeZone};
use p_lace::cli::{Env, Outcome, parse_for, parse_until, run};
use p_lace::model::{Actor, Surface};
use serde_json::{Value, json};

const NOW: i64 = 1_800_000_000; // 2027-01-15T08:00:00Z

fn at(offset: i64) -> Timestamp {
    Timestamp::from_second(NOW + offset).unwrap()
}

struct World {
    dir: tempfile::TempDir,
    now: Timestamp,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let cfg = dir.path().join("p-lace.toml");
        std::fs::write(&cfg, "[server]\nadmin_groups = [\"site-admins\"]\n").unwrap();
        std::fs::set_permissions(&cfg, std::fs::Permissions::from_mode(0o644)).unwrap();
        World { dir, now: at(0) }
    }

    fn db(&self) -> PathBuf {
        self.dir.path().join("state").join("place.db")
    }

    fn run_with(&self, actor: Option<Actor>, extra: &[&str], args: &[&str]) -> Outcome {
        let cfg = self.dir.path().join("p-lace.toml");
        let mut all = vec![
            "place".to_owned(),
            "--config".into(),
            cfg.display().to_string(),
            "--direct".into(),
            "--database".into(),
            self.db().display().to_string(),
        ];
        all.extend(extra.iter().map(|s| (*s).to_owned()));
        all.extend(args.iter().map(|s| (*s).to_owned()));
        run(all, &Env { now: self.now, tz: TimeZone::UTC, actor, ..Env::process() })
    }

    fn as_(&self, login: &str, groups: &[&str], args: &[&str]) -> Outcome {
        self.run_with(Some(Actor::new(login, groups, Surface::Cli)), &[], args)
    }

    fn json(&self, login: &str, groups: &[&str], args: &[&str]) -> Value {
        let out = self.run_with(Some(Actor::new(login, groups, Surface::Cli)), &["--format", "json"], args);
        serde_json::from_str(&out.stdout).unwrap_or_else(|e| panic!("{e}: {out:?}"))
    }

    fn boss(&self, args: &[&str]) -> Outcome {
        self.as_("boss", &["site-admins"], args)
    }

    /// A world with `ws01` (capacity `cap`) and alice, bob, carol, dave seen (they ran `me`).
    fn with_ws01(cap: &str) -> World {
        let w = World::new();
        let out = w.boss(&[
            "resource",
            "add",
            "ws01",
            "--kind",
            "workstation",
            "--name",
            "Workstation 01",
            "--label",
            "room=r101",
            "--reserve-group",
            "users",
            "--capacity",
            cap,
        ]);
        assert_eq!(out.code, 0, "{out:?}");
        for (l, g) in [("alice", "users"), ("bob", "users"), ("carol", "users"), ("dave", "other")] {
            assert_eq!(w.as_(l, &[g], &["me"]).code, 0);
        }
        w
    }
}

fn ok(o: &Outcome) -> &str {
    assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{o:?}");
    &o.stdout
}

fn refused(o: &Outcome, code: &str) {
    assert_eq!(o.code, 1, "{o:?}");
    assert!(o.stderr.starts_with(&format!("place: {code}:")), "{o:?}");
    assert_eq!(o.stdout, "");
}

// --- the flow --------------------------------------------------------------------------------------------------

#[test]
fn reserve_who_list_show_release() {
    let w = World::with_ws01("1");
    let out = w.as_("alice", &["users"], &["reserve", "ws01", "--purpose", "latency tests", "--for", "3h"]);
    assert_eq!(
        ok(&out),
        format!("alice holds ws01: alice (alice) since {}, until {}: latency tests\n", at(0), at(3 * 3600))
    );
    let who = w.as_("bob", &["users"], &["who", "ws01"]);
    assert_eq!(ok(&who), format!("reserved by alice (alice) since {}, until {}: latency tests\n", at(0), at(3 * 3600)));
    let list = w.as_("bob", &["users"], &["list"]);
    let text = ok(&list);
    assert!(text.starts_with("ID    KIND         STATE  HELD BY\n"), "{text}");
    assert!(text.contains("ws01  workstation  held   alice (alice) since "), "{text}");
    let mine = w.as_("alice", &["users"], &["list", "--mine"]);
    assert!(ok(&mine).contains("held (yours)"));
    assert_eq!(ok(&w.as_("bob", &["users"], &["list", "--mine"])), "");
    assert_eq!(ok(&w.as_("bob", &["users"], &["list", "--free"])), "");
    assert!(ok(&w.as_("bob", &["users"], &["list", "--held"])).contains("ws01"));
    let show = w.as_("bob", &["users"], &["show", "ws01"]);
    let s = ok(&show);
    for want in [
        "id              ws01",
        "name            Workstation 01",
        "kind            workstation",
        "state           held",
        "labels          room=r101",
        "reserve groups  users",
        "held            reserved by alice",
        "history",
        "reserved by alice",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    let rel = w.as_("alice", &["users"], &["release", "ws01"]);
    assert_eq!(ok(&rel), "released ws01 (holder)\n");
    assert_eq!(ok(&w.as_("bob", &["users"], &["who", "ws01"])), "free\n");
    assert!(ok(&w.as_("bob", &["users"], &["list", "--free"])).contains("free"));
}

#[test]
fn refusals_have_exit_code_1_and_the_closed_code() {
    let w = World::with_ws01("1");
    ok(&w.as_("alice", &["users"], &["reserve", "ws01"]));
    refused(&w.as_("bob", &["users"], &["reserve", "ws01"]), "held");
    refused(&w.as_("alice", &["users"], &["reserve", "ws01"]), "held");
    refused(&w.as_("dave", &["other"], &["reserve", "ws01"]), "not-allowed");
    refused(&w.as_("bob", &["users"], &["reserve", "nope"]), "unknown-resource");
    refused(&w.as_("bob", &["users"], &["release", "ws01"]), "unknown-reservation");
    refused(&w.as_("bob", &["users"], &["release", "ws01", "--holder", "alice"]), "not-allowed");
    refused(&w.as_("alice", &["users"], &["share", "ws01", "stranger"]), "unknown-person");
}

#[test]
fn an_until_in_the_past_or_too_far_is_invalid() {
    let w = World::with_ws01("2");
    refused(&w.as_("alice", &["users"], &["reserve", "ws01", "--until", "2020-01-01T00:00:00Z"]), "invalid");
    refused(&w.as_("alice", &["users"], &["reserve", "ws01", "--for", "91d"]), "invalid");
    ok(&w.as_("alice", &["users"], &["reserve", "ws01", "--for", "90d"]));
}

#[test]
fn extend_share_unshare_hand_over_and_the_administrators_way() {
    let w = World::with_ws01("1");
    ok(&w.as_("alice", &["users"], &["reserve", "ws01", "--for", "1h"]));
    assert!(
        ok(&w.as_("alice", &["users"], &["extend", "ws01", "--for", "5h"]))
            .contains(&format!("until {}", at(5 * 3600)))
    );
    assert!(ok(&w.as_("alice", &["users"], &["extend", "ws01", "--open-ended"])).contains("open-ended"));
    let shared = w.as_("alice", &["users"], &["share", "ws01", "bob", "carol"]);
    assert!(ok(&shared).contains("[shared with bob, carol]"), "{shared:?}");
    assert!(ok(&w.as_("alice", &["users"], &["unshare", "ws01", "carol"])).contains("[shared with bob]"));
    // someone else's: refused for a person, done for an administrator
    refused(&w.as_("bob", &["users"], &["extend", "ws01", "--for", "1h", "--holder", "alice"]), "not-allowed");
    assert!(
        ok(&w.boss(&["extend", "ws01", "--for", "2h", "--holder", "alice"]))
            .contains(&format!("until {}", at(2 * 3600)))
    );
    let handed = w.as_("alice", &["users"], &["hand-over", "ws01", "carol"]);
    assert!(ok(&handed).starts_with("carol holds ws01"), "{handed:?}");
    refused(&w.as_("alice", &["users"], &["release", "ws01"]), "unknown-reservation");
    assert_eq!(ok(&w.boss(&["release", "ws01", "--holder", "carol"])), "released ws01 (admin)\n");
    let adopted = w.boss(&["adopt", "ws01", "seatuser", "--purpose", "found on the host"]);
    assert!(ok(&adopted).starts_with("seatuser holds ws01"), "{adopted:?}");
    refused(&w.as_("alice", &["users"], &["adopt", "ws01", "alice"]), "not-allowed");
    let evs = w.as_("bob", &["users"], &["show", "ws01", "--history", "50"]);
    assert!(ok(&evs).contains("released by boss cli admin"), "{evs:?}");
    assert!(ok(&evs).contains("handed-over by alice"));
}

#[test]
fn a_login_that_does_not_fit_named_on_the_command_line_is_invalid() {
    let w = World::with_ws01("1");
    ok(&w.as_("alice", &["users"], &["reserve", "ws01"]));
    for bad in ["x;reboot", "$(id)", "-x", "a b", "j\u{f6}rg", "", ".", "..", "Alice", "a@b", "a.b", "1a"] {
        for args in [["share", "ws01", "--", bad], ["unshare", "ws01", "--", bad], ["hand-over", "ws01", "--", bad]] {
            refused(&w.as_("alice", &["users"], &args), "invalid");
        }
        refused(&w.boss(&["adopt", "ws01", "--", bad]), "invalid");
        refused(&w.boss(&["release", "ws01", &format!("--holder={bad}")]), "invalid");
    }
}

#[test]
fn the_note() {
    let w = World::with_ws01("1");
    assert_eq!(ok(&w.as_("alice", &["users"], &["note", "ws01", "new driver"])), "note changed\n");
    assert!(ok(&w.as_("bob", &["users"], &["show", "ws01"])).contains("note            new driver"));
    refused(&w.as_("dave", &["other"], &["note", "ws01", "x"]), "not-allowed");
    refused(&w.as_("alice", &["users"], &["note", "ws01", &"x".repeat(201)]), "invalid");
}

#[test]
fn busy_has_the_exit_codes() {
    let w = World::with_ws01("1");
    let b = w.as_("bob", &["users"], &["busy", "ws01"]);
    assert_eq!((b.code, b.stdout.as_str(), b.stderr.as_str()), (0, "", ""));
    ok(&w.as_("alice", &["users"], &["reserve", "ws01", "--purpose", "work"]));
    let b = w.as_("bob", &["users"], &["busy", "ws01"]);
    assert_eq!((b.code, b.stderr.as_str()), (3, ""));
    assert!(b.stdout.starts_with("reserved by alice (alice) since ") && b.stdout.ends_with(": work\n"), "{b:?}");
    // several, by label: the highest code; held ones are named
    ok(&w.boss(&["resource", "add", "ws02", "--kind", "workstation", "--label", "room=r101"]));
    ok(&w.boss(&["resource", "add", "ws03", "--kind", "workstation", "--label", "room=r202"]));
    let b = w.as_("bob", &["users"], &["busy", "--label", "room=r101"]);
    assert_eq!(b.code, 3);
    assert!(b.stdout.starts_with("ws01: reserved by alice") && !b.stdout.contains("ws02"), "{b:?}");
    let b = w.as_("bob", &["users"], &["busy", "ws02", "ws03"]);
    assert_eq!((b.code, b.stdout.as_str()), (0, ""));
    refused(&w.as_("bob", &["users"], &["busy", "nope"]), "unknown-resource");
    refused(&w.as_("bob", &["users"], &["busy"]), "invalid");
}

#[test]
fn import_with_check_and_resources_of_the_ui() {
    let w = World::new();
    let file = w.dir.path().join("import.json");
    std::fs::write(
        &file,
        json!({"schema_version": 1, "source": "provisioning", "resources": [
            {"id": "a", "kind": "k", "links": [{"title": "bad", "url": "ftp://x"}]}, {"id": "b", "kind": "k"}
        ]})
        .to_string(),
    )
    .unwrap();
    let f = file.display().to_string();
    let checked = w.boss(&["import", &f, "--check"]);
    let text = ok(&checked);
    assert!(
        text.starts_with("check only, nothing was applied\ncreated: a, b\n")
            && text.contains("dropped link: a bad:")
            && text.ends_with("unchanged: 0\n"),
        "{text}"
    );
    assert_eq!(ok(&w.boss(&["list"])), "", "nothing was applied");
    assert!(ok(&w.boss(&["import", &f])).starts_with("created: a, b\n"));
    assert_eq!(ok(&w.boss(&["list"])).lines().count(), 3);
    // another import that leaves b out retires it; list hides it unless asked
    std::fs::write(
        &file,
        json!({"schema_version": 1, "source": "provisioning", "resources": [{"id": "a", "kind": "k"}]}).to_string(),
    )
    .unwrap();
    assert!(ok(&w.boss(&["import", &f])).contains("retired: b"));
    assert_eq!(ok(&w.boss(&["list"])).lines().count(), 2);
    assert!(ok(&w.boss(&["list", "--retired"])).contains("retired"));
    refused(&w.as_("alice", &["users"], &["import", &f]), "not-allowed");
    // usage-level problems of the file are refusals of the file, exit 1 with the reason
    std::fs::write(&file, "not json").unwrap();
    let bad = w.boss(&["import", &f]);
    assert_eq!(bad.code, 2, "{bad:?}");
    // resources of the ui
    ok(&w.boss(&[
        "resource",
        "add",
        "drill1",
        "--kind",
        "tool",
        "--reserve-group",
        "workshop",
        "--capability",
        "notice={\"mode\":\"warn\"}",
    ]));
    refused(&w.boss(&["resource", "add", "drill1", "--kind", "tool"]), "invalid");
    refused(&w.as_("alice", &["users"], &["resource", "add", "x", "--kind", "k"]), "not-allowed");
    refused(&w.boss(&["resource", "edit", "a", "--name", "A"]), "not-allowed"); // imported
    let edited = w.boss(&[
        "resource",
        "edit",
        "drill1",
        "--name",
        "Drill",
        "--label",
        "room=w1",
        "--capacity",
        "2",
        "--remove-capability",
        "notice",
    ]);
    let s = ok(&edited);
    assert!(
        s.contains("name            Drill")
            && s.contains("capacity        2")
            && s.contains("room=w1")
            && !s.contains("capabilities"),
        "{s}"
    );
    assert!(ok(&w.boss(&["resource", "retire", "drill1"])).contains("retired"));
    refused(&w.boss(&["reserve", "drill1"]), "retired");
    assert!(ok(&w.boss(&["resource", "retire", "drill1", "--undo"])).contains("state           free"));
    // a definition from a file
    let def = w.dir.path().join("def.json");
    std::fs::write(&def, json!({"id": "inst1", "kind": "instrument", "reserve_groups": ["lab"]}).to_string()).unwrap();
    ok(&w.boss(&["resource", "add", "inst1", "--json", &def.display().to_string()]));
    assert_eq!(w.boss(&["resource", "add", "other", "--json", &def.display().to_string()]).code, 2, "id mismatch");
    std::fs::write(&def, r#"{"id":"inst2","id":"x","kind":"k"}"#).unwrap();
    assert_eq!(w.boss(&["resource", "add", "inst2", "--json", &def.display().to_string()]).code, 2, "repeated key");
}

#[test]
fn me() {
    let w = World::new();
    assert_eq!(ok(&w.as_("alice", &["users", "b"], &["me"])), "alice (groups: users, b)\n");
    assert_eq!(ok(&w.boss(&["me"])), "boss (groups: site-admins), administrator\n");
}

// --- JSON --------------------------------------------------------------------------------------------------------

#[test]
fn json_has_schema_version_and_one_type_per_answer() {
    let w = World::with_ws01("1");
    let r = w.json("alice", &["users"], &["reserve", "ws01", "--purpose", "p", "--until", "2027-01-15T12:00:00Z"]);
    assert_eq!((r["schema_version"].clone(), r["type"].clone()), (json!(1), json!("reservation")));
    assert_eq!(
        (
            r["resource"].clone(),
            r["holder"].clone(),
            r["purpose"].clone(),
            r["until"].clone(),
            r["shared_with"].clone()
        ),
        (json!("ws01"), json!("alice"), json!("p"), json!("2027-01-15T12:00:00Z"), json!([]))
    );
    assert_eq!(r["id"].as_str().unwrap().len(), 36);
    let l = w.json("bob", &["users"], &["list"]);
    assert_eq!((l["type"].clone(), l["schema_version"].clone()), (json!("resources"), json!(1)));
    let ws = &l["resources"][0];
    assert_eq!(
        (ws["id"].clone(), ws["state"].clone(), ws["mine"].clone(), ws["capacity"].clone()),
        (json!("ws01"), json!("held"), json!(false), json!(1))
    );
    assert_eq!(ws["reservations"][0]["holder_name"], json!("alice"));
    let s = w.json("bob", &["users"], &["show", "ws01"]);
    assert_eq!(s["type"], json!("show"));
    assert_eq!(s["history"].as_array().unwrap().last().unwrap()["kind"], json!("reserved"));
    let who = w.json("bob", &["users"], &["who", "ws01"]);
    assert_eq!((who["type"].clone(), who["holders"].as_array().unwrap().len()), (json!("who"), 1));
    let busy = w.run_with(Some(Actor::new("bob", &["users"], Surface::Cli)), &["--format", "json"], &["busy", "ws01"]);
    assert_eq!(busy.code, 3);
    let b: Value = serde_json::from_str(&busy.stdout).unwrap();
    assert_eq!(
        (b["type"].clone(), b["code"].clone(), b["resources"][0]["held"].clone()),
        (json!("busy"), json!(3), json!(true))
    );
    let rel = w.json("alice", &["users"], &["release", "ws01"]);
    assert_eq!((rel["type"].clone(), rel["reason"].clone()), (json!("released"), json!("holder")));
    let me = w.json("boss", &["site-admins"], &["me"]);
    assert_eq!((me["type"].clone(), me["admin"].clone()), (json!("me"), json!(true)));
}

#[test]
fn a_json_error_is_a_record_on_standard_output() {
    let w = World::with_ws01("1");
    let out =
        w.run_with(Some(Actor::new("dave", &["other"], Surface::Cli)), &["--format", "json"], &["reserve", "ws01"]);
    assert_eq!((out.code, out.stderr.as_str()), (1, ""));
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        (v["schema_version"].clone(), v["type"].clone(), v["error"]["code"].clone()),
        (json!(1), json!("error"), json!("not-allowed"))
    );
    assert!(v["error"]["message"].as_str().unwrap().contains("group"));
}

// --- usage -------------------------------------------------------------------------------------------------------

#[test]
fn usage_errors_exit_2_and_help_exits_0() {
    let w = World::with_ws01("1");
    for args in [
        vec!["nonsense"],
        vec!["reserve"],
        vec!["reserve", "ws01", "--until", "18:00", "--for", "3h"],
        vec!["reserve", "ws01", "--until", "tomorrow"],
        vec!["reserve", "ws01", "--for", "3 hours"],
        vec!["reserve", "ws01", "--until", "3h"],
        vec!["extend", "ws01"],
        vec!["extend", "ws01", "--open-ended", "--for", "1h"],
        vec!["share", "ws01"],
        vec!["list", "--free", "--mine"],
        vec!["list", "--label", "novalue"],
        vec!["resource", "add", "x"],
        vec!["resource", "add", "x", "--kind", "k", "--capability", "notice=notjson"],
        vec!["resource", "add", "x", "--kind", "k", "--capability", "notice=[1]"],
        vec!["--format", "yaml", "list"],
    ] {
        let o = w.as_("alice", &["users"], &args);
        assert_eq!((o.code, o.stdout.as_str()), (2, ""), "{args:?}: {o:?}");
        assert!(!o.stderr.is_empty());
    }
    for args in [vec!["--help"], vec!["reserve", "--help"], vec!["--version"]] {
        let o = w.as_("alice", &["users"], &args);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{args:?}");
        assert!(!o.stdout.is_empty());
    }
    assert!(w.as_("alice", &["users"], &["--help"]).stdout.contains("hand-over"));
}

#[test]
fn a_time_that_is_not_one_is_not_echoed() {
    let w = World::with_ws01("1");
    let o = w.as_("alice", &["users"], &["reserve", "ws01", "--until", "SECRET-VALUE"]);
    assert_eq!(o.code, 2);
    assert!(!o.stderr.contains("SECRET"), "{o:?}");
}

// --- times -------------------------------------------------------------------------------------------------------

#[test]
fn times_and_durations() {
    let now = at(0); // 2027-01-15T08:00:00Z
    let utc = TimeZone::UTC;
    let plus2 = TimeZone::fixed(tz::offset(2));
    let ts = |s: &str| s.parse::<Timestamp>().unwrap();
    assert_eq!(parse_until("18:00", now, &utc), Ok(ts("2027-01-15T18:00:00Z")));
    assert_eq!(parse_until("7:30", now, &utc), Ok(ts("2027-01-16T07:30:00Z")), "already past today: tomorrow");
    assert_eq!(parse_until("08:00", now, &utc), Ok(ts("2027-01-16T08:00:00Z")), "now is past");
    assert_eq!(parse_until("18:00", now, &plus2), Ok(ts("2027-01-15T16:00:00Z")), "in the given zone");
    assert_eq!(parse_until("2027-01-20T09:00", now, &plus2), Ok(ts("2027-01-20T07:00:00Z")));
    assert_eq!(parse_until("2027-01-20T09:00:30", now, &utc), Ok(ts("2027-01-20T09:00:30Z")));
    assert_eq!(parse_until("2027-01-20T09:00:00Z", now, &plus2), Ok(ts("2027-01-20T09:00:00Z")));
    assert_eq!(parse_until("2027-01-20T09:00:00+05:00", now, &utc), Ok(ts("2027-01-20T04:00:00Z")));
    for bad in ["", "25:00", "18:60", "18:", ":30", "18:00:00", "3h", "tomorrow", "2027-13-01T00:00", "18.00", "SECRET"]
    {
        let e = parse_until(bad, now, &utc).unwrap_err();
        assert!(e.starts_with("not a time") && !e.contains("SECRET"), "{bad}: {e}");
    }
    assert_eq!(parse_for("90m", now), Ok(at(5400)));
    assert_eq!(parse_for("3h", now), Ok(at(3 * 3600)));
    assert_eq!(parse_for("2d", now), Ok(at(2 * 86400)));
    assert_eq!(parse_for("30s", now), Ok(at(30)));
    for bad in ["", "0h", "3", "h", "1.5h", "3 h", "-3h", "3w", "18:00"] {
        assert!(parse_for(bad, now).unwrap_err().starts_with("not a duration"), "{bad}");
    }
}

// --- text from outside --------------------------------------------------------------------------------------------

#[test]
fn nothing_raw_from_the_database_reaches_the_terminal() {
    let w = World::with_ws01("1");
    ok(&w.as_("alice", &["users"], &["reserve", "ws01", "--purpose", "fine"]));
    ok(&w.as_("alice", &["users"], &["note", "ws01", "fine"]));
    // text another writer put into the file, which validation would have refused at the door
    let raw = rusqlite::Connection::open(w.db()).unwrap();
    raw.execute("UPDATE reservations SET purpose = 'run\u{85}ning \u{202e}now\u{7}'", []).unwrap();
    raw.execute("UPDATE persons SET name = 'Al\u{202e}ice\u{1b}[31m' WHERE login = 'alice'", []).unwrap();
    raw.execute("UPDATE resources SET note = 'no\u{85}te'", []).unwrap();
    raw.execute("UPDATE events SET detail = 'de\u{202e}tail' WHERE kind = 'Reserved'", []).ok(); // append-only: refused, fine
    for args in [vec!["list"], vec!["show", "ws01"], vec!["who", "ws01"], vec!["busy", "ws01"]] {
        let o = w.as_("bob", &["users"], &args);
        for c in o.stdout.chars() {
            assert!(c == '\n' || (!c.is_control() && !p_ermit::text::is_bidi_mark(c)), "{args:?}: {:?}", o.stdout);
        }
        assert!(
            o.stdout.contains("\\u{85}") || args[0] == "list" || args[0] == "busy" || o.stdout.contains("\\u{202e}"),
            "{args:?}: {:?}",
            o.stdout
        );
    }
}

// --- the database and the settings -------------------------------------------------------------------------------

#[test]
fn a_database_or_settings_file_that_is_not_acceptable_exits_1_naming_the_file() {
    let w = World::with_ws01("1");
    std::fs::set_permissions(w.db(), std::fs::Permissions::from_mode(0o644)).unwrap();
    let o = w.as_("alice", &["users"], &["list"]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("place.db") && o.stdout.is_empty(), "{o:?}");
    std::fs::set_permissions(w.db(), std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(w.as_("alice", &["users"], &["list"]).code, 0);
    std::fs::set_permissions(w.dir.path().join("p-lace.toml"), std::fs::Permissions::from_mode(0o666)).unwrap();
    let o = w.as_("alice", &["users"], &["list"]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("p-lace.toml"), "{o:?}");
}

#[test]
fn a_reservation_that_ended_is_gone_for_the_next_command() {
    let mut w = World::with_ws01("1");
    ok(&w.as_("alice", &["users"], &["reserve", "ws01", "--for", "1h"]));
    w.now = at(3600);
    assert_eq!(ok(&w.as_("bob", &["users"], &["who", "ws01"])), "free\n");
    ok(&w.as_("bob", &["users"], &["reserve", "ws01"]));
    let hist = w.as_("bob", &["users"], &["show", "ws01", "--history", "20"]);
    assert!(ok(&hist).contains("released by server server ended"), "{hist:?}");
}

// --- the real binary ---------------------------------------------------------------------------------------------

#[test]
fn the_binary_as_the_running_account() {
    let uid = p_ermit::peer::own_uid();
    let (Some(login), gid) = (p_ermit::peer::account_of(uid), p_ermit::peer::own_gid()) else {
        eprintln!("SKIPPED: this uid has no account");
        assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none());
        return;
    };
    let Ok(groups) = p_ermit::peer::account_groups(&login, gid) else {
        eprintln!("SKIPPED: the groups of this account cannot be read");
        assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none());
        return;
    };
    let Some(group) = groups.iter().find(|g| !g.contains(char::is_whitespace)).cloned() else {
        eprintln!("SKIPPED: the account has no group with a usable name");
        assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none());
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let cfg = dir.path().join("p-lace.toml");
    std::fs::write(&cfg, format!("[server]\nadmin_groups = [\"{group}\"]\n")).unwrap();
    std::fs::set_permissions(&cfg, std::fs::Permissions::from_mode(0o644)).unwrap();
    let db = dir.path().join("place.db");
    let place = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_place"))
            .args(["--config", &cfg.display().to_string(), "--direct", "--database", &db.display().to_string()])
            .args(args)
            .output()
            .unwrap()
    };
    let code = |o: &std::process::Output| o.status.code().unwrap();
    let me = place(&["--format", "json", "me"]);
    assert_eq!(code(&me), 0, "{}", String::from_utf8_lossy(&me.stderr));
    let v: Value = serde_json::from_slice(&me.stdout).unwrap();
    assert_eq!((v["login"].clone(), v["admin"].clone()), (json!(login), json!(true)));
    let add = place(&["resource", "add", "bin1", "--kind", "tool", "--reserve-group", &group]);
    assert_eq!(code(&add), 0, "{}", String::from_utf8_lossy(&add.stderr));
    assert_eq!(code(&place(&["reserve", "bin1", "--purpose", "binary", "--for", "1h"])), 0);
    let busy = place(&["busy", "bin1"]);
    assert_eq!(code(&busy), 3);
    assert!(String::from_utf8_lossy(&busy.stdout).contains(&format!("({login})")));
    let again = place(&["reserve", "bin1"]);
    assert_eq!(code(&again), 1);
    assert!(String::from_utf8_lossy(&again.stderr).starts_with("place: held:"));
    assert_eq!(code(&place(&["release", "bin1"])), 0);
    assert_eq!(code(&place(&["busy", "bin1"])), 0);
    let usage = place(&["reserve"]);
    assert_eq!(code(&usage), 2);
    assert!(usage.stdout.is_empty());
    let help = place(&["--help"]);
    assert_eq!(code(&help), 0);
    assert!(String::from_utf8_lossy(&help.stdout).contains("Resources and who holds them"));
    // a mode of 0700 for the directory the binary made is not its business: the file it made is 0600
    assert_eq!(std::fs::metadata(&db).unwrap().permissions().mode() & 0o7777, 0o600);
}
