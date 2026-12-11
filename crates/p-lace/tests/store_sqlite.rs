//! The same suites as `store_mem.rs`, against SQLite: every test makes a new directory with its own database file
//! (mode 0600 in a 0700 directory) and removes it when the store is dropped. Then the tests of SQLite itself.

use std::os::unix::fs::PermissionsExt;

use p_lace::{Result, SqliteStore, Store, Tx};

mod guard;

/// A SQLite store in a directory of its own, removed with it.
struct TestStore {
    // Declared first: the connection is closed before the directory is removed.
    store: SqliteStore,
    _dir: tempfile::TempDir,
}

impl Store for TestStore {
    fn transaction<R>(&self, f: impl FnOnce(&mut dyn Tx) -> Result<R>) -> Result<R> {
        self.store.transaction(f)
    }
}

fn new_store() -> TestStore {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let store = SqliteStore::open(&dir.path().join("place.db")).unwrap();
    TestStore { store, _dir: dir }
}

mod core {
    include!("suites/core.rs");
}
mod import {
    include!("suites/import.rs");
}
mod host {
    include!("suites/host.rs");
}
mod tokens {
    include!("suites/tokens.rs");
}

// --- SQLite itself ---------------------------------------------------------------------------------------------

mod sqlite {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Barrier, Mutex, OnceLock, mpsc};
    use std::time::Duration;

    use crate::guard::HANG_GUARD;
    use jiff::Timestamp;
    use p_lace::model::{Actor, EventKind, Person, Reservation, Resource, ResourceDef, Surface, SyncState};
    use p_lace::{Code, Core, Policy, SqliteStore, Store};
    use rusqlite::Connection;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    fn t(offset: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + offset).unwrap()
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o7777
    }

    fn dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        d
    }

    fn policy() -> Policy {
        Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() }
    }

    fn def(id: &str, capacity: u32) -> ResourceDef {
        serde_json::from_value(json!({"id": id, "kind": "k", "reserve_groups": ["users"], "capacity": capacity}))
            .unwrap()
    }

    fn boss() -> Actor {
        Actor::new("boss", &["site-admins"], Surface::Cli)
    }

    fn user(l: &str) -> Actor {
        Actor::new(l, &["users"], Surface::Web)
    }

    /// A database with resource `ws01` of `capacity` and persons u0..u(people-1) seen.
    fn seeded(path: &Path, capacity: u32, people: usize) {
        let core = Core::new(SqliteStore::open(path).unwrap(), policy());
        core.create_resource(&boss(), def("ws01", capacity), t(0)).unwrap();
        for i in 0..people {
            core.see(&format!("u{i}"), "", "", &["users".to_owned()], Surface::Web, t(0)).unwrap();
        }
    }

    // -- the file and its directory --

    #[test]
    fn the_file_and_a_new_directory_get_their_modes_whatever_the_umask() {
        let base = dir();
        let sub = base.path().join("state");
        let path = sub.join("place.db");
        let store = SqliteStore::open(&path).unwrap();
        let core = Core::new(store, policy());
        core.create_resource(&boss(), def("ws01", 1), t(0)).unwrap();
        assert_eq!(mode(&sub), 0o700, "a directory made by the store");
        assert_eq!(mode(&path), 0o600);
        // write-ahead log and shared-memory files, while the database is open and has been written to
        for name in ["place.db-wal", "place.db-shm"] {
            let p = sub.join(name);
            if p.exists() {
                assert_eq!(mode(&p), 0o600, "{name}");
            }
        }
        drop(core);
        // only one level is made: a deeper missing path is an error, not a tree
        let deep = base.path().join("a").join("b").join("place.db");
        assert!(SqliteStore::open(&deep).is_err());
    }

    #[test]
    fn a_file_or_directory_that_others_can_reach_is_refused_naming_the_path() {
        let base = dir();
        let path = base.path().join("place.db");
        drop(SqliteStore::open(&path).unwrap());
        for m in [0o640, 0o604, 0o644, 0o660, 0o666, 0o700 | 0o001] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m)).unwrap();
            let e = SqliteStore::open(&path).unwrap_err().to_string();
            assert!(e.contains("place.db"), "{m:o}: {e}");
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(SqliteStore::open(&path).is_ok());
        for m in [0o770, 0o707, 0o777, 0o722] {
            std::fs::set_permissions(base.path(), std::fs::Permissions::from_mode(m)).unwrap();
            let e = SqliteStore::open(&path).unwrap_err().to_string();
            assert!(e.contains(&base.path().display().to_string()) && e.contains("writable"), "{m:o}: {e}");
        }
        std::fs::set_permissions(base.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        // a symbolic link in place of the directory, and a directory in place of the file
        let real = base.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = base.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(SqliteStore::open(&link.join("place.db")).is_err());
        let as_dir = base.path().join("isdir.db");
        std::fs::create_dir(&as_dir).unwrap();
        assert!(SqliteStore::open(&as_dir).is_err());
    }

    // -- persistence, migrations --

    #[test]
    fn what_was_written_is_there_after_the_store_is_closed_and_opened_again() {
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 2, 2);
        {
            let core = Core::new(SqliteStore::open(&path).unwrap(), policy());
            let r = core.reserve(&user("u0"), "ws01", "ünï \u{2014} 日本", Some(t(900)), t(1)).unwrap();
            core.share(&user("u0"), r.id, &["u1".into()], t(2)).unwrap();
            core.edit_note(&user("u1"), "ws01", "a note", t(3)).unwrap();
        }
        let core = Core::new(SqliteStore::open(&path).unwrap(), policy());
        let rs = core.reservations("ws01").unwrap();
        assert_eq!(rs.len(), 1);
        assert_eq!(
            (rs[0].purpose.as_str(), rs[0].shared_with.clone(), rs[0].until, rs[0].since),
            ("ünï \u{2014} 日本", vec!["u1".to_owned()], Some(t(900)), t(1))
        );
        assert_eq!(core.resource("ws01").unwrap().note, "a note");
        let kinds: Vec<_> = core.history("ws01").unwrap().iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            vec![EventKind::ResourceCreated, EventKind::Reserved, EventKind::Shared, EventKind::NoteEdited]
        );
        // the sequence goes on where it stopped
        core.release(&user("u0"), rs[0].id, t(4)).unwrap();
        assert_eq!(core.history("ws01").unwrap().last().unwrap().seq, 5);
    }

    #[test]
    fn every_field_survives_the_round_trip() {
        let base = dir();
        let store = SqliteStore::open(&base.path().join("place.db")).unwrap();
        let res: Resource = Resource {
            def: serde_json::from_value(json!({
                "id": "x1", "kind": "k", "name": "Ünï", "labels": {"room": "r1"},
                "attributes": {"n": 1.5, "deep": {"a": [1, "two", null, true]}},
                "links": [{"title": "t", "url": "https://x/{{ id }}"}],
                "status": {"query": "up", "facts": {"cpu": "q"}},
                "reserve_groups": ["a", "b"], "admin_groups": ["c"], "capacity": 7,
                "capabilities": {"notice": {"mode": "warn"}}
            }))
            .unwrap(),
            note: "n".into(),
            source: "provisioning".into(),
            retired: Some(t(5)),
        };
        let person = Person {
            login: "p".into(),
            name: "P".into(),
            mail: "p@x".into(),
            groups: vec!["g".into()],
            groups_at: Some(t(3)),
            last_seen: t(4),
        };
        let person2 = Person { groups_at: None, login: "q".into(), ..person.clone() };
        let rsv = Reservation {
            id: uuid::Uuid::from_u128(0x0123_4567_89ab_7def_8123_4567_89ab_cdef),
            resource: "x1".into(),
            holder: "p".into(),
            purpose: "purpose ✓".into(),
            since: t(1),
            until: None,
            shared_with: vec!["q".into()],
            logins: vec!["shared01".into()],
        };
        store
            .transaction(|tx| {
                tx.put_resource(res.clone())?;
                tx.put_person(person.clone())?;
                tx.put_person(person2.clone())?;
                tx.put_reservation(rsv.clone())
            })
            .unwrap();
        let got = store
            .transaction(|tx| {
                Ok((tx.resource("x1")?, tx.person("p")?, tx.person("q")?, tx.reservation(rsv.id)?, tx.resources()?))
            })
            .unwrap();
        assert_eq!(got.0, Some(res.clone()));
        assert_eq!((got.1, got.2), (Some(person), Some(person2)));
        assert_eq!(got.3, Some(rsv));
        assert_eq!(got.4, vec![res]);
        assert_eq!(store.transaction(|tx| tx.resource("nope")).unwrap(), None);
    }

    #[test]
    fn migrations_are_applied_once_and_a_foreign_or_newer_database_is_refused() {
        let base = dir();
        let path = base.path().join("place.db");
        drop(SqliteStore::open(&path).unwrap());
        let version = |p: &Path| -> i64 {
            Connection::open(p).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
        };
        assert_eq!(version(&path), 6);
        drop(SqliteStore::open(&path).unwrap());
        assert_eq!(version(&path), 6, "opening again changes nothing");
        // from a newer p-lace
        Connection::open(&path).unwrap().pragma_update(None, "user_version", 99).unwrap();
        let e = SqliteStore::open(&path).unwrap_err().to_string();
        assert!(e.contains("newer") && e.contains("place.db"), "{e}");
        // another application's database
        let other = base.path().join("other.db");
        {
            let c = Connection::open(&other).unwrap();
            c.execute_batch("CREATE TABLE t (x)").unwrap();
        }
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(SqliteStore::open(&other).unwrap_err().to_string().contains("not a p-lace database"));
        // a p-lace schema with someone else's application id
        let third = base.path().join("third.db");
        drop(SqliteStore::open(&third).unwrap());
        Connection::open(&third).unwrap().pragma_update(None, "application_id", 7).unwrap();
        assert!(SqliteStore::open(&third).unwrap_err().to_string().contains("not a p-lace database"));
    }

    #[test]
    fn a_migration_turns_waiting_rows_into_pending_rows() {
        let base = dir();
        let path = base.path().join("place.db");
        {
            let policy = Policy { adapters: ["dcv".to_owned()].into(), ..policy() };
            let core = Core::new(SqliteStore::open(&path).unwrap(), policy);
            core.see("u0", "", "", &["users".to_owned()], Surface::Web, t(0)).unwrap();
            for id in ["ws01", "ws02"] {
                let mut d = def(id, 1);
                d.capabilities = [("dcv".to_owned(), json!({})), ("notice".to_owned(), json!({}))].into();
                core.create_resource(&boss(), d, t(0)).unwrap();
                core.reserve(&user("u0"), id, "", None, t(1)).unwrap();
            }
        }
        // The register as the version before left it: an outbox, with two changes of ws01 waiting, the older one refused.
        let before = json!({"id": "r0", "holder": "anna", "holder_name": "", "holder_mail": "", "purpose": "",
                            "since": "2027-01-15T08:00:00Z", "until": null, "shared_with": [], "logins": []});
        {
            let raw = Connection::open(&path).unwrap();
            raw.execute_batch(
                "DROP TABLE sync;
                 CREATE TABLE outbox (
                     seq INTEGER PRIMARY KEY AUTOINCREMENT, adapter TEXT NOT NULL, resource TEXT NOT NULL,
                     event TEXT NOT NULL, payload TEXT NOT NULL, tries INTEGER NOT NULL, next_at INTEGER NOT NULL,
                     attention INTEGER NOT NULL, error TEXT NOT NULL, log TEXT NOT NULL
                 ) STRICT;
                 PRAGMA user_version = 4;",
            )
            .unwrap();
            let insert = "INSERT INTO outbox (adapter, resource, event, payload, tries, next_at, attention, error, log)
                          VALUES ('dcv', 'ws01', ?1, ?2, 1, 0, ?3, ?4, '')";
            let released = json!({"before": before, "after": null}).to_string();
            raw.execute(insert, rusqlite::params!["released", released, true, "refused: no"]).unwrap();
            let reserved = json!({"before": null, "after": before}).to_string();
            raw.execute(insert, rusqlite::params!["reserved", reserved, false, ""]).unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let rows = store.transaction(|tx| tx.sync_rows(None)).unwrap();
        let seen: Vec<(&str, &str, SyncState, Vec<&str>)> = rows
            .iter()
            .map(|r| {
                let applied = r.applied.iter().flatten().map(|a| a.holder.as_str()).collect();
                (r.resource.as_str(), r.adapter.as_str(), r.state, applied)
            })
            .collect();
        assert_eq!(
            seen,
            [("ws01", "dcv", SyncState::Pending, vec!["anna"]), ("ws02", "dcv", SyncState::InStep, vec!["u0"])]
        );
        assert_eq!((rows[0].tries, rows[0].error.as_str()), (0, "refused: no"));
        assert_ne!(rows[0].generation, rows[0].wanted);
    }

    #[test]
    fn a_migration_keeps_the_rows_of_the_version_that_did_not_gather() {
        let base = dir();
        let path = base.path().join("place.db");
        let before = {
            let policy = Policy { adapters: ["dcv".to_owned()].into(), ..policy() };
            let core = Core::new(SqliteStore::open(&path).unwrap(), policy);
            core.see("u0", "", "", &["users".to_owned()], Surface::Web, t(0)).unwrap();
            let mut d = def("ws01", 1);
            d.capabilities = [("dcv".to_owned(), json!({}))].into();
            core.create_resource(&boss(), d, t(0)).unwrap();
            core.reserve(&user("u0"), "ws01", "", None, t(1)).unwrap();
            let mut rows = core.store().transaction(|tx| tx.sync_rows(None)).unwrap();
            rows.iter_mut().for_each(|r| r.came.clear());
            rows
        };
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch("ALTER TABLE sync DROP COLUMN came; PRAGMA user_version = 5;").unwrap();
        drop(raw);
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.transaction(|tx| tx.sync_rows(None)).unwrap(), before);
    }

    // -- the rules SQLite itself keeps --

    #[test]
    fn events_are_append_only_even_for_someone_with_the_file() {
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 1, 1);
        let raw = Connection::open(&path).unwrap();
        let before: i64 = raw.query_row("SELECT count(*) FROM events", [], |r| r.get(0)).unwrap();
        assert!(before >= 1);
        for sql in ["UPDATE events SET by = 'mallory'", "DELETE FROM events", "DELETE FROM events WHERE seq = 1"] {
            let e = raw.execute(sql, []).unwrap_err().to_string();
            assert!(e.contains("append-only"), "{sql}: {e}");
        }
        let after: i64 = raw.query_row("SELECT count(*) FROM events", [], |r| r.get(0)).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn the_partial_unique_index_holds_without_the_checks_and_closed_rows_do_not_count() {
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 5, 2);
        let core = Core::new(SqliteStore::open(&path).unwrap(), policy());
        let r1 = core.reserve(&user("u0"), "ws01", "", None, t(1)).unwrap();
        let raw = Connection::open(&path).unwrap();
        raw.busy_timeout(HANG_GUARD).unwrap();
        raw.pragma_update(None, "foreign_keys", true).unwrap();
        let insert = "INSERT INTO reservations (id, resource, holder, purpose, since, shared_with, logins) VALUES (?1, 'ws01', ?2, '', 1, '[]', '[]')";
        let e = raw.execute(insert, rusqlite::params!["a-second-row", "u0"]).unwrap_err().to_string();
        assert!(e.contains("UNIQUE"), "{e}");
        // a reservation of a resource that does not exist is refused too
        let e = raw
            .execute("INSERT INTO reservations (id, resource, holder, purpose, since, shared_with, logins) VALUES ('x', 'nope', 'u1', '', 1, '[]', '[]')", [])
            .unwrap_err()
            .to_string();
        assert!(e.contains("FOREIGN KEY"), "{e}");
        // closed: the same person may hold a place again; the old row is kept
        core.release(&user("u0"), r1.id, t(2)).unwrap();
        core.reserve(&user("u0"), "ws01", "again", None, t(3)).unwrap();
        let (all, open): (i64, i64) = raw
            .query_row("SELECT count(*), count(*) FILTER (WHERE closed IS NULL) FROM reservations", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((all, open), (2, 1));
    }

    // -- two at once, against SQLite --

    /// `threads` threads, each with its **own connection** to `path`, released together, run `work(i, core)`.
    fn at_once<T: Send + 'static>(path: &Path, threads: usize, work: fn(usize, &Core<SqliteStore>) -> T) -> Vec<T> {
        let barrier = Arc::new(Barrier::new(threads));
        let handles: Vec<_> = (0..threads)
            .map(|i| {
                let (path, barrier): (PathBuf, _) = (path.to_owned(), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    // the hang guard: a loaded machine must not turn waiting into failing
                    let core = Core::new(SqliteStore::open_with(&path, HANG_GUARD).unwrap(), policy());
                    barrier.wait();
                    work(i, &core)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    }

    #[test]
    fn many_people_reserving_at_once_on_separate_connections_get_exactly_capacity() {
        for cap in [1_u32, 3] {
            let base = dir();
            let path = base.path().join("place.db");
            seeded(&path, cap, 16);
            let results = at_once(&path, 16, |i, core| core.reserve(&user(&format!("u{i}")), "ws01", "", None, t(1)));
            assert_eq!(results.iter().filter(|r| r.is_ok()).count(), cap as usize);
            let expect = if cap == 1 { Code::Held } else { Code::Full };
            for e in results.iter().filter_map(|r| r.as_ref().err()) {
                assert_eq!(e.code(), Some(expect), "{e}");
            }
            let core = Core::new(SqliteStore::open(&path).unwrap(), policy());
            assert_eq!(core.reservations("ws01").unwrap().len(), cap as usize);
            let reserved = core.history("ws01").unwrap().iter().filter(|e| e.kind == EventKind::Reserved).count();
            assert_eq!(reserved, cap as usize, "one event per reservation, none for the refused");
        }
    }

    #[test]
    fn one_person_pressing_reserve_at_once_on_separate_connections_gets_one() {
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 5, 1);
        let results = at_once(&path, 12, |_, core| core.reserve(&user("u0"), "ws01", "", None, t(1)));
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(results.iter().filter_map(|r| r.as_ref().err()).all(|e| e.code() == Some(Code::Held)));
    }

    #[test]
    fn a_reserve_racing_a_release_and_a_hand_over_never_breaks_the_rules() {
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 1, 6);
        let core = Core::new(SqliteStore::open(&path).unwrap(), policy());
        core.reserve(&user("u0"), "ws01", "", None, t(1)).unwrap();
        drop(core);
        // u0 releases while five others try to take the place, and u1..u5 are all in `users`
        let results = at_once(&path, 6, |i, core| {
            if i == 0 {
                let id = core.reservations("ws01").unwrap()[0].id;
                core.release(&user("u0"), id, t(2)).map(|_| ())
            } else {
                core.reserve(&user(&format!("u{i}")), "ws01", "", None, t(2)).map(|_| ())
            }
        });
        assert!(results[0].is_ok(), "the release always works");
        let core = Core::new(SqliteStore::open(&path).unwrap(), policy());
        let open = core.reservations("ws01").unwrap();
        assert!(open.len() <= 1, "capacity 1 is never exceeded: {open:?}");
        assert_eq!(results[1..].iter().filter(|r| r.is_ok()).count(), open.len());
    }

    // -- when the database is busy --

    #[test]
    fn a_locked_database_gives_busy_after_the_timeout_and_nothing_is_written() {
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 1, 2);
        let core = Core::new(SqliteStore::open_with(&path, Duration::from_millis(50)).unwrap(), policy());
        // another connection (another process would do the same) holds the write lock
        let mut holder = Connection::open(&path).unwrap();
        let lock = holder.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
        let e = core.reserve(&user("u0"), "ws01", "", None, t(1)).unwrap_err();
        assert!(matches!(e, p_lace::Error::Storage(ref m) if m.contains("busy")), "{e}");
        assert_eq!(e.code(), None, "a busy database is not a refusal");
        drop(lock); // rolls back
        // nothing was written, and it works as soon as the lock is gone
        let r = core.reserve(&user("u0"), "ws01", "", None, t(2)).unwrap();
        assert_eq!(core.reservations("ws01").unwrap(), vec![r]);
        let reserved = core.history("ws01").unwrap().iter().filter(|e| e.kind == EventKind::Reserved).count();
        assert_eq!(reserved, 1);
    }

    #[test]
    fn a_writer_waits_for_a_short_lock_instead_of_failing() {
        // The writer says through its busy handler that it found the lock held and waits; the handler lets it go on
        // once the holder has given the lock up.
        static WAITS: OnceLock<mpsc::SyncSender<()>> = OnceLock::new();
        static FREE: Mutex<Option<mpsc::Receiver<()>>> = Mutex::new(None);
        fn busy(_asked: i32) -> bool {
            let freed = FREE.lock().unwrap().take();
            if let Some(freed) = freed {
                WAITS.get().unwrap().send(()).unwrap();
                freed.recv_timeout(HANG_GUARD).expect("the holder gives the lock up");
            }
            true
        }
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 1, 1);
        let store = SqliteStore::open(&path).unwrap();
        store.on_busy(busy).unwrap();
        let core = Core::new(store, policy());
        let (waits, waited) = mpsc::sync_channel(1);
        let (free, freed) = mpsc::sync_channel(1);
        WAITS.set(waits).unwrap();
        *FREE.lock().unwrap() = Some(freed);
        let mut holder = Connection::open(&path).unwrap();
        let lock = holder.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
        let waiter = std::thread::scope(|s| {
            let writer = s.spawn(|| core.reserve(&user("u0"), "ws01", "", None, t(1)));
            waited.recv_timeout(HANG_GUARD).expect("the writer finds the lock held and waits");
            drop(lock);
            free.send(()).unwrap();
            writer.join().unwrap()
        });
        assert!(waiter.is_ok(), "{waiter:?}");
    }

    // -- bad data and bad values --

    #[test]
    fn a_time_the_database_cannot_hold_is_an_error_not_a_panic() {
        let base = dir();
        let store = SqliteStore::open(&base.path().join("place.db")).unwrap();
        store
            .transaction(|tx| {
                tx.put_resource(Resource { def: def("a", 1), note: String::new(), source: "ui".into(), retired: None })
            })
            .unwrap();
        let far = Timestamp::from_second(32_000_000_000).unwrap(); // the year 3000
        let e = store
            .transaction(|tx| {
                tx.put_person(Person {
                    login: "p".into(),
                    name: String::new(),
                    mail: String::new(),
                    groups: vec![],
                    groups_at: None,
                    last_seen: far,
                })
            })
            .unwrap_err();
        assert!(matches!(e, p_lace::Error::Storage(_)), "{e}");
        assert_eq!(store.transaction(|tx| tx.person("p")).unwrap(), None);
    }

    #[test]
    fn a_damaged_row_is_an_error_naming_no_value() {
        let base = dir();
        let path = base.path().join("place.db");
        seeded(&path, 1, 1);
        let core = Core::new(SqliteStore::open(&path).unwrap(), policy());
        let r = core.reserve(&user("u0"), "ws01", "", None, t(1)).unwrap();
        let raw = Connection::open(&path).unwrap();
        raw.execute("UPDATE reservations SET shared_with = 'SECRET not json'", []).unwrap();
        let e = core.reservations("ws01").unwrap_err().to_string();
        assert!(e.starts_with("storage") && !e.contains("SECRET"), "{e}");
        raw.execute("UPDATE reservations SET shared_with = '[]', id = 'SECRET-not-a-uuid'", []).unwrap();
        let e = core.reservations("ws01").unwrap_err().to_string();
        assert!(!e.contains("SECRET"), "{e}");
        raw.execute("UPDATE reservations SET id = ?1", [r.id.to_string()]).unwrap();
        assert_eq!(core.reservations("ws01").unwrap().len(), 1);
        // a definition with a repeated key is refused when read (p_ermit::json), not read as the last one
        raw.execute(r#"UPDATE resources SET def = '{"id":"ws01","id":"other","kind":"k"}'"#, []).unwrap();
        assert!(core.resource("ws01").is_err());
        raw.execute("UPDATE resources SET def = '{\"id\":\"ws01\",\"kind\":\"k\",\"surprise\":1}'", []).unwrap();
        assert!(core.resource("ws01").is_err(), "an unknown member is not ignored");
    }
}
