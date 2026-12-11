//! The register in SQLite (SPEC 12): the second implementation of [`Tx`], under the same rules as [`crate::MemStore`].
//!
//! - **One transaction per operation**, `BEGIN IMMEDIATE`: the write lock is taken first, so the check and the write of
//!   two callers (threads on one connection, other connections, other processes) never interleave; the second waits up
//!   to the busy timeout and then gets `Error::Storage("the database is busy")` with nothing written.
//! - A **partial unique index** on (`resource`, `holder`) for open reservations is the second line behind the checks;
//!   its violation is the refusal `held`.
//! - **Events are append-only**: triggers refuse `UPDATE` and `DELETE`.
//! - Migrations are written by hand, applied in order inside one transaction, and recorded in `PRAGMA user_version`;
//!   a database from a newer version is refused.
//! - **The file** is created with mode 0600 and must be a regular file owned by the running user with no group or other
//!   permission bit; **its directory** is created with mode 0700 and must be a real directory owned by the running user
//!   (or root) that group and others cannot write to. WAL mode makes SQLite write `-wal` and `-shm` beside it with the
//!   mode of the database file. Only the server's own account (and root) can read the register.
//! - Stored text is the text that passed `validate` when it was written; it is **not** validated again on reading (the
//!   file is the server's own, 0600). The resource definition is read back through `p_ermit::json`, so a repeated key
//!   in that column is refused.

use std::fs::{DirBuilder, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use jiff::Timestamp;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::error::{Code, Error, Refusal, Result};
use crate::model::{Event, Person, Reservation, Resource, SyncRow, SyncState};
use crate::store::{Store, Tx};
use crate::token::{Scope, TokenRecord};

/// `PRAGMA application_id`: "plac".
const APPLICATION_ID: i64 = 0x706C_6163;

/// How long a transaction waits for another writer by default.
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const MIGRATIONS: &[&str] = &[
    // 1: the register
    "CREATE TABLE resources (
         id TEXT PRIMARY KEY, source TEXT NOT NULL, retired INTEGER, note TEXT NOT NULL, def TEXT NOT NULL
     ) STRICT;
     CREATE TABLE persons (
         login TEXT PRIMARY KEY, name TEXT NOT NULL, mail TEXT NOT NULL, groups TEXT NOT NULL,
         groups_at INTEGER, last_seen INTEGER NOT NULL
     ) STRICT;
     CREATE TABLE reservations (
         id TEXT PRIMARY KEY, resource TEXT NOT NULL REFERENCES resources(id), holder TEXT NOT NULL,
         purpose TEXT NOT NULL, since INTEGER NOT NULL, until INTEGER, shared_with TEXT NOT NULL,
         logins TEXT NOT NULL, closed INTEGER
     ) STRICT;
     CREATE UNIQUE INDEX reservations_one_open_per_holder ON reservations(resource, holder) WHERE closed IS NULL;
     CREATE INDEX reservations_due ON reservations(until) WHERE closed IS NULL AND until IS NOT NULL;
     CREATE TABLE events (
         seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, kind TEXT NOT NULL, resource TEXT NOT NULL,
         reservation TEXT, by TEXT NOT NULL, surface TEXT NOT NULL, call_id TEXT, reason TEXT, detail TEXT
     ) STRICT;
     CREATE INDEX events_by_resource ON events(resource, seq);
     CREATE TRIGGER events_no_update BEFORE UPDATE ON events BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;
     CREATE TRIGGER events_no_delete BEFORE DELETE ON events BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;",
    // 2: tokens (SHA-256 of the secret; the secret is never stored)
    "CREATE TABLE tokens (
         id TEXT PRIMARY KEY, hash BLOB NOT NULL, scope TEXT NOT NULL, created_by TEXT NOT NULL,
         created INTEGER NOT NULL, expires INTEGER
     ) STRICT;",
    // 3: an administrator's releases by holder (shown to the holder on the next visit)
    "CREATE INDEX events_admin_releases ON events(detail, at) WHERE kind = 'Released' AND reason = 'Admin';",
    // 4: the outbox of the adapters
    "CREATE TABLE outbox (
         seq INTEGER PRIMARY KEY AUTOINCREMENT, adapter TEXT NOT NULL, resource TEXT NOT NULL, event TEXT NOT NULL,
         payload TEXT NOT NULL, tries INTEGER NOT NULL, next_at INTEGER NOT NULL, attention INTEGER NOT NULL,
         error TEXT NOT NULL, log TEXT NOT NULL
     ) STRICT;
     CREATE INDEX outbox_by_resource ON outbox(resource, seq);",
    // 5: one row per resource and adapter in place of the outbox, whose rows `outbox_to_rows` carries over
    "CREATE TABLE sync (
         resource TEXT NOT NULL, adapter TEXT NOT NULL, applied TEXT, generation INTEGER NOT NULL,
         wanted INTEGER NOT NULL, state TEXT NOT NULL, since INTEGER, tries INTEGER NOT NULL, next_at INTEGER NOT NULL,
         judged INTEGER NOT NULL, reason TEXT NOT NULL, error TEXT NOT NULL, log TEXT NOT NULL,
         PRIMARY KEY (resource, adapter)
     ) STRICT;",
    // 6: what came since a try read the register
    "ALTER TABLE sync ADD COLUMN came TEXT NOT NULL DEFAULT '[]';",
];

