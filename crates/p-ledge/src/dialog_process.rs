//! Dialogs shown by a program of their own (`adr/mac-process-split.md`): [`ProcessDialogs`] starts the dialog
//! program as a child, one process for one request, and speaks `doc/dialog-protocol.md` to it, whose examples are
//! checked against this code.
//!
//! The dialog program can say only that the person declined or that the window was closed. Nothing it writes is
//! read as a yes, and every way it can fail is a question that could not be asked ([`Outcome::Unavailable`]). The
//! questions that have a yes among their answers (admitting a program, a presence check, a confirmation) cannot be
//! asked through it at all: they go to the dialogs beside it ([`ProcessDialogs::beside`], pledge's terminal), or
//! cannot be asked.
//!
//! `pledge serve` uses these dialogs where `config.json` names the program (`serve::choose`).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use crate::agent::wire::{Reader, put_string, put_u32};
use crate::dialog::{Description, Dialogs, Outcome, Wait};
use crate::policy::Admission;

/// The version of the protocol this code speaks.
pub const VERSION: u32 = 1;
/// The longest message pledge sends, without its length.
pub const MAX_MESSAGE: usize = 65_536;
/// The longest title, in bytes.
pub const MAX_TITLE_BYTES: usize = 256;
/// The most lines a dialog shows.
pub const MAX_LINES: usize = 128;
/// The longest label, in bytes.
pub const MAX_LABEL_BYTES: usize = 64;
/// The longest value, in bytes.
pub const MAX_VALUE_BYTES: usize = 4096;
/// How long the dialog program has to say that the window is up, and to end after a stop.
pub const GRACE: Duration = Duration::from_secs(5);

/// The longest message the dialog program sends, without its length.
const MAX_REPLY: usize = 5;

const SHOW: u8 = 1;
const STOP: u8 = 2;
const SHOWING: u8 = 3;
const DECLINED: u8 = 4;
const CLOSED: u8 = 5;

/// Why the dialog program closed the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    Deadline,
    Stop,
    /// The person closed it.
    Window,
}

/// What a dialog program can say. Nothing here agrees to anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Said {
    /// The window is up; the version the program speaks.
    Showing(u32),
    Declined,
    Closed(Cause),
}

/// Whether `text` may be shown in a window: pledge's rule for text from outside, and no line or paragraph separator.
fn showable(text: &str) -> bool {
    p_ermit::text::check(text).is_ok() && !text.contains(['\u{2028}', '\u{2029}'])
}

/// The show for `what`, as it crosses the pipe. `None` if a length or count is outside its bound or a text cannot be
/// shown (protocol sections 3 and 5): such a dialog is not shown at all, never shortened.
pub(crate) fn show_frame(what: &Description, timeout_ms: u32) -> Option<Vec<u8>> {
    let fits = |text: &str, least: usize, most: usize| (least..=most).contains(&text.len()) && showable(text);
    if timeout_ms == 0 || !fits(&what.title, 1, MAX_TITLE_BYTES) || !(1..=MAX_LINES).contains(&what.fields.len()) {
        return None;
    }
    let mut message = vec![SHOW];
    put_u32(&mut message, VERSION);
    put_u32(&mut message, timeout_ms);
    put_string(&mut message, what.title.as_bytes());
    put_u32(&mut message, u32::try_from(what.fields.len()).ok()?);
    for (label, value) in &what.fields {
        if !fits(label, 1, MAX_LABEL_BYTES) || !fits(value, 0, MAX_VALUE_BYTES) {
            return None;
        }
        put_string(&mut message, label.as_bytes());
        put_string(&mut message, value.as_bytes());
    }
    if message.len() > MAX_MESSAGE {
        return None;
    }
    let mut frame = Vec::with_capacity(4 + message.len());
    put_string(&mut frame, &message);
    Some(frame)
}

/// Stop, as it crosses the pipe.
pub(crate) fn stop_frame() -> Vec<u8> {
    vec![0, 0, 0, 1, STOP]
}

