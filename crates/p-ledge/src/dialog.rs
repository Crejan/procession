//! Dialogs. One at a time, text only from what was checked, nothing
//! shortened or altered (`SPEC.md`, section 5; `doc/approvals.md`, R9).
//!
//! A dialog shows labelled fields, one per line, each exactly as it was
//! signed. A field cannot start another line (control characters were
//! refused before), so one field cannot pass for two. The development form
//! asks on the terminal of `pledge serve`: it prints the dialog on standard
//! output and reads the answer from standard input.

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, TryLockError};
use std::thread;
use std::time::Duration;

use crate::agent::binding::SessionBinding;
use crate::agent::known_hosts::HostName;
use crate::agent::sign_content::SignContent;
use crate::policy::Admission;

/// How a dialog ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome<T> {
    /// The person answered.
    Answer(T),
    /// Nobody answered in time.
    Timeout,
    /// The one who asked no longer wants an answer: the dialog was closed.
    Cancelled,
    /// There is nobody to ask (no terminal input).
    Unavailable,
}

impl<T> Outcome<T> {
    /// Goes on with the answer, or passes on what is not one.
    pub fn and_then<U>(self, next: impl FnOnce(T) -> Outcome<U>) -> Outcome<U> {
        match self {
            Self::Answer(answer) => next(answer),
            Self::Timeout => Outcome::Timeout,
            Self::Cancelled => Outcome::Cancelled,
            Self::Unavailable => Outcome::Unavailable,
        }
    }
}

/// How long a dialog may take, and whether it is still wanted. A dialog that
/// waits its turn behind another counts that wait against `timeout`.
pub struct Wait<'a> {
    /// The longest the dialog stays: for a request, until its deadline.
    pub timeout: Duration,
    /// Asked while the dialog waits or is open; `true` closes it.
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
}

impl Wait<'static> {
    /// A wait that is never cancelled.
    #[must_use]
    pub fn up_to(timeout: Duration) -> Self {
        Self { timeout, cancelled: &|| false }
    }
}

/// What a dialog shows: a title and labelled fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    /// What is being asked for.
    pub title: String,
    /// Label and value, each value exactly as it was signed.
    pub fields: Vec<(&'static str, String)>,
}

impl Description {
    /// The dialog's lines.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = format!("  {}\n", self.title);
        for (label, value) in &self.fields {
            text.push_str(&format!("    {label}: {value}\n"));
        }
        text
    }
}

/// What a signing request is, in the dialog's words, from the parsed data
/// and the host the SSH agent verified (or `None`).
#[must_use]
pub fn describe(content: &SignContent, verified: Option<&SessionBinding>, name: &HostName) -> Description {
    match content {
        SignContent::Sshsig(signature) => Description {
            title: "create an SSH signature".into(),
            fields: vec![("namespace", signature.namespace.clone())],
        },
        SignContent::Userauth(login) => {
            let host = match (verified, name) {
                (None, _) => "NOT verified: this login does not prove which host it is for".to_owned(),
                (Some(binding), HostName::Named(names)) => {
                    format!("{} ({}, verified)", names.join(", "), binding.host_key.fingerprint())
                }
                (Some(binding), HostName::HashedOnly) => {
                    format!("a known host ({}, verified)", binding.host_key.fingerprint())
                }
                (Some(binding), HostName::Unknown) => {
                    format!("an unknown host ({}, verified)", binding.host_key.fingerprint())
                }
            };
            Description { title: "sign in over SSH".into(), fields: vec![("user", login.user.clone()), ("host", host)] }
        }
    }
}

