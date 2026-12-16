//! The form `config.json` chooses: two key holders and a dialog program. Against the doubles of this crate
//! everywhere, and on a Mac against the key holder built with its fake and the dialog program built without a
//! window (`mac/`). Nothing here starts the real holder or a window.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use p_act::Request;
use p_act::exchange::PledgeReason;
use p_act::peer::own_uid;
use p_act::rating::Rating;
use p_act::sign::ApprovalKind;
use serde_json::json;

use crate::approvals::{OneStep, one_step};
use crate::approvals_tests::{INTERNAL, Lab, Material, approval, dialogs, hold, refusal};
use crate::config::Config as Settings;
use crate::control::Client;
use crate::dialog::{Description, Dialogs, Outcome, Wait};
use crate::dialog_process::{GRACE, on_clock};
use crate::holder::{KeyType, Protection};
use crate::holder_double::{Script, ScriptedHolder, Step};
use crate::holders::Holders;
use crate::paths::Paths;
use crate::policy::Admission;
use crate::serve::{self, Owner, choose};
use crate::shared::KeyMeta;
use crate::testing::guard::{HANG_GUARD, holds};
use crate::testing::{Rig, TestDir};
use crate::ticks::Hand;

/// Dialogs a test replaces while pledge runs.
struct Switch(Mutex<Arc<dyn Dialogs>>);

impl Switch {
    fn to(&self, dialogs: Arc<dyn Dialogs>) {
        *self.0.lock().expect("lock") = dialogs;
    }

    fn now(&self) -> Arc<dyn Dialogs> {
        Arc::clone(&self.0.lock().expect("lock"))
    }
}

impl Dialogs for Switch {
    fn ask_admission(&self, program: &str, what: &Description, general: bool, wait: &Wait<'_>) -> Outcome<Admission> {
        self.now().ask_admission(program, what, general, wait)
    }
    fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.now().presence(program, what, wait)
    }
    fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool> {
        self.now().confirm(question, wait)
    }
    fn go_on(&self, question: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.now().go_on(question, what, wait)
    }
    fn answers_by_click(&self) -> bool {
        self.now().answers_by_click()
    }
    fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        self.now().show_request(what, wait, shown)
    }
    fn tell(&self, text: &str) {
        self.now().tell(text);
    }
}

/// A lab on `holders`, whose dialogs are what `asked_with` makes of the scripted ones, with four P-256 keys.
fn lab_on(holders: Holders, asked_with: impl FnOnce(Arc<crate::dialog::Scripted>) -> Arc<dyn Dialogs>) -> Lab {
    let material = Material::new();
    let rig = Rig::with_holders(holders, asked_with, true, Lab::settings(&material, json!({})));
    Lab::keyed(rig, material, |_| KeyType::EcdsaP256)
}

/// The purposes of the keys the holder of `protection` lists itself, sorted.
fn held(lab: &Lab, protection: Protection) -> Vec<String> {
    let listed = lab.rig.shared.holders.of(protection).lock().expect("holder").list().expect("list");
    let mut purposes: Vec<String> =
        listed.iter().map(|key| serde_json::from_slice::<KeyMeta>(&key.meta).expect("meta").purpose).collect();
    purposes.sort();
    purposes
}

#[track_caller]
fn eventually(what: &str, f: impl FnMut() -> bool) {
    holds(what, f);
}

#[test]
fn a_key_is_with_the_holder_of_its_protection_and_a_prompt_that_waits_holds_up_no_key_that_does_not_ask() {
    let (asking, asked) = ScriptedHolder::new();
    let (quiet, never_asked) = ScriptedHolder::new();
    let mut lab = lab_on(Holders::two(Box::new(asking), Box::new(quiet)), |scripted| scripted);
    assert_eq!(held(&lab, Protection::Presence), ["confirmed", "delegation"]);
    assert_eq!(held(&lab, Protection::None), ["automatic", "connection"]);
    asked.push(Step::Yes);
    let agent = lab.default_agent();
    // A confirmed approval waits for its touch.
    asked.push(Step::Hold);
    lab.rig.dialogs.push(hold());
    let (waiting, waiting_sig) = lab.make(&agent, &["a=1"], INTERNAL);
    let mut first = lab.connect();
    first.submit(&waiting, &waiting_sig);
    eventually("the prompt of the confirmed key is up", || asked.prompts().len() == 2);
    // Meanwhile an automatic approval is signed, by the other holder.
    let (harmless, sig) = lab.make(&agent, &["a=2"], Rating::HARMLESS);
    let answer = lab.connect().ask(&harmless, &sig);
    assert_eq!(lab.verifies(&harmless, approval(&answer)), ApprovalKind::Automatic);
    assert!(never_asked.prompts().is_empty(), "the holder of the keys that do not ask raised a prompt");
    first.cancel(&waiting);
}