/// What a message of the dialog program (type and payload) says; `None` if it does not read, to the byte.
pub(crate) fn said(message: &[u8]) -> Option<Said> {
    let mut reader = Reader::new(message);
    let said = match reader.u8()? {
        SHOWING => Said::Showing(reader.u32()?),
        DECLINED => Said::Declined,
        CLOSED => Said::Closed(match reader.u8()? {
            1 => Cause::Deadline,
            2 => Cause::Stop,
            3 => Cause::Window,
            _ => return None,
        }),
        _ => return None,
    };
    (reader.remaining() == 0).then_some(said)
}

/// The next message of the dialog program; `None` at the end of its output and for a frame outside the bound.
fn read_reply(input: &mut impl Read) -> Option<Vec<u8>> {
    let mut header = [0_u8; 4];
    input.read_exact(&mut header).ok()?;
    let length = usize::try_from(u32::from_be_bytes(header)).ok()?;
    if !(1..=MAX_REPLY).contains(&length) {
        return None;
    }
    let mut message = vec![0; length];
    input.read_exact(&mut message).ok()?;
    Some(message)
}

/// Where one question stands, by what its dialog program has said (protocol sections 6 and 7).
#[derive(Default)]
struct Course {
    showing: bool,
    /// What pledge stopped the dialog for, once it has: no longer wanted, or its own deadline.
    stopped: Option<Outcome<bool>>,
}

impl Course {
    /// Takes one message of the dialog program; `Some` once the question is over. There is no message for which
    /// this is a yes: the most a dialog program reaches is the person's no.
    fn take(&mut self, message: &[u8]) -> Option<Outcome<bool>> {
        match said(message) {
            Some(Said::Showing(VERSION)) if !self.showing => {
                self.showing = true;
                None
            }
            Some(Said::Declined | Said::Closed(Cause::Window)) if self.showing => Some(Outcome::Answer(false)),
            Some(Said::Closed(Cause::Deadline)) => Some(Outcome::Timeout),
            Some(Said::Closed(Cause::Stop)) if self.stopped.is_some() => self.stopped,
            _ => Some(Outcome::Unavailable),
        }
    }
}

/// Dialogs shown by the dialog program, started anew for each request.
pub struct ProcessDialogs {
    program: PathBuf,
    #[cfg(test)]
    arguments: Vec<&'static str>,
    grace: Duration,
    one_at_a_time: Mutex<()>,
    /// Where the questions go that the dialog program cannot ask.
    rest: Option<Arc<dyn Dialogs>>,
}

