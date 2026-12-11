//! Dialogs shown by a program of their own (`adr/mac-process-split.md`): [`ProcessDialogs`] starts the dialog
//! program as a child, one process for one request, and speaks `doc/dialog-protocol.md` to it, whose examples are
//! checked against this code.
//!
//! The dialog program can say that the person declined, that the window was closed, or which of the buttons pledge
//! named in the show the person pressed. Nothing it writes is read as a yes: a button is a step before a touch of the
//! key holder, or an answer that only narrows, and every way the program can fail is a question that could not be
//! asked ([`Outcome::Unavailable`]). What cannot be asked through it, a presence check that is itself the yes, goes
//! to the dialogs beside it ([`ProcessDialogs::beside`], pledge's terminal), or cannot be asked.
//!
//! `pledge serve` uses these dialogs where `config.json` names the program (`serve::choose`).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use p_ermit::spawn::StdioOnly as _;

use crate::agent::wire::{Reader, put_string, put_u32};
use crate::dialog::{Description, Dialogs, Outcome, Wait};
use crate::policy::Admission;

/// The version of the protocol this code speaks.
pub const VERSION: u32 = 2;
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
/// The most buttons a show names besides the one that declines.
pub const MAX_CHOICES: usize = 3;
/// The longest label of a button, in bytes.
pub const MAX_CHOICE_BYTES: usize = 64;
/// How long the dialog program has to say that the window is up, and to end after a stop.
pub const GRACE: Duration = Duration::from_secs(5);

/// The longest message the dialog program sends, without its length.
const MAX_REPLY: usize = 5;

const SHOW: u8 = 1;
const STOP: u8 = 2;
const SHOWING: u8 = 3;
const DECLINED: u8 = 4;
const CLOSED: u8 = 5;
const CHOSE: u8 = 6;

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
    /// The person pressed the button at this place in the show's list of choices. Never a yes.
    Chose(u8),
}

/// Whether `text` may be shown in a window: pledge's rule for text from outside.
fn showable(text: &str) -> bool {
    p_ermit::text::check(text).is_ok()
}

/// The show for `what`, as it crosses the pipe. `None` if a length or count is outside its bound or a text cannot be
/// shown (protocol sections 3 and 5): such a dialog is not shown at all, never shortened.
#[cfg(test)]
pub(crate) fn show_frame(what: &Description, timeout_ms: u32) -> Option<Vec<u8>> {
    show_frame_with(what, &[], timeout_ms)
}

