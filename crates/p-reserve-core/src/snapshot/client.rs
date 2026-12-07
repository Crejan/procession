//! preserve's end of the helper on a Mac: a connection to the helper's Mach service with the helper's code signing
//! requirement on it (the team of preserve's own signature, the helper's identifier), one request at a time, and the
//! reply read as the answer to that request. The connection lasts as long as the client: a hold is released with it
//! if the client is killed (hand check H6).

use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use p_ermit::xpc::{self, Connection, End, Event};

use super::protocol::{HELPER_IDENTIFIER, Hold, Reply, Request};
use super::source::{HelperError, SnapshotHelper};

/// How long a reply may take: a snapshot and its mount are quick, but `launchd` starts the helper at the first message.
const REPLY: Duration = Duration::from_secs(600);

/// The helper, connected.
pub struct Helper {
    connection: Arc<dyn Connection>,
    replies: Mutex<Receiver<Option<Vec<u8>>>>,
    ended: Arc<OnceLock<End>>,
    reply: Duration,
}

impl Helper {
    /// Connects, with the requirement on the helper set before anything is sent. No message is sent yet.
    ///
    /// # Errors
    ///
    /// Why there is no connection: this program has no team or its signature cannot be read, or libxpc gives none.
    pub fn connect() -> Result<Helper, HelperError> {
        let unreachable = |why: String| Err(HelperError::Unreachable(why));
        match xpc::own_team() {
            xpc::OwnTeam::Team(team) => Helper::connect_for(&team, REPLY),
            xpc::OwnTeam::NoTeam => unreachable("this program is signed by no team".to_owned()),
            xpc::OwnTeam::NotRead(why) => unreachable(format!("this program's own signature could not be read: {why}")),
        }
    }

    /// As [`Helper::connect`] for the helper of `team`, and with a reply that may take `reply` at most. For the hand
    /// script's tool, which must reach the helper from a program that is signed by no team or by another one.
    ///
    /// # Errors
    ///
    /// Why there is no connection.
    pub fn connect_for(team: &str, reply: Duration) -> Result<Helper, HelperError> {
        let unreachable = |why: &str| HelperError::Unreachable(why.to_owned());
        let requirement = xpc::developer_id_requirement(team, HELPER_IDENTIFIER)
            .ok_or_else(|| unreachable("the team of this program's signature is not a team identifier"))?;
        let (messages, replies) = mpsc::channel();
        let ended = Arc::new(OnceLock::new());
        let seen = Arc::clone(&ended);
        let connection = xpc::connect(
            HELPER_IDENTIFIER,
            &requirement,
            Box::new(move |event| match event {
                Event::Data(bytes) => messages.send(Some(bytes.to_vec())).is_err(),
                Event::End(end) => {
                    let _ = seen.set(end);
                    let _ = messages.send(None);
                    true
                }
            }),
        )
        .map_err(HelperError::Unreachable)?;
        Ok(Helper { connection, replies: Mutex::new(replies), ended, reply })
    }

    fn ask(&self, request: Request) -> Result<Reply, HelperError> {
        let replies = self.replies.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(end) = self.ended.get() {
            return Err(HelperError::Unreachable(format!("the connection has ended: {end:?}")));
        }
        self.connection.send(&request.encode());
        match replies.recv_timeout(self.reply) {
            Ok(Some(bytes)) => Reply::parse(&bytes, request)
                .ok_or_else(|| HelperError::Unreachable("an answer that is none".to_owned())),
            Ok(None) => Err(HelperError::Unreachable(match self.ended.get() {
                Some(End::Invalid) => "the helper is not installed or not started".to_owned(),
                Some(End::Requirement) => "the helper does not satisfy preserve's requirement".to_owned(),
                other => format!("the connection ended before the answer: {other:?}"),
            })),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                Err(HelperError::Unreachable("no answer".to_owned()))
            }
        }
    }
}

impl SnapshotHelper for Helper {
    fn take(&self) -> Result<Hold, HelperError> {
        match self.ask(Request::Take)? {
            Reply::Taken(hold) => Ok(hold),
            Reply::Refused(code) => Err(HelperError::Refused(code)),
            _ => Err(HelperError::Unreachable("an answer that is not to the request".to_owned())),
        }
    }

    fn release(&self, hold: &Hold) -> Result<(), HelperError> {
        match self.ask(Request::Release(hold.number))? {
            Reply::Released => Ok(()),
            Reply::Refused(code) => Err(HelperError::Refused(code)),
            _ => Err(HelperError::Unreachable("an answer that is not to the request".to_owned())),
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.ended.get_or_init(|| End::Ours);
        self.connection.cancel();
    }
}
