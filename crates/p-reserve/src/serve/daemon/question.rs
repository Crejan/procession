//! The question for the person's yes before a repository's contents are handed out
//! (`what-widens-on-preserves-socket`, point 3; `doc/socket-protocol.md`, "Questions").
//!
//! **One gate.** Every request of [`proto::CONTENTS`] that this daemon serves comes through [`Daemon::persons_yes`]
//! on its connection's reading thread before anything of the repository is looked at.
//!
//! **A yes is the connection's.** It holds until the connection closes, and at most 30 minutes.
//!
//! **One question at a time.** The person sees one prompt, and what it names is what a yes gives; another
//! connection's request waits its turn.
//!
//! **Closed once.** The owner's answer, a front end's `decline`, the deadline and the end of the connection each close
//! it; the first under the daemon's lock wins. Only the owner's own authentication closes it with a yes: nothing on
//! the socket does. A no ends every request of that connection that was waiting by then, so that a client that sent
//! thirty does not put thirty prompts on the screen.

use std::time::{Instant, SystemTime};

use serde_json::{Value, json};

use super::browse::Refusal;
use super::{Daemon, State, answer_bytes, log, unix};
use crate::owner::{self, Owner, POLL, Reading, Yes};
use crate::serve::proto::{self, Code, Topic};

/// How a question ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Closed {
    Approved,
    Declined,
    TimedOut,
    Gone,
}

impl Closed {
    fn name(self) -> &'static str {
        match self {
            Closed::Approved => "approved",
            Closed::Declined => "declined",
            Closed::TimedOut => "timed-out",
            Closed::Gone => "connection-closed",
        }
    }
}

/// The question that is on the screen. It stays here, closed or not, until its prompt has been taken off.
pub(super) struct Asking {
    id: String,
    conn: u64,
    targets: Vec<String>,
    /// When it closes by itself, in seconds of the Unix epoch.
    deadline: u64,
    closed: Option<Closed>,
}

impl Asking {
    fn json(&self) -> Value {
        let mut question =
            json!({"question": self.id, "asks": "browse", "targets": self.targets, "deadline": self.deadline});
        if let Some(closed) = self.closed {
            question["closed"] = json!(closed.name());
        }
        question
    }
}

impl State {
    /// The open questions, as `status` lists them.
    pub(super) fn open_questions(&self) -> Vec<Value> {
        self.asking.iter().filter(|a| a.closed.is_none()).map(Asking::json).collect()
    }

    /// Close the open question, give its connection what the end means, and tell the subscribers. Nothing happens
    /// where none is open.
    fn close_question(&mut self, how: Closed) {
        let Some(asking) = self.asking.as_mut().filter(|a| a.closed.is_none()) else { return };
        asking.closed = Some(how);
        let (conn, value) = (asking.conn, asking.json());
        if let Some(conn) = self.conns.get_mut(&conn) {
            if how == Closed::Approved {
                conn.yes = Some(Yes::given(Instant::now(), SystemTime::now()));
            } else {
                conn.no = Some((conn.arrived, how));
            }
        }
        self.emit(Topic::Questions, "question", None, &value);
    }

    /// `conn` is gone: a question asked for it closes.
    pub(super) fn withdraw(&mut self, conn: u64) {
        if self.asking.as_ref().is_some_and(|a| a.conn == conn) {
            self.close_question(Closed::Gone);
        }
    }
}

fn refused(how: Closed) -> Refusal {
    (Code::Refused, Some(how.name()))
}

impl Daemon {
    /// Return once the person's yes holds for `conn`, asking for it where it does not. `arrival` is the number of the
    /// request that waits.
    pub(super) fn persons_yes(&self, conn: u64, arrival: u64) -> Result<(), Refusal> {
        let owner = match &self.reading {
            Reading::Free => return Ok(()),
            Reading::Asks(owner) => owner,
            Reading::Never => return Err((Code::Unsupported, None)),
        };
        loop {
            {
                let mut state = self.lock();
                let Some(c) = state.conns.get(&conn) else { return Err(refused(Closed::Gone)) };
                if let Some((through, how)) = c.no
                    && arrival <= through
                {
                    return Err(refused(how));
                }
                if c.yes.is_some_and(|yes| yes.holds(Instant::now(), SystemTime::now())) {
                    return Ok(());
                }
                if self.stopping() {
                    return Err((Code::ShuttingDown, None));
                }
                if state.asking.is_none() {
                    let program = c.program.clone();
                    self.open_question(&mut state, conn);
                    drop(state);
                    return self.put(owner.as_ref(), program.as_deref());
                }
            }
            self.wait_a_turn(|| format!("conn {conn}"));
        }
    }

    /// The question for `conn` is open: on the list and told. It names every declared target, since the yes is the
    /// connection's, whichever of them it reads.
    fn open_question(&self, state: &mut State, conn: u64) {
        state.next_question += 1;
        let asking = Asking {
            id: format!("q-{:08x}-{}", self.boot as u32, state.next_question),
            conn,
            targets: self.config().target.iter().map(|t| t.name.clone()).collect(),
            deadline: unix(SystemTime::now() + self.deadline),
            closed: None,
        };
        let value = asking.json();
        state.asking = Some(asking);
        state.emit(Topic::Questions, "question", None, &value);
    }

    /// Put the open question on the owner's screen, wait until something closes it, and take it off.
    fn put(&self, owner: &dyn Owner, program: Option<&str>) -> Result<(), Refusal> {
        let config = self.config();
        let targets: Vec<&str> = config.target.iter().map(|t| t.name.as_str()).collect();
        let reason = owner::reason("show and restore files", &targets, program);
        let until = self.question_time() + self.deadline;
        let mut prompt = owner.ask(&reason);
        let how = loop {
            let answer = prompt.answer(POLL);
            let mut state = self.lock();
            // A yes that comes after the deadline is none.
            if self.question_time() >= until {
                state.close_question(Closed::TimedOut);
            } else if let Some(yes) = answer {
                state.close_question(if yes { Closed::Approved } else { Closed::Declined });
            }
            if let Some(how) = state.asking.as_ref().and_then(|a| a.closed) {
                break how;
            }
        };
        // Off the screen first, so that the next question's prompt does not meet this one.
        drop(prompt);
        self.lock().asking = None;
        log(&format!("the question for a repository's contents is closed: {}", how.name()));
        if how == Closed::Approved { Ok(()) } else { Err(refused(how)) }
    }

    /// `decline`: a front end's no.
    pub(super) fn decline(&self, conn: u64, id: &str, question: &str) {
        let mut state = self.lock();
        if !self.can.contains(&"questions") {
            state.send(conn, proto::error(Some(id), Code::Unsupported, None, None));
            return;
        }
        if !state.asking.as_ref().is_some_and(|a| a.id == question && a.closed.is_none()) {
            state.send(conn, proto::error(Some(id), Code::NotFound, None, None));
            return;
        }
        state.close_question(Closed::Declined);
        let value = state.asking.as_ref().map(Asking::json);
        state.send(conn, answer_bytes(id, json!({"question": value})));
    }
}