impl ProcessDialogs {
    /// Dialogs shown by `program`, which is started without arguments and with an empty environment. Whether it
    /// can be started shows at the first request.
    #[must_use]
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            #[cfg(test)]
            arguments: Vec::new(),
            grace: GRACE,
            one_at_a_time: Mutex::new(()),
            rest: None,
        }
    }

    /// [`new`](Self::new), with `rest` for every question that is not a request's. One dialog at a time holds
    /// across both.
    #[must_use]
    pub fn beside(program: PathBuf, rest: Arc<dyn Dialogs>) -> Self {
        Self { rest: Some(rest), ..Self::new(program) }
    }

    /// A question the dialog program cannot ask, put to the dialogs beside it in its turn.
    fn elsewhere<T>(&self, wait: &Wait<'_>, ask: impl FnOnce(&dyn Dialogs, &Wait<'_>) -> Outcome<T>) -> Outcome<T> {
        let Some(rest) = &self.rest else { return Outcome::Unavailable };
        let until = Instant::now() + wait.timeout;
        let _turn = match self.turn(wait, until) {
            Ok(turn) => turn,
            Err(outcome) => return outcome,
        };
        let left = Wait { timeout: until.saturating_duration_since(Instant::now()), cancelled: wait.cancelled };
        ask(rest.as_ref(), &left)
    }

    /// Waits for the turn of one dialog; the wait counts against the question's time.
    fn turn<T>(&self, wait: &Wait<'_>, until: Instant) -> Result<MutexGuard<'_, ()>, Outcome<T>> {
        const SLICE: Duration = Duration::from_millis(25);
        loop {
            match self.one_at_a_time.try_lock() {
                Ok(turn) => return Ok(turn),
                Err(TryLockError::Poisoned(_)) => return Err(Outcome::Unavailable),
                Err(TryLockError::WouldBlock) => {
                    if (wait.cancelled)() {
                        return Err(Outcome::Cancelled);
                    }
                    if Instant::now() >= until {
                        return Err(Outcome::Timeout);
                    }
                    thread::sleep(SLICE);
                }
            }
        }
    }

    /// Starts one dialog program, sends it `show` and follows it to its ending: stop when the question is cancelled
    /// or at `until`, and the program taken as broken when it keeps silent past [`GRACE`]. `shown` is called when
    /// the program says that the window is up. The program is ended before this returns, whatever it did.
    fn ask(&self, show: Vec<u8>, wait: &Wait<'_>, until: Instant, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        const SLICE: Duration = Duration::from_millis(10);
        let mut command = Command::new(&self.program);
        // Nothing of pledge's own start reaches it: no argument, no variable.
        command.env_clear();
        #[cfg(test)]
        command.args(&self.arguments);
        let mut child = match command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() {
            Ok(child) => child,
            Err(e) => {
                eprintln!("pledge: the dialog program {} cannot be started: {e}", self.program.display());
                return Outcome::Unavailable;
            }
        };
        // Written and read beside this thread: a program that neither reads nor writes does not hold pledge.
        let (to_child, frames) = mpsc::channel::<Vec<u8>>();
        if let Some(mut output) = child.stdin.take() {
            thread::spawn(move || {
                for frame in frames {
                    if output.write_all(&frame).and_then(|()| output.flush()).is_err() {
                        return;
                    }
                }
            });
        }
        let (from_child, replies) = mpsc::channel();
        if let Some(mut input) = child.stdout.take() {
            thread::spawn(move || {
                loop {
                    let reply = read_reply(&mut input);
                    let end = reply.is_none();
                    if from_child.send(reply).is_err() || end {
                        return;
                    }
                }
            });
        }
        let _ = to_child.send(show);
        let show_by = Instant::now() + self.grace;
        let mut course = Course::default();
        let mut give_up: Option<Instant> = None;
        let outcome = loop {
            match replies.recv_timeout(SLICE) {
                Ok(Some(message)) => match course.take(&message) {
                    Some(Outcome::Unavailable) => {
                        eprintln!("pledge: the dialog program said what the protocol does not allow: {message:02x?}");
                        break Outcome::Unavailable;
                    }
                    Some(outcome) => break outcome,
                    None => {
                        shown();
                        continue;
                    }
                },
                Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                    eprintln!("pledge: the dialog program ended without an answer");
                    break Outcome::Unavailable;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            match give_up {
                None => {
                    let stop = if (wait.cancelled)() {
                        Some(Outcome::Cancelled)
                    } else if now >= until {
                        Some(Outcome::Timeout)
                    } else {
                        None
                    };
                    if stop.is_some() {
                        course.stopped = stop;
                        give_up = Some(now + self.grace);
                        let _ = to_child.send(stop_frame());
                    } else if !course.showing && now >= show_by {
                        eprintln!("pledge: the dialog program did not show the request in time");
                        break Outcome::Unavailable;
                    }
                }
                Some(at) if now >= at => {
                    eprintln!("pledge: the dialog program did not close after stop");
                    break Outcome::Unavailable;
                }
                Some(_) => {}
            }
        };
        drop(to_child);
        let _ = child.kill();
        let _ = child.wait();
        outcome
    }
}

impl Dialogs for ProcessDialogs {
    /// Cannot be asked by the dialog program: admitting is among the answers.
    fn ask_admission(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<Admission> {
        self.elsewhere(wait, |rest, wait| rest.ask_admission(program, what, wait))
    }

    /// Cannot be asked by the dialog program: the answer wanted is a yes.
    fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.elsewhere(wait, |rest, wait| rest.presence(program, what, wait))
    }

    /// Cannot be asked by the dialog program: the answer wanted is a yes.
    fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool> {
        self.elsewhere(wait, |rest, wait| rest.confirm(question, wait))
    }

    /// Shows the request. `Answer(false)` is the person's no; there is no `Answer(true)`.
    fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        let until = Instant::now() + wait.timeout;
        let _turn = match self.turn(wait, until) {
            Ok(turn) => turn,
            Err(outcome) => return outcome,
        };
        if (wait.cancelled)() {
            return Outcome::Cancelled;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Outcome::Timeout;
        }
        let timeout_ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).max(1);
        let Some(show) = show_frame(what, timeout_ms) else {
            eprintln!("pledge: a request cannot be shown: it breaks a bound or holds text the dialog cannot show");
            return Outcome::Unavailable;
        };
        self.ask(show, wait, until, shown)
    }

    /// The dialog program shows requests only: told beside it, or on pledge's standard error.
    fn tell(&self, text: &str) {
        match &self.rest {
            Some(rest) => rest.tell(text),
            None => eprintln!("pledge: {text}"),
        }
    }
}

