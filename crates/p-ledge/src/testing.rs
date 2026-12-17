//! Helpers for the tests of this crate.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

pub(crate) mod guard;
mod short_dir;

/// A fresh directory, private to its test and removed when dropped. Where it lies, and why its path is short:
/// [`short_dir`].
pub struct TestDir(PathBuf);

impl TestDir {
    /// A new empty directory named after `name`.
    ///
    /// # Panics
    ///
    /// If no directory can be made.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self(short_dir::make("pl", name))
    }

    /// The directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::short_dir::{ROOM_BELOW, SOCKET_PATH_MAX, under};

    #[test]
    fn a_tests_directory_leaves_room_for_the_issuing_socket_whatever_the_temporary_directory_is() {
        let issuing = "work/issue-0123456789abcdef/issue.sock";
        // A person's session on a Mac has 49 characters; the others are short, or longer than it.
        let mac = format!("/var/folders/xx/{}/T/", "x".repeat(30));
        let (longer, longest) = (format!("{mac}{}/", "y".repeat(10)), format!("/{}", "z".repeat(200)));
        let name = "a-name-that-is-longer-than-the-room-any-of-them-leaves";
        let short = ["/tmp", "/tmp/claude", "/tmp/pb.a1B2c3", "/var/tmp/"];
        let long = [mac.as_str(), longer.as_str(), longest.as_str()];
        let mut taken = Vec::new();
        for base in short.into_iter().chain(long) {
            for (n, name) in [(0, "conn"), (4_000_000, name)] {
                let Some(dir) = under(Path::new(base), "pl-it", 99_999, n, name) else { continue };
                let socket = dir.join(issuing);
                assert!(socket.as_os_str().len() <= SOCKET_PATH_MAX, "{}", socket.display());
                assert!(dir.as_os_str().len() + ROOM_BELOW <= SOCKET_PATH_MAX, "{}", dir.display());
                let unique = dir.strip_prefix(base).expect("under the base").to_string_lossy().into_owned();
                assert!(unique.starts_with(&format!("pl-it-99999-{n}")) && !unique.contains('/'), "{unique}");
                taken.push(base);
            }
        }
        taken.dedup();
        assert_eq!(taken, short, "a long one is not taken: the directory goes under a short one");
        let whole = under(Path::new("/tmp"), "pl", 1_234_567, 3, "conn");
        assert_eq!(whole.as_deref(), Some(Path::new("/tmp/pl-34567-3-conn")), "a name that fits is kept whole");
    }
}

/// Writes a settings file the way pledge's rules want one: mode 0600, whatever the umask says.
#[cfg(test)]
pub(crate) fn write_settings(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).expect("write settings");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("chmod settings");
}

/// Runs the named tests of this binary in a child process under `umask 002` (what a system account or a
/// shared-group setup often has), where a file made by `fs::write` is 0664. A process-wide umask in
/// the test process itself would disturb the tests running beside it.
#[cfg(test)]
pub(crate) fn run_under_umask_002(tests: &[&str]) {
    let exe = std::env::current_exe().expect("exe");
    let mut args: Vec<String> =
        vec!["-c".into(), "umask 002; exec \"$0\" --test-threads=1 --exact \"$@\"".into(), exe.display().to_string()];
    args.extend(tests.iter().map(|t| (*t).to_owned()));
    let out = std::process::Command::new("sh").args(&args).env("PLEDGE_UMASK_CHILD", "1").output().expect("sh");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "under umask 002: {text}");
    assert!(text.contains(&format!("{} passed", tests.len())), "every test ran: {text}");
}

#[cfg(test)]
pub(crate) use rig::Rig;