#[test]
fn two_holders_each_give_only_the_keys_of_their_own_protection() {
    use crate::holder::{KeyHolder as _, KeyPurpose};
    // As on a Mac, where both processes see every item of the keychain: each lists a key of the other kind too.
    let (mut asking, _) = ScriptedHolder::new();
    let (mut quiet, _) = ScriptedHolder::new();
    for holder in [&mut asking, &mut quiet] {
        holder.create(KeyType::EcdsaP256, b"{}", Protection::Presence, KeyPurpose::Confirmed).expect("create");
        holder.create(KeyType::EcdsaP256, b"{}", Protection::None, KeyPurpose::Automatic).expect("create");
    }
    let holders = Holders::two(Box::new(asking), Box::new(quiet));
    let listed = holders.list().expect("list");
    let own_kind = |protection| {
        let holder = holders.of(protection).lock().expect("holder").list().expect("list");
        holder.into_iter().filter(|key| key.protection == protection).collect::<Vec<_>>()
    };
    assert_eq!(listed, [own_kind(Protection::Presence), own_kind(Protection::None)].concat());
    assert_eq!(listed.len(), 2);
}

/// The config `serve::run` hands to `choose`, with the socket directory as `run` has made it by then: a holder is
/// started in a directory below it, and `choose` does not make it.
fn serve_config(dir: &TestDir, dialogs: Arc<dyn Dialogs>, program_owner: Owner) -> serve::Config {
    let paths = Paths { state: dir.path().join("state"), sockets: dir.path().join("run") };
    crate::paths::ensure_socket_dir(&paths.sockets, false).expect("the socket directory");
    serve::Config {
        paths,
        holder_program: PathBuf::from("/nonexistent/pledge"),
        known_hosts: Vec::new(),
        dialogs,
        program_owner,
    }
}

fn naming(holder: &Path, dialog: Option<&Path>) -> Settings {
    Settings { key_holder: Some(holder.to_owned()), dialog: dialog.map(Path::to_owned), ..Settings::default() }
}

#[test]
fn a_form_that_is_named_and_cannot_be_started_is_refused_and_keys_in_files_never_take_its_place() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TestDir::new("form-refused");
    // A program the person can change: a script of the test's own, not a copy of a program of the system (a Mac ends such a
    // copy at its start).
    let own = dir.path().join("pledge-key-holder");
    std::fs::write(&own, "#!/bin/sh\nexit 0\n").expect("write");
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let silent = Path::new("/usr/bin/true");
    let mut cases = vec![
        ("there is no such program", naming(Path::new("/nonexistent/pledge-key-holder"), None), "cannot be found"),
        ("it speaks no protocol", naming(silent, None), "speaks no version"),
        ("the dialog is no program", naming(silent, Some(Path::new("/usr/bin"))), "dialog in config.json"),
        ("the dialog is not there", naming(silent, Some(Path::new("/nonexistent/dialog"))), "dialog in config.json"),
    ];
    // A release's pledge: the built-in holder and dialog, and a dialog that is not there stops the start at once.
    let built_in = crate::package_form::Fixed {
        holder: "org.example.pledge.holder".into(),
        dialog: PathBuf::from("/nonexistent/pledge-dialog"),
    };
    let release = crate::package_form::apply(Settings::default(), &built_in).expect("applies");
    cases.push(("the release's dialog is not there", release, "dialog program built into this pledge"));
    if own_uid() != 0 {
        cases.push(("the person can change it", naming(&own, None), "not by root"));
        cases.push(("the person can change the dialog", naming(silent, Some(&own)), "not by root"));
    }
    if !cfg!(target_os = "macos") {
        let service = Settings { key_holder_service: Some("org.example.pledge.holder".into()), ..Settings::default() };
        cases.push(("there is no service but on a Mac", service, "key_holder_service in config.json"));
    }
    for (what, settings, words) in cases {
        let nobody: Arc<dyn Dialogs> = Arc::new(crate::dialog::Scripted::new([]));
        let Err(error) = choose(&settings, &serve_config(&dir, nobody, Owner::Root)) else { panic!("{what}: started") };
        assert!(error.to_string().contains(words), "{what}: {error}");
        assert!(!dir.path().join("state").exists(), "{what}: the holder in files was started");
    }
}