/// Dialogs shown by `program`, started with `arguments` (a shell that stands in for a dialog program), which take
/// a program as broken after `grace`, not after [`GRACE`]; `rest` as in [`ProcessDialogs::beside`].
#[cfg(test)]
pub(crate) fn impatient(
    program: PathBuf,
    arguments: &[&'static str],
    grace: Duration,
    rest: Arc<dyn Dialogs>,
) -> ProcessDialogs {
    ProcessDialogs { arguments: arguments.to_vec(), grace, ..ProcessDialogs::beside(program, rest) }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;

    fn description(title: &str) -> Description {
        Description { title: title.into(), fields: vec![("action", "restart".into()), ("host", "a.example".into())] }
    }

    fn dialogs(program: &Path, arguments: &[&'static str], grace: Duration) -> ProcessDialogs {
        ProcessDialogs { arguments: arguments.to_vec(), grace, ..ProcessDialogs::new(program.to_path_buf()) }
    }

    /// The hex blocks of `doc/dialog-protocol.md` section 9, by their example names.
    fn page_examples() -> Vec<(String, Vec<u8>)> {
        let mut examples = Vec::new();
        let (mut name, mut in_hex) = (String::new(), false);
        for line in include_str!("../doc/dialog-protocol.md").lines() {
            if let Some(example) = line.strip_prefix("#### Example: ") {
                example.clone_into(&mut name);
            } else if line == "```hex" {
                in_hex = true;
            } else if in_hex && line == "```" {
                in_hex = false;
            } else if in_hex {
                let bytes = line.split_whitespace().map(|b| u8::from_str_radix(b, 16).expect("hex")).collect();
                examples.push((name.clone(), bytes));
            }
        }
        examples
    }

    #[test]
    fn the_bytes_on_the_dialog_pipe_are_those_of_the_page() {
        let page = page_examples();
        let example = |name: &str| {
            let found: Vec<_> = page.iter().filter(|(n, _)| n == name).collect();
            assert_eq!(found.len(), 1, "the example {name}");
            found[0].1.clone()
        };
        assert_eq!(page.len(), 7, "examples on the page");
        assert_eq!(show_frame(&description("a request"), 60_000), Some(example("show")));
        assert_eq!(stop_frame(), example("stop"));
        for (name, wanted) in [
            ("showing", Said::Showing(1)),
            ("declined", Said::Declined),
            ("closed at the deadline", Said::Closed(Cause::Deadline)),
            ("closed by stop", Said::Closed(Cause::Stop)),
            ("closed by the person", Said::Closed(Cause::Window)),
        ] {
            let frame = example(name);
            assert_eq!(read_reply(&mut frame.as_slice()).as_deref().and_then(said), Some(wanted), "{name}");
        }
    }

    #[test]
    fn nothing_a_dialog_program_writes_is_read_as_a_yes() {
        // Every message of one and of two bytes, every type with four bytes after it, and a longer one, from every
        // state a question can be in.
        let mut messages: Vec<Vec<u8>> = (0..=u8::MAX).map(|a| vec![a]).collect();
        messages.extend((0..=u16::MAX).map(|n| n.to_be_bytes().to_vec()));
        for payload in [[0, 0, 0, 0], [0, 0, 0, 1], [0, 0, 0, 2], [1, 1, 1, 1], [0xff; 4]] {
            messages.extend((0..=u8::MAX).map(|a| [&[a][..], &payload[..]].concat()));
        }
        messages.push(vec![SHOWING, 0, 0, 0, 1, 0]);
        for showing in [false, true] {
            for stopped in [None, Some(Outcome::Cancelled), Some(Outcome::Timeout)] {
                for message in &messages {
                    let mut course = Course { showing, stopped };
                    let outcome = course.take(message);
                    assert_ne!(outcome, Some(Outcome::Answer(true)), "{message:02x?}");
                    // What the page does not know ends the question as one that could not be asked.
                    if said(message).is_none() {
                        assert_eq!(outcome, Some(Outcome::Unavailable), "{message:02x?}");
                    }
                }
            }
        }
        // The person's no counts only from a window that was up; a stop only if pledge sent one.
        let take = |showing, stopped, message: &[u8]| Course { showing, stopped }.take(message);
        assert_eq!(take(true, None, &[DECLINED]), Some(Outcome::Answer(false)));
        assert_eq!(take(true, None, &[CLOSED, 3]), Some(Outcome::Answer(false)));
        assert_eq!(take(false, None, &[DECLINED]), Some(Outcome::Unavailable));
        assert_eq!(take(false, None, &[CLOSED, 3]), Some(Outcome::Unavailable));
        assert_eq!(take(true, None, &[CLOSED, 2]), Some(Outcome::Unavailable));
        assert_eq!(take(false, Some(Outcome::Cancelled), &[CLOSED, 2]), Some(Outcome::Cancelled));
        assert_eq!(take(false, None, &[CLOSED, 1]), Some(Outcome::Timeout));
        assert_eq!(take(true, None, &[SHOWING, 0, 0, 0, 1]), Some(Outcome::Unavailable), "showing twice");
        assert_eq!(take(false, None, &[SHOWING, 0, 0, 0, 2]), Some(Outcome::Unavailable), "another version");
        assert_eq!(take(false, None, &[SHOWING, 0, 0, 0, 1]), None);
    }

    #[test]
    fn a_request_that_breaks_a_bound_or_cannot_be_shown_is_not_sent_and_never_cut() {
        let with = |title: &str, label: &'static str, value: &str| Description {
            title: title.into(),
            fields: vec![(label, value.into())],
        };
        let lines = |count: usize| Description { title: "t".into(), fields: vec![("l", String::new()); count] };
        let label = |bytes: usize| -> &'static str { Box::leak("l".repeat(bytes).into_boxed_str()) };
        let most = with(&"t".repeat(MAX_TITLE_BYTES), label(MAX_LABEL_BYTES), &"v".repeat(MAX_VALUE_BYTES));
        assert!(show_frame(&most, 1).is_some(), "the most");
        assert!(show_frame(&lines(MAX_LINES), u32::MAX).is_some(), "the most lines");
        let too_long = label(MAX_LABEL_BYTES + 1);
        let broken = [
            ("no title", with("", "l", "v")),
            ("a title too long", with(&"t".repeat(MAX_TITLE_BYTES + 1), "l", "v")),
            ("a title too long in bytes", with(&format!("{}t", "é".repeat(MAX_TITLE_BYTES / 2)), "l", "v")),
            ("no label", with("t", "", "v")),
            ("a label too long", with("t", too_long, "v")),
            ("a value too long", with("t", "l", &"v".repeat(MAX_VALUE_BYTES + 1))),
            ("no line", lines(0)),
            ("too many lines", lines(MAX_LINES + 1)),
            ("a line break", with("t", "l", "one\ntwo")),
            ("a bidirectional mark", with("a\u{202e}b", "l", "v")),
            ("a line separator", with("t", "l", "one\u{2028}two")),
            ("a paragraph separator", with("t", "a\u{2029}b", "v")),
        ];
        // Never started: a program of this name does not exist, and a question that cannot be shown does not get so far.
        let none = dialogs(Path::new("/nonexistent/pledge-dialog"), &[], GRACE);
        let second = Wait::up_to(Duration::from_secs(1));
        for (what, description) in &broken {
            assert_eq!(show_frame(description, 1), None, "{what}");
            assert_eq!(none.ask_request(description, &second), Outcome::Unavailable, "{what}");
        }
        assert_eq!(show_frame(&with("t", "l", "v"), 0), None, "a timeout of 0");
        assert_eq!(none.ask_request(&most, &second), Outcome::Unavailable, "a program that cannot be started");
        // The questions with a yes among their answers are not asked at all.
        assert_eq!(none.presence("p", &most, &second), Outcome::Unavailable);
        assert_eq!(none.confirm("q", &second), Outcome::Unavailable);
        assert_eq!(none.ask_admission("p", &most, &second), Outcome::Unavailable);
    }

    /// A program that says the window is up and then neither answers nor closes: a shell stands in for it.
    #[test]
    fn a_dialog_program_that_does_not_close_is_ended_and_the_question_could_not_be_asked() {
        let deaf = ["-c", r"printf '\000\000\000\005\003\000\000\000\001'; exec /bin/sleep 10"];
        let dialogs = dialogs(Path::new("/bin/sh"), &deaf, Duration::from_millis(300));
        let begun = Instant::now();
        let outcome = dialogs.ask_request(&description("t"), &Wait::up_to(Duration::from_millis(200)));
        assert_eq!(outcome, Outcome::Unavailable, "no ending after the stop at the deadline");
        assert!(begun.elapsed() >= Duration::from_millis(500), "before the stop's time was up");
        assert!(begun.elapsed() < Duration::from_secs(8), "the program was waited for, not ended");
    }

    #[cfg(target_os = "macos")]
    pub(crate) mod swift {
        use std::fs;
        use std::path::PathBuf;
        use std::time::SystemTime;

        use super::*;

        /// The newest change of a file that goes into the dialog program.
        fn newest_source(mac: &Path) -> SystemTime {
            let mut newest = SystemTime::UNIX_EPOCH;
            let mut dirs = vec![mac.join("dialog")];
            let mut files = vec![mac.join("Makefile"), mac.join("src/Wire.swift")];
            while let Some(dir) = dirs.pop() {
                for entry in fs::read_dir(dir).expect("sources") {
                    let path = entry.expect("entry").path();
                    if path.is_dir() { dirs.push(path) } else { files.push(path) }
                }
            }
            for file in files {
                newest = newest.max(fs::metadata(file).and_then(|m| m.modified()).expect("modified"));
            }
            newest
        }

        /// The dialog program built without a window (`mac/`), if it is built and not older than its sources.
        /// Otherwise the test says SKIPPED, and fails instead under `PLEDGE_REQUIRE_SWIFT_HOLDER` (set, not empty,
        /// not `0`). Its step is the last word of the title, in brackets.
        pub(crate) fn scripted() -> Option<PathBuf> {
            let mac = Path::new(env!("CARGO_MANIFEST_DIR")).join("mac");
            let program = mac.join("build/pledge-dialog-scripted");
            let why = match fs::metadata(&program).and_then(|m| m.modified()) {
                Err(_) => "is not built",
                Ok(built) if built < newest_source(&mac) => "is older than its sources",
                Ok(_) => return Some(program),
            };
            let why = format!("{} {why}: make -C {} dialog-scripted", program.display(), mac.display());
            assert!(
                std::env::var_os("PLEDGE_REQUIRE_SWIFT_HOLDER").is_none_or(|v| v.is_empty() || v == "0"),
                "PLEDGE_REQUIRE_SWIFT_HOLDER is set and {why}"
            );
            eprintln!("SKIPPED: {why}");
            None
        }

        fn minute() -> Wait<'static> {
            Wait::up_to(Duration::from_secs(60))
        }

        #[test]
        fn the_person_can_decline_or_close_the_window_and_both_are_a_no() {
            let Some(program) = scripted() else { return };
            let dialogs = ProcessDialogs::new(program);
            assert_eq!(dialogs.ask_request(&description("a request [decline]"), &minute()), Outcome::Answer(false));
            assert_eq!(dialogs.ask_request(&description("a request [close]"), &minute()), Outcome::Answer(false));
        }

        #[test]
        fn the_dialog_closes_at_the_deadline_and_on_stop() {
            let Some(program) = scripted() else { return };
            let dialogs = ProcessDialogs::new(program);
            let held = description("nobody answers [hold]");
            // The dialog's own timeout, long before pledge's.
            let begun = Instant::now();
            let show = show_frame(&held, 200).expect("a show");
            let outcome = dialogs.ask(show, &minute(), Instant::now() + Duration::from_secs(60), &|| {});
            assert_eq!(outcome, Outcome::Timeout, "closed at its deadline");
            assert!(begun.elapsed() >= Duration::from_millis(200), "before its time");
            assert!(begun.elapsed() < GRACE, "long after its time");
            // pledge's deadline.
            let begun = Instant::now();
            assert_eq!(dialogs.ask_request(&held, &Wait::up_to(Duration::from_millis(200))), Outcome::Timeout);
            assert!(begun.elapsed() >= Duration::from_millis(200), "before its time");
            assert!(begun.elapsed() < GRACE, "long after its time");
            // No longer wanted.
            let begun = Instant::now();
            let cancelled = move || begun.elapsed() > Duration::from_millis(100);
            let wait = Wait { timeout: Duration::from_secs(600), cancelled: &cancelled };
            assert_eq!(dialogs.ask_request(&held, &wait), Outcome::Cancelled);
            assert!(begun.elapsed() < GRACE, "the window stayed after stop");
        }

        #[test]
        fn a_dialog_program_that_dies_or_says_what_the_page_does_not_know_is_never_a_yes_and_not_a_no() {
            let Some(program) = scripted() else { return };
            let dialogs = ProcessDialogs::new(program.clone());
            // Dead before and after the window is up; then, with the window up: the key holder's "done", types the
            // page does not have, a byte too many, a cause it does not have, showing twice, a stop nobody sent.
            for step in [
                "die",
                "die-shown",
                "say 00",
                "say 0000",
                "say 06",
                "say 0401",
                "say 0504",
                "say 0300000001",
                "say 0502",
                "no such step",
            ] {
                let begun = Instant::now();
                let outcome = dialogs.ask_request(&description(&format!("a request [{step}]")), &minute());
                assert_eq!(outcome, Outcome::Unavailable, "{step}");
                assert!(begun.elapsed() < GRACE, "{step}: waited for");
            }
            // The window never comes up.
            let impatient = super::dialogs(&program, &[], Duration::from_millis(300));
            let begun = Instant::now();
            assert_eq!(impatient.ask_request(&description("a request [mute]"), &minute()), Outcome::Unavailable);
            assert!(begun.elapsed() >= Duration::from_millis(300), "before the time to show was up");
            assert!(begun.elapsed() < GRACE, "waited for");
        }

        #[test]
        fn one_dialog_at_a_time_and_the_wait_counts() {
            let Some(program) = scripted() else { return };
            let dialogs = ProcessDialogs::new(program);
            let begun = Instant::now();
            thread::scope(|scope| {
                let first = scope.spawn(|| {
                    dialogs.ask_request(&description("first [hold]"), &Wait::up_to(Duration::from_millis(600)))
                });
                thread::sleep(Duration::from_millis(150));
                // Gives up at its own deadline, behind the first.
                let waited =
                    dialogs.ask_request(&description("second [decline]"), &Wait::up_to(Duration::from_millis(100)));
                assert_eq!(waited, Outcome::Timeout, "answered while another dialog was open");
                // Has the time to wait for its turn.
                assert_eq!(dialogs.ask_request(&description("third [decline]"), &minute()), Outcome::Answer(false));
                assert!(begun.elapsed() >= Duration::from_millis(600), "shown beside the first");
                assert_eq!(first.join().expect("thread"), Outcome::Timeout);
            });
        }
    }
}