/// Asking the person. Implementations show one dialog at a time.
pub trait Dialogs: Send + Sync {
    /// An unknown program asks to use a key: block, decline once, admit once, or admit generally, which is offered
    /// where `general` (a program that cannot be admitted generally is only ever admitted once).
    fn ask_admission(&self, program: &str, what: &Description, general: bool, wait: &Wait<'_>) -> Outcome<Admission>;
    /// The presence check for one signature. In the development form it is
    /// a question; in the hardware form it is a touch.
    fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool>;
    /// A yes or no to `question`, for what the person asked pledge to do
    /// itself, or the presence check of an approval.
    fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool>;
    /// The step before a touch of the key holder's: `true` is only that the person goes on to it, never the yes.
    /// `question` is the terminal's words, `what` the same as a window shows it. Where the dialogs are the
    /// terminal's, it is the question on the terminal.
    fn go_on(&self, question: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        let _ = what;
        self.confirm(question, wait)
    }
    /// Whether the answers about a program are given with clicks in a window, which a program can send as well as
    /// a person, so that "admit generally" is followed by a touch of the key holder's and is not typed on a terminal.
    fn answers_by_click(&self) -> bool {
        false
    }
    /// A request from an agent: show it as it is and ask whether to approve.
    fn ask_request(&self, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.show_request(what, wait, &|| {})
    }
    /// [`ask_request`](Self::ask_request), telling when the request is on the screen: `shown` is called once, when
    /// every line of it is, and never for a dialog that could not be shown. Where a key's prompt is the yes, the
    /// prompt is raised only from then on.
    fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool>;
    /// Tells the person something; nothing is asked.
    fn tell(&self, text: &str);
}

/// Dialogs on a terminal: prompts to a writer, answers from lines read.
pub struct Terminal {
    lines: Mutex<Receiver<String>>,
    out: Mutex<Box<dyn Write + Send>>,
    interactive: bool,
    ticks: crate::ticks::Ticks,
}

impl Terminal {
    /// Dialogs on the terminal of this process.
    #[must_use]
    pub fn stdio() -> Self {
        // SAFETY: isatty only reads the descriptor's type.
        let interactive = unsafe { libc::isatty(0) } == 1;
        Self::new(std::io::stdin(), std::io::stdout(), interactive)
    }

    /// Dialogs that read lines from `input` and write to `output`. When
    /// `interactive`, lines typed while no dialog is open are discarded when
    /// the next one opens, so that a stray line cannot answer it.
    pub fn new<R: Read + Send + 'static, W: Write + Send + 'static>(input: R, output: W, interactive: bool) -> Self {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(input).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let ticks = crate::ticks::Ticks::default();
        Self { lines: Mutex::new(receiver), out: Mutex::new(Box::new(output)), interactive, ticks }
    }

    fn say(&self, text: &str) {
        if let Ok(mut out) = self.out.lock() {
            let _ = out.write_all(text.as_bytes());
            let _ = out.flush();
        }
    }

    /// Runs one dialog: waits its turn, shows `prompt`, and gives `body` a
    /// way to read the next answer line.
    fn dialog<T>(
        &self,
        wait: &Wait<'_>,
        prompt: &str,
        body: impl FnOnce(&dyn Fn(&str) -> Outcome<String>) -> Outcome<T>,
    ) -> Outcome<T> {
        const SLICE: Duration = Duration::from_millis(25);
        let until = self.ticks.now() + wait.timeout;
        let lines = loop {
            match self.lines.try_lock() {
                Ok(lines) => break lines,
                Err(TryLockError::Poisoned(_)) => return Outcome::Unavailable,
                Err(TryLockError::WouldBlock) => {
                    if (wait.cancelled)() {
                        return Outcome::Cancelled;
                    }
                    if self.ticks.now() >= until {
                        return Outcome::Timeout;
                    }
                    thread::sleep(SLICE);
                }
            }
        };
        if self.interactive {
            while lines.try_recv().is_ok() {}
        }
        self.say(prompt);
        let read = |again: &str| {
            if !again.is_empty() {
                self.say(again);
            }
            loop {
                if (wait.cancelled)() {
                    return Outcome::Cancelled;
                }
                let left = until.saturating_duration_since(self.ticks.now());
                if left.is_zero() {
                    return Outcome::Timeout;
                }
                match lines.recv_timeout(left.min(SLICE)) {
                    Ok(line) => return Outcome::Answer(line.trim().to_owned()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return Outcome::Unavailable,
                }
            }
        };
        let outcome = body(&read);
        match outcome {
            Outcome::Unavailable => {}
            Outcome::Timeout | Outcome::Cancelled => self.say("\n[closed]\n"),
            Outcome::Answer(_) => self.say("\n"),
        }
        outcome
    }
}

fn yes(answer: &str) -> Outcome<bool> {
    Outcome::Answer(matches!(answer, "y" | "yes"))
}

impl Dialogs for Terminal {
    fn ask_admission(&self, program: &str, what: &Description, _general: bool, wait: &Wait<'_>) -> Outcome<Admission> {
        let prompt = format!(
            "\npledge: an unknown program asks to use your SSH key\n  program: {program}\n{}\
             [b]lock, [d]ecline once (default), admit [o]nce, admit [g]enerally? ",
            what.render()
        );
        self.dialog(wait, &prompt, |read| {
            read("").and_then(|answer| match answer.as_str() {
                "b" => Outcome::Answer(Admission::Block),
                "o" => Outcome::Answer(Admission::AdmitOnce),
                "g" => read("Type the program's name to admit it: ").and_then(|typed| {
                    Outcome::Answer(if typed == program { Admission::AdmitGenerally } else { Admission::DeclineOnce })
                }),
                _ => Outcome::Answer(Admission::DeclineOnce),
            })
        })
    }

    fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        let prompt = format!(
            "\npledge: presence check\n  program: {program}\n{}Allow this one signature? [y/N] ",
            what.render()
        );
        self.dialog(wait, &prompt, |read| read("").and_then(|answer| yes(&answer)))
    }

    fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool> {
        let prompt = format!("\npledge: presence check\n  {question}\nAllow? [y/N] ");
        self.dialog(wait, &prompt, |read| read("").and_then(|answer| yes(&answer)))
    }

    fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        let prompt = format!("\npledge: a request\n{}Approve it? [y/N] ", what.render());
        self.dialog(wait, &prompt, |read| {
            shown();
            read("").and_then(|answer| yes(&answer))
        })
    }

    fn tell(&self, text: &str) {
        self.say(&format!("\npledge: {text}\n"));
    }
}

/// Dialogs answered from a script, for tests.
#[cfg(test)]
pub struct Scripted {
    answers: Mutex<std::collections::VecDeque<Outcome<Answer>>>,
    /// Every dialog that was shown: its text.
    pub shown: Mutex<Vec<String>>,
    /// Where a held dialog that was cancelled stops before it closes.
    closing: Mutex<Option<crate::testing::Gate>>,
    /// What happens once, while the next dialog is open.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// What happens once, after the next request's dialog was said to be shown and before it is answered.
    once_shown: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The clock a held dialog's time runs on: it stands until a test moves it.
    pub(crate) hand: crate::ticks::Hand,
    held: std::sync::atomic::AtomicUsize,
}

/// One scripted answer.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// To an admission question.
    Admission(Admission),
    /// To a presence check or a confirmation.
    Yes(bool),
    /// The dialog stays open until it is cancelled or its time is up on [`Scripted::hand`].
    Hold,
}