/// The migration whose rows [`outbox_to_rows`] makes.
const ROWS_MIGRATION: usize = 5;

/// A resource and adapter with rows in the outbox becomes one `pending` row whose `applied` is the `before` of the
/// oldest; every other resource and adapter gets an `in-step` row whose `applied` is its open reservations. The outbox
/// goes.
fn outbox_to_rows(tx: &rusqlite::Transaction<'_>, now: Timestamp) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Change {
        before: Option<p_lace_adapter::Reservation>,
    }
    let mut oldest = std::collections::BTreeMap::new();
    {
        let mut stmt =
            tx.prepare("SELECT resource, adapter, payload, error, log FROM outbox ORDER BY seq").map_err(|e| db(&e))?;
        let rows = stmt
            .query_map([], |r| {
                let key: (String, String) = (r.get(0)?, r.get(1)?);
                let rest: (String, String, String) = (r.get(2)?, r.get(3)?, r.get(4)?);
                Ok((key, rest))
            })
            .map_err(|e| db(&e))?;
        for row in rows {
            let (key, rest) = row.map_err(|e| db(&e))?;
            oldest.entry(key).or_insert(rest);
        }
    }
    let mut store = SqlTx(tx);
    for res in store.resources()? {
        for capability in res.def.capabilities.keys().filter(|c| *c != crate::acts::BUILT_IN) {
            let mut row = SyncRow::new(&res.def.id, capability, now);
            match oldest.remove(&(res.def.id.clone(), capability.clone())) {
                Some((payload, error, log)) => {
                    let change: Change =
                        serde_json::from_str(&payload).map_err(|_| storage("a stored event is not valid"))?;
                    row.applied = change.before.map(|b| vec![b]);
                    row.generation = 1;
                    row.state = SyncState::Pending;
                    row.since = Some(now);
                    row.error = error;
                    row.log = log;
                }
                None => row.applied = Some(crate::acts::wire_open(&store, &res.def.id)?),
            }
            store.put_sync_row(row)?;
        }
    }
    tx.execute_batch("DROP TABLE outbox").map_err(|e| db(&e))
}

/// The register in a SQLite file.
#[derive(Debug)]
pub struct SqliteStore {
    conn: Mutex<Connection>,
}

fn storage(why: impl Into<String>) -> Error {
    Error::Storage(why.into())
}

fn db(e: &rusqlite::Error) -> Error {
    match e.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => storage("the database is busy"),
        Some(code) => storage(format!("database error ({code:?})")),
        None => storage("database error"),
    }
}

fn ts(t: Timestamp) -> Result<i64> {
    i64::try_from(t.as_nanosecond()).map_err(|_| storage("a time is out of the range the database holds"))
}

fn from_ts(n: i64) -> Result<Timestamp> {
    Timestamp::from_nanosecond(i128::from(n)).map_err(|_| storage("a stored time is out of range"))
}

