//! The root helper's logic: the three verbs, the one hold per user, the directories it makes, the record of what it
//! took, and what it does when a connection ends or when it starts. The four commands it may run are behind
//! [`Commands`], so that all of this is tested on any system with the commands faked; [`super::tools::Tools`] is the
//! real ones, and `super::daemon` joins this to XPC on a Mac.
//!
//! The helper takes nothing from a peer but a verb and a hold's number (`protocol`). Every path it builds is under
//! its own directory, from its own numbers.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::protocol::{Code, Hold, Reply, Request, VERBS, VERSION};

/// A command that did not do what it was run for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The command was refused for want of Full Disk Access.
    pub needs_full_disk_access: bool,
    /// The command's own words, for the helper's log only; they never cross a connection.
    pub detail: String,
}

impl Failure {
    #[must_use]
    pub fn new(detail: impl Into<String>) -> Failure {
        Failure { needs_full_disk_access: false, detail: detail.into() }
    }
}

/// The four commands of the helper (`tmutil` and `mount_apfs` and `umount`; `adr/mac-snapshots-through-a-root-helper.md`,
/// point 4), each with values the helper made.
pub trait Commands: Send + Sync {
    /// Takes a local snapshot of the Data volume; the date of the snapshot as `tmutil` reports it
    /// (`2026-12-07-103045`).
    fn take_snapshot(&self) -> Result<String, Failure>;
    /// Mounts the snapshot of `date` read-only and not browsable, with owners honoured, on `at`.
    fn mount(&self, date: &str, at: &Path) -> Result<(), Failure>;
    /// Unmounts `at`.
    fn unmount(&self, at: &Path) -> Result<(), Failure>;
    /// Removes the snapshot of `date`.
    fn delete_snapshot(&self, date: &str) -> Result<(), Failure>;
}

/// Where the helper keeps what it makes, and whose they must be.
#[derive(Debug, Clone)]
pub struct Paths {
    /// The mount directory: a directory per user, in it one per hold.
    pub run: PathBuf,
    /// The record of the snapshots taken.
    pub state: PathBuf,
    /// The user that must own `run` and `state`: root, except in a test.
    pub owner: u32,
}

/// The record's file in `state`.
const RECORD: &str = "holds.json";

/// One snapshot the helper took.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Held {
    number: u64,
    user: u32,
    date: String,
    path: PathBuf,
    /// The connection that took it; not recorded, for a helper that starts anew has none.
    #[serde(skip)]
    connection: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    holds: Vec<Held>,
}

struct Inner {
    next: u64,
    holds: Vec<Held>,
    /// The connections that sent a message and have not ended.
    served: BTreeSet<u64>,
}

/// What to do with the bytes of one request.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    /// The bytes of the reply.
    pub reply: Vec<u8>,
    /// The connection is to be cancelled after the reply.
    pub cancel: bool,
}

/// The helper.
pub struct Helper<C: Commands> {
    commands: C,
    paths: Paths,
    inner: Mutex<Inner>,
}

fn log(line: &str) {
    eprintln!("preserve-helper: {line}");
}

/// Whether `date` is what `tmutil` calls a snapshot's date: `YYYY-MM-DD-HHMMSS`.
#[must_use]
pub fn is_date(date: &str) -> bool {
    let b = date.as_bytes();
    b.len() == 17
        && b.iter().enumerate().all(|(i, c)| if matches!(i, 4 | 7 | 10) { *c == b'-' } else { c.is_ascii_digit() })
}

/// A directory the helper owns: a real directory (not a link), owned by `owner`, with none of the bits in `forbidden`.
fn owned_directory(path: &Path, owner: u32, forbidden: u32) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a directory", path.display()));
    }
    if meta.uid() != owner || meta.mode() & forbidden != 0 {
        return Err(format!("{} is not the directory this helper made: its owner or mode is another", path.display()));
    }
    Ok(())
}