/// Counts from now on every signature `shared`'s key holder makes; returns the counter.
#[cfg(test)]
pub(crate) fn count_signatures(shared: &crate::shared::Shared) -> std::sync::Arc<AtomicU32> {
    use crate::holder::{Ask, Ending, Failure, HeldKey, KeyHolder, KeyPurpose, KeyType, Protection};
    struct Counting(Box<dyn KeyHolder>, std::sync::Arc<AtomicU32>);
    impl KeyHolder for Counting {
        fn asks(&self) -> bool {
            self.0.asks()
        }
        fn list(&mut self) -> crate::error::Result<Vec<HeldKey>> {
            self.0.list()
        }
        fn sign(&mut self, blob: &[u8], data: &[u8], ask: &Ask<'_>) -> Ending<Vec<u8>> {
            self.1.fetch_add(1, Ordering::SeqCst);
            self.0.sign(blob, data, ask)
        }
        fn check(&mut self, ask: &Ask<'_>) -> Ending<()> {
            self.0.check(ask)
        }
        fn create(
            &mut self,
            key_type: KeyType,
            meta: &[u8],
            protection: Protection,
            purpose: KeyPurpose,
        ) -> crate::error::Result<Vec<u8>> {
            self.0.create(key_type, meta, protection, purpose)
        }
        fn retire(&mut self, blob: &[u8], ask: &Ask<'_>) -> Ending<()> {
            self.0.retire(blob, ask)
        }
    }
    struct Gone;
    impl KeyHolder for Gone {
        fn asks(&self) -> bool {
            false
        }
        fn list(&mut self) -> crate::error::Result<Vec<HeldKey>> {
            Err(crate::error::Error::Holder("gone".into()))
        }
        fn sign(&mut self, _: &[u8], _: &[u8], _: &Ask<'_>) -> Ending<Vec<u8>> {
            Ending::Failed(Failure::holder("gone"))
        }
        fn check(&mut self, _: &Ask<'_>) -> Ending<()> {
            Ending::Failed(Failure::holder("gone"))
        }
        fn create(&mut self, _: KeyType, _: &[u8], _: Protection, _: KeyPurpose) -> crate::error::Result<Vec<u8>> {
            Err(crate::error::Error::Holder("gone".into()))
        }
        fn retire(&mut self, _: &[u8], _: &Ask<'_>) -> Ending<()> {
            Ending::Failed(Failure::holder("gone"))
        }
    }
    let count = std::sync::Arc::new(AtomicU32::new(0));
    let mut holder = shared.holders.of(Protection::None).lock().expect("holder");
    let inner = std::mem::replace(&mut *holder, Box::new(Gone));
    *holder = Box::new(Counting(inner, std::sync::Arc::clone(&count)));
    count
}

/// A point a thread of pledge stops at while the gate is closed; the test sees how many stand there.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct Gate(std::sync::Arc<(std::sync::Mutex<GateState>, std::sync::Condvar)>);

#[cfg(test)]
#[derive(Default)]
pub(crate) struct GateState {
    closed: bool,
    waiting: usize,
}

#[cfg(test)]
impl Gate {
    fn state(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.0.0.lock().expect("gate")
    }

    pub(crate) fn close(&self) {
        self.state().closed = true;
    }

    pub(crate) fn open(&self) {
        self.state().closed = false;
        self.0.1.notify_all();
    }

    /// Called by pledge's thread: returns once the gate is open.
    pub(crate) fn pass(&self) {
        let mut state = self.state();
        state.waiting += 1;
        self.0.1.notify_all();
        while state.closed {
            state = self.0.1.wait(state).expect("gate");
        }
        state.waiting -= 1;
    }

    /// Waits until `n` threads stand at the gate, under the hang guard.
    pub(crate) fn wait_for(&self, n: usize) {
        let (state, timeout) =
            self.0.1.wait_timeout_while(self.state(), guard::HANG_GUARD, |s| s.waiting < n).expect("gate");
        assert!(!timeout.timed_out() || state.waiting >= n, "{} at the gate, not {n}", state.waiting);
    }
}

/// A client of [`serve_holder`](crate::holder::serve_holder) running in a thread on the keys in `keys`, and that
/// thread. One pipe per direction, as the child holder has: dropping the client ends the thread, and the thread's
/// end ends the client's reader.
pub(crate) fn holder_in_thread(
    keys: &Path,
) -> (crate::holder::HolderClient<std::io::PipeWriter>, std::thread::JoinHandle<crate::error::Result<()>>) {
    let (input, requests) = std::io::pipe().expect("pipe");
    let (replies, output) = std::io::pipe().expect("pipe");
    let store = crate::holder::KeyStore::open(keys).expect("store");
    let holder = std::thread::spawn(move || crate::holder::serve_holder(store, input, output));
    let client = crate::holder::HolderClient::new(replies, requests).expect("version agreed");
    (client, holder)
}

/// A complete `Shared` with an in-process key holder, scripted dialogs and a
/// real record in a temporary directory.
#[cfg(test)]
mod rig {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::thread;

    use p_act::Timestamp;
    use serde_json::Value;