fn opt_ts(t: Option<Timestamp>) -> Result<Option<i64>> {
    t.map(ts).transpose()
}

fn from_opt_ts(n: Option<i64>) -> Result<Option<Timestamp>> {
    n.map(from_ts).transpose()
}

/// An enum as its serde word (`"Reserved"`).
fn word<T: Serialize>(v: &T) -> Result<String> {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => Ok(s),
        _ => Err(storage("a value has no word")),
    }
}

fn unword<T: DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_value(serde_json::Value::String(s.to_owned())).map_err(|_| storage("a stored word is not known"))
}

fn json_list(v: &[String]) -> Result<String> {
    serde_json::to_string(v).map_err(|_| storage("a list could not be written"))
}

fn unjson_list(s: &str) -> Result<Vec<String>> {
    serde_json::from_str(s).map_err(|_| storage("a stored list is not valid"))
}

fn uuid(s: &str) -> Result<Uuid> {
    Uuid::parse_str(s).map_err(|_| storage("a stored identifier is not valid"))
}

fn check_dir(dir: &Path, file_uid: u32) -> std::io::Result<()> {
    let bad =
        |why: &str| std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{}: {why}", dir.display()));
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(bad("is not a directory"));
    }
    if meta.uid() != file_uid && meta.uid() != 0 {
        return Err(bad("is not owned by the running user or root"));
    }
    if meta.permissions().mode() & 0o022 != 0 {
        return Err(bad("is writable by group or others"));
    }
    Ok(())
}

impl SqliteStore {
    /// Open (and create, with the modes above) the register at `path`, waiting up to [`DEFAULT_BUSY_TIMEOUT`] for other
    /// writers.
    ///
    /// # Errors
    /// `Storage`, naming the path for a file or directory that is not acceptable.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, DEFAULT_BUSY_TIMEOUT)
    }

    /// Asks `handler` in place of the busy timeout whether a locked database is waited for once more; it is given how
    /// often it has been asked for this wait. For a test that has to know that a writer waits.
    ///
    /// # Errors
    /// `Storage`.
    pub fn on_busy(&self, handler: fn(i32) -> bool) -> Result<()> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .busy_handler(Some(handler))
            .map_err(|e| db(&e))
    }

    /// As [`SqliteStore::open`] with another busy timeout.
    ///
    /// # Errors
    /// As [`SqliteStore::open`].
    pub fn open_with(path: &Path, busy_timeout: Duration) -> Result<Self> {
        let shown = path.display().to_string();
        let io = |what: &str, e: &std::io::Error| storage(format!("{shown}: {what}: {}", e.kind()));
        let parent = path.parent().filter(|d| !d.as_os_str().is_empty());
        if let Some(dir) = parent.filter(|d| !d.exists()) {
            DirBuilder::new().mode(0o700).create(dir).map_err(|e| io("cannot create the directory", &e))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| io("cannot create the database file", &e))?;
        p_ermit::settings::check_open_secret(&file, &shown, true).map_err(|e| storage(e.to_string()))?;
        let owner = file.metadata().map_err(|e| io("cannot examine the file", &e))?.uid();
        if let Some(dir) = parent {
            check_dir(dir, owner).map_err(|e| storage(e.to_string()))?;
        }
        drop(file);
        let mut conn = Connection::open(path).map_err(|e| db(&e))?;
        conn.busy_timeout(busy_timeout).map_err(|e| db(&e))?;
        conn.pragma_update(None, "foreign_keys", true).map_err(|e| db(&e))?;
        conn.pragma_update(None, "synchronous", "FULL").map_err(|e| db(&e))?;
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0)).map_err(|e| db(&e))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(storage(format!("{shown}: the database cannot use write-ahead logging")));
        }
        Self::migrate(&mut conn, &shown)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    fn migrate(conn: &mut Connection, shown: &str) -> Result<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| db(&e))?;
        let version: usize = tx.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| db(&e))?;
        let id: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0)).map_err(|e| db(&e))?;
        if version > MIGRATIONS.len() {
            return Err(storage(format!("{shown}: the database is from a newer p-lace")));
        }
        if version > 0 && id != APPLICATION_ID {
            return Err(storage(format!("{shown}: this is not a p-lace database")));
        }
        if version == 0 {
            let tables: i64 =
                tx.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0)).map_err(|e| db(&e))?;
            if tables != 0 {
                return Err(storage(format!("{shown}: this is not a p-lace database")));
            }
        }
        for sql in MIGRATIONS.iter().skip(version) {
            tx.execute_batch(sql).map_err(|e| db(&e))?;
        }
        // After all of them: it writes rows as the schema of now has them.
        if version < ROWS_MIGRATION {
            outbox_to_rows(&tx, Timestamp::now())?;
        }
        tx.pragma_update(None, "application_id", APPLICATION_ID).map_err(|e| db(&e))?;
        tx.pragma_update(None, "user_version", MIGRATIONS.len()).map_err(|e| db(&e))?;
        tx.commit().map_err(|e| db(&e))
    }
}