/// [`show_frame`] with `choices`: the labels of the buttons that stand beside the one that declines, at most
/// [`MAX_CHOICES`], each of 1 to [`MAX_CHOICE_BYTES`] bytes of showable text.
pub(crate) fn show_frame_with(what: &Description, choices: &[&str], timeout_ms: u32) -> Option<Vec<u8>> {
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
    if choices.len() > MAX_CHOICES {
        return None;
    }
    put_u32(&mut message, u32::try_from(choices.len()).ok()?);
    for choice in choices {
        if !fits(choice, 1, MAX_CHOICE_BYTES) {
            return None;
        }
        put_string(&mut message, choice.as_bytes());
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
        CHOSE => Said::Chose(reader.u8()?),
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

/// What the person did in the window: `None` is the no (the button that declines, or the window closed), `Some(i)`
/// the button at place `i` of the show's choices.
pub(crate) type Pick = Option<u8>;

/// Where one question stands, by what its dialog program has said (protocol sections 6 and 7).
#[derive(Default)]
struct Course {
    showing: bool,
    /// How many buttons the show named besides the one that declines.
    choices: u8,
    /// What pledge stopped the dialog for, once it has: no longer wanted, or its own deadline.
    stopped: Option<Outcome<Pick>>,
}

impl Course {
    /// Takes one message of the dialog program; `Some` once the question is over. There is no message for which
    /// this is a yes. A button of the show is the most it reaches, and not one pledge sent stop before.
    fn take(&mut self, message: &[u8]) -> Option<Outcome<Pick>> {
        match said(message) {
            Some(Said::Showing(VERSION)) if !self.showing => {
                self.showing = true;
                None
            }
            Some(Said::Declined | Said::Closed(Cause::Window)) if self.showing => Some(Outcome::Answer(None)),
            Some(Said::Chose(place)) if self.showing && place < self.choices => {
                Some(self.stopped.unwrap_or(Outcome::Answer(Some(place))))
            }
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
    ticks: crate::ticks::Ticks,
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
            ticks: crate::ticks::Ticks::default(),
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
        let until = self.ticks.now() + wait.timeout;
        let _turn = match self.turn(wait, until) {
            Ok(turn) => turn,
            Err(outcome) => return outcome,
        };
        let left = Wait { timeout: until.saturating_duration_since(self.ticks.now()), cancelled: wait.cancelled };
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
                    if self.ticks.now() >= until {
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
    fn ask(
        &self,
        show: Vec<u8>,
        choices: u8,
        wait: &Wait<'_>,
        until: Instant,
        shown: &(dyn Fn() + Sync),
    ) -> Outcome<Pick> {
        const SLICE: Duration = Duration::from_millis(10);
        let mut command = Command::new(&self.program);
        // Nothing of pledge's own start reaches it: no argument, no variable.
        command.env_clear();
        #[cfg(test)]
        command.args(&self.arguments);
        let mut child = match command.stdin(Stdio::piped()).stdout(Stdio::piped()).stdio_only().spawn() {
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
        let show_by = self.ticks.now() + self.grace;
        let mut course = Course { choices, ..Course::default() };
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
            let now = self.ticks.now();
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

/// The button of a question that a touch follows, in the window's words.
pub(crate) const GO_ON: &str = "Go on to the touch";
/// The buttons of the question about an unknown program.
pub(crate) const ADMIT_ONCE: &str = "Admit once";
pub(crate) const ADMIT_GENERALLY: &str = "Admit generally";
pub(crate) const BLOCK: &str = "Block this program";

impl ProcessDialogs {
    /// Shows `what` with the buttons `choices` beside the one that declines, in its turn, and gives what the person
    /// did. Never a yes: the button is a step before a touch, or an answer that only narrows.
    fn pick(&self, what: &Description, choices: &[&str], wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<Pick> {
        let until = self.ticks.now() + wait.timeout;
        let _turn = match self.turn(wait, until) {
            Ok(turn) => turn,
            Err(outcome) => return outcome,
        };
        if (wait.cancelled)() {
            return Outcome::Cancelled;
        }
        let left = until.saturating_duration_since(self.ticks.now());
        if left.is_zero() {
            return Outcome::Timeout;
        }
        let timeout_ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).max(1);
        let Some(show) = show_frame_with(what, choices, timeout_ms) else {
            eprintln!("pledge: a question cannot be shown: it breaks a bound or holds text the dialog cannot show");
            return Outcome::Unavailable;
        };
        let Ok(count) = u8::try_from(choices.len()) else { return Outcome::Unavailable };
        self.ask(show, count, wait, until, shown)
    }
}

impl Dialogs for ProcessDialogs {
    /// Asked in the window: block, decline once, admit once, admit generally where `general`. The window's yes is
    /// a click, so that the caller asks for a touch before it takes "generally" (`answers_by_click`).
    fn ask_admission(&self, program: &str, what: &Description, general: bool, wait: &Wait<'_>) -> Outcome<Admission> {
        let mut shows = Description {
            title: "an unknown program asks to use your SSH key".into(),
            fields: vec![("program", program.to_owned())],
        };
        shows.fields.extend(what.fields.iter().cloned());
        shows.fields.insert(1, ("what", what.title.clone()));
        let mut answers = vec![(ADMIT_ONCE, Admission::AdmitOnce)];
        if general {
            answers.push((ADMIT_GENERALLY, Admission::AdmitGenerally));
        }
        answers.push((BLOCK, Admission::Block));
        let labels: Vec<&str> = answers.iter().map(|(label, _)| *label).collect();
        self.pick(&shows, &labels, wait, &|| {}).and_then(|pick| {
            Outcome::Answer(match pick {
                None => Admission::DeclineOnce,
                Some(place) => answers.get(usize::from(place)).map_or(Admission::DeclineOnce, |(_, answer)| *answer),
            })
        })
    }

    /// Cannot be asked by the dialog program: the answer wanted is a yes.
    fn presence(&self, program: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.elsewhere(wait, |rest, wait| rest.presence(program, what, wait))
    }

    /// Cannot be asked by the dialog program: the answer wanted is a yes.
    fn confirm(&self, question: &str, wait: &Wait<'_>) -> Outcome<bool> {
        self.elsewhere(wait, |rest, wait| rest.confirm(question, wait))
    }

    /// Asked in the window, with one button that goes on to the key holder's prompt. `true` is that button and no
    /// more: the touch that follows is the yes.
    fn go_on(&self, _question: &str, what: &Description, wait: &Wait<'_>) -> Outcome<bool> {
        self.pick(what, &[GO_ON], wait, &|| {}).and_then(|pick| Outcome::Answer(pick.is_some()))
    }

    fn answers_by_click(&self) -> bool {
        true
    }

    /// Shows the request. `Answer(false)` is the person's no; there is no `Answer(true)`.
    fn show_request(&self, what: &Description, wait: &Wait<'_>, shown: &(dyn Fn() + Sync)) -> Outcome<bool> {
        self.pick(what, &[], wait, shown).and_then(|_| Outcome::Answer(false))
    }

    /// The dialog program shows questions only: told beside it, or on pledge's standard error.
    fn tell(&self, text: &str) {
        match &self.rest {
            Some(rest) => rest.tell(text),
            None => eprintln!("pledge: {text}"),
        }
    }
}

/// Dialogs shown by `program`, started with `arguments` (a shell that stands in for a dialog program), on the clock
/// `ticks`: the time to show a window and to close one passes as the test moves it. `rest` as in
/// [`ProcessDialogs::beside`].
#[cfg(test)]
pub(crate) fn on_clock(
    program: PathBuf,
    arguments: &[&'static str],
    ticks: crate::ticks::Ticks,
    rest: Arc<dyn Dialogs>,
) -> ProcessDialogs {
    ProcessDialogs { arguments: arguments.to_vec(), ticks, ..ProcessDialogs::beside(program, rest) }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;
    #[cfg(target_os = "macos")]
    use crate::testing::guard::ran;
    use crate::testing::guard::{HANG_GUARD, holds, recv};
    use crate::ticks::Hand;

    fn description(title: &str) -> Description {
        Description { title: title.into(), fields: vec![("action", "restart".into()), ("host", "a.example".into())] }
    }

    /// Dialogs on a clock that stands unless `hand` moves it: no program is called broken for being slow to start.
    fn dialogs(program: &Path, arguments: &[&'static str], hand: &Hand) -> ProcessDialogs {
        let ticks = hand.ticks();
        ProcessDialogs { arguments: arguments.to_vec(), ticks, ..ProcessDialogs::new(program.to_path_buf()) }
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
        assert_eq!(page.len(), 9, "examples on the page");
        assert_eq!(show_frame(&description("a request"), 60_000), Some(example("show")));
        assert_eq!(show_frame_with(&description("a request"), &[GO_ON], 60_000), Some(example("show with a button")));
        assert_eq!(stop_frame(), example("stop"));
        for (name, wanted) in [
            ("showing", Said::Showing(2)),
            ("declined", Said::Declined),
            ("chose the first button", Said::Chose(0)),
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
        messages.push(vec![SHOWING, 0, 0, 0, 2, 0]);
        for showing in [false, true] {
            for choices in [0, 1, 3] {
                for stopped in [None, Some(Outcome::Cancelled), Some(Outcome::Timeout)] {
                    for message in &messages {
                        let mut course = Course { showing, choices, stopped };
                        let outcome = course.take(message);
                        // The most it reaches is a button of the show, and only one that is there, from a window
                        // that is up, and not after a stop.
                        if let Some(Outcome::Answer(Some(place))) = outcome {
                            assert!(showing && place < choices && stopped.is_none(), "{message:02x?}");
                        }
                        // What the page does not know ends the question as one that could not be asked.
                        if said(message).is_none() {
                            assert_eq!(outcome, Some(Outcome::Unavailable), "{message:02x?}");
                        }
                    }
                }
            }
        }
        // The person's no counts only from a window that was up; a stop only if pledge sent one.
        let take = |showing, choices, stopped, message: &[u8]| Course { showing, choices, stopped }.take(message);
        assert_eq!(take(true, 0, None, &[DECLINED]), Some(Outcome::Answer(None)));
        assert_eq!(take(true, 0, None, &[CLOSED, 3]), Some(Outcome::Answer(None)));
        assert_eq!(take(false, 0, None, &[DECLINED]), Some(Outcome::Unavailable));
        assert_eq!(take(false, 0, None, &[CLOSED, 3]), Some(Outcome::Unavailable));
        assert_eq!(take(true, 0, None, &[CLOSED, 2]), Some(Outcome::Unavailable));
        assert_eq!(take(false, 0, Some(Outcome::Cancelled), &[CLOSED, 2]), Some(Outcome::Cancelled));
        assert_eq!(take(false, 0, None, &[CLOSED, 1]), Some(Outcome::Timeout));
        assert_eq!(take(true, 0, None, &[SHOWING, 0, 0, 0, 2]), Some(Outcome::Unavailable), "showing twice");
        assert_eq!(take(false, 0, None, &[SHOWING, 0, 0, 0, 1]), Some(Outcome::Unavailable), "another version");
        assert_eq!(take(false, 0, None, &[SHOWING, 0, 0, 0, 2]), None);
        // A button: the one that was named, from a window that was up; a show without buttons has none to press.
        assert_eq!(take(true, 2, None, &[CHOSE, 1]), Some(Outcome::Answer(Some(1))));
        assert_eq!(take(true, 2, None, &[CHOSE, 2]), Some(Outcome::Unavailable), "a button that was not named");
        assert_eq!(take(true, 0, None, &[CHOSE, 0]), Some(Outcome::Unavailable), "no buttons in the show");
        assert_eq!(take(false, 1, None, &[CHOSE, 0]), Some(Outcome::Unavailable), "before showing");
        assert_eq!(take(true, 1, Some(Outcome::Cancelled), &[CHOSE, 0]), Some(Outcome::Cancelled), "after stop");
        assert_eq!(take(true, 1, Some(Outcome::Cancelled), &[DECLINED]), Some(Outcome::Answer(None)), "a no stands");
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
        let none = dialogs(Path::new("/nonexistent/pledge-dialog"), &[], &Hand::new());
        let second = Wait::up_to(HANG_GUARD);
        for (what, description) in &broken {
            assert_eq!(show_frame(description, 1), None, "{what}");
            assert_eq!(none.ask_request(description, &second), Outcome::Unavailable, "{what}");
        }
        assert_eq!(show_frame(&with("t", "l", "v"), 0), None, "a timeout of 0");
        assert_eq!(none.ask_request(&most, &second), Outcome::Unavailable, "a program that cannot be started");
        // The buttons are bounded too: at most three, each of 1 to 64 bytes of text that can be shown.
        let one = description("t");
        let long = "b".repeat(MAX_CHOICE_BYTES);
        assert!(show_frame_with(&one, &["a", "b", &long], 1).is_some(), "the most buttons");
        for (what, choices) in [
            ("too many buttons", vec!["a", "b", "c", "d"]),
            ("a button with no label", vec![""]),
            ("a line break in a label", vec!["a\nb"]),
            ("a bidirectional mark in a label", vec!["a\u{202e}b"]),
        ] {
            assert_eq!(show_frame_with(&one, &choices, 1), None, "{what}");
        }
        assert_eq!(show_frame_with(&one, &[&format!("{long}b")], 1), None, "a label of 65 bytes");
        // What is asked in a window and cannot be shown is not asked; the touch itself is not asked in it at all.
        assert_eq!(none.presence("p", &most, &second), Outcome::Unavailable);
        assert_eq!(none.confirm("q", &second), Outcome::Unavailable);
        assert_eq!(none.ask_admission("p", &most, true, &second), Outcome::Unavailable);
        assert_eq!(none.go_on("q", &most, &second), Outcome::Unavailable);
    }

    /// A shell that says the window is up (version 2) and then writes `then`, which is octal escapes for `printf`,
    /// and waits: it stands in for the dialog program.
    fn saying(then: &'static str) -> Vec<&'static str> {
        let script: &'static str = Box::leak(
            format!(r"printf '\000\000\000\005\003\000\000\000\002'; printf '{then}'; exec /bin/cat 3>&1 >/dev/null")
                .into_boxed_str(),
        );
        vec!["-c", script]
    }

    const CHOSE_FIRST: &str = r"\000\000\000\002\006\000";
    const CHOSE_SECOND: &str = r"\000\000\000\002\006\001";
    const CHOSE_THIRD: &str = r"\000\000\000\002\006\002";
    const CHOSE_FOURTH: &str = r"\000\000\000\002\006\003";
    const DECLINED_FRAME: &str = r"\000\000\000\001\004";

    #[test]
    fn a_button_that_goes_on_is_not_a_yes_and_the_other_ways_out_are_a_no_or_no_answer() {
        let minute = Wait::up_to(HANG_GUARD);
        let ask = |then: &'static str| {
            let arguments = saying(then);
            dialogs(Path::new("/bin/sh"), &arguments, &Hand::new()).go_on("q", &description("t"), &minute)
        };
        assert_eq!(ask(CHOSE_FIRST), Outcome::Answer(true), "the one button");
        assert_eq!(ask(DECLINED_FRAME), Outcome::Answer(false));
        assert_eq!(ask(CHOSE_SECOND), Outcome::Unavailable, "a button that is not there");
        assert_eq!(ask(r"\000\000\000\002\005\003"), Outcome::Answer(false), "the window closed");
        // A request has no button to press.
        let arguments = saying(CHOSE_FIRST);
        let dialogs = dialogs(Path::new("/bin/sh"), &arguments, &Hand::new());
        assert_eq!(dialogs.ask_request(&description("t"), &minute), Outcome::Unavailable);
    }

    #[test]
    fn each_button_of_the_question_about_an_unknown_program_is_one_answer_and_decline_is_no_admission() {
        let minute = Wait::up_to(HANG_GUARD);
        let ask = |then: &'static str, general: bool| {
            let arguments = saying(then);
            dialogs(Path::new("/bin/sh"), &arguments, &Hand::new()).ask_admission(
                "/usr/bin/git",
                &description("sign in over SSH"),
                general,
                &minute,
            )
        };
        // With "generally": once, generally, block.
        assert_eq!(ask(CHOSE_FIRST, true), Outcome::Answer(Admission::AdmitOnce));
        assert_eq!(ask(CHOSE_SECOND, true), Outcome::Answer(Admission::AdmitGenerally));
        assert_eq!(ask(CHOSE_THIRD, true), Outcome::Answer(Admission::Block));
        assert_eq!(ask(CHOSE_FOURTH, true), Outcome::Unavailable);
        assert_eq!(ask(DECLINED_FRAME, true), Outcome::Answer(Admission::DeclineOnce));
        // Without it, "generally" is not a button: the second is block, and there is no third.
        assert_eq!(ask(CHOSE_FIRST, false), Outcome::Answer(Admission::AdmitOnce));
        assert_eq!(ask(CHOSE_SECOND, false), Outcome::Answer(Admission::Block));
        assert_eq!(ask(CHOSE_THIRD, false), Outcome::Unavailable);
    }

    /// A program that says the window is up and then neither answers nor closes: a shell stands in for it.
    #[test]
    fn a_dialog_program_that_does_not_close_is_ended_and_the_question_could_not_be_asked() {
        let deaf = ["-c", r"printf '\000\000\000\005\003\000\000\000\002'; exec /bin/sleep 86400"];
        let hand = Hand::new();
        let dialogs = dialogs(Path::new("/bin/sh"), &deaf, &hand);
        let (up, is_up) = std::sync::mpsc::channel();
        let asked = thread::spawn(move || {
            let wait = Wait::up_to(Hand::secs(60));
            dialogs.show_request(&description("t"), &wait, &|| up.send(()).expect("the test waits"))
        });
        recv("the window is up", &is_up);
        // The deadline passes: pledge says stop, and gives the program its time to close.
        hand.advance(Hand::secs(60));
        hand.looked_again();
        assert!(!asked.is_finished(), "before the stop's time was up");
        hand.advance(GRACE);
        holds("the program that does not close is ended", || asked.is_finished());
        assert_eq!(asked.join().expect("thread"), Outcome::Unavailable);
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
            Wait::up_to(HANG_GUARD)
        }

        #[test]
        fn the_person_can_decline_or_close_the_window_and_both_are_a_no() {
            let Some(program) = scripted() else { return };
            let dialogs = ProcessDialogs::new(program);
            assert_eq!(dialogs.ask_request(&description("a request [decline]"), &minute()), Outcome::Answer(false));
            assert_eq!(dialogs.ask_request(&description("a request [close]"), &minute()), Outcome::Answer(false));
        }

        #[test]
        fn a_button_reaches_pledge_as_its_place_and_one_the_show_did_not_name_is_no_answer() {
            let Some(program) = scripted() else { return };
            let dialogs = ProcessDialogs::new(program);
            assert_eq!(dialogs.go_on("q", &description("set up [choose 0]"), &minute()), Outcome::Answer(true));
            assert_eq!(dialogs.go_on("q", &description("set up [decline]"), &minute()), Outcome::Answer(false));
            assert_eq!(dialogs.go_on("q", &description("set up [choose 1]"), &minute()), Outcome::Unavailable);
            // A request names no button.
            assert_eq!(dialogs.ask_request(&description("a request [choose 0]"), &minute()), Outcome::Unavailable);
        }

        /// Dialogs of `program` on a clock of the test's own.
        fn clocked(program: &Path) -> (Arc<ProcessDialogs>, Hand) {
            let hand = Hand::new();
            (Arc::new(super::dialogs(program, &[], &hand)), hand)
        }

        /// The request `title` of `dialogs`, asked on a thread of its own; returns once the window is up.
        fn up(dialogs: &Arc<ProcessDialogs>, title: &str, wait: Duration) -> thread::JoinHandle<Outcome<bool>> {
            let (dialogs, what) = (Arc::clone(dialogs), description(title));
            let (up, is_up) = std::sync::mpsc::channel();
            let asked = thread::spawn(move || {
                dialogs.show_request(&what, &Wait::up_to(wait), &|| up.send(()).expect("the test waits"))
            });
            recv("the window is up", &is_up);
            asked
        }

        #[test]
        fn the_dialog_closes_at_the_deadline_and_on_stop() {
            let Some(program) = scripted() else { return };
            let (dialogs, hand) = clocked(&program);
            let held = description("nobody answers [hold]");
            // The dialog's own timeout, while pledge's clock stands: the program's own time, waited for as its answer.
            let (own, until) = (Arc::clone(&dialogs), hand.ticks().now() + HANG_GUARD);
            let show = show_frame(&held, 200).expect("a show");
            let outcome = ran("the program closes at its deadline", move || own.ask(show, 0, &minute(), until, &|| {}));
            assert_eq!(outcome, Outcome::Timeout, "closed at its deadline");
            // pledge's deadline.
            let asked = up(&dialogs, "nobody answers [hold]", Hand::secs(60));
            hand.advance(Hand::secs(60));
            holds("the window closes at pledge's deadline", || asked.is_finished());
            assert_eq!(asked.join().expect("thread"), Outcome::Timeout);
            // No longer wanted.
            let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (up, is_up) = std::sync::mpsc::channel();
            let (asking, no_more) = (Arc::clone(&dialogs), Arc::clone(&cancelled));
            let asked = thread::spawn(move || {
                let cancelled = || no_more.load(std::sync::atomic::Ordering::SeqCst);
                let wait = Wait { timeout: HANG_GUARD, cancelled: &cancelled };
                asking.show_request(&held, &wait, &|| up.send(()).expect("the test waits"))
            });
            recv("the window is up", &is_up);
            cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
            holds("the window goes on stop", || asked.is_finished());
            assert_eq!(asked.join().expect("thread"), Outcome::Cancelled);
        }

        #[test]
        fn a_dialog_program_that_dies_or_says_what_the_page_does_not_know_is_never_a_yes_and_not_a_no() {
            let Some(program) = scripted() else { return };
            // pledge's clock stands: none of these is ended by a time pledge gives a program.
            let (dialogs, hand) = clocked(&program);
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
                "say 0600",
                "say 0300000002",
                "say 0502",
                "no such step",
            ] {
                let (asking, what) = (Arc::clone(&dialogs), description(&format!("a request [{step}]")));
                let outcome = ran(step, move || asking.ask_request(&what, &minute()));
                assert_eq!(outcome, Outcome::Unavailable, "{step}");
            }
            // The window never comes up: pledge's time to show it passes.
            let mute = thread::spawn(move || dialogs.ask_request(&description("a request [mute]"), &minute()));
            holds("the program that shows nothing is given up", || {
                hand.advance(GRACE);
                mute.is_finished()
            });
            assert_eq!(mute.join().expect("thread"), Outcome::Unavailable);
        }

        #[test]
        fn one_dialog_at_a_time_and_the_wait_counts() {
            let Some(program) = scripted() else { return };
            let (dialogs, hand) = clocked(&program);
            let first = up(&dialogs, "first [hold]", Hand::secs(60));
            let behind = |title: &str, wait: Duration| {
                let (dialogs, what) = (Arc::clone(&dialogs), description(title));
                let asked = thread::spawn(move || dialogs.ask_request(&what, &Wait::up_to(wait)));
                holds("it waits for its turn", || hand.looks(asked.thread().id()) >= 2 || asked.is_finished());
                assert!(!asked.is_finished(), "answered while another dialog was open");
                asked
            };
            // Gives up at its own deadline, behind the first.
            let second = behind("second [decline]", Hand::secs(10));
            hand.advance(Hand::secs(10));
            assert_eq!(second.join().expect("thread"), Outcome::Timeout);
            // Has the time to wait for its turn, which comes when the first's has passed.
            let third = behind("third [decline]", Hand::secs(600));
            hand.advance(Hand::secs(60));
            holds("the third gets its turn", || third.is_finished());
            assert_eq!(first.join().expect("thread"), Outcome::Timeout);
            assert_eq!(third.join().expect("thread"), Outcome::Answer(false));
        }
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = crate::testing::TestDir::new("fd-dialog");
        let report = dir.path().join("report");
        let leak = Leak::new();
        let script: &'static str = Box::leak(leak.script(&report).into_boxed_str());
        let dialogs = dialogs(Path::new("/bin/sh"), &["-c", script], &Hand::new());
        let asked = dialogs.ask_request(&description("t"), &Wait::up_to(HANG_GUARD));
        assert_eq!(asked, Outcome::Unavailable);
        assert_free(&report, "the dialog program");
    }
}