/// One request in one step, by hand: a holder double that asks, and dialogs a test names for each try.
struct Trap {
    lab: Lab,
    script: Script,
    switch: Arc<Switch>,
    request: Request,
}

impl Trap {
    fn new() -> Self {
        let (holder, script) = ScriptedHolder::new();
        let mut switch = None;
        let mut lab = lab_on(Holders::one(Box::new(holder)), |scripted| {
            let all: Arc<dyn Dialogs> = scripted;
            let made = Arc::new(Switch(Mutex::new(all)));
            switch = Some(Arc::clone(&made));
            made
        });
        script.push(Step::Yes);
        let agent = lab.default_agent();
        let (request, _) = lab.make(&agent, &[], INTERNAL);
        Self { lab, script, switch: switch.expect("made"), request }
    }

    /// The dialogs beside a dialog program: the scripted ones.
    fn rest(&self) -> Arc<dyn Dialogs> {
        self.lab.rig.dialogs.clone()
    }

    /// The request in one step, shown by `program` with `arguments`, with a holder that would answer a prompt with
    /// `step`: how it ended, how many prompts were raised, and how many answers no prompt came for.
    ///
    /// The dialog program's time to show a window and to close one runs on a clock the test moves only once it may
    /// pass: from the start where no window is to come (`no_window`), else once the prompt is raised, which pledge
    /// raises with a window that is up. A program that is slow to start never runs out of it.
    fn run(
        &self,
        (program, arguments): (&Path, &[&'static str]),
        what: &Description,
        step: Step,
        no_window: bool,
    ) -> (OneStep, usize, usize) {
        let hand = Hand::new();
        self.switch.to(Arc::new(on_clock(program.to_path_buf(), arguments, hand.ticks(), self.rest())));
        let before = self.script.prompts().len();
        self.script.push(step);
        let shared = &self.lab.rig.shared;
        let key = shared.key_with_purpose("confirmed").expect("key");
        let long = || HANG_GUARD * 1000;
        let over = AtomicBool::new(false);
        let ended = std::thread::scope(|scope| {
            scope.spawn(|| {
                holds("the request in one step ends", || {
                    if no_window || self.script.prompts().len() > before {
                        hand.advance(GRACE);
                    }
                    over.load(Ordering::SeqCst)
                });
            });
            let ended = one_step(shared, &key, &key.blob, &self.request, what, &long, &|| false);
            over.store(true, Ordering::SeqCst);
            ended
        });
        (ended, self.script.prompts().len() - before, self.script.take_unasked())
    }
}

fn what(title: &str) -> Description {
    Description { title: title.into(), fields: vec![("action", "restart".into())] }
}

/// What a dialog program writes when its window is up.
const SHOWING: &str = r"printf '\000\000\000\005\003\000\000\000\002'";

#[test]
fn no_touch_approves_a_request_whose_dialog_died_or_never_said_that_it_shows() {
    let trap = Trap::new();
    // A shell stands in for the dialog program. One that stays keeps its output open (descriptor 3) while it takes what
    // pledge writes. The holder would say yes at once: it is never asked.
    for (how, script) in [
        ("it dies", "exit 3"),
        ("it never says that it shows", "exec /bin/cat 3>&1 >/dev/null"),
        ("it says what the page does not know", r"printf '\000\000\000\001\011'; exec /bin/cat 3>&1 >/dev/null"),
    ] {
        let shell: (&Path, &[&'static str]) = (Path::new("/bin/sh"), &["-c", script]);
        let (ended, prompts, unasked) = trap.run(shell, &what("a request"), Step::Yes, true);
        assert!(matches!(ended, OneStep::Failed(_)), "{how}: {ended:?}");
        assert_eq!((prompts, unasked), (0, 1), "{how}: a prompt was raised without the dialog");
    }
    // Up, then gone: the prompt that was raised with it is stopped. The window goes when the test says so, which is
    // once the prompt is up.
    let dir = TestDir::new("window-gone");
    let go = dir.path().join("go");
    let path = std::ffi::CString::new(go.as_os_str().as_encoded_bytes()).expect("a path");
    // SAFETY: a call with a path that ends in a nul byte and a mode.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0, "a pipe with a name");
    let gone: &'static str = Box::leak(format!("{SHOWING}; read _ < '{}'; exit 3", go.display()).into_boxed_str());
    let raised = trap.script.clone();
    let before = raised.prompts().len();
    let told = std::thread::spawn(move || {
        holds("the prompt is raised", || raised.prompts().len() > before);
        std::fs::write(go, "go\n").expect("the window reads it");
    });
    let (ended, prompts, unasked) =
        trap.run((Path::new("/bin/sh"), &["-c", gone]), &what("a request"), Step::Hold, false);
    told.join().expect("told");
    assert!(matches!(ended, OneStep::Failed(_)), "{ended:?}");
    assert_eq!((prompts, unasked), (1, 0), "the prompt comes with the dialog");
    // Up and staying: the touch is the yes.
    let stays: &'static str = Box::leak(format!("{SHOWING}; exec /bin/cat 3>&1 >/dev/null").into_boxed_str());
    let (ended, prompts, _) = trap.run((Path::new("/bin/sh"), &["-c", stays]), &what("a request"), Step::Yes, false);
    assert!(matches!(ended, OneStep::Signed(_)), "{ended:?}");
    assert_eq!(prompts, 1);
}

/// Dialogs that note which of the two ways a question was asked in, over the scripted ones.
struct Noting {
    scripted: Arc<crate::dialog::Scripted>,
    asked: Arc<Mutex<Vec<&'static str>>>,
}

impl Dialogs for Noting {
    fn ask_admission(&self, program: &str, what: &Description, general: bool, wait: &Wait<'_>) -> Outcome<Admission> {
        self.scripted.ask_admission(program, what, general, wait)
    }
    fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.scripted.presence(program, what, wait)
    }
    fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool> {
        self.asked.lock().expect("lock").push("confirm");
        self.scripted.confirm(question, wait)
    }
    fn go_on(&self, question: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.asked.lock().expect("lock").push("go on");
        assert!(what.fields.iter().any(|(label, _)| *label == "groups"), "the window's lines: {what:?}");
        assert!(question.starts_with("start an agent for "), "{question}");
        self.scripted.confirm(question, wait)
    }
    fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        self.scripted.show_request(what, wait, shown)
    }
    fn tell(&self, text: &str) {
        self.scripted.tell(text);
    }
}

#[test]
fn a_delegation_is_asked_as_the_step_before_a_touch_only_where_its_key_asks_for_one() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let noting = |asked: &Arc<Mutex<Vec<&'static str>>>| {
        let asked = Arc::clone(asked);
        move |scripted| -> Arc<dyn Dialogs> { Arc::new(Noting { scripted, asked }) }
    };
    // The delegation key asks: the question is the step before its touch, which then follows.
    let (asking, touches) = ScriptedHolder::new();
    let (quiet, _) = ScriptedHolder::new();
    let mut lab = lab_on(Holders::two(Box::new(asking), Box::new(quiet)), noting(&asked));
    touches.push(Step::Yes);
    lab.default_agent();
    assert_eq!(*asked.lock().expect("lock"), ["go on"]);
    assert_eq!(touches.prompts().len(), 1, "then the delegation key's own prompt");
    // Keys in files: nothing is a touch, and the question is the check.
    asked.lock().expect("lock").clear();
    let dir = TestDir::new("files-form");
    let files = Holders::one(Box::new(crate::testing::holder_in_thread(dir.path()).0));
    let mut lab = lab_on(files, noting(&asked));
    lab.default_agent();
    assert_eq!(*asked.lock().expect("lock"), ["confirm"]);
}

