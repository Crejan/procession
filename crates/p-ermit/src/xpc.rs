//! libxpc and Security.framework, for the programs of procession that talk over a Mach service with a code signing
//! requirement on the peer: pledge's client of its key holder, preserve's client of its root helper, and the listeners
//! of that helper and of pledge's bound key service. One message is a dictionary of one member `frame`, data; what the bytes mean is the caller's.
//!
//! What needs no Mac is here for every system: [`Event`], [`End`], [`Connection`], [`Peer`] and [`Handler`], so that
//! a caller's logic is tested against a model of libxpc. The calls into libxpc are in `mac`, which builds for macOS
//! only; [`connect`], [`listen`], [`serve`] and [`own_team`] are re-exported from it.
//!
//! The declarations are those of `xpc/xpc.h`, `xpc/connection.h`, `dispatch/queue.h`, `Security/SecCode.h` and
//! `CoreFoundation` as they are known, not read from an SDK: a Linux guest can type-check them for
//! `aarch64-apple-darwin` and cannot link or run them.

use std::sync::Arc;

/// Why a connection ended, or what was wrong with what it delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// `XPC_ERROR_CONNECTION_INVALID`: the name is not served, or the connection is cancelled.
    Invalid,
    /// `XPC_ERROR_CONNECTION_INTERRUPTED`: the program at the other end ended or let the connection go.
    Interrupted,
    /// `XPC_ERROR_PEER_CODE_SIGNING_REQUIREMENT`: what arrived is from a sender the requirement does not hold of.
    Requirement,
    /// A message that is not a dictionary of one member `frame` holding data.
    NotAFrame,
    /// An error this module has no name for.
    Other,
    /// The caller cancelled it. Libxpc never says this; callers record it before they cancel, so that the "invalid"
    /// that a cancel brings is not read as a service that is not there.
    Ours,
}

/// What the event handler of a connection is given.
#[derive(Debug)]
pub enum Event<'a> {
    /// A message that is a dictionary whose one member `frame` is data: those bytes.
    Data(&'a [u8]),
    /// An error, or a message of another form.
    End(End),
}

/// What handles the events of one connection, on libxpc's serial queue, one at a time. `true`: the connection is to be
/// cancelled and nothing more is wanted from it.
pub type Handler = Box<dyn Fn(Event<'_>) -> bool + Send + Sync>;

/// A connection to a Mach service, as a client uses one.
pub trait Connection: Send + Sync {
    /// Sends one message, a dictionary whose one member `frame` is the data `frame`.
    fn send(&self, frame: &[u8]);
    /// Ends the connection; nothing sent later is delivered.
    fn cancel(&self);
}

/// The other end of one connection a listener accepted.
pub trait Peer: Send + Sync {
    /// The effective user of the process at the other end, from the connection and not from a message
    /// (`xpc_connection_get_euid`).
    fn user(&self) -> u32;
    /// The process at the other end, from the connection (`xpc_connection_get_pid`). A process id says nothing by
    /// itself: the requirement judges each message, and what is read by this id can only narrow that.
    fn process(&self) -> i32;
    /// Sends one message that holds `frame`.
    fn send(&self, frame: &[u8]);
    /// Ends the connection.
    fn cancel(&self);
}

/// Makes the handler of each connection a listener accepts. It is called on libxpc's serial queue.
pub type Accept = Box<dyn Fn(Arc<dyn Peer>) -> Handler + Send + Sync>;

/// A team identifier: ten capital letters or digits.
#[must_use]
pub fn is_team(team: &str) -> bool {
    team.len() == 10 && team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// The code signing requirement of a program of `team` under `identifier`: Apple's anchor for a Developer ID
/// Application certificate (leaf extension 1.2.840.113635.100.6.1.13), that team, and that identifier. `None` for a
/// team that is none or an identifier outside letters, digits, dots and hyphens, so that neither can end the quotes
/// they stand in.
#[must_use]
pub fn developer_id_requirement(team: &str, identifier: &str) -> Option<String> {
    let identifier_ok =
        !identifier.is_empty() && identifier.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    (is_team(team) && identifier_ok).then(|| {
        format!(
            "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
             leaf[subject.OU] = \"{team}\" and identifier \"{identifier}\""
        )
    })
}

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{connect, listen, own_team, serve};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_requirement_names_the_team_and_the_identifier_and_neither_can_end_its_quotes() {
        assert_eq!(
            developer_id_requirement("ABCDE12345", "org.example.app").as_deref(),
            Some(
                "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
                 leaf[subject.OU] = \"ABCDE12345\" and identifier \"org.example.app\""
            )
        );
        for (team, identifier) in [
            ("abcde12345", "a.b"),
            ("ABCDE1234", "a.b"),
            ("ABCDE12345\"", "a.b"),
            ("ABCDE12345", ""),
            ("ABCDE12345", "a\" or true"),
            ("ABCDE12345", "a b"),
        ] {
            assert_eq!(developer_id_requirement(team, identifier), None, "{team} {identifier}");
        }
    }
}