fn make_directory(path: &Path, mode: u32) -> std::io::Result<()> {
    match fs::DirBuilder::new().mode(mode).create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

impl<C: Commands> Helper<C> {
    /// Makes ready: its directories (a directory that is there must be as the helper would have made it), and what a
    /// helper that died left: every snapshot in the record is unmounted and removed, then the record is empty.
    ///
    /// # Errors
    ///
    /// Why the helper cannot start: a directory that is not its own, or a record it cannot read or write. It would
    /// rather not run than forget a snapshot.
    pub fn start(commands: C, paths: Paths) -> Result<Helper<C>, String> {
        make_directory(&paths.run, 0o755).map_err(|e| format!("{}: {e}", paths.run.display()))?;
        make_directory(&paths.state, 0o700).map_err(|e| format!("{}: {e}", paths.state.display()))?;
        owned_directory(&paths.run, paths.owner, 0o022)?;
        owned_directory(&paths.state, paths.owner, 0o077)?;
        let helper = Helper {
            commands,
            paths,
            inner: Mutex::new(Inner { next: 1, holds: Vec::new(), served: BTreeSet::new() }),
        };
        let left = helper.read_record()?;
        for held in &left.holds {
            log(&format!("removing the snapshot {} that a helper before this one left", held.date));
            // A snapshot that macOS thinned, or a mount that is gone, fails here and is let go all the same: this is
            // the one try the record gets.
            let _ = helper.release_hold(held, true);
        }
        helper.sweep_run_directory();
        helper.write_record(&[])?;
        Ok(helper)
    }

    fn record_path(&self) -> PathBuf {
        self.paths.state.join(RECORD)
    }

    fn read_record(&self) -> Result<Record, String> {
        match fs::read(self.record_path()) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| format!("the record of snapshots cannot be read: {e}"))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Record::default()),
            Err(e) => Err(format!("the record of snapshots cannot be read: {e}")),
        }
    }

    /// Writes the record whole and renames it into place, so that it is the old one or the new one.
    fn write_record(&self, holds: &[Held]) -> Result<(), String> {
        let text = serde_json::to_vec(&Record { holds: holds.to_vec() }).map_err(|e| e.to_string())?;
        let temporary = self.paths.state.join(format!("{RECORD}.new"));
        let write = || -> std::io::Result<()> {
            let _ = fs::remove_file(&temporary);
            let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
            file.write_all(&text)?;
            file.sync_all()?;
            fs::rename(&temporary, self.record_path())
        };
        write().map_err(|e| format!("the record of snapshots cannot be written: {e}"))
    }

    /// Removes the empty directories of users that a helper before this one left. A directory with anything in it
    /// stays, and is refused when its user takes next.
    fn sweep_run_directory(&self) {
        let Ok(listing) = fs::read_dir(&self.paths.run) else { return };
        for entry in listing.flatten() {
            let _ = fs::remove_dir(entry.path());
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Answers what `connection`, run by `user`, sent. A connection that is not served by a user other than root, or
    /// sent what is no request, gets a refusal and is to be cancelled.
    pub fn answer(&self, connection: u64, user: u32, bytes: &[u8]) -> Answer {
        self.lock().served.insert(connection);
        if user == 0 {
            log("a peer that runs as root is not served");
            return Answer { reply: Reply::Refused(Code::NotAllowed).encode(), cancel: true };
        }
        let Some(request) = Request::parse(bytes) else {
            log("a connection sent what is no request");
            return Answer { reply: Reply::Refused(Code::BadRequest).encode(), cancel: true };
        };
        let reply = match request {
            Request::Take => self.take(connection, user),
            Request::Release(number) => self.release(user, number),
            Request::Status => self.status(user),
        };
        Answer { reply: reply.encode(), cancel: false }
    }

    /// `connection` has ended: its holds are released. `true`: it was served and no served connection is left, which is
    /// when the helper ends.
    pub fn ended(&self, connection: u64) -> bool {
        let (mine, was_served) = {
            let mut inner = self.lock();
            let was = inner.served.remove(&connection);
            let mine: Vec<Held> = inner.holds.iter().filter(|h| h.connection == Some(connection)).cloned().collect();
            (mine, was)
        };
        for held in &mine {
            if self.release_hold(held, false).is_err() {
                // Stays in the record: the next start tries again.
                log(&format!("the snapshot {} could not be released with its connection", held.date));
                if let Some(h) = self.lock().holds.iter_mut().find(|h| h.number == held.number) {
                    h.connection = None;
                }
            }
        }
        was_served && self.lock().served.is_empty()
    }

    fn take(&self, connection: u64, user: u32) -> Reply {
        let mut inner = self.lock();
        if inner.holds.iter().any(|h| h.user == user) {
            return Reply::Refused(Code::Busy);
        }
        let user_dir = self.paths.run.join(user.to_string());
        let made = fs::DirBuilder::new().mode(0o700).create(&user_dir).and_then(|()| {
            std::os::unix::fs::chown(&user_dir, Some(user), None)?;
            fs::set_permissions(&user_dir, fs::Permissions::from_mode(0o700))
        });
        if let Err(e) = made {
            log(&format!("{} cannot be made: {e}", user_dir.display()));
            // Made and then failed on: it is the helper's, and goes. Not made because it was there: not touched.
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                let _ = fs::remove_dir(&user_dir);
            }
            return Reply::Refused(Code::UnexpectedPath);
        }
        let number = inner.next;
        let hold_dir = user_dir.join(number.to_string());
        let fail = |code: Code, why: &str, date: Option<&str>| {
            log(why);
            if let Some(date) = date {
                let _ = self.commands.delete_snapshot(date);
            }
            let _ = fs::remove_dir(&hold_dir);
            let _ = fs::remove_dir(&user_dir);
            Reply::Refused(code)
        };
        let date = match self.commands.take_snapshot() {
            Ok(date) if is_date(&date) => date,
            Ok(_) => return fail(Code::SnapshotFailed, "tmutil named a snapshot in no date the helper knows", None),
            Err(f) => return fail(Code::SnapshotFailed, &format!("tmutil made no snapshot: {}", f.detail), None),
        };
        let held = Held { number, user, date: date.clone(), path: hold_dir.clone(), connection: Some(connection) };
        let mut recorded = inner.holds.clone();
        recorded.push(held.clone());
        // Before the mount and before the answer: a helper that dies from here on finds the snapshot in its record.
        if let Err(why) = self.write_record(&recorded) {
            return fail(Code::SnapshotFailed, &why, Some(&date));
        }
        let mounted = fs::DirBuilder::new()
            .mode(0o700)
            .create(&hold_dir)
            .map_err(|e| Failure::new(format!("{}: {e}", hold_dir.display())))
            .and_then(|()| self.commands.mount(&date, &hold_dir));
        if let Err(f) = mounted {
            let code = if f.needs_full_disk_access { Code::HelperNeedsFullDiskAccess } else { Code::MountFailed };
            let reply = fail(code, &format!("the snapshot {date} was not mounted: {}", f.detail), Some(&date));
            let _ = self.write_record(&inner.holds);
            return reply;
        }
        inner.next += 1;
        inner.holds.push(held);
        Reply::Taken(Hold { number, path: hold_dir.to_string_lossy().into_owned() })
    }

    fn release(&self, user: u32, number: u64) -> Reply {
        let held = self.lock().holds.iter().find(|h| h.number == number && h.user == user).cloned();
        match held {
            None => Reply::Refused(Code::NoSuchHold),
            Some(held) => match self.release_hold(&held, false) {
                Ok(()) => Reply::Released,
                Err(why) => {
                    log(&why);
                    Reply::Refused(Code::NoSuchHold)
                }
            },
        }
    }

    fn status(&self, user: u32) -> Reply {
        let holds = self
            .lock()
            .holds
            .iter()
            .filter(|h| h.user == user)
            .map(|h| Hold { number: h.number, path: h.path.to_string_lossy().into_owned() })
            .collect();
        Reply::Status { version: VERSION, verbs: VERBS.map(str::to_owned).to_vec(), holds }
    }

    /// Unmounts, removes the directories and the snapshot of `held`, and takes it out of the record. A mount that will
    /// not go keeps the hold (`Err`) unless `forget`: then it is let go whatever failed.
    fn release_hold(&self, held: &Held, forget: bool) -> Result<(), String> {
        if let Err(f) = self.commands.unmount(&held.path)
            && !forget
        {
            return Err(format!("{} would not unmount: {}", held.path.display(), f.detail));
        }
        let _ = fs::remove_dir(&held.path);
        if let Some(user_dir) = held.path.parent() {
            let _ = fs::remove_dir(user_dir);
        }
        if let Err(f) = self.commands.delete_snapshot(&held.date) {
            log(&format!("the snapshot {} was not removed: {}", held.date, f.detail));
        }
        let mut inner = self.lock();
        inner.holds.retain(|h| h.number != held.number);
        let rest = inner.holds.clone();
        drop(inner);
        if forget { Ok(()) } else { self.write_record(&rest) }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use super::*;

    /// The commands as a Mac's would answer them: snapshots that exist until removed, and mounts that exist until
    /// unmounted. Time Machine's own snapshot is there from the start, and no verb may touch it.
    #[derive(Default)]
    struct Fake {
        log: Mutex<Vec<String>>,
        snapshots: Mutex<BTreeSet<String>>,
        mounted: Mutex<BTreeSet<PathBuf>>,
        made: AtomicU32,
        no_snapshot: AtomicBool,
        mount_fails: Mutex<Option<Failure>>,
        unmount_fails: AtomicBool,
    }

    const TIME_MACHINE: &str = "2026-01-01-000000";

    impl Fake {
        fn new() -> Arc<Fake> {
            let fake = Arc::new(Fake::default());
            fake.snapshots.lock().expect("lock").insert(TIME_MACHINE.to_owned());
            fake
        }

        fn said(&self) -> Vec<String> {
            self.log.lock().expect("lock").clone()
        }

        fn snapshots(&self) -> Vec<String> {
            self.snapshots.lock().expect("lock").iter().cloned().collect()
        }
    }

    impl Commands for Arc<Fake> {
        fn take_snapshot(&self) -> Result<String, Failure> {
            self.log.lock().expect("lock").push("take".to_owned());
            if self.no_snapshot.load(Ordering::SeqCst) {
                return Err(Failure::new("no space"));
            }
            let date = format!("2026-12-07-10{:04}", self.made.fetch_add(1, Ordering::SeqCst));
            self.snapshots.lock().expect("lock").insert(date.clone());
            Ok(date)
        }

        fn mount(&self, date: &str, at: &Path) -> Result<(), Failure> {
            self.log.lock().expect("lock").push(format!("mount {date}"));
            if let Some(failure) = self.mount_fails.lock().expect("lock").clone() {
                return Err(failure);
            }
            self.mounted.lock().expect("lock").insert(at.to_path_buf());
            Ok(())
        }

        fn unmount(&self, at: &Path) -> Result<(), Failure> {
            self.log.lock().expect("lock").push(format!("unmount {}", at.display()));
            if self.unmount_fails.load(Ordering::SeqCst) {
                return Err(Failure::new("busy"));
            }
            if self.mounted.lock().expect("lock").remove(at) { Ok(()) } else { Err(Failure::new("not mounted")) }
        }

        fn delete_snapshot(&self, date: &str) -> Result<(), Failure> {
            self.log.lock().expect("lock").push(format!("delete {date}"));
            if self.snapshots.lock().expect("lock").remove(date) {
                Ok(())
            } else {
                Err(Failure::new("no such snapshot"))
            }
        }
    }

    fn me() -> u32 {
        // SAFETY: no arguments, no memory.
        unsafe { libc::geteuid() }
    }

    fn paths(root: &Path) -> Paths {
        Paths { run: root.join("run"), state: root.join("state"), owner: me() }
    }

    fn started(fake: &Arc<Fake>, root: &Path) -> Helper<Arc<Fake>> {
        Helper::start(Arc::clone(fake), paths(root)).expect("start")
    }

    fn ask(helper: &Helper<Arc<Fake>>, connection: u64, user: u32, request: Request) -> Reply {
        let answer = helper.answer(connection, user, &request.encode());
        Reply::parse(&answer.reply, request).expect("a reply")
    }

    fn taken(reply: Reply) -> Hold {
        match reply {
            Reply::Taken(hold) => hold,
            other => panic!("not a hold: {other:?}"),
        }
    }

    fn recorded(root: &Path) -> String {
        std::fs::read_to_string(root.join("state").join(RECORD)).expect("record")
    }

    #[test]
    fn a_take_mounts_a_snapshot_for_its_user_records_it_first_and_a_release_removes_all_of_it() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        let hold = taken(ask(&helper, 1, me(), Request::Take));
        let mount = root.path().join("run").join(me().to_string()).join("1");
        assert_eq!(hold, Hold { number: 1, path: mount.to_string_lossy().into_owned() });
        assert!(mount.is_dir() && fake.mounted.lock().expect("lock").contains(&mount));
        assert_eq!(std::fs::metadata(mount.parent().expect("parent")).expect("meta").mode() & 0o777, 0o700);
        assert!(recorded(root.path()).contains("2026-12-07-100000"), "the record names the snapshot");
        assert_eq!(fake.said(), ["take", "mount 2026-12-07-100000"]);

        let Reply::Status { holds, .. } = ask(&helper, 1, me(), Request::Status) else { panic!("status") };
        assert_eq!(holds, std::slice::from_ref(&hold));
        assert_eq!(ask(&helper, 1, me(), Request::Release(hold.number)), Reply::Released);
        assert!(!mount.exists() && !mount.parent().expect("parent").exists(), "no directory is left");
        assert_eq!(fake.snapshots(), [TIME_MACHINE], "only the snapshot the helper took is gone");
        assert!(!recorded(root.path()).contains("2026-12-07"), "the record is empty again");
    }

    #[test]
    fn a_second_take_of_the_same_user_is_busy_and_takes_no_snapshot() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        taken(ask(&helper, 1, me(), Request::Take));
        assert_eq!(ask(&helper, 2, me(), Request::Take), Reply::Refused(Code::Busy));
        assert_eq!(fake.said().iter().filter(|c| *c == "take").count(), 1);
    }

    #[test]
    fn root_is_never_served_a_request_that_is_none_is_refused_and_another_users_hold_is_not_found() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        let answer = helper.answer(1, 0, &Request::Take.encode());
        assert_eq!(
            (Reply::parse(&answer.reply, Request::Take), answer.cancel),
            (Some(Reply::Refused(Code::NotAllowed)), true)
        );
        let answer = helper.answer(2, me(), b"{\"verb\":\"take\",\"path\":\"/\"}");
        assert_eq!(
            (Reply::parse(&answer.reply, Request::Take), answer.cancel),
            (Some(Reply::Refused(Code::BadRequest)), true)
        );
        assert!(fake.said().is_empty(), "nothing was run for either");

        let hold = taken(ask(&helper, 3, me(), Request::Take));
        let other = me() + 1;
        assert_eq!(ask(&helper, 4, other, Request::Release(hold.number)), Reply::Refused(Code::NoSuchHold));
        let Reply::Status { holds, .. } = ask(&helper, 4, other, Request::Status) else { panic!("status") };
        assert!(holds.is_empty(), "another user's holds are not shown");
        assert!(Path::new(&hold.path).is_dir(), "and are not released");
    }

    #[test]
    fn the_end_of_a_connection_releases_its_holds_and_the_helper_is_idle_only_when_the_last_served_one_ends() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        let hold = taken(ask(&helper, 1, me(), Request::Take));
        let _ = ask(&helper, 2, me(), Request::Status);
        assert!(!helper.ended(1), "another served connection is open");
        assert!(!Path::new(&hold.path).exists());
        assert_eq!(fake.snapshots(), [TIME_MACHINE]);
        assert!(!helper.ended(9), "a connection that never sent anything ends nothing");
        assert!(helper.ended(2));
    }

    #[test]
    fn a_mount_that_will_not_unmount_keeps_its_snapshot_in_the_record_for_the_next_start() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        let hold = taken(ask(&helper, 1, me(), Request::Take));
        fake.unmount_fails.store(true, Ordering::SeqCst);
        assert_eq!(ask(&helper, 1, me(), Request::Release(hold.number)), Reply::Refused(Code::NoSuchHold));
        let _ = helper.ended(1);
        assert!(recorded(root.path()).contains("2026-12-07-100000"));
        assert_eq!(fake.snapshots().len(), 2, "the snapshot is still held");
        fake.unmount_fails.store(false, Ordering::SeqCst);
        drop(helper);
        let _again = started(&fake, root.path());
        assert_eq!(fake.snapshots(), [TIME_MACHINE]);
        assert!(!Path::new(&hold.path).exists());
    }

    #[test]
    fn a_take_that_fails_part_way_leaves_no_snapshot_no_directory_and_no_record_and_names_why() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        let user_dir = root.path().join("run").join(me().to_string());

        fake.no_snapshot.store(true, Ordering::SeqCst);
        assert_eq!(ask(&helper, 1, me(), Request::Take), Reply::Refused(Code::SnapshotFailed));
        assert!(!user_dir.exists());
        fake.no_snapshot.store(false, Ordering::SeqCst);

        *fake.mount_fails.lock().expect("lock") = Some(Failure { needs_full_disk_access: true, detail: "x".into() });
        assert_eq!(ask(&helper, 1, me(), Request::Take), Reply::Refused(Code::HelperNeedsFullDiskAccess));
        *fake.mount_fails.lock().expect("lock") = Some(Failure::new("x"));
        assert_eq!(ask(&helper, 1, me(), Request::Take), Reply::Refused(Code::MountFailed));
        assert!(!user_dir.exists());
        assert_eq!(fake.snapshots(), [TIME_MACHINE], "what was taken is removed again");
        assert!(!recorded(root.path()).contains("2026-12-07"));
        // And the user can take again afterwards.
        *fake.mount_fails.lock().expect("lock") = None;
        taken(ask(&helper, 1, me(), Request::Take));
    }

    #[test]
    fn something_the_helper_did_not_make_where_it_means_to_make_its_own_is_refused_and_left_alone() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        let user_dir = root.path().join("run").join(me().to_string());
        std::fs::create_dir(&user_dir).expect("theirs");
        std::fs::write(user_dir.join("theirs"), "x").expect("file");
        assert_eq!(ask(&helper, 1, me(), Request::Take), Reply::Refused(Code::UnexpectedPath));
        assert!(user_dir.join("theirs").exists());
        assert!(fake.said().is_empty(), "no snapshot was taken for it");
    }

    #[test]
    fn a_start_removes_what_its_record_names_and_nothing_else_and_refuses_directories_that_are_not_its_own() {
        let (fake, root) = (Fake::new(), tempfile::tempdir().expect("dir"));
        let helper = started(&fake, root.path());
        let hold = taken(ask(&helper, 1, me(), Request::Take));
        // The helper dies: nothing of it runs again, its record and its mount stay.
        std::mem::forget(helper);
        let _again = started(&fake, root.path());
        assert!(!Path::new(&hold.path).exists());
        assert_eq!(fake.snapshots(), [TIME_MACHINE], "Time Machine's snapshot is in place");
        assert!(fake.said().iter().all(|c| !c.contains(TIME_MACHINE)));

        for (what, run_mode, state_mode) in [("run", 0o777, 0o700), ("state", 0o755, 0o755)] {
            let root = tempfile::tempdir().expect("dir");
            std::fs::create_dir(root.path().join("run")).expect("run");
            std::fs::create_dir(root.path().join("state")).expect("state");
            std::fs::set_permissions(root.path().join("run"), std::fs::Permissions::from_mode(run_mode)).expect("mode");
            std::fs::set_permissions(root.path().join("state"), std::fs::Permissions::from_mode(state_mode))
                .expect("mode");
            assert!(Helper::start(Arc::clone(&fake), paths(root.path())).is_err(), "{what}");
        }
        let root = tempfile::tempdir().expect("dir");
        std::fs::create_dir(root.path().join("state")).expect("state");
        std::fs::set_permissions(root.path().join("state"), std::fs::Permissions::from_mode(0o700)).expect("mode");
        std::fs::write(root.path().join("state").join(RECORD), "not json").expect("record");
        assert!(Helper::start(Arc::clone(&fake), paths(root.path())).is_err(), "a record that cannot be read");
    }

    #[test]
    fn a_date_is_what_tmutil_prints() {
        assert!(is_date("2026-12-07-103045"));
        for bad in
            ["", "2026-12-07", "2026-12-07-10304", "2026-12-07-10304a", "2026/12/07-103045", "../../etc/passwd--"]
        {
            assert!(!is_date(bad), "{bad}");
        }
    }
}