#[cfg(test)]
impl Scripted {
    pub fn new(answers: impl IntoIterator<Item = Outcome<Answer>>) -> Self {
        Self {
            answers: Mutex::new(answers.into_iter().collect()),
            shown: Mutex::new(Vec::new()),
            closing: Mutex::default(),
            meanwhile: Mutex::default(),
            once_shown: Mutex::default(),
            hand: crate::ticks::Hand::new(),
            held: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Runs `what` once the next request's dialog is shown, before it is answered.
    pub(crate) fn once_shown(&self, what: impl FnOnce() + Send + 'static) {
        *self.once_shown.lock().expect("lock") = Some(Box::new(what));
    }

    /// How many dialogs have been held so far, each with its time set: from then on moving the hand counts for it.
    pub(crate) fn held(&self) -> usize {
        self.held.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Runs `what` while the next dialog is open, before it is answered.
    pub(crate) fn meanwhile(&self, what: impl FnOnce() + Send + 'static) {
        *self.meanwhile.lock().expect("lock") = Some(Box::new(what));
    }

    /// From now on a held dialog that was cancelled closes only when `gate` lets it pass.
    pub(crate) fn gate_closing(&self, gate: crate::testing::Gate) {
        *self.closing.lock().expect("lock") = Some(gate);
    }

    /// Adds an answer for a dialog still to come.
    pub fn push(&self, answer: Outcome<Answer>) {
        self.answers.lock().expect("lock").push_back(answer);
    }

    fn next(&self, text: String) -> Outcome<Answer> {
        self.shown.lock().expect("lock").push(text);
        let meanwhile = self.meanwhile.lock().expect("lock").take();
        if let Some(what) = meanwhile {
            what();
        }
        self.answers.lock().expect("lock").pop_front().unwrap_or(Outcome::Unavailable)
    }

    fn hold<T>(&self, wait: &Wait<'_>) -> Outcome<T> {
        let ticks = self.hand.ticks();
        let end = ticks.now() + wait.timeout;
        self.held.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        crate::testing::guard::until("a held dialog is cancelled or its time is up", || {
            if (wait.cancelled)() {
                let gate = self.closing.lock().expect("lock").clone();
                if let Some(gate) = gate {
                    gate.pass();
                }
                return Some(Outcome::Cancelled);
            }
            (ticks.now() >= end).then_some(Outcome::Timeout)
        })
    }

    fn yes_or_hold(&self, text: String, wait: &Wait<'_>) -> Outcome<bool> {
        self.shown_yes_or_hold(text, wait, &|| {})
    }

    /// [`yes_or_hold`](Self::yes_or_hold); a dialog that is answered or held was shown, one that is unavailable not.
    fn shown_yes_or_hold(&self, text: String, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        let next = self.next(text);
        if next != Outcome::Unavailable {
            shown();
            let once = self.once_shown.lock().expect("lock").take();
            if let Some(what) = once {
                what();
            }
        }
        match next {
            Outcome::Answer(Answer::Hold) => self.hold(wait),
            other => other.and_then(|answer| match answer {
                Answer::Yes(y) => Outcome::Answer(y),
                Answer::Admission(_) | Answer::Hold => Outcome::Unavailable,
            }),
        }
    }
}

#[cfg(test)]
impl Dialogs for Scripted {
    fn ask_admission(&self, program: &str, what: &Description, _: bool, _: &Wait<'_>) -> Outcome<Admission> {
        self.next(format!("admission {program}\n{}", what.render())).and_then(|a| match a {
            Answer::Admission(a) => Outcome::Answer(a),
            Answer::Yes(_) | Answer::Hold => Outcome::Unavailable,
        })
    }
    fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.yes_or_hold(format!("presence {program}\n{}", what.render()), wait)
    }
    fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool> {
        self.yes_or_hold(format!("confirm {question}"), wait)
    }
    fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        self.shown_yes_or_hold(format!("request\n{}", what.render()), wait, shown)
    }
    fn tell(&self, text: &str) {
        self.shown.lock().expect("lock").push(format!("tell {text}"));
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::testing::guard::{HANG_GUARD, holds};
    use crate::ticks::Hand;

    /// A writer whose contents can be read back.
    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);
    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("lock").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Capture {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().expect("lock")).into_owned()
        }
    }

    /// Counts the reads: the terminal asks for more only after it has handed over what it read before.
    struct Reads(std::os::unix::net::UnixStream, Arc<std::sync::atomic::AtomicUsize>);
    impl std::io::Read for Reads {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.0.read(buffer)
        }
    }

    /// A dialog that is answered from what is already there: its time is not what the test is about.
    fn answered() -> Wait<'static> {
        Wait::up_to(HANG_GUARD)
    }

    fn what() -> Description {
        Description {
            title: "sign in over SSH".into(),
            fields: vec![("user", "jan".into()), ("host", "a.example".into())],
        }
    }

    fn terminal(input: &str) -> (Terminal, Capture) {
        let capture = Capture::default();
        (Terminal::new(Cursor::new(input.to_owned().into_bytes()), capture.clone(), false), capture)
    }

    #[test]
    fn the_four_answers_about_an_unknown_program() {
        for (typed, expected) in [
            ("b\n", Admission::Block),
            ("d\n", Admission::DeclineOnce),
            ("\n", Admission::DeclineOnce),
            ("nonsense\n", Admission::DeclineOnce),
            ("o\n", Admission::AdmitOnce),
            ("g\n/usr/bin/git\n", Admission::AdmitGenerally),
            ("g\n/usr/bin/gi\n", Admission::DeclineOnce),
            ("g\n\n", Admission::DeclineOnce),
        ] {
            let (terminal, _) = terminal(typed);
            assert_eq!(
                terminal.ask_admission("/usr/bin/git", &what(), true, &answered()),
                Outcome::Answer(expected),
                "{typed:?}"
            );
        }
    }

    #[test]
    fn the_dialog_shows_the_program_and_every_field_as_it_is() {
        let (terminal, capture) = terminal("y\n");
        assert_eq!(terminal.presence("/usr/bin/ssh", &what(), &answered()), Outcome::Answer(true));
        let text = capture.text();
        assert!(text.contains("program: /usr/bin/ssh\n"), "{text}");
        assert!(text.contains("    user: jan\n    host: a.example\n"), "{text}");
    }

    #[test]
    fn only_yes_is_yes() {
        for (typed, expected) in
            [("y\n", true), ("yes\n", true), ("Y\n", false), ("\n", false), ("n\n", false), ("yy\n", false)]
        {
            let (terminal, _) = terminal(typed);
            assert_eq!(terminal.confirm("make a key", &answered()), Outcome::Answer(expected), "{typed:?}");
        }
    }

    /// A terminal on a clock of the test's own.
    fn timed(input: impl std::io::Read + Send + 'static, interactive: bool) -> (Arc<Terminal>, Capture, Hand) {
        let (capture, hand) = (Capture::default(), Hand::new());
        let mut terminal = Terminal::new(input, capture.clone(), interactive);
        terminal.ticks = hand.ticks();
        (Arc::new(terminal), capture, hand)
    }

    #[test]
    fn no_input_is_unavailable_and_silence_is_a_timeout() {
        let (terminal, _) = terminal("");
        assert_eq!(terminal.presence("p", &what(), &answered()), Outcome::Unavailable);
        let (_sender, receiver) = std::os::unix::net::UnixStream::pair().expect("pair");
        let (silent, capture, hand) = timed(receiver, false);
        let asked = thread::spawn(move || silent.presence("p", &what(), &Wait::up_to(Hand::secs(60))));
        holds("the prompt", || capture.text().contains("[y/N]"));
        hand.advance(Hand::secs(60));
        assert_eq!(asked.join().expect("thread"), Outcome::Timeout);
    }

    #[test]
    fn an_interactive_terminal_discards_lines_typed_before_the_dialog() {
        let (mut writer, reader) = std::os::unix::net::UnixStream::pair().expect("pair");
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (terminal, capture, _) = timed(Reads(reader, Arc::clone(&reads)), true);
        writer.write_all(b"y\n").expect("write");
        holds("the stray line is read", || reads.load(std::sync::atomic::Ordering::SeqCst) >= 2);
        let asked = thread::spawn(move || terminal.presence("p", &what(), &answered()));
        // Once the dialog shows: what came before its prompt is discarded, and the stray y answers nothing.
        holds("the prompt", || capture.text().contains("[y/N]"));
        writer.write_all(b"n\n").expect("write");
        assert_eq!(asked.join().expect("thread"), Outcome::Answer(false), "the no typed while the dialog is open");
    }

    #[test]
    fn a_dialog_closes_when_it_is_cancelled_and_one_that_waits_its_turn_counts_the_wait() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (_keep, reader) = std::os::unix::net::UnixStream::pair().expect("pair");
        let (terminal, capture, hand) = timed(reader, false);
        let cancelled = Arc::new(AtomicBool::new(false));
        let first = {
            let (terminal, cancelled) = (Arc::clone(&terminal), Arc::clone(&cancelled));
            thread::spawn(move || {
                let is_cancelled = || cancelled.load(Ordering::SeqCst);
                terminal.ask_request(&what(), &Wait { timeout: Hand::secs(120), cancelled: &is_cancelled })
            })
        };
        holds("the first dialog shows", || !capture.text().is_empty());
        // A second dialog waits behind the first, and gives up at its own deadline.
        let second = {
            let terminal = Arc::clone(&terminal);
            thread::spawn(move || terminal.ask_request(&what(), &Wait::up_to(Hand::secs(60))))
        };
        holds("the second has set its time and waits", || hand.looks(second.thread().id()) >= 2);
        hand.advance(Hand::secs(60));
        assert_eq!(second.join().expect("thread"), Outcome::Timeout);
        assert!(!capture.text().contains("[closed]"), "the one that never showed prints nothing");
        cancelled.store(true, Ordering::SeqCst);
        assert_eq!(first.join().expect("thread"), Outcome::Cancelled);
        assert!(capture.text().contains("[closed]"));
    }

    #[test]
    fn a_description_of_a_login_says_when_the_host_is_not_verified() {
        use crate::agent::sign_content::Userauth;
        let login = SignContent::Userauth(Userauth {
            session_id: vec![1],
            user: "jan".into(),
            algorithm: "ssh-ed25519".into(),
            host_key: None,
        });
        let text = describe(&login, None, &HostName::Unknown).render();
        assert!(text.contains("host: NOT verified"), "{text}");
        let signature = describe(
            &SignContent::Sshsig(crate::agent::sign_content::Sshsig {
                namespace: "git".into(),
                hash_algorithm: crate::agent::sign_content::HashAlgorithm::Sha512,
                digest: vec![0; 64],
            }),
            None,
            &HostName::Unknown,
        );
        assert_eq!(signature.fields, [("namespace", "git".to_owned())]);
    }
}