    use super::TestDir;
    use crate::agent_conn::serve;
    use crate::dialog::{Answer, Outcome, Scripted};
    use crate::holder::{KeyHolder, KeyType};
    use crate::holders::Holders;
    use crate::record::{Record, read_and_verify};
    use crate::shared::{KeyMeta, Parts, Shared};

    pub const NOW: i64 = 1_800_000_000;

    /// The machine of a rig: no Mac, wherever the test runs.
    struct NoMac;

    impl crate::vpn_profile::Host for NoMac {
        fn writes_profiles(&self) -> bool {
            false
        }

        fn ipsec_trusts(&self, _: &std::path::Path) -> Result<bool, String> {
            Err("a test's machine is no Mac".into())
        }

        fn trust_for_ipsec(&self, _: &std::path::Path) -> Result<(), String> {
            Err("a test's machine is no Mac".into())
        }

        fn open(&self, _: &std::path::Path) -> Result<(), String> {
            Err("a test's machine is no Mac".into())
        }

        fn macos_major(&self) -> Option<u32> {
            None
        }
    }

    pub struct Rig {
        pub shared: Arc<Shared>,
        pub dialogs: Arc<Scripted>,
        pub dir: TestDir,
        live: bool,
        stands_at: Arc<std::sync::atomic::AtomicI64>,
    }

    impl Rig {
        /// A rig whose clock stands at [`NOW`].
        pub fn new(answers: impl IntoIterator<Item = Outcome<Answer>>) -> Self {
            Self::build(answers, false, |_| {}, None)
        }

        /// [`new`](Self::new), after `setup` has put files into the state directory.
        pub fn configured(
            answers: impl IntoIterator<Item = Outcome<Answer>>,
            setup: impl FnOnce(&std::path::Path),
        ) -> Self {
            Self::build(answers, false, setup, None)
        }

        /// [`new`](Self::new) with `holder` instead of the holder in files.
        pub fn with_holder(answers: impl IntoIterator<Item = Outcome<Answer>>, holder: Box<dyn KeyHolder>) -> Self {
            Self::build(answers, false, |_| {}, Some(Holders::one(holder)))
        }

        /// A rig with `holders`, and with what `dialogs` makes of the scripted dialogs as the dialogs pledge asks
        /// with; on the real clock if `live`.
        pub fn with_holders(
            holders: Holders,
            dialogs: impl FnOnce(Arc<Scripted>) -> Arc<dyn crate::dialog::Dialogs>,
            live: bool,
            setup: impl FnOnce(&std::path::Path),
        ) -> Self {
            let mut rig = Self::build([], live, setup, Some(holders));
            let asked_with = dialogs(Arc::clone(&rig.dialogs));
            Arc::get_mut(&mut rig.shared).expect("not shared yet").dialogs = asked_with;
            rig
        }

        /// A rig whose clock gives `first`, then one second more at each reading: every reading is later than the one before,
        /// so what an entry's time says is when it was read, in order.
        pub fn stepping(first: i64) -> Self {
            let mut rig = Self::build([], false, |_| {}, None);
            let counter = Arc::new(std::sync::atomic::AtomicI64::new(first));
            Arc::get_mut(&mut rig.shared).expect("not shared yet").clock = Box::new(move || {
                Timestamp::from_unix(counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst)).expect("time")
            });
            rig
        }

        /// A rig on the real clock (signatures are checked by `ssh-keygen`, which uses it),
        /// after `setup` has put files into the state directory.
        pub fn live(answers: impl IntoIterator<Item = Outcome<Answer>>, setup: impl FnOnce(&std::path::Path)) -> Self {
            Self::build(answers, true, setup, None)
        }

        /// [`live`](Self::live) with `holder` instead of the holder in files; a restart brings the holder in
        /// files back.
        pub fn live_with_holder(
            answers: impl IntoIterator<Item = Outcome<Answer>>,
            setup: impl FnOnce(&std::path::Path),
            holder: Box<dyn KeyHolder>,
        ) -> Self {
            Self::build(answers, true, setup, Some(Holders::one(holder)))
        }

        fn build(
            answers: impl IntoIterator<Item = Outcome<Answer>>,
            live: bool,
            setup: impl FnOnce(&std::path::Path),
            holder: Option<Holders>,
        ) -> Self {
            let dir = TestDir::new("conn");
            setup(dir.path());
            let dialogs = Arc::new(Scripted::new(answers));
            let stands_at = Arc::default();
            let shared = Self::shared_for(&dir, &dialogs, live, holder, &stands_at);
            Self { shared: Arc::new(shared), dialogs, dir, live, stands_at }
        }