#[test]
fn a_key_that_ended_is_shown_as_ended_never_offered_and_never_asked_for_again() {
    let (holder, script) = ScriptedHolder::new();
    let mut lab = Lab::holding(Box::new(holder));
    script.push(Step::Yes);
    let agent = lab.default_agent();
    // The hardware no longer signs with the confirmed key: the holder says so at the prompt.
    script.push(Step::KeyGone);
    lab.rig.dialogs.push(hold());
    let (request, sig) = lab.make(&agent, &["a=1"], INTERNAL);
    assert_eq!(refusal(&lab.connect().ask(&request, &sig)), PledgeReason::Unavailable);
    let (asked, prompts) = (dialogs(&lab), script.prompts().len());
    // From then on nobody is asked and the holder is not called.
    let (request, sig) = lab.make(&agent, &["a=2"], INTERNAL);
    assert_eq!(refusal(&lab.connect().ask(&request, &sig)), PledgeReason::Unavailable);
    assert_eq!((dialogs(&lab), script.prompts().len()), (asked, prompts));
    assert!(lab.entries()[1]["why"].as_str().is_some_and(|why| why.contains("has ended")), "{}", lab.entries()[1]);
    let shared = &lab.rig.shared;
    let key = shared.key_with_purpose("confirmed").expect("still listed");
    let wait = Wait::up_to(HANG_GUARD);
    let ask = crate::holder::Ask { words: "sign", wait: &wait };
    assert_eq!(shared.sign(&key.blob, b"data", &ask), crate::holder::Ending::KeyEnded);
    assert_eq!(script.prompts().len(), prompts, "the holder was asked for a key that ended");
    // `pledge keys list` says so.
    let (client, server) = std::os::unix::net::UnixStream::pair().expect("pair");
    let serving = Arc::clone(shared);
    std::thread::spawn(move || crate::control::serve(&serving, server));
    let listed = Client::from_stream(client).call("keys.list", json!({})).expect("keys.list");
    let line = |purpose: &str| {
        let keys = listed["keys"].as_array().expect("keys");
        let key = keys.iter().find(|key| key["purpose"] == purpose).expect("listed");
        (key["protection"].as_str().map(str::to_owned), key["ended"] == true, key["own"] == true)
    };
    assert_eq!(line("confirmed"), (Some("presence".into()), true, true));
    assert_eq!(line("automatic"), (Some("none".into()), false, true));
    // In the text the key's line is what it was, and the line under it says how the key stands.
    let text = crate::cli::keys_text(&listed);
    let lines: Vec<&str> = text.lines().collect();
    let under = |purpose: &str| {
        let at = lines.iter().position(|line| line.starts_with(purpose)).expect("a line");
        assert_eq!(lines[at].split_whitespace().nth(2), Some("ssh-ed25519"), "{text}");
        lines[at + 1]
    };
    assert_eq!((under("confirmed"), under("automatic")), ("        presence, ended", "        none, usable"));
}