impl Store for SqliteStore {
    fn transaction<R>(&self, f: impl FnOnce(&mut dyn Tx) -> Result<R>) -> Result<R> {
        let mut conn = self.conn.lock().map_err(|_| storage("the database lock is poisoned"))?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| db(&e))?;
        // An `Err` (or a panic) drops `tx` without committing: SQLite rolls back.
        let out = f(&mut SqlTx(&tx))?;
        tx.commit().map_err(|e| db(&e))?;
        Ok(out)
    }
}

struct SqlTx<'a>(&'a rusqlite::Transaction<'a>);

type RawResource = (String, String, Option<i64>, String, String);
type RawReservation = (String, String, String, String, i64, Option<i64>, String, String);
type RawPerson = (String, String, String, String, Option<i64>, i64);
type RawEvent =
    (i64, i64, String, String, Option<String>, String, String, Option<String>, Option<String>, Option<String>);

const RESOURCE_COLS: &str = "id, source, retired, note, def";
const RESERVATION_COLS: &str = "id, resource, holder, purpose, since, until, shared_with, logins";

fn raw_resource(r: &Row<'_>) -> rusqlite::Result<RawResource> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

fn raw_reservation(r: &Row<'_>) -> rusqlite::Result<RawReservation> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
}

fn resource_of(raw: RawResource) -> Result<Resource> {
    let (_id, source, retired, note, def) = raw;
    let def = p_ermit::json::from_str(&def).map_err(|_| storage("a stored resource definition is not valid"))?;
    Ok(Resource { def, note, source, retired: from_opt_ts(retired)? })
}

fn reservation_of(raw: RawReservation) -> Result<Reservation> {
    let (id, resource, holder, purpose, since, until, shared, logins) = raw;
    Ok(Reservation {
        id: uuid(&id)?,
        resource,
        holder,
        purpose,
        since: from_ts(since)?,
        until: from_opt_ts(until)?,
        shared_with: unjson_list(&shared)?,
        logins: unjson_list(&logins)?,
    })
}

impl SqlTx<'_> {
    fn reservations(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Reservation>> {
        let mut stmt = self.0.prepare_cached(sql).map_err(|e| db(&e))?;
        let rows = stmt.query_map(args, raw_reservation).map_err(|e| db(&e))?;
        rows.map(|r| reservation_of(r.map_err(|e| db(&e))?)).collect()
    }
}

impl Tx for SqlTx<'_> {
    fn resource(&self, id: &str) -> Result<Option<Resource>> {
        let sql = format!("SELECT {RESOURCE_COLS} FROM resources WHERE id = ?1");
        self.0.query_row(&sql, [id], raw_resource).optional().map_err(|e| db(&e))?.map(resource_of).transpose()
    }

    fn put_resource(&mut self, r: Resource) -> Result<()> {
        let def = serde_json::to_string(&r.def).map_err(|_| storage("a resource could not be written"))?;
        self.0
            .execute(
                "INSERT INTO resources (id, source, retired, note, def) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET source = ?2, retired = ?3, note = ?4, def = ?5",
                params![r.def.id, r.source, opt_ts(r.retired)?, r.note, def],
            )
            .map(drop)
            .map_err(|e| db(&e))
    }

    fn resources(&self) -> Result<Vec<Resource>> {
        let sql = format!("SELECT {RESOURCE_COLS} FROM resources ORDER BY id");
        let mut stmt = self.0.prepare_cached(&sql).map_err(|e| db(&e))?;
        let rows = stmt.query_map([], raw_resource).map_err(|e| db(&e))?;
        rows.map(|r| resource_of(r.map_err(|e| db(&e))?)).collect()
    }

    fn reservations_of(&self, resource: &str) -> Result<Vec<Reservation>> {
        let sql = format!(
            "SELECT {RESERVATION_COLS} FROM reservations WHERE resource = ?1 AND closed IS NULL ORDER BY since, id"
        );
        self.reservations(&sql, &[&resource])
    }

    fn reservation(&self, id: Uuid) -> Result<Option<Reservation>> {
        let sql = format!("SELECT {RESERVATION_COLS} FROM reservations WHERE id = ?1 AND closed IS NULL");
        self.0
            .query_row(&sql, [id.to_string()], raw_reservation)
            .optional()
            .map_err(|e| db(&e))?
            .map(reservation_of)
            .transpose()
    }

    fn reservations_due(&self, now: Timestamp, resource: Option<&str>) -> Result<Vec<Reservation>> {
        let now = ts(now)?;
        let base = format!(
            "SELECT {RESERVATION_COLS} FROM reservations WHERE closed IS NULL AND until IS NOT NULL AND until <= ?1"
        );
        match resource {
            Some(r) => self.reservations(&format!("{base} AND resource = ?2 ORDER BY until, id"), &[&now, &r]),
            None => self.reservations(&format!("{base} ORDER BY until, id"), &[&now]),
        }
    }

    fn put_reservation(&mut self, r: Reservation) -> Result<()> {
        let result = self.0.execute(
            "INSERT INTO reservations (id, resource, holder, purpose, since, until, shared_with, logins)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET resource = ?2, holder = ?3, purpose = ?4, since = ?5, until = ?6,
                                           shared_with = ?7, logins = ?8",
            params![
                r.id.to_string(),
                r.resource,
                r.holder,
                r.purpose,
                ts(r.since)?,
                opt_ts(r.until)?,
                json_list(&r.shared_with)?,
                json_list(&r.logins)?
            ],
        );
        match result {
            Ok(_) => Ok(()),
            // The partial unique index: another open reservation of the same resource has this holder.
            Err(rusqlite::Error::SqliteFailure(e, _)) if e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE => {
                Err(Refusal::new(Code::Held, "holder", "already holds a place of this resource").into())
            }
            Err(e) => Err(db(&e)),
        }
    }

    fn close_reservation(&mut self, id: Uuid, at: Timestamp) -> Result<()> {
        self.0
            .execute(
                "UPDATE reservations SET closed = ?2 WHERE id = ?1 AND closed IS NULL",
                params![id.to_string(), ts(at)?],
            )
            .map(drop)
            .map_err(|e| db(&e))
    }

    fn person(&self, login: &str) -> Result<Option<Person>> {
        let raw: Option<RawPerson> = self
            .0
            .query_row(
                "SELECT login, name, mail, groups, groups_at, last_seen FROM persons WHERE login = ?1",
                [login],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(|e| db(&e))?;
        raw.map(|(login, name, mail, groups, groups_at, last_seen)| {
            Ok(Person {
                login,
                name,
                mail,
                groups: unjson_list(&groups)?,
                groups_at: from_opt_ts(groups_at)?,
                last_seen: from_ts(last_seen)?,
            })
        })
        .transpose()
    }

    fn put_person(&mut self, p: Person) -> Result<()> {
        self.0
            .execute(
                "INSERT INTO persons (login, name, mail, groups, groups_at, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(login) DO UPDATE SET name = ?2, mail = ?3, groups = ?4, groups_at = ?5, last_seen = ?6",
                params![p.login, p.name, p.mail, json_list(&p.groups)?, opt_ts(p.groups_at)?, ts(p.last_seen)?],
            )
            .map(drop)
            .map_err(|e| db(&e))
    }

    fn person_logins(&self) -> Result<Vec<String>> {
        let mut stmt = self.0.prepare_cached("SELECT login FROM persons ORDER BY login").map_err(|e| db(&e))?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| db(&e))?;
        rows.map(|r| r.map_err(|e| db(&e))).collect()
    }

    fn append_event(&mut self, e: Event) -> Result<()> {
        self.0
            .execute(
                "INSERT INTO events (at, kind, resource, reservation, by, surface, call_id, reason, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    ts(e.at)?,
                    word(&e.kind)?,
                    e.resource,
                    e.reservation.map(|u| u.to_string()),
                    e.by,
                    word(&e.surface)?,
                    e.call_id,
                    e.reason.as_ref().map(word).transpose()?,
                    e.detail
                ],
            )
            .map(drop)
            .map_err(|e| db(&e))
    }

    fn events_of(&self, resource: &str) -> Result<Vec<Event>> {
        self.events("WHERE resource = ?1 ORDER BY seq", &[&resource])
    }

    fn last_event_seq(&self) -> Result<u64> {
        let n: i64 =
            self.0.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |r| r.get(0)).map_err(|e| db(&e))?;
        u64::try_from(n).map_err(|_| storage("a stored sequence number is negative"))
    }

    fn events_after(&self, seq: u64, limit: usize) -> Result<Vec<Event>> {
        let seq = i64::try_from(seq).map_err(|_| storage("a sequence number is out of range"))?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.events("WHERE seq > ?1 ORDER BY seq LIMIT ?2", &[&seq, &limit])
    }

    fn admin_releases_of(&self, holder: &str, since: Timestamp) -> Result<Vec<Event>> {
        let since = ts(since)?;
        self.events(
            "WHERE kind = 'Released' AND reason = 'Admin' AND detail = ?1 AND at >= ?2 ORDER BY seq",
            &[&holder, &since],
        )
    }

    fn put_token(&mut self, t: TokenRecord) -> Result<()> {
        self.0
            .execute(
                "INSERT INTO tokens (id, hash, scope, created_by, created, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET hash = ?2, scope = ?3, created_by = ?4, created = ?5, expires = ?6",
                params![t.id, t.hash.as_slice(), t.scope.to_string(), t.created_by, ts(t.created)?, opt_ts(t.expires)?],
            )
            .map(drop)
            .map_err(|e| db(&e))
    }

    fn tokens(&self) -> Result<Vec<TokenRecord>> {
        let mut stmt = self
            .0
            .prepare_cached("SELECT id, hash, scope, created_by, created, expires FROM tokens ORDER BY created, id")
            .map_err(|e| db(&e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                ))
            })
            .map_err(|e| db(&e))?;
        rows.map(|row| {
            let (id, hash, scope, created_by, created, expires) = row.map_err(|e| db(&e))?;
            Ok(TokenRecord {
                id,
                hash: <[u8; 32]>::try_from(hash.as_slice())
                    .map_err(|_| storage("a stored token hash has the wrong length"))?,
                scope: Scope::parse(&scope).map_err(|_| storage("a stored token scope is not valid"))?,
                created_by,
                created: from_ts(created)?,
                expires: from_opt_ts(expires)?,
            })
        })
        .collect()
    }

    fn remove_token(&mut self, id: &str) -> Result<bool> {
        self.0.execute("DELETE FROM tokens WHERE id = ?1", [id]).map(|n| n > 0).map_err(|e| db(&e))
    }

    fn sync_row(&self, resource: &str, adapter: &str) -> Result<Option<SyncRow>> {
        Ok(self.rows("WHERE resource = ?1 AND adapter = ?2", &[&resource, &adapter])?.pop())
    }

    fn sync_rows(&self, resource: Option<&str>) -> Result<Vec<SyncRow>> {
        self.rows("WHERE ?1 IS NULL OR resource = ?1 ORDER BY resource, adapter", &[&resource])
    }

    fn put_sync_row(&mut self, r: SyncRow) -> Result<()> {
        let applied = r
            .applied
            .as_ref()
            .map(|a| serde_json::to_string(a).map_err(|_| storage("a list could not be written")))
            .transpose()?;
        let came = serde_json::to_string(&r.came).map_err(|_| storage("a list could not be written"))?;
        let count = |n: u64| i64::try_from(n).map_err(|_| storage("a generation is out of range"));
        self.0
            .execute(
                "INSERT OR REPLACE INTO sync (resource, adapter, applied, generation, wanted, state, since, tries,
                                              next_at, judged, reason, error, log, came)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    r.resource,
                    r.adapter,
                    applied,
                    count(r.generation)?,
                    count(r.wanted)?,
                    word(&r.state)?,
                    opt_ts(r.since)?,
                    r.tries,
                    ts(r.next_at)?,
                    r.judged,
                    r.reason,
                    r.error,
                    r.log,
                    came
                ],
            )
            .map(drop)
            .map_err(|e| db(&e))
    }

    fn remove_sync_row(&mut self, resource: &str, adapter: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM sync WHERE resource = ?1 AND adapter = ?2", [resource, adapter])
            .map(drop)
            .map_err(|e| db(&e))
    }
}