        /// Stops pledge's clock at `unix`, for as long as the test says.
        pub fn clock_at(&self, unix: i64) {
            self.stands_at.store(unix, std::sync::atomic::Ordering::SeqCst);
        }

        /// What [`clock_at`](Self::clock_at) sets, for a closure that moves the clock while a dialog is open.
        pub fn clock_hand(&self) -> Arc<std::sync::atomic::AtomicI64> {
            Arc::clone(&self.stands_at)
        }

        /// Lets pledge's clock go as it did before [`clock_at`](Self::clock_at).
        pub fn clock_goes(&self) {
            self.clock_at(0);
        }

        fn shared_for(
            dir: &TestDir,
            dialogs: &Arc<Scripted>,
            live: bool,
            holder: Option<Holders>,
            stands_at: &Arc<std::sync::atomic::AtomicI64>,
        ) -> Shared {
            let holders =
                holder.unwrap_or_else(|| Holders::one(Box::new(super::holder_in_thread(&dir.path().join("keys")).0)));
            let (record, _) =
                Record::open(&dir.path().join("record.jsonl"), crate::shared::system_clock()).expect("record");
            let mut shared = Shared::new(Parts {
                holders,
                record,
                dialogs: Arc::clone(dialogs) as Arc<dyn crate::dialog::Dialogs>,
                programs_file: dir.path().join("programs.json"),
                known_hosts: vec![dir.path().join("known_hosts")],
                state_dir: dir.path().to_owned(),
                work_dir: dir.path().join("work"),
                agent_socket: dir.path().join("a run/agent.sock"),
                form: "files",
            })
            .expect("shared");
            // No test reaches the programs of the machine it runs on, which on a Mac would change the person's trust
            // settings and hand them a profile: a test of that path puts its own stand-in here.
            shared.host = Box::new(NoMac);
            shared.ticks = dialogs.hand.ticks();
            let stands_at = Arc::clone(stands_at);
            shared.clock = Box::new(move || match stands_at.load(std::sync::atomic::Ordering::SeqCst) {
                0 if live => crate::shared::system_clock(),
                0 => Timestamp::from_unix(NOW).expect("time"),
                at => Timestamp::from_unix(at).expect("time"),
            });
            shared
        }

        /// Stops pledge and starts it again on the same files, as a restart does.
        pub fn restart(&mut self) {
            // Close the old record so that its lock is released.
            *self.shared.record.lock().expect("lock") = Record::failing();
            self.shared = Arc::new(Self::shared_for(&self.dir, &self.dialogs, self.live, None, &self.stands_at));
            self.shared.settle_lost();
        }

        pub fn key(&self, meta: KeyMeta) -> Vec<u8> {
            self.shared.create_key(KeyType::Ed25519, meta).expect("key").blob
        }

        pub fn shared_key(&self) -> Vec<u8> {
            self.key(KeyMeta {
                purpose: "shared".into(),
                program: None,
                use_: None,
                comment: "shared".into(),
                key_type: String::new(),
                created: String::new(),
            })
        }

        /// Connects as `program`; returns the connection's far end.
        pub fn connect(&self, program: &str) -> UnixStream {
            let (client, server) = UnixStream::pair().expect("pair");
            let shared = Arc::clone(&self.shared);
            let program = program.to_owned();
            thread::spawn(move || serve(&shared, server, Some(&program)));
            client
        }

        /// [`connect`](Self::connect) with what the person may answer about the program.
        pub fn connect_with(&self, program: &str, reach: crate::code_identity::Reach) -> UnixStream {
            let (client, server) = UnixStream::pair().expect("pair");
            let shared = Arc::clone(&self.shared);
            let program = program.to_owned();
            thread::spawn(move || crate::agent_conn::serve_with(&shared, server, Some(&program), reach));
            client
        }

        pub fn record(&self) -> Vec<Value> {
            let report = read_and_verify(&self.dir.path().join("record.jsonl")).expect("record");
            assert!(report.breaks.is_empty(), "{:?}", report.breaks);
            report.entries
        }

        pub fn shown(&self) -> Vec<String> {
            self.dialogs.shown.lock().expect("lock").clone()
        }
    }
}