#[cfg(target_os = "macos")]
mod swift {
    use super::*;
    use crate::approvals_tests::shown;

    /// The key holder with its fake and the dialog program without a window, where both are built.
    fn programs() -> Option<(PathBuf, PathBuf)> {
        Some((crate::holder::mac_tests::program()?, crate::dialog_process::tests::swift::scripted()?))
    }

    /// The dialogs `config.json` chose, with the one step the scripted dialog program cannot take by itself: the
    /// delegation key asks, so `agents start` puts its question to the dialog program as a window with one button
    /// (`go_on`), and the scripted program answers by the last word of the title, in brackets, holding where there is
    /// none (the person's name, a login, cannot carry one). The question is shown with the press of its button added
    /// to the title; every other question is put as it comes.
    struct Presses(Arc<dyn Dialogs>);

    impl Dialogs for Presses {
        fn ask_admission(
            &self,
            program: &str,
            what: &Description,
            general: bool,
            wait: &Wait<'_>,
        ) -> Outcome<Admission> {
            self.0.ask_admission(program, what, general, wait)
        }
        fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
            self.0.presence(program, what, wait)
        }
        fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool> {
            self.0.confirm(question, wait)
        }
        fn go_on(&self, question: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
            let pressed = Description { title: format!("{} [choose 0]", what.title), fields: what.fields.clone() };
            self.0.go_on(question, &pressed, wait)
        }
        fn answers_by_click(&self) -> bool {
            self.0.answers_by_click()
        }
        fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
            self.0.show_request(what, wait, shown)
        }
        fn tell(&self, text: &str) {
            self.0.tell(text);
        }
    }

    /// The two holders and the dialogs that `config.json` would choose, for programs of this account's own
    /// making, and the scripted dialogs that stand in for pledge's terminal.
    fn chosen(holder: &Path, dialog: &Path) -> Lab {
        let dir = TestDir::new("form");
        let nobody: Arc<dyn Dialogs> = Arc::new(crate::dialog::Scripted::new([]));
        let terminal = Arc::new(Switch(Mutex::new(nobody)));
        let config = serve_config(&dir, terminal.clone(), Owner::RootOr(own_uid()));
        let chosen = choose(&naming(holder, Some(dialog)), &config).expect("the form starts");
        assert_eq!(chosen.form, "holder");
        assert!(!dir.path().join("state").exists(), "no holder in files beside it");
        lab_on(chosen.holders, |scripted| {
            terminal.to(scripted);
            Arc::new(Presses(chosen.dialogs))
        })
    }

    #[test]
    fn one_approval_goes_from_the_request_to_the_signature_through_the_swift_holders_and_the_dialog_in_one_step() {
        let Some((holder, dialog)) = programs() else { return };
        let mut lab = chosen(&holder, &dialog);
        // Each process holds the keys of its kind: the fake keeps its keys in its own memory.
        assert_eq!(held(&lab, Protection::Presence), ["confirmed", "delegation"]);
        assert_eq!(held(&lab, Protection::None), ["automatic", "connection"]);
        for key in lab.rig.shared.keys.read().expect("keys").iter() {
            assert!(key.own && key.public_line().starts_with("ecdsa-sha2-nistp256 "), "{}", key.public_line());
        }
        // The question of `agents start` is the dialog program's (the delegation key asks); the delegation key's prompt
        // follows it.
        let agent = lab.default_agent();
        // The request is shown by the dialog program, which holds; the fake's prompt is answered with yes.
        let (request, sig) = lab.make(&agent, &["pid=4711"], INTERNAL);
        let answer = lab.connect().ask(&request, &sig);
        assert_eq!(lab.verifies(&request, approval(&answer)), ApprovalKind::Confirmed);
        assert_eq!(lab.entries()[0]["key"], "confirmed");
        assert_eq!(shown(&lab), Vec::<String>::new(), "the request was asked on the terminal");
        // And one that asks nobody, by the other process.
        let (harmless, sig) = lab.make(&agent, &[], Rating::HARMLESS);
        let answer = lab.connect().ask(&harmless, &sig);
        assert_eq!(lab.verifies(&harmless, approval(&answer)), ApprovalKind::Automatic);
    }

    #[test]
    fn no_touch_approves_a_request_whose_swift_dialog_died_or_never_said_that_it_shows() {
        let Some((_, dialog)) = programs() else { return };
        let trap = Trap::new();
        let program: (&Path, &[&'static str]) = (&dialog, &[]);
        for step in ["die", "mute", "no such step"] {
            let (ended, prompts, unasked) = trap.run(program, &what(&format!("a request [{step}]")), Step::Yes, true);
            assert!(matches!(ended, OneStep::Failed(_)), "{step}: {ended:?}");
            assert_eq!((prompts, unasked), (0, 1), "{step}: a prompt was raised without the dialog");
        }
        // It says that it shows and is gone at once: whether or not the prompt came up, nothing is signed.
        let (ended, prompts, unasked) = trap.run(program, &what("a request [die-shown]"), Step::Hold, false);
        assert!(matches!(ended, OneStep::Failed(_)), "{ended:?}");
        assert_eq!(prompts + unasked, 1);
        let (ended, ..) = trap.run(program, &what("a request [hold]"), Step::Yes, false);
        assert!(matches!(ended, OneStep::Signed(_)), "{ended:?}");
    }
}