impl SqlTx<'_> {
    fn rows(&self, tail: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<SyncRow>> {
        let sql = format!(
            "SELECT resource, adapter, applied, generation, wanted, state, since, tries, next_at, judged, reason, error,
                    log, came FROM sync {tail}"
        );
        let mut stmt = self.0.prepare_cached(&sql).map_err(|e| db(&e))?;
        let rows = stmt
            .query_map(args, |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?),
                    (r.get::<_, i64>(3)?, r.get::<_, i64>(4)?, r.get::<_, String>(5)?, r.get::<_, Option<i64>>(6)?),
                    (r.get::<_, u32>(7)?, r.get::<_, i64>(8)?, r.get::<_, bool>(9)?),
                    (r.get::<_, String>(10)?, r.get::<_, String>(11)?, r.get::<_, String>(12)?),
                    r.get::<_, String>(13)?,
                ))
            })
            .map_err(|e| db(&e))?;
        let count = |n: i64| u64::try_from(n).map_err(|_| storage("a stored generation is negative"));
        rows.map(|row| {
            let (
                (resource, adapter, applied),
                (generation, wanted, state, since),
                (tries, next_at, judged),
                (reason, error, log),
                came,
            ) = row.map_err(|e| db(&e))?;
            let applied = applied
                .map(|a| serde_json::from_str(&a).map_err(|_| storage("a stored list is not valid")))
                .transpose()?;
            let came = serde_json::from_str(&came).map_err(|_| storage("a stored list is not valid"))?;
            Ok(SyncRow {
                resource,
                adapter,
                applied,
                came,
                generation: count(generation)?,
                wanted: count(wanted)?,
                state: unword(&state)?,
                since: from_opt_ts(since)?,
                tries,
                next_at: from_ts(next_at)?,
                judged,
                reason,
                error,
                log,
            })
        })
        .collect()
    }
}

impl SqlTx<'_> {
    fn events(&self, tail: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Event>> {
        let sql = format!(
            "SELECT seq, at, kind, resource, reservation, by, surface, call_id, reason, detail FROM events {tail}"
        );
        let mut stmt = self.0.prepare_cached(&sql).map_err(|e| db(&e))?;
        let rows = stmt
            .query_map(args, |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            })
            .map_err(|e| db(&e))?;
        rows.map(|row| {
            let (seq, at, kind, resource, reservation, by, surface, call_id, reason, detail): RawEvent =
                row.map_err(|e| db(&e))?;
            Ok(Event {
                seq: u64::try_from(seq).map_err(|_| storage("a stored sequence number is negative"))?,
                at: from_ts(at)?,
                kind: unword(&kind)?,
                resource,
                reservation: reservation.as_deref().map(uuid).transpose()?,
                by,
                surface: unword(&surface)?,
                call_id,
                reason: reason.as_deref().map(unword).transpose()?,
                detail,
            })
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_migration_list_is_not_empty() {
        assert!(!MIGRATIONS.is_empty());
    }
}
